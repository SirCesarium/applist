use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use applist_core::desktop::{LaunchRequest, launch_actions, plan_launch_with};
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

    /// Desktop action to run (list them with --list-actions)
    #[arg(long)]
    action: Option<String>,

    /// URI or path argument passed to Exec (%u, %U, %f, %F)
    #[arg(long = "uri", value_name = "URI")]
    uris: Vec<String>,

    /// List the entry's desktop actions and exit
    #[arg(long)]
    list_actions: bool,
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

        if self.list_actions {
            let actions = match launch_actions(&app) {
                Ok(actions) => actions,
                Err(error) => {
                    eprintln!("{} {error}", style("error:").red().bold());
                    return ExitCode::FAILURE;
                }
            };

            if actions.is_empty() {
                println!(
                    "No desktop actions for {} [{}]",
                    app.name.as_deref().unwrap_or("Unnamed"),
                    app.id
                );
                return ExitCode::SUCCESS;
            }

            let id_width = actions
                .iter()
                .map(|action| action.id.chars().count())
                .max()
                .unwrap_or(0)
                .max("ID".len());
            let name_width = actions
                .iter()
                .map(|action| action.name.as_deref().unwrap_or("").chars().count())
                .max()
                .unwrap_or(0)
                .max("Name".len());

            println!(
                "{}  {}",
                style(format!("{:<id_width$}", "ID")).bold(),
                style(format!("{:<name_width$}", "Name")).bold()
            );

            for action in actions {
                println!(
                    "{}  {}",
                    style(format!("{:<id_width$}", action.id)).cyan().bold(),
                    action.name.as_deref().unwrap_or("-"),
                );
            }

            return ExitCode::SUCCESS;
        }

        let request = LaunchRequest {
            action: self.action.clone(),
            uris: self.uris.clone(),
        };
        let plan = match plan_launch_with(&app, &request) {
            Ok(plan) => plan,
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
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
