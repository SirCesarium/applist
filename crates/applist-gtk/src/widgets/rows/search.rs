use crate::app::Ui;
use crate::features::details::open_details;
use crate::widgets::common::{app_image, label, one_line_label};
use crate::widgets::format::{app_display_name, source_badge};
use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::pango::EllipsizeMode;
use gtk::{Align, Box, Button, Orientation, Widget};

pub fn search_row(ui: &Ui, app: &DesktopEntry) -> Widget {
    let container = Box::new(Orientation::Horizontal, 12);
    container.add_css_class("card");
    container.add_css_class("row-card");

    container.append(&app_image(ui, app, 40));

    let text = Box::new(Orientation::Vertical, 3);
    text.set_hexpand(true);
    text.set_valign(Align::Center);

    let title_row = Box::new(Orientation::Horizontal, 8);
    let title = label(&app_display_name(app), &["title-4", "app-title"]);
    title.set_wrap(false);
    title.set_ellipsize(EllipsizeMode::End);
    title.set_max_width_chars(36);
    title.set_hexpand(false);
    title.set_halign(Align::Start);
    title_row.append(&title);

    let badge = source_badge(app);
    badge.set_valign(Align::Center);
    title_row.append(&badge);
    text.append(&title_row);
    text.append(&one_line_label(&app.id, &["caption", "dim-label"]));
    container.append(&text);

    let details = Button::with_label("Details");
    details.set_valign(Align::Center);
    let ui_details = ui.clone();
    let app_details = app.clone();
    details.connect_clicked(move |_| {
        open_details(&ui_details, &app_details);
    });
    container.append(&details);

    container.upcast()
}
