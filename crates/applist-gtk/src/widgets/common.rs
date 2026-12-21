use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::app::Ui;
use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, IconImage, load_icon_file};
use gtk::gdk::{self, Display, MemoryFormat, MemoryTexture, Monitor};
use gtk::glib::Bytes;
use gtk::pango::EllipsizeMode;
use gtk::{Box, Grid, IconLookupFlags, IconTheme, Image, Label, TextDirection};

pub(crate) fn label(text: &str, css: &[&str]) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);

    for class in css {
        label.add_css_class(class);
    }

    label
}

pub(crate) fn one_line_label(text: &str, css: &[&str]) -> Label {
    let label = label(text, css);
    label.set_wrap(false);
    label.set_ellipsize(EllipsizeMode::End);

    label
}

/// Shows an icon from the active GTK icon theme, preferring the full-color
/// variant over symbolic icons when an app provides both.
pub fn apply_named_icon(image: &Image, icon_name: &str, size: i32) {
    image.set_pixel_size(size);

    let Some(display) = Display::default() else {
        image.set_icon_name(Some(icon_name));
        return;
    };

    let scale = display
        .monitors()
        .item(0)
        .and_then(|monitor| monitor.downcast::<Monitor>().ok())
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1);
    let theme = IconTheme::for_display(&display);
    let paintable = theme.lookup_icon(
        icon_name,
        &[],
        size,
        scale,
        TextDirection::None,
        IconLookupFlags::FORCE_REGULAR,
    );

    image.set_paintable(Some(&paintable));
}

type TextureCache = HashMap<(PathBuf, u32), Option<gdk::Texture>>;
type RawIconCache = HashMap<(PathBuf, u32), Option<IconImage>>;

fn texture_cache() -> &'static Mutex<TextureCache> {
    static CACHE: OnceLock<Mutex<TextureCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn raw_icon_cache() -> &'static Mutex<RawIconCache> {
    static CACHE: OnceLock<Mutex<RawIconCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalized_icon_size(size: u32) -> u32 {
    if size <= 64 { 64 } else { 128 }
}

/// Decodes icon files in parallel off the GTK thread so cards can bind instantly.
pub(crate) fn predecode_icons(paths: Vec<PathBuf>, size: i32) {
    let size = normalized_icon_size(size.max(1) as u32);
    let mut seen = HashSet::new();
    let missing: Vec<PathBuf> = {
        let cache = raw_icon_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .filter(|path| !cache.contains_key(&(path.clone(), size)))
            .collect()
    };

    if missing.is_empty() {
        return;
    }

    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .clamp(1, 4)
        .min(missing.len());
    let decode_chunk = |chunk: &[PathBuf]| {
        for path in chunk {
            let icon = load_icon_file(path, size);
            let mut cache = raw_icon_cache()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            cache.insert((path.clone(), size), icon);
        }
    };

    if workers <= 1 {
        decode_chunk(&missing);
        return;
    }

    let chunk_size = missing.len().div_ceil(workers);

    std::thread::scope(|scope| {
        for chunk in missing.chunks(chunk_size) {
            scope.spawn(move || decode_chunk(chunk));
        }
    });
}

fn raw_icon(path: &Path, size: u32) -> Option<IconImage> {
    let key = (path.to_path_buf(), size);

    if let Ok(cache) = raw_icon_cache().lock()
        && let Some(cached) = cache.get(&key)
    {
        return cached.clone();
    }

    let icon = load_icon_file(path, size);

    if let Ok(mut cache) = raw_icon_cache().lock() {
        cache.insert(key, icon.clone());
    }

    icon
}

fn scaled_texture(path: &Path, size: u32) -> Option<gdk::Texture> {
    let size = normalized_icon_size(size);
    let key = (path.to_path_buf(), size);

    if let Ok(cache) = texture_cache().lock()
        && let Some(cached) = cache.get(&key)
    {
        return cached.clone();
    }

    let texture = raw_icon(path, size).map(|icon| {
        let bytes = Bytes::from_owned(icon.rgba);
        let texture = MemoryTexture::new(
            icon.width as i32,
            icon.height as i32,
            MemoryFormat::R8g8b8a8,
            &bytes,
            icon.width as usize * 4,
        );

        gdk::Texture::from(texture)
    });

    if let Ok(mut cache) = texture_cache().lock() {
        cache.insert(key, texture.clone());
    }

    texture
}

pub fn app_image(ui: &Ui, app: &DesktopEntry, size: i32) -> Image {
    let path = ui.state.borrow().icons.get(&app.id).cloned();

    if let Some(path) = path {
        let image = Image::new();

        if let Some(texture) = scaled_texture(&path, size.max(1) as u32) {
            image.set_paintable(Some(&texture));
        } else {
            image.set_from_file(Some(&path));
        }

        image.set_pixel_size(size);
        return image;
    }

    let icon_name = app
        .icon
        .as_deref()
        .map(|value| value.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or("application-x-executable-symbolic");
    let image = Image::new();

    image.set_icon_name(Some(icon_name));
    image.set_pixel_size(size);
    image
}

fn clear_children<W: IsA<gtk::Widget>>(container: &W) {
    let widget = container.as_ref();

    while let Some(child) = widget.first_child() {
        child.unparent();
    }
}

pub fn clear_box(container: &Box) {
    clear_children(container);
}

pub fn clear_grid(container: &Grid) {
    clear_children(container);
}
