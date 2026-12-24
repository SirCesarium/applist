use adw::StatusPage;
use adw::prelude::*;
use applist_shell::commands;
use gtk::Button;

use crate::app::{Scope, Ui, request_view, save_preferences};
use crate::features::preferences::sync_if_built;

pub fn empty_applications_card(ui: &Ui) -> StatusPage {
    let status = StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title("No results found")
        .description("Try adjusting the active filters or reset them.")
        .hexpand(true)
        .vexpand(true)
        .build();

    let reset = Button::with_label("Reset filters");
    reset.set_halign(gtk::Align::Center);
    reset.add_css_class("pill");
    let ui_reset = ui.clone();
    reset.connect_clicked(move |_| {
        commands::reset_scope_filter(&mut ui_reset.state.borrow_mut(), Scope::Applications);

        save_preferences(&ui_reset);
        sync_if_built(&ui_reset);
        request_view(&ui_reset);
    });

    status.set_child(Some(&reset));
    status
}

pub fn empty_search_page() -> StatusPage {
    StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title("No results found")
        .description("Try a different search or adjust the active filters.")
        .hexpand(true)
        .vexpand(true)
        .build()
}
