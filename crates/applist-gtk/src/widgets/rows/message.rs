use adw::prelude::*;
use gtk::{Label, Widget};

pub fn message_row(text: &str) -> Widget {
    let label = Label::new(Some(text));
    label.add_css_class("dim-label");
    label.set_margin_top(20);
    label.set_margin_bottom(20);
    label.upcast()
}
