use std::path::Path;
use std::process::{Command, ExitCode};

use applist_core::desktop::{resolve_icon, resolve_raster_icon};
use clap::Args;
use viuer::{KittySupport, print_from_file};

use crate::cmd::find_app;

#[derive(Args)]
pub struct Icon {
    /// Application ID, name, or substring
    query: String,

    /// Skip terminal rendering and always open the image externally
    #[arg(long)]
    open: bool,
}

fn protocol_supported() -> bool {
    viuer::is_iterm_supported() || viuer::get_kitty_support() != KittySupport::None
}

fn is_raster(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "gif", "webp"]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(ext))
        })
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
            eprintln!("{} has no Icon entry", app.name.as_deref().unwrap_or("application"));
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

        if !render || !is_raster(&path) {
            return open_external(&path);
        }

        let config = viuer::Config {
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
