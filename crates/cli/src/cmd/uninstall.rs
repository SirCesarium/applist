use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use applist_core::desktop::{UninstallPlan, applications, plan_uninstall};
use clap::Args;
use console::style;

use crate::cmd::find_app;

#[derive(Args)]
pub struct Uninstall {
    /// Desktop entry ID (use applist search to find it)
    query: String,

    /// Print the command without executing it
    #[arg(long)]
    dry_run: bool,

    /// Skip confirmation prompt
    #[arg(short, long)]
    yes: bool,
}

enum Elevation {
    Direct,
    Pkexec { pkexec: PathBuf, program: PathBuf },
    Sudo,
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;

    env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn has_graphical_session() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|key| env::var_os(key).is_some_and(|value| !value.is_empty()))
}

fn choose_elevation(plan: &UninstallPlan) -> Result<Elevation, String> {
    if !plan.needs_root {
        return Ok(Elevation::Direct);
    }

    if has_graphical_session() {
        if let (Some(pkexec), Some(program)) =
            (find_in_path("pkexec"), find_in_path(&plan.program))
        {
            return Ok(Elevation::Pkexec { pkexec, program });
        }
    }

    if find_in_path(&plan.program).is_some() && find_in_path("sudo").is_some() {
        return Ok(Elevation::Sudo);
    }

    Err("root privileges are required and neither pkexec nor sudo is available".to_string())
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

fn command_string(plan: &UninstallPlan, elevation: &Elevation) -> String {
    let manager = match elevation {
        Elevation::Direct => {
            let mut parts = vec![shell_word(&plan.program)];
            parts.extend(plan.args.iter().map(|arg| shell_word(arg)));
            parts.join(" ")
        }
        Elevation::Sudo => {
            let mut parts = vec!["sudo".to_string(), shell_word(&plan.program)];
            parts.extend(plan.args.iter().map(|arg| shell_word(arg)));
            parts.join(" ")
        }
        Elevation::Pkexec { program, .. } => {
            let mut parts = vec![
                "pkexec".to_string(),
                shell_word(&program.to_string_lossy()),
            ];
            parts.extend(plan.args.iter().map(|arg| shell_word(arg)));
            parts.join(" ")
        }
    };

    manager
}

fn confirm(prompt: &str) -> bool {
    print!("{prompt} [y/N] ");
    let _ = io::stdout().flush();

    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_err() {
        return false;
    }

    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn run_sudo(plan: &UninstallPlan) -> ExitCode {
    let Some(program) = find_in_path(&plan.program) else {
        eprintln!(
            "{} {} not found in PATH",
            style("error:").red().bold(),
            plan.program
        );
        return ExitCode::FAILURE;
    };

    match Command::new("sudo").arg(&program).args(&plan.args).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            eprintln!("uninstall command exited with {status}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("failed to run sudo: {error}");
            ExitCode::FAILURE
        }
    }
}

fn execute(plan: &UninstallPlan, elevation: &Elevation) -> ExitCode {
    match elevation {
        Elevation::Direct => match Command::new(&plan.program).args(&plan.args).status() {
            Ok(status) if status.success() => ExitCode::SUCCESS,
            Ok(status) => {
                eprintln!("uninstall command exited with {status}");
                ExitCode::FAILURE
            }
            Err(error) => {
                eprintln!("failed to run {}: {error}", plan.program);
                ExitCode::FAILURE
            }
        },
        Elevation::Sudo => run_sudo(plan),
        Elevation::Pkexec { pkexec, program } => {
            let result = Command::new(pkexec).arg(program).args(&plan.args).status();

            match result {
                Ok(status) if status.success() => ExitCode::SUCCESS,
                Ok(status) if status.code() == Some(126) => {
                    eprintln!("authentication was cancelled");
                    ExitCode::FAILURE
                }
                Ok(status) if status.code() == Some(127) => {
                    eprintln!("{} pkexec could not authenticate; falling back to sudo", style("note:").yellow().bold());
                    run_sudo(plan)
                }
                Ok(status) => {
                    eprintln!("uninstall command exited with {status}");
                    ExitCode::FAILURE
                }
                Err(error) => {
                    eprintln!("failed to run pkexec: {error}; falling back to sudo");
                    run_sudo(plan)
                }
            }
        }
    }
}

impl Uninstall {
    pub fn run(self) -> ExitCode {
        let app = match find_app(&self.query) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };

        let apps = applications();
        let plan = match plan_uninstall(&app, &apps) {
            Ok(plan) => plan,
            Err(message) => {
                eprintln!("{} {message}", style("error:").red().bold());
                return ExitCode::FAILURE;
            }
        };

        let elevation = match choose_elevation(&plan) {
            Ok(elevation) => elevation,
            Err(message) => {
                eprintln!("{} {message}", style("error:").red().bold());
                return ExitCode::FAILURE;
            }
        };

        println!("{}", style("Uninstall plan").bold());
        println!(
            "  App:      {} {}",
            app.name.as_deref().unwrap_or("Unnamed"),
            style(format!("[{}]", app.id)).cyan()
        );
        println!("  Package:  {}", style(&plan.package).yellow().bold());
        println!("  Source:   {}", app.source);
        println!("  Command:  {}", style(command_string(&plan, &elevation)).cyan());

        if plan.affected.len() > 1 {
            println!(
                "  Affects:  {} desktop entries",
                plan.affected.len()
            );
            for id in &plan.affected {
                println!("    {id}");
            }
        }

        if self.dry_run {
            println!("{} nothing was executed", style("dry-run:").bold());
            return ExitCode::SUCCESS;
        }

        if !self.yes
            && !confirm(&format!(
                "{} Uninstall {}?",
                style("confirm:").yellow().bold(),
                style(&plan.package).yellow().bold()
            ))
        {
            eprintln!("cancelled");
            return ExitCode::FAILURE;
        }

        let code = execute(&plan, &elevation);

        if code == ExitCode::SUCCESS {
            println!(
                "{} {} {}",
                style("uninstalled").green().bold(),
                app.name.as_deref().unwrap_or(&plan.id),
                style(format!("({})", plan.package)).dim()
            );
        }

        code
    }
}
