use std::process::ExitCode;

use applist_core::desktop::{
    LaunchRequest, execute_launch, launch_actions, plan_launch_with, resolve_launch,
};
use clap::Args;
use console::style;

use crate::cmd::find_app;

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
        let command = match resolve_launch(&plan) {
            Ok(command) => command,
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
                return ExitCode::FAILURE;
            }
        };

        if self.dry_run {
            println!("{}", command.command_line());
            return ExitCode::SUCCESS;
        }

        match execute_launch(&command) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{} {error}", style("error:").red().bold());
                ExitCode::FAILURE
            }
        }
    }
}
