use std::path::Path;
use std::process::{Command, ExitCode};

use applist_core::desktop::{is_raster_image, resolve_icon, resolve_raster_icon};
use clap::Args;
use viuer::{Config, KittySupport, get_kitty_support, is_iterm_supported, print_from_file};

use crate::cmd::find_app;

#[derive(Args)]
pub struct Icon {
    /// Desktop entry ID (use applist search to find it)
    query: String,

    /// Skip terminal rendering and always open the image externally
    #[arg(long)]
    open: bool,
}

fn protocol_supported() -> bool {
    is_iterm_supported() || get_kitty_support() != KittySupport::None
}

fn open_external(path: &Path) -> ExitCode {
    match Command::new("xdg-open").arg(path).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("failed to run xdg-open: {error}");
            ExitCode::FAILURE
        }
    }
}

impl Icon {
    pub fn run(self) -> ExitCode {
        let app = match find_app(&self.query) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };

        let Some(icon_value) = app.icon.as_deref() else {
            eprintln!(
                "{} has no Icon entry",
                app.name.as_deref().unwrap_or("application")
            );
            return ExitCode::FAILURE;
        };

        let render = !self.open && protocol_supported();
        let resolved = if render {
            resolve_raster_icon(icon_value)
        } else {
            resolve_icon(icon_value)
        };

        let Some(path) = resolved else {
            eprintln!("could not resolve icon '{icon_value}'");
            return ExitCode::FAILURE;
        };

        if !render || !is_raster_image(&path) {
            return open_external(&path);
        }

        let config = Config {
            width: Some(16),
            absolute_offset: false,
            ..Default::default()
        };

        match print_from_file(&path, &config) {
            Ok(_) => ExitCode::SUCCESS,
            Err(_) => open_external(&path),
        }
    }
}
