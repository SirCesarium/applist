use adw::Application;
use adw::prelude::*;
use gtk::gdk::Display;
use gtk::gio;
use gtk::{
    CssProvider, IconTheme, STYLE_PROVIDER_PRIORITY_APPLICATION, Window,
    style_context_add_provider_for_display,
};

use app::activate;

mod app;
mod features;
mod trace;
mod widgets;

pub(crate) use applist_core::desktop::APP_ID;

const ICON_RESOURCE_PATH: &str = "/io/github/sircesarium/Applist/icons";

fn main() {
    trace::start();
    if let Err(error) = gio::resources_register_include!("applist.gresource") {
        panic!("register app resources: {error}");
    }

    let app = Application::builder().application_id(APP_ID).build();

    app.connect_startup(|_| {
        load_icon_theme();
        load_css();
        trace::mark("startup complete");
    });
    app.connect_activate(activate);
    app.run();
    trace::mark("main loop exited");
}

fn load_icon_theme() {
    Window::set_default_icon_name(APP_ID);

    if let Some(display) = Display::default() {
        IconTheme::for_display(&display).add_resource_path(ICON_RESOURCE_PATH);
    }
}

fn load_css() {
    let provider = CssProvider::new();

    provider.load_from_data(include_str!("style.css"));

    if let Some(display) = Display::default() {
        style_context_add_provider_for_display(
            &display,
            &provider,
            STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
