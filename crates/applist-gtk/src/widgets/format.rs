use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, format_size};
use gtk::{Align, Label};

use crate::app::Ui;

pub(crate) fn size_badge(ui: &Ui, app: &DesktopEntry) -> Option<Label> {
    let size = ui.state.borrow().sizes.get(&app.id).copied()?;
    let badge = Label::new(Some(&format_size(size)));
    badge.add_css_class("badge");
    badge.add_css_class("dim-label");
    badge.set_tooltip_text(Some("Installed size"));
    badge.set_valign(Align::Center);

    Some(badge)
}

pub fn app_display_name(app: &DesktopEntry) -> String {
    app.name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Unnamed")
        .to_string()
}

pub fn app_card_subtitle(app: &DesktopEntry) -> String {
    app.comment
        .as_deref()
        .map(str::trim)
        .filter(|comment| !comment.is_empty())
        .unwrap_or(&app.id)
        .to_string()
}
