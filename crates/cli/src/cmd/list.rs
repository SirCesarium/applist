use std::path::Path;

use applist_core::desktop::{applications, applications_in_dir};
use clap::Args;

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
}

impl List {
    pub fn run(self) {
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
            let output = serde_json::to_string_pretty(&apps).expect("serialize applications");
            println!("{output}");
            return;
        }

        for app in apps {
            println!("{}", app.name.as_deref().unwrap_or("Unnamed"));
        }
    }
}
