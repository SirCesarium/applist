use std::process::ExitCode;

use applist_core::desktop::{
    AppMetadata, current_desktops, describe_app, menu_hide_reason, resolve_icon,
};
use clap::Args;
use serde::Serialize;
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

        let metadata = describe_app(&app);

        if self.json {
            #[derive(Serialize)]
            struct InfoJson<'a> {
                #[serde(flatten)]
                entry: &'a applist_core::desktop::DesktopEntry,
                metadata: AppMetadata,
            }

            let payload = InfoJson {
                entry: &app,
                metadata,
            };
            let output = to_string_pretty(&payload).expect("serialize application");
            println!("{output}");
            return ExitCode::SUCCESS;
        }

        let icon_path = app.icon.as_deref().and_then(resolve_icon);

        println!("Name:       {}", app.name.as_deref().unwrap_or("Unnamed"));
        println!("Generic:    {}", app.generic_name.as_deref().unwrap_or("-"));
        println!("Comment:    {}", app.comment.as_deref().unwrap_or("-"));
        println!("ID:         {}", app.id);
        println!("Path:       {}", app.path.display());
        println!("Source:     {}", app.source);
        println!("Package:    {}", app.package_name.as_deref().unwrap_or("-"));
        println!("Kind:       {}", app.kind);
        println!("Version:    {}", metadata.version.as_deref().unwrap_or("-"));
        println!(
            "Size:       {}",
            metadata.size_label().as_deref().unwrap_or("-")
        );
        println!("License:    {}", metadata.license.as_deref().unwrap_or("-"));
        println!(
            "Homepage:   {}",
            metadata.homepage.as_deref().unwrap_or("-")
        );
        println!(
            "Installed:  {}",
            metadata.install_date.as_deref().unwrap_or("-")
        );
        println!(
            "Categories: {}",
            if app.categories.is_empty() {
                "-".to_string()
            } else {
                app.categories.join(";")
            }
        );
        println!(
            "Keywords:   {}",
            if app.keywords.is_empty() {
                "-".to_string()
            } else {
                app.keywords.join(";")
            }
        );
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
