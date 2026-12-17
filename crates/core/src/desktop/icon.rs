use std::path::{Path, PathBuf};

use freedesktop_icons::{default_theme_gtk, lookup};

const SIZES: [u16; 7] = [256, 128, 64, 48, 32, 24, 16];

fn current_theme() -> String {
    default_theme_gtk().unwrap_or_else(|| "hicolor".to_string())
}

fn is_raster(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "webp"]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(ext))
        })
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

    for size in SIZES {
        if let Some(found) = lookup(icon)
            .with_theme(&theme)
            .with_size(size)
            .with_cache()
            .find()
        {
            return Some(found);
        }
    }

    lookup(icon).with_cache().find()
}

/// Like [`resolve_icon`], but guarantees a raster image when one exists anywhere.
pub fn resolve_raster_icon(icon: &str) -> Option<PathBuf> {
    let resolved = resolve_icon(icon)?;

    if is_raster(&resolved) {
        return Some(resolved);
    }

    let direct = Path::new(icon.trim());
    let name = if direct.is_absolute() {
        return Some(resolved);
    } else {
        icon.trim()
    };
    let theme = current_theme();

    for size in SIZES {
        if let Some(found) = lookup(name)
            .with_theme(&theme)
            .with_size(size)
            .with_cache()
            .find()
            .filter(|path| is_raster(path))
        {
            return Some(found);
        }
    }

    Some(resolved)
}
