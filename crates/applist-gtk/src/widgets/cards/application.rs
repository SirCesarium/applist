use crate::app::Ui;
use crate::features::actions::launch_app;
use crate::features::details::open_details;
use crate::widgets::common::{app_image, label, one_line_label};
use crate::widgets::format::{app_card_subtitle, app_display_name, size_badge};
use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::pango::EllipsizeMode;
use gtk::{Align, Box, Button, GestureClick, Orientation, Widget};

fn title_row(ui: &Ui, app: &DesktopEntry, title_class: &str) -> Box {
    let row = Box::new(Orientation::Horizontal, 8);

    let title = label(&app_display_name(app), &[title_class, "app-title"]);
    title.set_wrap(false);
    title.set_ellipsize(EllipsizeMode::End);
    title.set_hexpand(true);
    title.set_valign(Align::Center);
    row.append(&title);

    if let Some(badge) = size_badge(ui, app) {
        row.append(&badge);
    }
    row
}

pub fn app_card(ui: &Ui, app: &DesktopEntry) -> Widget {
    let card = Box::new(Orientation::Vertical, 6);
    card.add_css_class("card");
    card.add_css_class("app-card");
    card.set_hexpand(true);

    let top = Box::new(Orientation::Horizontal, 6);
    top.append(&app_image(ui, app, 44));
    card.append(&top);

    card.append(&title_row(ui, app, "title-3"));
    card.append(&one_line_label(
        &app_card_subtitle(app),
        &["caption", "dim-label"],
    ));

    let actions = Box::new(Orientation::Horizontal, 6);
    actions.set_margin_top(6);

    let open = Button::with_label("Launch app");
    open.set_hexpand(true);
    let ui_open = ui.clone();
    let app_open = app.clone();
    open.connect_clicked(move |_| launch_app(&ui_open, &app_open, None));
    actions.append(&open);

    let details = Button::with_label("Details");
    let ui_details = ui.clone();
    let app_details = app.clone();
    details.connect_clicked(move |_| open_details(&ui_details, &app_details));
    actions.append(&details);

    card.append(&actions);

    let click = GestureClick::new();
    let ui_click = ui.clone();
    let app_click = app.clone();
    click.connect_released(move |_, _, _, _| {
        open_details(&ui_click, &app_click);
    });
    card.add_controller(click);

    card.upcast()
}
