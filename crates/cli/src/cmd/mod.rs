mod doctor;
mod filter;
mod icon;
mod info;
mod launch;
mod list;
mod overrides;
mod search;
mod uninstall;
mod visibility;

use std::error::Error as StdError;
use std::fmt::{self, Formatter, Write as _};
use std::io::{self, Write};
use std::process::{self, ExitCode};

use applist_core::desktop::{
    AppRegistry, DesktopEntry, LookupError, current_desktops, menu_hide_reason,
};
use clap::Subcommand;
use console::style;
use serde::Serialize;

#[derive(Subcommand)]
pub enum Commands {
    /// List installed applications
    List(list::List),
    /// Show full details for an application
    Info(info::Info),
    /// Search installed applications
    Search(search::Search),
    /// Show or open an application's icon
    Icon(icon::Icon),
    /// Hide or show an application
    Visibility(visibility::Visibility),
    /// Manage overrides created by applist
    Overrides(overrides::Overrides),
    /// Launch an application or one of its desktop actions
    Launch(launch::Launch),
    /// Uninstall an application
    Uninstall(uninstall::Uninstall),
    /// Diagnose hidden apps, broken launch commands and missing icons
    Doctor(doctor::Doctor),
    /// Explain why a single application is hidden or broken
    Why(doctor::Why),
}

impl Commands {
    pub fn run(self) {
        let code = match self {
            Commands::List(cmd) => cmd.run(),
            Commands::Info(cmd) => cmd.run(),
            Commands::Search(cmd) => {
                cmd.run();
                ExitCode::SUCCESS
            }
            Commands::Icon(cmd) => cmd.run(),
            Commands::Visibility(cmd) => cmd.run(),
            Commands::Overrides(cmd) => cmd.run(),
            Commands::Launch(cmd) => cmd.run(),
            Commands::Uninstall(cmd) => cmd.run(),
            Commands::Doctor(cmd) => cmd.run(),
            Commands::Why(cmd) => cmd.run(),
        };

        if code != ExitCode::SUCCESS {
            process::exit(1);
        }
    }
}

/// Prompts for a yes/no answer on stdin; defaults to no.
pub fn confirm(prompt: &str) -> bool {
    print!("{prompt} [y/N] ");
    let _ = io::stdout().flush();

    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_err() {
        return false;
    }

    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Typed lookup failure formatted for terminal output at the boundary.
#[derive(Debug)]
pub enum FindError {
    EmptyQuery,
    NotFound {
        query: String,
        suggestions: Vec<DesktopEntry>,
        declined: bool,
    },
}

impl From<LookupError> for FindError {
    fn from(error: LookupError) -> Self {
        match error {
            LookupError::EmptyQuery => Self::EmptyQuery,
            LookupError::NotFound { query, suggestions } => Self::NotFound {
                query,
                suggestions,
                declined: false,
            },
        }
    }
}

impl fmt::Display for FindError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyQuery => formatter.write_str("empty query"),
            Self::NotFound {
                query,
                suggestions,
                declined,
            } => {
                let message = not_found_message_with_note(
                    query,
                    suggestions,
                    declined.then_some("suggestion declined"),
                );

                if *declined {
                    write!(formatter, "\n{message}")
                } else {
                    formatter.write_str(&message)
                }
            }
        }
    }
}

impl StdError for FindError {}

/// Prints a pretty JSON payload, returning false after reporting a serialization failure.
pub fn print_json<T: Serialize>(value: &T, label: &str) -> bool {
    match serde_json::to_string_pretty(value) {
        Ok(output) => {
            println!("{output}");
            true
        }
        Err(error) => {
            eprintln!(
                "{} could not serialize {label}: {error}",
                style("error:").red().bold()
            );
            false
        }
    }
}

pub fn find_app(query: &str) -> Result<DesktopEntry, FindError> {
    let registry = AppRegistry::load();

    registry.find(query).cloned().map_err(FindError::from)
}

/// Resolves an exact ID; with `ask`, offers the top fuzzy suggestion with a [Y/n] prompt.
pub fn find_app_or_confirm(
    query: &str,
    ask: bool,
    action: &str,
) -> Result<DesktopEntry, FindError> {
    let registry = AppRegistry::load();

    match registry.find(query) {
        Ok(app) => Ok(app.clone()),
        Err(LookupError::EmptyQuery) => Err(FindError::EmptyQuery),
        Err(LookupError::NotFound { query, suggestions }) => {
            if ask && let Some(candidate) = suggestions.first() {
                let name = candidate.name.as_deref().unwrap_or("Unnamed");
                println!(
                    "{} no exact match for {}",
                    style("note:").yellow().bold(),
                    style(format!("'{query}'")).yellow().bold()
                );
                print!(
                    "{} {} {} {} ({}/{})? {} ",
                    style("did you mean:").bold(),
                    style(action).bold().yellow(),
                    style(name).bold(),
                    style(format!("[{}]", candidate.id)).cyan().bold(),
                    style(&candidate.source).dim(),
                    style(&candidate.kind).dim(),
                    style("[Y/n]").bold()
                );
                let _ = io::stdout().flush();

                let mut answer = String::new();
                let read = io::stdin().read_line(&mut answer).is_ok();
                let normalized = answer.trim().to_ascii_lowercase();
                let accepted =
                    read && (normalized.is_empty() || normalized == "y" || normalized == "yes");

                if accepted {
                    return Ok(candidate.clone());
                }

                return Err(FindError::NotFound {
                    query,
                    suggestions,
                    declined: true,
                });
            }

            Err(FindError::NotFound {
                query,
                suggestions,
                declined: false,
            })
        }
    }
}

fn not_found_message_with_note(
    needle: &str,
    matches: &[DesktopEntry],
    note: Option<&str>,
) -> String {
    let mut message = format!(
        "{} no application matches {}\n",
        style("error:").red().bold(),
        style(format!("'{needle}'")).yellow().bold()
    );

    if let Some(note) = note {
        let _ = writeln!(message, "{} {note}", style("note:").yellow().bold());
    }

    if matches.is_empty() {
        let _ = write!(
            message,
            "\n{} {}",
            style("try:").bold(),
            style(format_args!("applist search {needle}")).cyan().bold()
        );
        return message;
    }

    let _ = writeln!(message, "\n{}", style("options:").bold());

    let desktops = current_desktops();
    let rows: Vec<_> = matches
        .iter()
        .map(|app| {
            (
                app.id.as_str(),
                app.name.as_deref().unwrap_or("Unnamed"),
                app.source.as_str(),
                app.kind.as_str(),
                menu_hide_reason(app, &desktops).is_some(),
            )
        })
        .collect();

    let id_width = rows
        .iter()
        .map(|row| row.0.chars().count())
        .max()
        .unwrap_or(0)
        .max("ID".len());
    let name_width = rows
        .iter()
        .map(|row| row.1.chars().count())
        .max()
        .unwrap_or(0)
        .max("Name".len());
    let source_width = rows
        .iter()
        .map(|row| row.2.chars().count())
        .max()
        .unwrap_or(0)
        .max("Source".len());
    let kind_width = rows
        .iter()
        .map(|row| row.3.chars().count())
        .max()
        .unwrap_or(0)
        .max("Kind".len());

    let _ = writeln!(
        message,
        "  {}  {}  {}  {}  {}",
        style(format_args!("{:<id_width$}", "ID")).bold(),
        style(format_args!("{:<name_width$}", "Name")).bold(),
        style(format_args!("{:<source_width$}", "Source")).bold(),
        style(format_args!("{:<kind_width$}", "Kind")).bold(),
        style("Status").bold(),
    );

    for (id, name, source, kind, hidden) in rows {
        let status = if hidden {
            style(format!("{:<6}", "hidden")).yellow().bold()
        } else {
            style(format!("{:<6}", "visible")).green()
        };

        let _ = writeln!(
            message,
            "  {}  {}  {}  {}  {}",
            style(format_args!("{id:<id_width$}")).cyan().bold(),
            format_args!("{name:<name_width$}"),
            format_args!("{source:<source_width$}"),
            format_args!("{kind:<kind_width$}"),
            status,
        );
    }

    let _ = write!(
        message,
        "\n{} {}",
        style("more:").dim(),
        style(format_args!("applist search {needle}")).cyan().bold()
    );

    message
}
