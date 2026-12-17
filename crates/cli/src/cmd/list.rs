use std::path::Path;

use applist_core::desktop::applications_in_dir;
use clap::Args;

#[derive(Args)]
pub struct List {
    /// Directory containing .desktop files
    #[arg(default_value = "/usr/share/applications")]
    dir: String,

    /// Print full entries as JSON
    #[arg(short, long)]
    json: bool,
}

impl List {
    pub fn run(self) {
        let apps = applications_in_dir(Path::new(&self.dir));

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
