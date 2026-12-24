use std::path::Path;
use std::process::ExitCode;

use applist_core::desktop::{
    DesktopEntry, applications, applications_in_dir, current_desktops, filter_apps_with_sizes,
};
use clap::Args;

use super::filter::{FilterArgs, print_facets};
use super::print_json;
use crate::pretty::print_apps;

#[derive(Args)]
pub struct List {
    /// Directory containing .desktop files (defaults to XDG and known app dirs)
    dir: Option<String>,

    /// Print full entries as JSON
    #[arg(short, long)]
    json: bool,

    #[command(flatten)]
    filter: FilterArgs,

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
        let filter = self.filter.to_filter();
        let sizes = self.filter.sizes_for(&apps);
        let result = filter_apps_with_sizes(&apps, &desktops, &filter, &sizes);
        let show_facets = self.filter.wants_facets();

        if self.json {
            let printed = if show_facets {
                print_json(&result, "applications")
            } else {
                print_json(&result.apps, "applications")
            };

            return if printed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }

        if self.quiet {
            let apps = &result.apps;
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
                .map(|app| app.source.as_str().chars().count())
                .max()
                .unwrap_or(0);
            let kind_width = apps
                .iter()
                .map(|app| app.kind.chars().count())
                .max()
                .unwrap_or(0);

            for app in apps {
                println!(
                    "{:<name_width$}  {:<id_width$}  {:<source_width$}  {:<kind_width$}  {}",
                    app.name.as_deref().unwrap_or("Unnamed"),
                    app.id,
                    app.source,
                    app.kind,
                    app.path.display()
                );
            }

            if show_facets {
                print_facets(&result.facets);
            }

            return ExitCode::SUCCESS;
        }

        let apps: Vec<DesktopEntry> = result.apps.iter().map(|app| (*app).clone()).collect();
        let code = print_apps(&apps);

        if show_facets {
            print_facets(&result.facets);
        }

        code
    }
}
