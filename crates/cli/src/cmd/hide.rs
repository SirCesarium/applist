use std::process::ExitCode;

use applist_core::desktop::hide_entry;
use clap::Args;

use crate::cmd::find_app;

#[derive(Args)]
pub struct Hide {
    /// Desktop entry ID (use applist search to find it)
    query: String,
}

impl Hide {
    pub fn run(self) -> ExitCode {
        let app = match find_app(&self.query) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };

        if app.no_display {
            println!(
                "{} [{}] is already hidden",
                app.name.as_deref().unwrap_or("Unnamed"),
                app.id
            );
            return ExitCode::SUCCESS;
        }

        match hide_entry(&app) {
            Ok(path) => {
                println!(
                    "Hidden {} [{}] via {}",
                    app.name.as_deref().unwrap_or("Unnamed"),
                    app.id,
                    path.display()
                );
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("failed to hide {}: {message}", app.id);
                ExitCode::FAILURE
            }
        }
    }
}
