mod cards;
mod rows;

pub use cards::{skeleton_app_card, skeleton_overview_card};
pub use rows::{skeleton_list_row, skeleton_problem_row, skeleton_search_row};

use adw::prelude::*;
use gtk::{Align, Box, Orientation};

pub(super) fn skeleton_block(width: i32, height: i32) -> Box {
    let block = Box::new(Orientation::Horizontal, 0);
    block.add_css_class("skeleton-block");
    block.set_size_request(width, height);
    block.set_can_target(false);
    block
}

pub(super) fn skeleton_line(width: i32, height: i32) -> Box {
    let line = skeleton_block(width, height);
    line.set_halign(Align::Start);

    line
}
