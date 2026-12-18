use std::process::ExitCode;

use applist_core::desktop::{Visibility as AppVisibility, VisibilityAction, set_visibility};
use clap::{Args, ValueEnum};
use console::style;

use crate::cmd::find_app_or_confirm;

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Hidden,
    Visible,
}

#[derive(Args)]
#[command(after_help = "\
Examples:
  applist visibility kitty hidden     # hide an app (creates/edits a marked override)
  applist visibility kitty visible    # show an app (removes the override when possible)
  applist visibility -i nvim hidden   # ask to use the top fuzzy suggestion on a miss

Manage applist overrides:
  applist overrides list            # show generated overrides and in-place edits
  applist overrides remove kitty    # remove one and restore the original state
  applist overrides remove --all    # remove all (asks for confirmation)")]
pub struct Visibility {
    /// Desktop entry ID (use applist search to find it)
    query: String,

    /// Desired visibility
    #[arg(value_enum)]
    mode: Mode,

    /// On an exact-ID miss, ask to use the top fuzzy suggestion
    #[arg(short, long)]
    interactive: bool,
}

fn print_hint(id: &str) {
    println!(
        "{} inspect with {} or remove with {}",
        style("note:").bold(),
        style("applist overrides list").cyan(),
        style(format!("applist overrides remove {id}")).cyan()
    );
}

impl Visibility {
    pub fn run(self) -> ExitCode {
        let action = match self.mode {
            Mode::Hidden => "Hide",
            Mode::Visible => "Show",
        };
        let app = match find_app_or_confirm(&self.query, self.interactive, action) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };

        let desired = match self.mode {
            Mode::Hidden => AppVisibility::Hidden,
            Mode::Visible => AppVisibility::Visible,
        };
        let label = match self.mode {
            Mode::Hidden => "Hidden",
            Mode::Visible => "Visible",
        };
        let outcome = match set_visibility(&app, desired) {
            Ok(outcome) => outcome,
            Err(message) => {
                eprintln!("{} {message}", style("error:").red().bold());
                return ExitCode::FAILURE;
            }
        };

        let name = app.name.as_deref().unwrap_or("Unnamed");
        let path = outcome.path.display();

        match outcome.action {
            VisibilityAction::NoChange => {
                println!(
                    "{} {name} [{}] is already {}",
                    label,
                    app.id,
                    desired.as_str()
                );
            }
            VisibilityAction::EditedInPlace => {
                println!("{label} {name} [{}] via {path} (edited in place)", app.id);
            }
            VisibilityAction::OverrideCreated => {
                println!("{label} {name} [{}] via {path} (override created)", app.id);
                print_hint(&app.id);
            }
            VisibilityAction::OverrideEdited => {
                println!("{label} {name} [{}] via {path} (override edited)", app.id);

                if let Some(shadow) = &outcome.shadows {
                    println!(
                        "{} existing override edited; it shadows {}",
                        style("note:").yellow().bold(),
                        shadow.display()
                    );
                }

                print_hint(&app.id);
            }
            VisibilityAction::OverrideRemoved => {
                println!(
                    "{label} {name} [{}] via {path} (override removed; original entry is visible)",
                    app.id
                );
            }
        }

        ExitCode::SUCCESS
    }
}
