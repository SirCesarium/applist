use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use applist_core::desktop::{
    ElevationPolicy, applications, execute_uninstall, list_overrides, plan_uninstall,
    remove_overrides_for, resolve_command,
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

    /// Keep Flatpak user data instead of passing --delete-data
    #[arg(long)]
    keep_data: bool,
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
        let plan = match plan_uninstall(&app, &apps, self.keep_data) {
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
        println!("  Removes:  {}", style(&plan.removes).yellow());
        println!("  Command:  {}", style(command.command_line()).cyan());

        if plan.affected.len() > 1 {
            println!("  Affects:  {} desktop entries", plan.affected.len());

            for id in &plan.affected {
                println!("    {id}");
            }
        }

        let overrides: Vec<_> = list_overrides()
            .into_iter()
            .filter(|over| plan.affected.iter().any(|id| id == &over.id))
            .collect();

        if !overrides.is_empty() {
            println!(
                "  Overrides: {} applist-managed entries will be removed",
                overrides.len()
            );

            for over in &overrides {
                println!("    {}", over.id);
            }
        }

        if self.dry_run {
            println!("{} nothing was executed", style("dry-run:").bold());
            return ExitCode::SUCCESS;
        }

        if !self.yes
            && !confirm(&format!(
                "{} Uninstall {}? This removes {}.",
                style("confirm:").yellow().bold(),
                style(&plan.package).yellow().bold(),
                plan.removes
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

                for (id, result) in remove_overrides_for(&plan.affected) {
                    match result {
                        Ok(_) => {
                            println!("  {} override for {id}", style("removed").green().bold())
                        }
                        Err(error) => eprintln!(
                            "{} could not remove override for {id}: {error}",
                            style("warning:").yellow().bold()
                        ),
                    }
                }

                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
                ExitCode::FAILURE
            }
        }
    }
}
