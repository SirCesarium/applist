use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::app::Ui;
use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, load_icon_file};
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

fn texture_cache() -> &'static Mutex<TextureCache> {
    static CACHE: OnceLock<Mutex<TextureCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn scaled_texture(path: &Path, size: u32) -> Option<gdk::Texture> {
    let key = (path.to_path_buf(), size);

    if let Ok(cache) = texture_cache().lock()
        && let Some(cached) = cache.get(&key)
    {
        return cached.clone();
    }

    let texture = load_icon_file(path, size).map(|icon| {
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

    apply_named_icon(&image, icon_name, size);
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
