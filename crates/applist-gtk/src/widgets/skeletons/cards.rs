use super::{skeleton_block, skeleton_line};
use adw::prelude::*;
use gtk::{Align, Box, Orientation, Widget};

pub fn skeleton_app_card() -> Widget {
    let card = Box::new(Orientation::Vertical, 6);
    card.add_css_class("card");
    card.add_css_class("app-card");
    card.add_css_class("skeleton-card");
    card.set_hexpand(true);

    let top = Box::new(Orientation::Horizontal, 6);
    let icon = skeleton_block(44, 44);
    icon.add_css_class("skeleton-icon");
    top.append(&icon);
    card.append(&top);

    card.append(&skeleton_line(150, 20));
    card.append(&skeleton_line(100, 13));

    let actions = Box::new(Orientation::Horizontal, 6);
    actions.set_margin_top(6);

    let open = skeleton_block(0, 34);
    open.set_hexpand(true);
    actions.append(&open);

    let details = skeleton_block(72, 34);
    actions.append(&details);

    card.append(&actions);
    card.upcast()
}

pub fn skeleton_overview_card() -> Widget {
    let card = Box::new(Orientation::Vertical, 10);
    card.add_css_class("card");
    card.add_css_class("app-card");
    card.add_css_class("overview-app-card");
    card.add_css_class("skeleton-card");
    card.set_hexpand(true);
    card.set_valign(Align::Fill);

    let top = Box::new(Orientation::Horizontal, 8);

    let icon = skeleton_block(54, 54);
    icon.add_css_class("skeleton-icon");
    top.append(&icon);

    let spacer = Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    top.append(&spacer);

    let badge = skeleton_block(54, 18);
    badge.set_valign(Align::Start);
    top.append(&badge);
    card.append(&top);

    card.append(&skeleton_line(190, 26));
    card.append(&skeleton_line(110, 13));

    card.upcast()
}
