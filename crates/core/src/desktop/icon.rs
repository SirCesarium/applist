use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use freedesktop_icons::lookup;
use image::ImageReader;
use infer::get_from_path;
use resvg::render as render_tree;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Resolvers, Tree};

const SIZES: [u16; 7] = [256, 128, 64, 48, 32, 24, 16];
const MAX_ICON_CACHE_ENTRIES: usize = 1024;

type FileStamp = (Option<SystemTime>, u64);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;

    Some((metadata.modified().ok(), metadata.len()))
}

fn theme_cache() -> &'static Mutex<Option<String>> {
    static THEME: OnceLock<Mutex<Option<String>>> = OnceLock::new();

    THEME.get_or_init(|| Mutex::new(None))
}

fn current_theme() -> String {
    let mut cached = theme_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(theme) = cached.as_ref() {
        return theme.clone();
    }

    let theme = resolve_active_theme();
    *cached = Some(theme.clone());

    theme
}

/// Clears resolved and decoded icon caches and re-resolves the icon theme on next use.
pub fn clear_icon_caches() {
    icon_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();

    let mut cached = theme_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    *cached = None;
}

/// Reads the icon theme from GTK configuration, gsettings and finally falls back to hicolor.
fn resolve_active_theme() -> String {
    read_gtk_settings_theme()
        .or_else(read_gsettings_theme)
        .unwrap_or_else(|| "hicolor".to_string())
}

fn read_gtk_settings_theme() -> Option<String> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;

    for version in ["gtk-4.0", "gtk-3.0"] {
        let path = config_home.join(version).join("settings.ini");
        let Ok(contents) = fs::read_to_string(path) else {
            continue;
        };

        for line in contents.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };

            if key.trim() == "gtk-icon-theme-name" {
                let value = value.trim().trim_matches('"').trim_matches('\'');

                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }

    None
}

fn read_gsettings_theme() -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let value = String::from_utf8(output.stdout).ok()?;
    let value = value.trim().trim_matches('\'').trim();

    (!value.is_empty()).then(|| value.to_string())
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

    resolve_icon_cached(icon, false)
}

/// Like [`resolve_icon`], but prefers a raster image when one exists.
pub fn resolve_raster_icon(icon: &str) -> Option<PathBuf> {
    let icon = icon.trim();

    if icon.is_empty() {
        return None;
    }

    resolve_icon_cached(icon, true)
}

#[derive(Debug, Clone)]
struct CachedIconPath {
    theme: String,
    path: PathBuf,
    stamp: FileStamp,
}

fn icon_cache() -> &'static Mutex<HashMap<(String, bool), CachedIconPath>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, bool), CachedIconPath>>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn resolve_icon_cached(icon: &str, raster_only: bool) -> Option<PathBuf> {
    let theme = current_theme();
    let key = (icon.to_string(), raster_only);

    {
        let cache = icon_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if let Some(cached) = cache.get(&key)
            && cached.theme == theme
            && file_stamp(&cached.path) == Some(cached.stamp)
        {
            return Some(cached.path.clone());
        }
    }

    let resolved = if raster_only {
        resolve_raster_icon_uncached(icon, &theme)
    } else {
        resolve_icon_uncached(icon, &theme)
    };
    let Some(path) = resolved else {
        if let Ok(mut cache) = icon_cache().lock() {
            // Negative results are not cached so new icons from packages or
            // themes are picked up without restarting the process.
            cache.remove(&key);
        }

        return None;
    };
    let stamp = file_stamp(&path)?;

    if let Ok(mut cache) = icon_cache().lock() {
        cache.retain(|_, cached| cached.theme == theme);

        if cache.len() >= MAX_ICON_CACHE_ENTRIES {
            cache.clear();
        }

        cache.insert(
            key,
            CachedIconPath {
                theme,
                path: path.clone(),
                stamp,
            },
        );
    }

    Some(path)
}

fn resolve_icon_uncached(icon: &str, theme: &str) -> Option<PathBuf> {
    let direct = Path::new(icon);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_path_buf());
    }

    lookup_by_size(icon, theme, false)
        .or_else(|| lookup(icon).with_theme(theme).with_cache().find())
}

fn resolve_raster_icon_uncached(icon: &str, theme: &str) -> Option<PathBuf> {
    let resolved = resolve_icon_uncached(icon, theme)?;

    if is_raster_image(&resolved) {
        return Some(resolved);
    }

    if Path::new(icon).is_absolute() {
        return Some(resolved);
    }

    lookup_by_size(icon, theme, true).or(Some(resolved))
}

/// Decoded icon in row-major RGBA format, suitable for GUI toolkits.
#[derive(Debug, Clone)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn render_svg(data: &[u8], max_size: u32) -> Option<IconImage> {
    let tree = Tree::from_data(data, &Options::default(), &Resolvers::default()).ok()?;
    let size = tree.size();
    let longest = size.width().max(size.height()).max(1.0);
    let scale = max_size.max(1) as f32 / longest;
    let width = (size.width() * scale).ceil().max(1.0) as u32;
    let height = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = Pixmap::new(width, height)?;

    render_tree(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    Some(IconImage {
        width,
        height,
        rgba: pixmap.take(),
    })
}

/// Loads and decodes an icon file as RGBA, scaling it down to fit `max_size`.
pub fn load_icon_file(path: &Path, max_size: u32) -> Option<IconImage> {
    let max_size = max_size.max(1);

    if is_raster_image(path) {
        let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
        let image = reader.decode().ok()?;
        let image = if image.width() > max_size || image.height() > max_size {
            image.thumbnail(max_size, max_size)
        } else {
            image
        };
        let rgba = image.to_rgba8();

        return Some(IconImage {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        });
    }

    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return render_svg(&fs::read(path).ok()?, max_size);
    }

    None
}

/// Resolves an Icon value and decodes it as RGBA for GUI toolkits.
pub fn load_icon(icon: &str, max_size: u32) -> Option<IconImage> {
    let path = resolve_raster_icon(icon)?;

    load_icon_file(&path, max_size)
}

#[derive(Debug)]
struct CachedDecodedIcon {
    stamp: FileStamp,
    image: Arc<IconImage>,
}

/// Thread-safe cache of decoded RGBA icons keyed by file path and target size.
#[derive(Debug, Default)]
pub struct IconCache {
    entries: Mutex<HashMap<(PathBuf, u32), CachedDecodedIcon>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves an Icon value from a .desktop file and returns a cached RGBA image.
    pub fn load_resolved(&self, icon: &str, max_size: u32) -> Option<Arc<IconImage>> {
        let path = resolve_raster_icon(icon)?;

        self.load_file(&path, max_size)
    }

    /// Loads an icon file from disk, returning the cached image when available.
    pub fn load_file(&self, path: &Path, max_size: u32) -> Option<Arc<IconImage>> {
        let max_size = max_size.max(1);
        let key = (path.to_path_buf(), max_size);
        let stamp = file_stamp(path)?;

        if let Ok(entries) = self.entries.lock()
            && let Some(cached) = entries.get(&key)
            && cached.stamp == stamp
        {
            return Some(cached.image.clone());
        }

        let image = Arc::new(load_icon_file(path, max_size)?);

        if let Ok(mut entries) = self.entries.lock() {
            if entries.len() >= MAX_ICON_CACHE_ENTRIES {
                entries.clear();
            }

            entries.insert(
                key,
                CachedDecodedIcon {
                    stamp,
                    image: image.clone(),
                },
            );
        }

        Some(image)
    }

    /// Removes all cached icons.
    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }

    /// Number of cached icon variants.
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .map(|entries| entries.len())
            .unwrap_or(0)
    }

    /// Returns true when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use image::{DynamicImage, Rgba, RgbaImage};

    use super::{IconCache, load_icon_file};

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applist-icon-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_scaled_raster_icon() {
        let dir = temp_dir();
        let path = dir.join("icon.png");
        let image = RgbaImage::from_pixel(128, 64, Rgba([255, 0, 0, 255]));
        DynamicImage::ImageRgba8(image).save(&path).unwrap();

        let icon = load_icon_file(&path, 32).unwrap();

        assert_eq!(icon.width, 32);
        assert_eq!(icon.height, 16);
        assert_eq!(icon.rgba.len(), 32 * 16 * 4);
        assert_eq!(&icon.rgba[..4], &[255, 0, 0, 255]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caches_decoded_icons_by_path_and_size() {
        let dir = temp_dir();
        let path = dir.join("icon.png");
        let image = RgbaImage::from_pixel(64, 64, Rgba([0, 128, 255, 255]));
        DynamicImage::ImageRgba8(image).save(&path).unwrap();

        let cache = IconCache::new();
        let first = cache.load_file(&path, 32).unwrap();
        let second = cache.load_file(&path, 32).unwrap();

        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());

        let other_size = cache.load_file(&path, 48).unwrap();

        assert!(!std::sync::Arc::ptr_eq(&first, &other_size));
        assert_eq!(other_size.width, 48);
        assert_eq!(cache.len(), 2);

        cache.clear();

        assert!(cache.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_svg_icon() {
        let dir = temp_dir();
        let path = dir.join("icon.svg");
        fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect width="64" height="32" fill="#00ff00"/></svg>"##,
        )
        .unwrap();

        let icon = load_icon_file(&path, 32).unwrap();

        assert_eq!(icon.width, 32);
        assert_eq!(icon.height, 16);
        assert_eq!(icon.rgba.len(), 32 * 16 * 4);
        assert!(icon.rgba[..4][3] > 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reloads_decoded_icon_when_file_changes() {
        use std::time::Duration;

        let dir = temp_dir();
        let path = dir.join("icon.png");
        let red = RgbaImage::from_pixel(16, 16, Rgba([255, 0, 0, 255]));
        DynamicImage::ImageRgba8(red).save(&path).unwrap();

        let cache = IconCache::new();
        let first = cache.load_file(&path, 16).unwrap();

        assert_eq!(&first.rgba[..4], &[255, 0, 0, 255]);

        std::thread::sleep(Duration::from_millis(10));
        let blue = RgbaImage::from_pixel(16, 16, Rgba([0, 0, 255, 255]));
        DynamicImage::ImageRgba8(blue).save(&path).unwrap();

        let second = cache.load_file(&path, 16).unwrap();

        assert_eq!(&second.rgba[..4], &[0, 0, 255, 255]);
        assert!(!std::sync::Arc::ptr_eq(&first, &second));

        let _ = fs::remove_dir_all(&dir);
    }
}
