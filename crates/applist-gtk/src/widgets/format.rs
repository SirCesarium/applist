use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::{Align, Label};

pub(crate) fn source_badge(app: &DesktopEntry) -> Label {
    let badge = Label::new(Some(app.source.label()));
    badge.add_css_class("badge");
    badge.add_css_class("dim-label");
    badge.set_tooltip_text(Some("Package source"));
    badge.set_valign(Align::Center);
    badge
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
