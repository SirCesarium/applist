use crate::app::Ui;
use crate::features::details::open_details;
use crate::widgets::common::{app_image, label, one_line_label};
use crate::widgets::format::{app_card_subtitle, app_display_name, size_badge};
use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::pango::EllipsizeMode;
use gtk::{Align, Box, GestureClick, Orientation, Overlay};

#[derive(Clone)]
pub struct OverviewCard {
    pub root: Overlay,
    pub fade: Box,
}

pub fn overview_card(ui: &Ui, app: &DesktopEntry) -> OverviewCard {
    let card = Box::new(Orientation::Vertical, 10);
    card.add_css_class("card");
    card.add_css_class("app-card");
    card.add_css_class("overview-app-card");
    card.set_hexpand(true);
    card.set_valign(Align::Fill);
    card.set_tooltip_text(Some("Open details"));

    let top = Box::new(Orientation::Horizontal, 8);
    top.append(&app_image(ui, app, 54));

    let spacer = Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    top.append(&spacer);

    if let Some(badge) = size_badge(ui, app) {
        badge.set_valign(Align::Start);
        top.append(&badge);
    }
    card.append(&top);

    let title = label(&app_display_name(app), &["title-2", "app-title"]);
    title.set_ellipsize(EllipsizeMode::End);
    title.set_wrap(false);
    card.append(&title);
    card.append(&one_line_label(
        &app_card_subtitle(app),
        &["caption", "dim-label"],
    ));

    let click = GestureClick::new();
    let ui_click = ui.clone();
    let app_click = app.clone();
    click.connect_released(move |_, _, _, _| {
        open_details(&ui_click, &app_click);
    });
    card.add_controller(click);

    let root = Overlay::new();
    root.set_hexpand(true);
    root.set_valign(Align::Fill);
    root.set_child(Some(&card));

    let fade = Box::new(Orientation::Vertical, 0);
    fade.add_css_class("fade-bottom");
    fade.set_halign(Align::Fill);
    fade.set_valign(Align::End);
    fade.set_height_request(28);
    fade.set_can_target(false);
    fade.set_visible(false);
    root.add_overlay(&fade);

    OverviewCard { root, fade }
}
