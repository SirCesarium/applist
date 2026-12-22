use crate::app::{Scope, Ui, default_filter, request_view, save_preferences};
use adw::StatusPage;
use adw::prelude::*;
use gtk::Button;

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
        {
            let mut state = ui_reset.state.borrow_mut();
            let sort = state.own_sort(Scope::Applications);

            state.set_follow_filter(Scope::Applications, false);
            *state.own_filter_mut(Scope::Applications) = default_filter();
            state
                .own_filter_mut(Scope::Applications)
                .set_sort(Some(sort));
            state.set_own_filters_enabled(Scope::Applications, true);
        }

        save_preferences(&ui_reset);
        crate::features::preferences::sync_if_built(&ui_reset);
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
