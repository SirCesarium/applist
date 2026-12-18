use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use applist_core::desktop::{
    ElevationPolicy, applications, execute_uninstall, plan_uninstall, resolve_command,
};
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

fn has_graphical_session() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|key| env::var_os(key).is_some_and(|value| !value.is_empty()))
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
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
                return ExitCode::FAILURE;
            }
        };
        let policy = ElevationPolicy::cli(has_graphical_session());
        let command = match resolve_command(&plan, policy) {
            Ok(command) => command,
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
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
        println!("  Command:  {}", style(command.command_line()).cyan());

        if plan.affected.len() > 1 {
            println!("  Affects:  {} desktop entries", plan.affected.len());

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

        match execute_uninstall(&plan, policy) {
            Ok(_) => {
                println!(
                    "{} {} {}",
                    style("uninstalled").green().bold(),
                    app.name.as_deref().unwrap_or(&plan.id),
                    style(format!("({})", plan.package)).dim()
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
                ExitCode::FAILURE
            }
        }
    }
}
