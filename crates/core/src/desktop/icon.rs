use std::path::{Path, PathBuf};

use freedesktop_icons::{default_theme_gtk, lookup};
use infer::get_from_path;

const SIZES: [u16; 7] = [256, 128, 64, 48, 32, 24, 16];

fn current_theme() -> String {
    default_theme_gtk().unwrap_or_else(|| "hicolor".to_string())
}

/// Returns true when the file is a raster image according to its magic bytes.
pub fn is_raster_image(path: &Path) -> bool {
    get_from_path(path)
        .ok()
        .flatten()
        .is_some_and(|kind| kind.mime_type().starts_with("image/"))
}

fn lookup_by_size(icon: &str, theme: &str, raster_only: bool) -> Option<PathBuf> {
    for size in SIZES {
        if let Some(found) = lookup(icon)
            .with_theme(theme)
            .with_size(size)
            .with_cache()
            .find()
            .filter(|path| !raster_only || is_raster_image(path))
        {
            return Some(found);
        }
    }

    None
}

/// Resolves an Icon value from a .desktop file to an image file on disk.
pub fn resolve_icon(icon: &str) -> Option<PathBuf> {
    let icon = icon.trim();
    if icon.is_empty() {
        return None;
    }

    let direct = Path::new(icon);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_path_buf());
    }

    let theme = current_theme();

    lookup_by_size(icon, &theme, false).or_else(|| lookup(icon).with_cache().find())
}

/// Like [`resolve_icon`], but prefers a raster image when one exists.
pub fn resolve_raster_icon(icon: &str) -> Option<PathBuf> {
    let resolved = resolve_icon(icon)?;

    if is_raster_image(&resolved) {
        return Some(resolved);
    }

    let icon = icon.trim();
    if Path::new(icon).is_absolute() {
        return Some(resolved);
    }

    let theme = current_theme();

    lookup_by_size(icon, &theme, true).or(Some(resolved))
}
