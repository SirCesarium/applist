use crate::app::Ui;
use crate::features::details::open_details;
use crate::widgets::common::label;
use crate::widgets::format::app_display_name;
use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, Issue, IssueSeverity, OrphanOverride};
use gtk::{Align, Box, Button, Image, Orientation, Widget};

pub fn issue_row(ui: &Ui, app: &DesktopEntry, issue: &Issue) -> Widget {
    let row = Box::new(Orientation::Horizontal, 10);
    row.add_css_class("card");
    row.add_css_class("problem-row");

    let (icon_name, class) = match issue.severity {
        IssueSeverity::Error => ("dialog-error-symbolic", "error"),
        IssueSeverity::Warning => ("emblem-important-symbolic", "warning"),
        IssueSeverity::Info => ("dialog-information-symbolic", "dim-label"),
    };
    let icon = Image::from_icon_name(icon_name);
    icon.set_pixel_size(20);
    icon.add_css_class(class);
    icon.set_valign(Align::Center);
    row.append(&icon);

    let text = Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&label(&app_display_name(app), &["title-4"]));
    let detail = label(&issue.message, &["caption", "dim-label"]);
    detail.set_tooltip_text(Some(&format!("{}: {}", issue.code, issue.message)));
    text.append(&detail);
    row.append(&text);

    let details = Button::with_label("Details");
    details.set_valign(Align::Center);
    details.add_css_class("flat");
    let ui_details = ui.clone();
    let app_details = app.clone();
    details.connect_clicked(move |_| {
        open_details(&ui_details, &app_details);
    });
    row.append(&details);

    row.upcast()
}

pub fn orphan_row(orphan: &OrphanOverride) -> Widget {
    let row = Box::new(Orientation::Horizontal, 10);
    row.add_css_class("card");
    row.add_css_class("problem-row");

    let icon = Image::from_icon_name("emblem-important-symbolic");
    icon.set_pixel_size(20);
    icon.add_css_class("warning");
    icon.set_valign(Align::Center);
    row.append(&icon);

    let text = Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);

    let title_row = Box::new(Orientation::Horizontal, 8);
    title_row.append(&label(
        &format!("Orphan override: {}", orphan.id),
        &["title-4"],
    ));
    let badge = label("Autofixable", &["badge", "dim-label"]);
    badge.set_valign(Align::Center);
    title_row.append(&badge);
    text.append(&title_row);

    text.append(&label(
        &format!(
            "{} no longer has an original desktop entry.",
            orphan.path.display()
        ),
        &["caption", "dim-label"],
    ));
    row.append(&text);

    row.upcast()
}

pub fn clean_banner() -> Widget {
    let banner = Box::new(Orientation::Horizontal, 14);
    banner.add_css_class("card");
    banner.add_css_class("clean-banner");

    let icon = Image::from_icon_name("emblem-ok-symbolic");
    icon.set_pixel_size(30);
    icon.add_css_class("clean-icon");
    icon.set_valign(Align::Center);
    banner.append(&icon);

    let text = Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&label("Everything looks great!", &["title-3"]));
    text.append(&label(
        "No broken launchers, missing icons, or orphan overrides were found.",
        &["dim-label"],
    ));
    banner.append(&text);

    banner.upcast()
}
