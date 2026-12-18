use std::process::ExitCode;

use applist_core::desktop::{current_desktops, menu_hide_reason, resolve_icon};
use clap::Args;
use serde_json::to_string_pretty;

use crate::cmd::find_app;

#[derive(Args)]
pub struct Info {
    /// Desktop entry ID (use applist search to find it)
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
            let output = to_string_pretty(&app).expect("serialize application");
            println!("{output}");
            return ExitCode::SUCCESS;
        }

        let icon_path = app.icon.as_deref().and_then(resolve_icon);

        println!("Name:       {}", app.name.as_deref().unwrap_or("Unnamed"));
        println!("ID:         {}", app.id);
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
        println!(
            "OnlyShowIn: {}",
            if app.only_show_in.is_empty() {
                "-".to_string()
            } else {
                app.only_show_in.join(";")
            }
        );
        println!(
            "NotShowIn:  {}",
            if app.not_show_in.is_empty() {
                "-".to_string()
            } else {
                app.not_show_in.join(";")
            }
        );
        println!(
            "In menu:    {}",
            match menu_hide_reason(&app, &current_desktops()) {
                None => "yes".to_string(),
                Some(reason) => format!("no ({})", reason.reason()),
            }
        );

        if !app.overrides.is_empty() {
            println!("Overrides:");

            for path in &app.overrides {
                println!("  {}", path.display());
            }
        }

        ExitCode::SUCCESS
    }
}
