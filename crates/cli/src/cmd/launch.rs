use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use applist_core::desktop::plan_launch;
use clap::Args;
use console::style;

use crate::cmd::find_app;

const TERMINALS: [&str; 8] = [
    "x-terminal-emulator",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "gnome-terminal",
    "konsole",
    "xterm",
];

#[derive(Args)]
pub struct Launch {
    /// Desktop entry ID (use applist search to find it)
    query: String,

    /// Print the command without executing it
    #[arg(long)]
    dry_run: bool,
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let path = Path::new(program);
        return path.is_file().then(|| path.to_path_buf());
    }

    let path = env::var_os("PATH")?;

    env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn terminal_command(program: &str, args: &[String]) -> Option<(PathBuf, Vec<String>)> {
    let terminal = env::var("TERMINAL")
        .ok()
        .filter(|value| !value.is_empty())
        .and_then(|value| find_in_path(&value))
        .or_else(|| {
            TERMINALS
                .iter()
                .find_map(|candidate| find_in_path(candidate))
        })?;

    let name = terminal.file_name()?.to_string_lossy().to_string();
    let mut command_args: Vec<String> = match name.as_str() {
        "gnome-terminal" | "konsole" => vec!["--".to_string()],
        "wezterm" => vec!["start".to_string(), "--".to_string()],
        _ => vec!["-e".to_string()],
    };

    command_args.push(program.to_string());
    command_args.extend(args.iter().cloned());

    Some((terminal, command_args))
}

fn shell_word(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_-./:=+@%".contains(ch))
    {
        return value.to_string();
    }

    format!("'{}'", value.replace('\'', "'\\''"))
}

fn format_command(program: &str, args: &[String]) -> String {
    let mut parts = vec![shell_word(program)];
    parts.extend(args.iter().map(|arg| shell_word(arg)));

    parts.join(" ")
}

impl Launch {
    pub fn run(self) -> ExitCode {
        let app = match find_app(&self.query) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };

        let plan = match plan_launch(&app) {
            Ok(plan) => plan,
            Err(message) => {
                eprintln!("{} {message}", style("error:").red().bold());
                return ExitCode::FAILURE;
            }
        };

        let (program, args) = if plan.terminal {
            match terminal_command(&plan.program, &plan.args) {
                Some((terminal, args)) => (terminal, args),
                None => {
                    eprintln!(
                        "{} {} requires a terminal but no terminal emulator was found",
                        style("error:").red().bold(),
                        app.id
                    );
                    return ExitCode::FAILURE;
                }
            }
        } else {
            (
                find_in_path(&plan.program).unwrap_or_else(|| PathBuf::from(&plan.program)),
                plan.args.clone(),
            )
        };

        if self.dry_run {
            println!("{}", format_command(&program.to_string_lossy(), &args));
            return ExitCode::SUCCESS;
        }

        let mut command = Command::new(&program);
        command.args(&args);

        if let Some(dir) = &plan.working_dir {
            command.current_dir(dir);
        }

        match command.spawn() {
            Ok(_) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!(
                    "{} failed to launch {}: {error}",
                    style("error:").red().bold(),
                    app.id
                );
                ExitCode::FAILURE
            }
        }
    }
}
