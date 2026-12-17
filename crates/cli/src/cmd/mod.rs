mod icon;
mod info;
mod list;
mod search;

use applist_core::desktop::{DesktopEntry, applications};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum Commands {
    List(list::List),
    Info(info::Info),
    Search(search::Search),
    Icon(icon::Icon),
}

impl Commands {
    pub fn run(self) {
        let code = match self {
            Commands::List(cmd) => {
                cmd.run();
                std::process::ExitCode::SUCCESS
            }
            Commands::Info(cmd) => cmd.run(),
            Commands::Search(cmd) => {
                cmd.run();
                std::process::ExitCode::SUCCESS
            }
            Commands::Icon(cmd) => cmd.run(),
        };

        if code != std::process::ExitCode::SUCCESS {
            std::process::exit(1);
        }
    }
}

fn entry_id(entry: &DesktopEntry) -> String {
    entry
        .path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub fn find_app(query: &str) -> Result<DesktopEntry, String> {
    let apps = applications();
    let needle = query.trim().to_lowercase();

    if needle.is_empty() {
        return Err("empty query".to_string());
    }

    let by_id: Vec<&DesktopEntry> = apps
        .iter()
        .filter(|app| entry_id(app).eq_ignore_ascii_case(&needle))
        .collect();

    if let Some(app) = by_id.first() {
        return Ok((*app).clone());
    }

    let by_name: Vec<&DesktopEntry> = apps
        .iter()
        .filter(|app| {
            app.name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&needle))
        })
        .collect();

    if let Some(app) = by_name.first() {
        return Ok((*app).clone());
    }

    let partial: Vec<&DesktopEntry> = apps
        .iter()
        .filter(|app| {
            entry_id(app).to_lowercase().contains(&needle)
                || app
                    .name
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
                || app
                    .package_name
                    .as_deref()
                    .is_some_and(|package| package.to_lowercase().contains(&needle))
        })
        .collect();

    match partial.as_slice() {
        [] => Err(format!("no application matches '{query}'")),
        [app] => Ok((*app).clone()),
        many => {
            let mut message = format!("'{query}' is ambiguous; matches:\n");

            for app in many.iter().take(10) {
                message.push_str(&format!(
                    "  {}  [{}]\n",
                    app.name.as_deref().unwrap_or("Unnamed"),
                    entry_id(app)
                ));
            }

            Err(message.trim_end().to_string())
        }
    }
}
