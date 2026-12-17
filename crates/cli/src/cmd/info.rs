use std::process::ExitCode;

use applist_core::desktop::resolve_icon;
use clap::Args;

use crate::cmd::find_app;

#[derive(Args)]
pub struct Info {
    /// Application ID, name, or substring
    query: String,

    /// Print the full entry as JSON
    #[arg(short, long)]
    json: bool,
}

impl Info {
    pub fn run(self) -> ExitCode {
        let app = match find_app(&self.query) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };

        if self.json {
            let output = serde_json::to_string_pretty(&app).expect("serialize application");
            println!("{output}");
            return ExitCode::SUCCESS;
        }

        let id = app
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let icon_path = app.icon.as_deref().and_then(resolve_icon);

        println!("Name:       {}", app.name.as_deref().unwrap_or("Unnamed"));
        println!("ID:         {id}");
        println!("Path:       {}", app.path.display());
        println!("Source:     {}", app.source);
        println!("Package:    {}", app.package_name.as_deref().unwrap_or("-"));
        println!("Kind:       {}", app.kind);
        println!("Exec:       {}", app.exec.as_deref().unwrap_or("-"));
        println!("TryExec:    {}", app.try_exec.as_deref().unwrap_or("-"));
        println!("Icon:       {}", app.icon.as_deref().unwrap_or("-"));
        println!(
            "Icon path:  {}",
            icon_path
                .as_deref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "-".to_string())
        );
        println!("Hidden:     {}", if app.is_hidden { "yes" } else { "no" });
        println!("NoDisplay:  {}", if app.no_display { "yes" } else { "no" });

        if !app.overrides.is_empty() {
            println!("Overrides:");

            for path in &app.overrides {
                println!("  {}", path.display());
            }
        }

        ExitCode::SUCCESS
    }
}
