use std::io::{self, Write};
use std::process::ExitCode;

use applist_core::desktop::{
    IssueSeverity, applications, apply_fixes, current_desktops, diagnose_app, doctor_report,
    menu_hide_reason, resolve_icon,
};
use clap::Args;
use console::style;
use serde_json::to_string_pretty;

use crate::cmd::find_app;

#[derive(Args)]
#[command(after_help = "\
Examples:
  applist doctor
  applist doctor --source flatpak
  applist doctor --all
  applist doctor --json
  applist doctor --strict
  applist doctor --fix --dry-run
  applist doctor --fix --yes

Exit status is 1 when errors are found; --strict also fails on warnings.")]
pub struct Doctor {
    /// Print the full report as JSON
    #[arg(short, long)]
    json: bool,

    /// Fail when warnings are present too
    #[arg(long)]
    strict: bool,

    /// Also print informational findings (hidden entries, overrides, shadows)
    #[arg(long)]
    all: bool,

    /// Only inspect entries from this source (e.g. pacman, flatpak, local)
    #[arg(long)]
    source: Option<String>,

    /// Apply safe automatic fixes (currently orphan overrides)
    #[arg(long, conflicts_with = "json")]
    fix: bool,

    /// Show what --fix would remove without touching files
    #[arg(long, requires = "fix")]
    dry_run: bool,

    /// Skip confirmation prompt for --fix
    #[arg(short, long, requires = "fix")]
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

#[derive(Args)]
#[command(after_help = "\
Examples:
  applist why vkcube
  applist why kitty")]
pub struct Why {
    /// Desktop entry ID (use applist search to find it)
    query: String,
}

fn style_issue(issue: &applist_core::desktop::Issue) -> String {
    let mut message = format!(
        "{} {}: {}",
        issue.severity.as_str(),
        issue.code,
        issue.message
    );

    if let Some(fix) = issue.fix {
        message.push_str(&format!(" (auto-fixable: {})", fix.label()));
    }

    match issue.severity {
        IssueSeverity::Info => style(message).dim().to_string(),
        IssueSeverity::Warning => style(message).yellow().bold().to_string(),
        IssueSeverity::Error => style(message).red().bold().to_string(),
    }
}

impl Doctor {
    pub fn run(self) -> ExitCode {
        let apps: Vec<_> = applications()
            .into_iter()
            .filter(|app| {
                self.source
                    .as_deref()
                    .is_none_or(|want| app.source.as_str().eq_ignore_ascii_case(want))
            })
            .collect();
        let desktops = current_desktops();
        let report = doctor_report(&apps, &desktops);

        if self.json {
            let output = to_string_pretty(&report).expect("serialize doctor report");
            println!("{output}");
        } else {
            let errors: usize = report
                .diagnoses
                .iter()
                .flat_map(|diagnosis| diagnosis.issues.iter())
                .filter(|issue| issue.severity == IssueSeverity::Error)
                .count();
            let warnings: usize = report
                .diagnoses
                .iter()
                .flat_map(|diagnosis| diagnosis.issues.iter())
                .filter(|issue| issue.severity == IssueSeverity::Warning)
                .count();
            let hidden = apps
                .iter()
                .filter(|app| menu_hide_reason(app, &desktops).is_some())
                .count();

            println!(
                "desktops: {}",
                if desktops.is_empty() {
                    "(unset, OnlyShowIn/NotShowIn skipped)".to_string()
                } else {
                    desktops.join(", ")
                }
            );
            println!(
                "scanned: {} apps | errors: {errors} | warnings: {warnings} | hidden by menu rules: {hidden} | orphan overrides: {}",
                apps.len(),
                report.orphan_overrides.len()
            );

            for diagnosis in &report.diagnoses {
                let issues: Vec<_> = diagnosis
                    .issues
                    .iter()
                    .filter(|issue| self.all || issue.severity != IssueSeverity::Info)
                    .collect();

                if issues.is_empty() {
                    continue;
                }

                println!(
                    "\n{} {} -> {}",
                    style(diagnosis.app.name.as_deref().unwrap_or("Unnamed")).bold(),
                    style(format!("[{}]", diagnosis.app.id)).cyan().bold(),
                    style(diagnosis.app.path.display()).dim()
                );

                for issue in issues {
                    println!("  {}", style_issue(issue));
                }
            }

            for orphan in &report.orphan_overrides {
                println!(
                    "\n{} {} {} ({})",
                    style("orphan override:").yellow().bold(),
                    style(&orphan.id).cyan().bold(),
                    style(orphan.path.display()).dim(),
                    style(format!("auto-fixable: {}", orphan.fix.label())).green()
                );
            }
        }

        let has_errors = report.diagnoses.iter().any(|diagnosis| {
            diagnosis
                .issues
                .iter()
                .any(|issue| issue.severity == IssueSeverity::Error)
        });
        let has_warnings = report.diagnoses.iter().any(|diagnosis| {
            diagnosis
                .issues
                .iter()
                .any(|issue| issue.severity == IssueSeverity::Warning)
        });

        if self.json {
            return ExitCode::SUCCESS;
        }

        let mut remaining_orphans = report.orphan_overrides.len();
        let mut fix_failed = false;

        if self.fix && !report.orphan_overrides.is_empty() {
            println!();

            if self.dry_run {
                for orphan in &report.orphan_overrides {
                    println!(
                        "{} would {}: {}",
                        style("fix:").cyan().bold(),
                        orphan.fix.label(),
                        style(orphan.path.display()).dim()
                    );
                }
            } else {
                let count = report.orphan_overrides.len();
                let prompt = format!(
                    "{} apply {} safe fix{}?",
                    style("fix:").cyan().bold(),
                    count,
                    if count == 1 { "" } else { "es" }
                );

                if self.yes || confirm(&prompt) {
                    let outcomes = apply_fixes(&report);
                    let mut failed = 0;

                    for outcome in &outcomes {
                        match &outcome.result {
                            Ok(()) => println!(
                                "{} removed {}",
                                style("fixed:").green().bold(),
                                style(outcome.path.display()).dim()
                            ),
                            Err(error) => {
                                failed += 1;
                                eprintln!(
                                    "{} {}: {error}",
                                    style("error:").red().bold(),
                                    outcome.path.display()
                                );
                            }
                        }
                    }

                    remaining_orphans = failed;
                    fix_failed = failed > 0;
                } else {
                    eprintln!("{}", style("cancelled").dim());
                    return ExitCode::FAILURE;
                }
            }
        }

        if has_errors || fix_failed || (self.strict && (has_warnings || remaining_orphans > 0)) {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }
}

impl Why {
    pub fn run(self) -> ExitCode {
        let app = match find_app(&self.query) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };
        let desktops = current_desktops();
        let diagnosis = diagnose_app(&app, &desktops);
        let icon_path = app.icon.as_deref().and_then(resolve_icon);

        println!("Name:       {}", app.name.as_deref().unwrap_or("Unnamed"));
        println!("ID:         {}", app.id);
        println!("Path:       {}", app.path.display());
        println!("Source:     {}/{}", app.source, app.kind);
        println!(
            "In menu:    {}",
            match menu_hide_reason(&app, &desktops) {
                None => "yes".to_string(),
                Some(reason) => format!("no ({})", reason.reason()),
            }
        );
        println!("Exec:       {}", app.exec.as_deref().unwrap_or("-"));
        println!("TryExec:    {}", app.try_exec.as_deref().unwrap_or("-"));
        println!(
            "Icon:       {} ({})",
            app.icon.as_deref().unwrap_or("-"),
            icon_path
                .as_deref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "not found".to_string())
        );

        if !app.overrides.is_empty() {
            println!("Overrides:");

            for path in &app.overrides {
                println!("  {}", path.display());
            }
        }

        if diagnosis.issues.is_empty() {
            println!();
            println!("{} no problems found", style("ok:").green().bold());
        } else {
            println!();
            println!("{}", style("issues:").bold());

            for issue in &diagnosis.issues {
                println!("  {}", style_issue(issue));
            }
        }

        ExitCode::SUCCESS
    }
}
