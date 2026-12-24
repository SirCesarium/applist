use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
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

fn explicit_theme() -> &'static Mutex<Option<String>> {
    static THEME: OnceLock<Mutex<Option<String>>> = OnceLock::new();

    THEME.get_or_init(|| Mutex::new(None))
}

fn current_theme() -> String {
    let mut cached = theme_cache().lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(theme) = cached.as_ref() {
        return theme.clone();
    }

    let theme = resolve_active_theme();
    *cached = Some(theme.clone());

    theme
}

fn reset_theme_cache() {
    *theme_cache().lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Overrides the icon theme used for lookup, for toolkits that already know the
/// active theme. Pass `None` to restore desktop environment detection.
pub fn set_icon_theme(theme: Option<&str>) {
    let theme = theme
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    *explicit_theme()
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = theme;

    reset_theme_cache();
}

/// Clears resolved and decoded icon caches and re-resolves the icon theme on next use.
pub fn clear_icon_caches() {
    icon_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();

    reset_theme_cache();
}

fn non_empty_env(key: &str) -> Option<OsString> {
    env::var_os(key).filter(|value| !value.is_empty())
}

fn config_home() -> Option<PathBuf> {
    non_empty_env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| non_empty_env("HOME").map(|home| PathBuf::from(home).join(".config")))
}

fn config_dirs() -> Vec<PathBuf> {
    non_empty_env("XDG_CONFIG_DIRS")
        .map(|value| env::split_paths(&value).collect::<Vec<_>>())
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| vec![PathBuf::from("/etc/xdg")])
}

fn icon_theme_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();

    if let Some(home) = non_empty_env("HOME") {
        roots.push(PathBuf::from(home).join(".icons"));
    }

    let data_home = non_empty_env("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| non_empty_env("HOME").map(|home| PathBuf::from(home).join(".local/share")));

    if let Some(data_home) = data_home {
        roots.push(data_home.join("icons"));
    }

    let data_dirs = non_empty_env("XDG_DATA_DIRS")
        .map(|value| env::split_paths(&value).collect::<Vec<_>>())
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        });

    roots.extend(data_dirs.into_iter().map(|dir| dir.join("icons")));

    roots
}

fn theme_is_installed(theme: &str) -> bool {
    icon_theme_roots().iter().any(|root| {
        let candidate = root.join(theme);

        candidate.join("index.theme").is_file()
    })
}

fn desktop_matches(desktops: &[String], names: &[&str]) -> bool {
    desktops
        .iter()
        .any(|desktop| names.iter().any(|name| desktop.eq_ignore_ascii_case(name)))
}

fn gsettings_schema_for_desktops(desktops: &[String]) -> Option<&'static str> {
    if desktop_matches(
        desktops,
        &[
            "GNOME",
            "GNOME-Classic",
            "GNOME-Flashback",
            "Unity",
            "Budgie",
            "Pantheon",
        ],
    ) {
        Some("org.gnome.desktop.interface")
    } else if desktop_matches(desktops, &["Cinnamon"]) {
        Some("org.cinnamon.desktop.interface")
    } else if desktop_matches(desktops, &["MATE"]) {
        Some("org.mate.interface")
    } else {
        None
    }
}

fn ini_value(contents: &str, section: Option<&str>, key: &str) -> Option<String> {
    let mut current = "";

    for line in contents.lines() {
        let line = line.trim();

        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            current = name.trim();
            continue;
        }

        let Some((name, value)) = line.split_once('=') else {
            continue;
        };

        if !name.trim().eq_ignore_ascii_case(key) {
            continue;
        }

        if section.is_some_and(|expected| !current.eq_ignore_ascii_case(expected)) {
            continue;
        }

        let value = value.trim().trim_matches('"').trim_matches('\'');

        if !value.is_empty() {
            return Some(value.to_string());
        }
    }

    None
}

fn read_gtk_settings_theme_from(config_dirs: &[PathBuf]) -> Option<String> {
    for version in ["gtk-4.0", "gtk-3.0"] {
        for config_dir in config_dirs {
            let path = config_dir.join(version).join("settings.ini");
            let Ok(contents) = fs::read_to_string(path) else {
                continue;
            };

            if let Some(theme) = ini_value(&contents, None, "gtk-icon-theme-name") {
                return Some(theme);
            }
        }
    }

    None
}

fn read_gtk_settings_theme() -> Option<String> {
    let mut dirs = Vec::new();

    if let Some(home) = config_home() {
        dirs.push(home);
    }

    dirs.extend(config_dirs());

    read_gtk_settings_theme_from(&dirs)
}

fn read_kde_theme(config_home: &Path) -> Option<String> {
    let contents = fs::read_to_string(config_home.join("kdeglobals")).ok()?;

    ini_value(&contents, Some("Icons"), "Theme")
}

fn read_lxqt_theme(config_home: &Path) -> Option<String> {
    let contents = fs::read_to_string(config_home.join("lxqt/lxqt.conf")).ok()?;

    ini_value(&contents, Some("General"), "icon_theme")
}

fn xml_property_value(contents: &str, property: &str) -> Option<String> {
    let needle = format!("name=\"{property}\"");
    let start = contents.find(&needle)?;
    let rest = &contents[start + needle.len()..];
    let tag_end = rest.find('>')?;
    let tag = &rest[..tag_end];
    let value_start = tag.find("value=\"")? + "value=\"".len();
    let value_end = tag[value_start..].find('"')? + value_start;
    let value = tag[value_start..value_end].trim();

    (!value.is_empty()).then(|| value.to_string())
}

fn read_xfce_theme(config_home: &Path) -> Option<String> {
    let path = config_home.join("xfce4/xfconf/xfconfd/xfconf-perchannel-xml/xsettings.xml");
    let contents = fs::read_to_string(path).ok()?;

    xml_property_value(&contents, "IconThemeName")
}

fn read_desktop_environment_theme() -> Option<String> {
    let config_home = config_home()?;
    let desktops = super::menu::current_desktops();

    if desktops.is_empty() {
        return read_kde_theme(&config_home)
            .or_else(|| read_xfce_theme(&config_home))
            .or_else(|| read_lxqt_theme(&config_home));
    }

    if desktop_matches(&desktops, &["KDE", "Plasma"])
        && let Some(theme) = read_kde_theme(&config_home)
    {
        return Some(theme);
    }

    if desktop_matches(&desktops, &["XFCE"])
        && let Some(theme) = read_xfce_theme(&config_home)
    {
        return Some(theme);
    }

    if desktop_matches(&desktops, &["LXQt"])
        && let Some(theme) = read_lxqt_theme(&config_home)
    {
        return Some(theme);
    }

    None
}

fn read_gsettings_theme() -> Option<String> {
    let desktops = super::menu::current_desktops();
    let schema = gsettings_schema_for_desktops(&desktops)?;
    let output = Command::new("gsettings")
        .args(["get", schema, "icon-theme"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let value = String::from_utf8(output.stdout).ok()?;
    let value = value.trim().trim_matches('\'').trim();

    (!value.is_empty() && theme_is_installed(value)).then(|| value.to_string())
}

fn resolve_active_theme() -> String {
    let explicit = explicit_theme()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();

    explicit
        .or_else(read_gtk_settings_theme)
        .or_else(read_desktop_environment_theme)
        .or_else(read_gsettings_theme)
        .unwrap_or_else(|| "hicolor".to_string())
}

/// Returns true when the file is a raster image according to its magic bytes.
#[must_use]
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
#[must_use]
pub fn resolve_icon(icon: &str) -> Option<PathBuf> {
    let icon = icon.trim();

    if icon.is_empty() {
        return None;
    }

    resolve_icon_cached(icon, false)
}

/// Like [`resolve_icon`], but prefers a raster image when one exists.
#[must_use]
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
        let cache = icon_cache().lock().unwrap_or_else(PoisonError::into_inner);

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

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn scale_length(value: f32, scale: f32) -> u32 {
    // SVG dimensions are positive and bounded by the requested icon size.
    (value * scale).ceil().max(1.0) as u32
}

fn render_svg(data: &[u8], max_size: u32) -> Option<IconImage> {
    let tree = Tree::from_data(data, &Options::default(), &Resolvers::default()).ok()?;
    let size = tree.size();
    let longest = size.width().max(size.height()).max(1.0);
    let target = f32::from(u16::try_from(max_size.max(1)).unwrap_or(u16::MAX));
    let scale = target / longest;
    let width = scale_length(size.width(), scale);
    let height = scale_length(size.height(), scale);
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
#[must_use]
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
#[must_use]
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
    #[must_use]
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
        self.entries.lock().map_or(0, |entries| entries.len())
    }

    /// Returns true when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use image::{DynamicImage, Rgba, RgbaImage};

    use super::{
        IconCache, gsettings_schema_for_desktops, ini_value, load_icon_file,
        read_gtk_settings_theme_from, read_kde_theme, read_lxqt_theme, read_xfce_theme,
        xml_property_value,
    };

    fn desktops(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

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

    #[test]
    fn reads_gtk_theme_with_version_and_dir_precedence() {
        let home = temp_dir();
        let system = temp_dir();

        fs::create_dir_all(home.join("gtk-4.0")).unwrap();
        fs::create_dir_all(home.join("gtk-3.0")).unwrap();
        fs::create_dir_all(system.join("gtk-4.0")).unwrap();

        fs::write(
            home.join("gtk-4.0/settings.ini"),
            "[Settings]\ngtk-icon-theme-name=UserFour\n",
        )
        .unwrap();
        fs::write(
            home.join("gtk-3.0/settings.ini"),
            "[Settings]\ngtk-icon-theme-name=UserThree\n",
        )
        .unwrap();
        fs::write(
            system.join("gtk-4.0/settings.ini"),
            "[Settings]\ngtk-icon-theme-name=SystemFour\n",
        )
        .unwrap();

        let dirs = vec![home.clone(), system.clone()];

        assert_eq!(
            read_gtk_settings_theme_from(&dirs).as_deref(),
            Some("UserFour")
        );

        fs::remove_dir_all(home.join("gtk-4.0")).unwrap();

        assert_eq!(
            read_gtk_settings_theme_from(&dirs).as_deref(),
            Some("SystemFour")
        );

        fs::remove_dir_all(system.join("gtk-4.0")).unwrap();

        assert_eq!(
            read_gtk_settings_theme_from(&dirs).as_deref(),
            Some("UserThree")
        );

        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&system);
    }

    #[test]
    fn parses_desktop_specific_theme_configs() {
        let home = temp_dir();

        fs::write(
            home.join("kdeglobals"),
            "[General]\nTheme=Ignored\n[Icons]\nTheme=Breeze Dark\n",
        )
        .unwrap();

        assert_eq!(read_kde_theme(&home).as_deref(), Some("Breeze Dark"));

        fs::create_dir_all(home.join("lxqt")).unwrap();
        fs::write(
            home.join("lxqt/lxqt.conf"),
            "[General]\nicon_theme=Papirus\n",
        )
        .unwrap();

        assert_eq!(read_lxqt_theme(&home).as_deref(), Some("Papirus"));

        fs::create_dir_all(home.join("xfce4/xfconf/xfconfd/xfconf-perchannel-xml")).unwrap();
        fs::write(
            home.join("xfce4/xfconf/xfconfd/xfconf-perchannel-xml/xsettings.xml"),
            "<channel name=\"xsettings\">\n\
             <property name=\"Net\" type=\"empty\">\n\
             <property name=\"ThemeName\" type=\"string\" value=\"Default\"/>\n\
             <property name=\"IconThemeName\" type=\"string\" value=\"elementary Xfce\"/>\n\
             </property>\n\
             </channel>\n",
        )
        .unwrap();

        assert_eq!(read_xfce_theme(&home).as_deref(), Some("elementary Xfce"));

        assert_eq!(ini_value("[Icons]\nTheme=\n", Some("Icons"), "Theme"), None);
        assert_eq!(
            xml_property_value(
                "<property name=\"IconThemeName\" value=\"\"/>",
                "IconThemeName"
            ),
            None
        );

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn restricts_gsettings_lookup_to_gnome_family_desktops() {
        assert_eq!(
            gsettings_schema_for_desktops(&desktops(&["ubuntu", "GNOME"])),
            Some("org.gnome.desktop.interface")
        );
        assert_eq!(
            gsettings_schema_for_desktops(&desktops(&["Cinnamon"])),
            Some("org.cinnamon.desktop.interface")
        );
        assert_eq!(
            gsettings_schema_for_desktops(&desktops(&["MATE"])),
            Some("org.mate.interface")
        );
        assert_eq!(gsettings_schema_for_desktops(&desktops(&["KDE"])), None);
        assert_eq!(gsettings_schema_for_desktops(&desktops(&["sway"])), None);
        assert_eq!(gsettings_schema_for_desktops(&[]), None);
    }
}
