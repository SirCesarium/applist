use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::Hash;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::SystemTime;

use crate::app::Ui;
use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, IconImage, load_icon_file};
use gtk::gdk::{self, Display, MemoryFormat, MemoryTexture, Monitor};
use gtk::glib::{Bytes, Object};
use gtk::pango::EllipsizeMode;
use gtk::{Box, Builder, Grid, IconLookupFlags, IconTheme, Image, Label, TextDirection};

/// Looks up a named widget in a builder template, panicking when the template is malformed.
pub(crate) fn template_object<T: IsA<Object>>(builder: &Builder, name: &str) -> T {
    let Some(object) = builder.object::<T>(name) else {
        panic!("missing template object '{name}'");
    };

    object
}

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
        .map_or(1, |monitor| monitor.scale_factor());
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

const MAX_ICON_CACHE_ENTRIES: usize = 1024;

type FileStamp = (Option<SystemTime>, u64);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;

    Some((metadata.modified().ok(), metadata.len()))
}

#[derive(Clone)]
struct CachedTexture {
    stamp: FileStamp,
    texture: Option<gdk::Texture>,
}

#[derive(Clone)]
struct CachedRawIcon {
    stamp: FileStamp,
    icon: Option<IconImage>,
}

type TextureCache = HashMap<(PathBuf, u32), CachedTexture>;
type RawIconCache = HashMap<(PathBuf, u32), CachedRawIcon>;

fn texture_cache() -> &'static Mutex<TextureCache> {
    static CACHE: OnceLock<Mutex<TextureCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn raw_icon_cache() -> &'static Mutex<RawIconCache> {
    static CACHE: OnceLock<Mutex<RawIconCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drops decoded icon bitmaps so a theme or file change is picked up on next render.
pub fn clear_icon_caches() {
    raw_icon_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();

    texture_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

fn insert_cached<K: Eq + Hash, V>(cache: &mut HashMap<K, V>, key: K, value: V) {
    if cache.len() >= MAX_ICON_CACHE_ENTRIES {
        cache.clear();
    }

    cache.insert(key, value);
}

fn normalized_icon_size(size: u32) -> u32 {
    if size <= 64 { 64 } else { 128 }
}

/// Decodes icon files in parallel off the GTK thread so cards can bind instantly.
pub(crate) fn predecode_icons(paths: Vec<PathBuf>, size: i32) {
    let size = normalized_icon_size(size.max(1).cast_unsigned());
    let mut seen = HashSet::new();
    let missing: Vec<PathBuf> = {
        let cache = raw_icon_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .filter(|path| {
                let Some(stamp) = file_stamp(path) else {
                    return false;
                };

                cache
                    .get(&(path.clone(), size))
                    .is_none_or(|cached| cached.stamp != stamp)
            })
            .collect()
    };

    if missing.is_empty() {
        return;
    }

    let workers = thread::available_parallelism()
        .map_or(1, NonZero::get)
        .clamp(1, 4)
        .min(missing.len());
    let decode_chunk = |chunk: &[PathBuf]| {
        for path in chunk {
            let Some(stamp) = file_stamp(path) else {
                continue;
            };
            let icon = load_icon_file(path, size);
            let mut cache = raw_icon_cache()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);

            insert_cached(
                &mut cache,
                (path.clone(), size),
                CachedRawIcon { stamp, icon },
            );
        }
    };

    if workers <= 1 {
        decode_chunk(&missing);
        return;
    }

    let chunk_size = missing.len().div_ceil(workers);

    thread::scope(|scope| {
        for chunk in missing.chunks(chunk_size) {
            scope.spawn(move || decode_chunk(chunk));
        }
    });
}

fn raw_icon(path: &Path, size: u32) -> Option<IconImage> {
    let key = (path.to_path_buf(), size);
    let stamp = file_stamp(path)?;

    if let Ok(cache) = raw_icon_cache().lock()
        && let Some(cached) = cache.get(&key)
        && cached.stamp == stamp
    {
        return cached.icon.clone();
    }

    let icon = load_icon_file(path, size);

    if let Ok(mut cache) = raw_icon_cache().lock() {
        insert_cached(
            &mut cache,
            key,
            CachedRawIcon {
                stamp,
                icon: icon.clone(),
            },
        );
    }

    icon
}

fn scaled_texture(path: &Path, size: u32) -> Option<gdk::Texture> {
    let size = normalized_icon_size(size);
    let key = (path.to_path_buf(), size);
    let stamp = file_stamp(path)?;

    if let Ok(cache) = texture_cache().lock()
        && let Some(cached) = cache.get(&key)
        && cached.stamp == stamp
    {
        return cached.texture.clone();
    }

    let texture = raw_icon(path, size).map(|icon| {
        let bytes = Bytes::from_owned(icon.rgba);
        let texture = MemoryTexture::new(
            icon.width.cast_signed(),
            icon.height.cast_signed(),
            MemoryFormat::R8g8b8a8,
            &bytes,
            icon.width as usize * 4,
        );

        gdk::Texture::from(texture)
    });

    if let Ok(mut cache) = texture_cache().lock() {
        insert_cached(
            &mut cache,
            key,
            CachedTexture {
                stamp,
                texture: texture.clone(),
            },
        );
    }

    texture
}

pub fn app_image(ui: &Ui, app: &DesktopEntry, size: i32) -> Image {
    let path = ui.state.borrow().icons.get(&app.id).cloned();

    if let Some(path) = path {
        let image = Image::new();

        if let Some(texture) = scaled_texture(&path, size.max(1).cast_unsigned()) {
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
        .map(str::trim)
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
