use std::path::Path;
use std::process::ExitCode;

use applist_core::desktop::{
    applications, applications_in_dir, current_desktops, shown_in_desktop,
};
use clap::{Args, ValueEnum};
use serde_json::to_string_pretty;

use crate::pretty::print_apps;

#[derive(Clone, Copy, ValueEnum)]
enum DisplayMode {
    False,
    True,
    All,
}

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

    /// Filter by menu visibility: false (shown, default), true (hidden), or all
    #[arg(long, value_enum, default_value = "false")]
    display: DisplayMode,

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

        let desktops = current_desktops();
        let apps: Vec<_> = apps
            .into_iter()
            .filter(|app| {
                let shown = shown_in_desktop(app, &desktops);

                match self.display {
                    DisplayMode::False => shown,
                    DisplayMode::True => !shown,
                    DisplayMode::All => true,
                }
            })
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
            let id_width = apps
                .iter()
                .map(|app| app.id.chars().count())
                .max()
                .unwrap_or(0);
            let source_width = apps
                .iter()
                .map(|app| app.source.chars().count())
                .max()
                .unwrap_or(0);
            let kind_width = apps
                .iter()
                .map(|app| app.kind.chars().count())
                .max()
                .unwrap_or(0);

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
