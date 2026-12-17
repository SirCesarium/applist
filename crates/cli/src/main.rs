use std::path::Path;

use applist_core::desktop::applications_in_dir;
use clap::Parser;

#[derive(Parser)]
#[command(name = "applist", version)]
struct Cli {
    /// Directory containing .desktop files
    #[arg(default_value = "/usr/share/applications")]
    dir: String,
}

fn main() {
    let cli = Cli::parse();
    let apps = applications_in_dir(Path::new(&cli.dir));

    for app in apps {
        println!("{}", app.name.as_deref().unwrap_or("Unnamed"));
    }
}
