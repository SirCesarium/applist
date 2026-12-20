use crate::app::{Ui, default_filter, request_view};
use adw::StatusPage;
use adw::prelude::*;
use gtk::{Button, Widget};

pub fn empty_applications_card(ui: &Ui) -> Widget {
    let status = StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title("No results found")
        .description("Try adjusting the active filters or reset them.")
        .hexpand(true)
        .build();

    let reset = Button::with_label("Reset filters");
    reset.set_halign(gtk::Align::Center);
    reset.add_css_class("pill");
    let ui_reset = ui.clone();
    reset.connect_clicked(move |_| {
        ui_reset.state.borrow_mut().filter = default_filter();
        ui_reset.state.borrow_mut().filters_enabled = true;
        request_view(&ui_reset);
    });

    status.set_child(Some(&reset));
    status.upcast()
}
