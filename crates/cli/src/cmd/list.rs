use std::path::Path;
use std::process::ExitCode;

use applist_core::desktop::{applications, applications_in_dir};
use clap::Args;
use serde_json::to_string_pretty;

use crate::pretty::print_apps;

#[derive(Args)]
pub struct List {
    /// Directory containing .desktop files (defaults to XDG and known app dirs)
    dir: Option<String>,

    /// Print full entries as JSON
    #[arg(short, long)]
    json: bool,

    /// Only show entries from these sources (comma-separated)
    #[arg(long, value_delimiter = ',')]
    filter: Vec<String>,

    /// Include Hidden and NoDisplay entries
    #[arg(long)]
    show_hidden: bool,

    /// Print one aligned line per app: name, id, source, kind, path
    #[arg(short, long)]
    quiet: bool,
}

impl List {
    pub fn run(self) -> ExitCode {
        let apps = match &self.dir {
            Some(dir) => applications_in_dir(Path::new(dir)),
            None => applications(),
        };

        let apps: Vec<_> = apps
            .into_iter()
            .filter(|app| self.show_hidden || (!app.is_hidden && !app.no_display))
            .filter(|app| {
                self.filter.is_empty()
                    || self
                        .filter
                        .iter()
                        .any(|want| app.source.eq_ignore_ascii_case(want.trim()))
            })
            .collect();

        if self.json {
            let output = to_string_pretty(&apps).expect("serialize applications");
            println!("{output}");
            return ExitCode::SUCCESS;
        }

        if self.quiet {
            let name_width = apps
                .iter()
                .map(|app| app.name.as_deref().unwrap_or("Unnamed").chars().count())
                .max()
                .unwrap_or(0);
            let id_width = apps.iter().map(|app| app.id.chars().count()).max().unwrap_or(0);
            let source_width = apps
                .iter()
                .map(|app| app.source.chars().count())
                .max()
                .unwrap_or(0);
            let kind_width = apps.iter().map(|app| app.kind.chars().count()).max().unwrap_or(0);

            for app in &apps {
                println!(
                    "{:<name_width$}  {:<id_width$}  {:<source_width$}  {:<kind_width$}  {}",
                    app.name.as_deref().unwrap_or("Unnamed"),
                    app.id,
                    app.source,
                    app.kind,
                    app.path.display()
                );
            }

            return ExitCode::SUCCESS;
        }

        print_apps(&apps)
    }
}
