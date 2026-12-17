mod hide;
mod icon;
mod info;
mod list;
mod search;
mod show;
mod uninstall;

use std::process::{self, ExitCode};

use applist_core::desktop::{DesktopEntry, applications};
use clap::Subcommand;
use console::style;
use fuzzy_matcher::skim::SkimMatcherV2;

#[derive(Subcommand)]
pub enum Commands {
    List(list::List),
    Info(info::Info),
    Search(search::Search),
    Icon(icon::Icon),
    Hide(hide::Hide),
    Show(show::Show),
    Uninstall(uninstall::Uninstall),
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
            Commands::Hide(cmd) => cmd.run(),
            Commands::Show(cmd) => cmd.run(),
            Commands::Uninstall(cmd) => cmd.run(),
        };

        if code != ExitCode::SUCCESS {
            process::exit(1);
        }
    }
}

pub fn find_app(query: &str) -> Result<DesktopEntry, String> {
    let apps = applications();
    let needle = query.trim();

    if needle.is_empty() {
        return Err("empty query".to_string());
    }

    if let Some(app) = apps.iter().find(|app| app.id.eq_ignore_ascii_case(needle)) {
        return Ok(app.clone());
    }

    let matcher = SkimMatcherV2::default().smart_case();
    let mut matches: Vec<(i64, &DesktopEntry)> = apps
        .iter()
        .filter_map(|app| search::score(&matcher, app, needle).map(|score| (score, app)))
        .collect();
    matches.sort_by(|a, b| b.0.cmp(&a.0));
    matches.truncate(5);

    let mut message = format!(
        "{} no application with ID {}\n",
        style("error:").red().bold(),
        style(format!("'{needle}'")).yellow().bold()
    );

    if matches.is_empty() {
        message.push_str(&format!(
            "\n{} {}",
            style("try:").bold(),
            style(format!("applist search {needle}")).cyan().bold()
        ));
        return Err(message);
    }

    message.push_str(&format!("\n{}\n", style("did you mean:").bold()));

    let rows: Vec<_> = matches
        .iter()
        .map(|(_, app)| {
            (
                app.id.as_str(),
                app.name.as_deref().unwrap_or("Unnamed"),
                app.source.as_str(),
                app.kind.as_str(),
                app.is_hidden || app.no_display,
            )
        })
        .collect();

    let id_width = rows.iter().map(|row| row.0.chars().count()).max().unwrap_or(0).max("ID".len());
    let name_width = rows.iter().map(|row| row.1.chars().count()).max().unwrap_or(0).max("Name".len());
    let source_width = rows
        .iter()
        .map(|row| row.2.chars().count())
        .max()
        .unwrap_or(0)
        .max("Source".len());
    let kind_width = rows.iter().map(|row| row.3.chars().count()).max().unwrap_or(0).max("Kind".len());

    message.push_str(&format!(
        "  {}  {}  {}  {}  {}\n",
        style(format!("{:<id_width$}", "ID")).bold(),
        style(format!("{:<name_width$}", "Name")).bold(),
        style(format!("{:<source_width$}", "Source")).bold(),
        style(format!("{:<kind_width$}", "Kind")).bold(),
        style("Status").bold(),
    ));

    for (id, name, source, kind, hidden) in rows {
        let status = if hidden {
            style(format!("{:<6}", "hidden")).yellow().bold()
        } else {
            style(format!("{:<6}", "visible")).green()
        };

        message.push_str(&format!(
            "  {}  {}  {}  {}  {}\n",
            style(format!("{:<id_width$}", id)).cyan().bold(),
            format!("{:<name_width$}", name),
            format!("{:<source_width$}", source),
            format!("{:<kind_width$}", kind),
            status,
        ));
    }

    message.push_str(&format!(
        "\n{} {}",
        style("more:").dim(),
        style(format!("applist search {needle}")).cyan().bold()
    ));

    Err(message)
}
