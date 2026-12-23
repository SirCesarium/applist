use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, format_size};
use gtk::{Align, Label};

pub use applist_shell::format::{app_card_subtitle, app_display_name};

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
