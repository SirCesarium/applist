use adw::Application;
use adw::prelude::*;
use applist_core::desktop::{AppFilter, FacetKind};
use gtk::Button;
use gtk::gio::SimpleAction;

use crate::app::{
    Scope, Ui, ensure_search, ensure_tab, request_view, save_preferences, show_loading_skeleton,
    spawn_load,
};
use crate::features::actions::toast;
use crate::features::doctor::show_doctor;
use crate::features::filters::close_filter_panels;
use crate::features::preferences::open_preferences;
use crate::features::search::refresh_search;

pub(crate) fn connect_header(
    ui: &Ui,
    search_button: &Button,
    overview_view_all: &Button,
    overview_doctor: &Button,
) {
    if let Some(tabs) = ui.tabs.upgrade() {
        let ui_tabs = ui.clone();
        tabs.connect_notify_local(Some("visible-child"), move |tabs, _| {
            if let Some(name) = tabs.visible_child_name() {
                ensure_tab(&ui_tabs, name.as_str());
            }

            close_filter_panels(&ui_tabs);
        });
    }

    if let Some(nav) = ui.nav.upgrade() {
        let ui_nav = ui.clone();
        nav.connect_notify_local(Some("visible-page"), move |_, _| {
            close_filter_panels(&ui_nav);
        });
    }

    let ui_search = ui.clone();
    search_button.connect_clicked(move |_| open_search(&ui_search));

    let ui_view_all = ui.clone();
    overview_view_all.connect_clicked(move |_| {
        if let Some(tabs) = ui_view_all.tabs.upgrade() {
            tabs.set_visible_child_name("applications");
        }
    });

    let ui_doctor = ui.clone();
    overview_doctor.connect_clicked(move |_| show_doctor(&ui_doctor));

    if let Some(button) = ui.overview.stat_installed_button.upgrade() {
        let ui_installed = ui.clone();
        button.connect_clicked(move |_| open_applications(&ui_installed, AppFilter::new()));
    }

    if let Some(button) = ui.overview.stat_hidden_button.upgrade() {
        let ui_hidden = ui.clone();
        button.connect_clicked(move |_| {
            let filter = AppFilter::new()
                .with_facet(FacetKind::NoDisplay, ["true"])
                .with_facet(FacetKind::Hidden, ["false"]);
            open_applications(&ui_hidden, filter);
        });
    }

    if let Some(button) = ui.overview.stat_issues_card.upgrade() {
        let ui_issues = ui.clone();
        button.connect_clicked(move |_| show_doctor(&ui_issues));
    }
}

fn open_applications(ui: &Ui, filter: AppFilter) {
    close_filter_panels(ui);

    {
        let mut state = ui.state.borrow_mut();
        let sort = state.own_sort(Scope::Applications);

        state.set_follow_filter(Scope::Applications, false);
        *state.own_filter_mut(Scope::Applications) = filter;
        state
            .own_filter_mut(Scope::Applications)
            .set_sort(Some(sort));
        state.set_own_filters_enabled(Scope::Applications, true);
    }

    save_preferences(ui);
    crate::features::preferences::sync_if_built(ui);
    request_view(ui);

    if let Some(tabs) = ui.tabs.upgrade() {
        tabs.set_visible_child_name("applications");
    }
}

fn open_search(ui: &Ui) {
    close_filter_panels(ui);
    ensure_search(ui);

    let search = ui.search();

    if let Some(page) = search.page()
        && let Some(nav) = ui.nav.upgrade()
    {
        nav.push(&page);
    }

    refresh_search(ui);

    if let Some(entry) = search.entry.upgrade() {
        entry.grab_focus();
    }
}

pub(crate) fn connect_menu(app: &Application, ui: &Ui) {
    let preferences = SimpleAction::new("preferences", None);
    let ui_preferences = ui.clone();
    preferences.connect_activate(move |_, _| open_preferences(&ui_preferences));
    app.add_action(&preferences);
    app.set_accels_for_action("app.preferences", &["<Primary>comma"]);

    let search = SimpleAction::new("search", None);
    let ui_search = ui.clone();
    search.connect_activate(move |_, _| open_search(&ui_search));
    app.add_action(&search);
    app.set_accels_for_action("app.search", &["<Primary>f"]);

    let refresh = SimpleAction::new("refresh", None);
    let ui_refresh = ui.clone();
    refresh.connect_activate(move |_, _| {
        toast(&ui_refresh, "Refreshing applications…");
        ui_refresh.overview.cards.borrow_mut().clear();
        show_loading_skeleton(&ui_refresh);
        spawn_load(&ui_refresh);
    });
    app.add_action(&refresh);
    app.set_accels_for_action("app.refresh", &["<Primary>r"]);

    let about = SimpleAction::new("about", None);
    let ui_about = ui.clone();
    about.connect_activate(move |_, _| show_about(&ui_about));
    app.add_action(&about);
}

fn show_about(ui: &Ui) {
    let dialog = adw::AboutDialog::builder()
        .application_name("Application Manager")
        .application_icon(crate::APP_ID)
        .comments("Manage the applications installed on your system.")
        .version(env!("CARGO_PKG_VERSION"))
        .build();

    if let Some(window) = ui.window.upgrade() {
        dialog.present(Some(&window));
    }
}
