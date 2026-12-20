use super::{skeleton_block, skeleton_line};
use adw::prelude::*;
use gtk::{Align, Box, Orientation, Widget};

pub fn skeleton_search_row() -> Widget {
    let container = Box::new(Orientation::Horizontal, 12);
    container.add_css_class("card");
    container.add_css_class("row-card");

    let icon = skeleton_block(40, 40);
    icon.add_css_class("skeleton-icon");
    container.append(&icon);

    let text = Box::new(Orientation::Vertical, 8);
    text.set_hexpand(true);
    text.set_valign(Align::Center);
    text.append(&skeleton_line(180, 16));
    text.append(&skeleton_line(110, 12));
    container.append(&text);

    let action = skeleton_block(68, 32);
    action.set_valign(Align::Center);
    container.append(&action);

    container.upcast()
}

pub fn skeleton_problem_row() -> Widget {
    let row = Box::new(Orientation::Horizontal, 10);
    row.add_css_class("card");
    row.add_css_class("problem-row");
    row.add_css_class("skeleton-card");

    let icon = skeleton_block(20, 20);
    icon.set_valign(Align::Center);
    row.append(&icon);

    let text = Box::new(Orientation::Vertical, 6);
    text.set_hexpand(true);
    text.append(&skeleton_line(170, 16));
    text.append(&skeleton_line(240, 12));
    row.append(&text);

    row.upcast()
}

pub fn skeleton_list_row() -> Widget {
    let container = Box::new(Orientation::Horizontal, 12);
    container.add_css_class("card");
    container.add_css_class("row-card");

    let icon = skeleton_block(24, 24);
    icon.set_valign(Align::Center);
    container.append(&icon);

    let text = Box::new(Orientation::Vertical, 6);
    text.set_hexpand(true);
    text.set_valign(Align::Center);
    text.append(&skeleton_line(180, 16));
    text.append(&skeleton_line(240, 12));
    container.append(&text);

    let action = skeleton_block(34, 34);
    action.set_valign(Align::Center);
    container.append(&action);

    container.upcast()
}
