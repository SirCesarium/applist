use std::io::{self, Write};
use std::process::ExitCode;

use applist_core::desktop::{
    AppOverride, OverrideError, OverrideKind, OverrideRemoval, list_overrides, remove_override,
};
use clap::{Args, Subcommand};
use console::style;

#[derive(Args)]
#[command(after_help = "\
Overrides are marked desktop files managed by applist:
  generated    local copy shadowing a system entry (e.g. pacman/flatpak)
  in-place     your own desktop file edited by applist

Examples:
  applist overrides list
  applist overrides remove kitty
  applist overrides remove --all")]
pub struct Overrides {
    #[command(subcommand)]
    command: OverridesCommand,
}

#[derive(Subcommand)]
enum OverridesCommand {
    /// List desktop files managed by applist
    #[command(after_help = "\
Examples:
  applist overrides list

Remove entries with:
  applist overrides remove <id>
  applist overrides remove --all")]
    List,

    /// Remove applist-managed overrides and restore the original state
    #[command(after_help = "\
Examples:
  applist overrides remove kitty
  applist overrides remove kitty --yes
  applist overrides remove --all

List entries first with:
  applist overrides list")]
    Remove(Remove),
}

#[derive(Args)]
struct Remove {
    /// Desktop entry ID of the override to remove (see applist overrides list)
    query: Option<String>,

    /// Remove every applist-managed override
    #[arg(long, conflicts_with = "query")]
    all: bool,

    /// Skip confirmation prompt
    #[arg(short, long)]
    yes: bool,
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

fn print_list(overrides: &[AppOverride]) -> ExitCode {
    if overrides.is_empty() {
        println!("No applist-managed overrides.");
        return ExitCode::SUCCESS;
    }

    let id_width = overrides
        .iter()
        .map(|entry| entry.id.chars().count())
        .max()
        .unwrap_or(0)
        .max("ID".len());
    let kind_width = overrides
        .iter()
        .map(|entry| entry.kind.as_str().len())
        .max()
        .unwrap_or(0)
        .max("Kind".len());
    let mode_width = overrides
        .iter()
        .map(|entry| entry.mode.chars().count())
        .max()
        .unwrap_or(0)
        .max("Mode".len());

    println!(
        "  {}  {}  {}  {}  {}",
        style(format!("{:<id_width$}", "ID")).bold(),
        style(format!("{:<kind_width$}", "Kind")).bold(),
        style(format!("{:<mode_width$}", "Mode")).bold(),
        style("Path").bold(),
        style("Shadows").bold(),
    );

    for entry in overrides {
        let shadows = entry
            .shadows
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "-".to_string());

        println!(
            "  {}  {:<kind_width$}  {:<mode_width$}  {}  {}",
            style(format!("{:<id_width$}", entry.id)).cyan().bold(),
            entry.kind.as_str(),
            entry.mode,
            entry.path.display(),
            shadows,
        );
    }

    println!(
        "\n{} remove with {}",
        style("hint:").dim(),
        style("applist overrides remove <id>").cyan()
    );

    ExitCode::SUCCESS
}

fn remove_one(entry: &AppOverride) -> Result<OverrideRemoval, OverrideError> {
    remove_override(entry)
}

fn print_removal(entry: &AppOverride, removal: &OverrideRemoval) {
    match removal {
        OverrideRemoval::DeletedOverride(path) => {
            println!("Removed override {} ({})", entry.id, path.display());
        }
        OverrideRemoval::RestoredInPlace { path, previous } => {
            let previous_label = if previous == "unset" {
                "unset (NoDisplay key removed)"
            } else {
                previous.as_str()
            };

            println!(
                "Restored {} ({path} edited in place; previous NoDisplay: {previous_label})",
                entry.id,
                path = path.display()
            );
        }
    }
}

fn run_remove(remove: Remove) -> ExitCode {
    let overrides = list_overrides();

    if remove.all {
        if overrides.is_empty() {
            println!("No applist-managed overrides to remove.");
            return ExitCode::SUCCESS;
        }

        if !remove.yes {
            println!("Removing {} applist-managed override(s):", overrides.len());
            for entry in &overrides {
                println!(
                    "  {}  [{}]  {}",
                    entry.id,
                    entry.kind.as_str(),
                    entry.path.display()
                );
            }

            if !confirm("Remove all?") {
                eprintln!("cancelled");
                return ExitCode::FAILURE;
            }
        }

        let mut failures = 0;
        for entry in &overrides {
            match remove_one(entry) {
                Ok(removal) => print_removal(entry, &removal),
                Err(message) => {
                    eprintln!("{} {message}", style("error:").red().bold());
                    failures += 1;
                }
            }
        }

        return if failures == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let Some(query) = remove
        .query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
    else {
        eprintln!(
            "{} specify an application ID or use {}",
            style("error:").red().bold(),
            style("applist overrides remove --all").cyan()
        );
        return ExitCode::FAILURE;
    };
    let Some(entry) = overrides
        .iter()
        .find(|entry| entry.id.eq_ignore_ascii_case(query))
    else {
        eprintln!(
            "{} no applist-managed override with ID '{}'",
            style("error:").red().bold(),
            query
        );
        eprintln!(
            "{} list overrides with {}",
            style("hint:").dim(),
            style("applist overrides list").cyan()
        );
        return ExitCode::FAILURE;
    };

    if !remove.yes {
        let action = match entry.kind {
            OverrideKind::Generated => "delete generated override",
            OverrideKind::InPlace => "restore in-place edited file",
        };

        if !confirm(&format!(
            "{action} {} ({})?",
            entry.id,
            entry.path.display()
        )) {
            eprintln!("cancelled");
            return ExitCode::FAILURE;
        }
    }

    match remove_one(entry) {
        Ok(removal) => {
            print_removal(entry, &removal);
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{} {message}", style("error:").red().bold());
            ExitCode::FAILURE
        }
    }
}

impl Overrides {
    pub fn run(self) -> ExitCode {
        match self.command {
            OverridesCommand::List => print_list(&list_overrides()),
            OverridesCommand::Remove(remove) => run_remove(remove),
        }
    }
}
