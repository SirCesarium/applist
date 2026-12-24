use std::env;
use std::path::Path;
use std::process::ExitCode;

use applist_core::desktop::{DesktopEntry, IconCache, resolve_raster_icon};
use crossterm::terminal::window_size;
use image::{DynamicImage, Rgba, RgbaImage, imageops};
use viuer::{Config, KittySupport, get_kitty_support, print};

const ICON_PIXELS: u32 = 64;
const LEFT_PADDING: usize = 1;
const ICON_GAP: usize = 3;

fn inside_kitty() -> bool {
    env::var_os("KITTY_WINDOW_ID").is_some()
        || env::var("TERM").is_ok_and(|term| term.contains("kitty"))
}

fn cell_ratio() -> f64 {
    let Ok(window) = window_size() else {
        return 2.0;
    };

    if window.columns == 0 || window.rows == 0 || window.width == 0 || window.height == 0 {
        return 2.0;
    }

    let cell_width = f64::from(window.width) / f64::from(window.columns);
    let cell_height = f64::from(window.height) / f64::from(window.rows);

    cell_height / cell_width
}

fn load_icon(cache: &IconCache, path: &Path) -> Option<DynamicImage> {
    let icon = cache.load_file(path, ICON_PIXELS)?;
    let rgba = RgbaImage::from_raw(icon.width, icon.height, icon.rgba.clone())?;

    Some(DynamicImage::ImageRgba8(rgba))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "terminal icon widths are positive and bounded by the window"
)]
fn icon_canvas_width(height: u32, columns: usize, ratio: f64) -> u32 {
    let columns = u32::try_from(columns).unwrap_or(u32::MAX);

    (f64::from(height) * f64::from(columns) / ratio)
        .round()
        .max(1.0) as u32
}

fn icon_canvas(image: &DynamicImage, columns: usize, ratio: f64) -> DynamicImage {
    let height = ICON_PIXELS;
    let width = icon_canvas_width(height, columns, ratio);
    let fit = width.min(height);
    let thumbnail = image.thumbnail(fit, fit);
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    let x = i64::from((width - thumbnail.width()) / 2);
    let y = i64::from((height - thumbnail.height()) / 2);

    imageops::overlay(&mut canvas, &thumbnail.to_rgba8(), x, y);

    DynamicImage::ImageRgba8(canvas)
}

fn render_icon(cache: &IconCache, app: &DesktopEntry, columns: usize, ratio: f64) -> bool {
    let Some(path) = app
        .icon
        .as_deref()
        .and_then(resolve_raster_icon)
        .filter(|path| path.is_file())
    else {
        return false;
    };

    let Some(image) = load_icon(cache, &path) else {
        return false;
    };

    let icon = icon_canvas(&image, columns, ratio);
    let config = Config {
        width: Some(u32::try_from(columns).unwrap_or(u32::MAX)),
        height: Some(1),
        absolute_offset: false,
        restore_cursor: false,
        use_iterm: false,
        ..Default::default()
    };

    print(&icon, &config).is_ok()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "terminal cell ratio is positive and bounded by the window"
)]
fn icon_columns(ratio: f64) -> usize {
    ratio.round().max(1.0) as usize
}

fn display_width(text: &str) -> usize {
    text.chars().count()
}

pub fn print_apps(apps: &[DesktopEntry]) -> ExitCode {
    let supports_images = inside_kitty() && get_kitty_support() != KittySupport::None;
    let mut name_width = display_width("Name");
    let mut source_width = display_width("Source");
    let mut kind_width = display_width("Kind");

    for app in apps {
        name_width = name_width.max(display_width(app.name.as_deref().unwrap_or("Unnamed")));
        source_width = source_width.max(display_width(app.source.as_str()));
        kind_width = kind_width.max(display_width(&app.kind));
    }

    if !supports_images {
        println!(
            "{:<name_width$}  {:<source_width$}  {:<kind_width$}",
            "Name", "Source", "Kind"
        );

        for app in apps {
            println!(
                "{:<name_width$}  {:<source_width$}  {:<kind_width$}",
                app.name.as_deref().unwrap_or("Unnamed"),
                app.source,
                app.kind
            );
        }

        return ExitCode::SUCCESS;
    }

    let ratio = cell_ratio();
    let icon_cols = icon_columns(ratio);
    let cache = IconCache::new();
    let text_offset = LEFT_PADDING + icon_cols + ICON_GAP;

    println!(
        "{:text_offset$}{:<name_width$}  {:<source_width$}  {:<kind_width$}",
        "", "Name", "Source", "Kind"
    );

    for app in apps {
        let name = app.name.as_deref().unwrap_or("Unnamed");
        print!("{:LEFT_PADDING$}", "");

        if render_icon(&cache, app, icon_cols, ratio) {
            print!("\x1b[1A\r\x1b[{text_offset}C");
        } else {
            print!("{:width$}", "", width = icon_cols + ICON_GAP);
        }

        println!(
            "{:<name_width$}  {:<source_width$}  {:<kind_width$}",
            name, app.source, app.kind
        );
    }

    ExitCode::SUCCESS
}
