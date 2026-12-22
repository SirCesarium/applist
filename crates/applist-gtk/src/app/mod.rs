mod loading;
mod preferences;
mod state;
mod view;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use adw::{
    Application, ApplicationWindow, NavigationPage, NavigationView, ToastOverlay, ViewStack,
};
use applist_core::desktop::AppWatcher;
use async_channel::unbounded;
use gtk::glib::{MainContext, timeout_add_local_once};
use gtk::{Box, Builder, Button, Revealer, ScrolledWindow, ToggleButton};

use crate::features::actions::{show_uninstall_dialog, toast};
use crate::features::applications::{
    ApplicationsUi, connect_applications, refresh_applications,
    show_loading as show_applications_loading,
};
use crate::features::details::{DetailsUi, refresh_open_details};
use crate::features::doctor::{
    DoctorUi, connect_doctor, refresh_doctor, show_loading as show_doctor_loading,
};
use crate::features::filters::{FiltersUi, attach};
use crate::features::navigation::{connect_header, connect_menu};
use crate::features::overrides::{
    OverridesUi, connect_overrides, refresh_overrides, show_loading as show_overrides_loading,
};
use crate::features::overview::OverviewUi;
use crate::features::preferences::{
    PreferencesUi, apply_visibility, connect_preferences, sync_preferences,
};
use crate::features::search::{
    SearchUi, connect_search, refresh_search, show_loading as show_search_loading,
};
use crate::trace;

pub(crate) use loading::{
    apply_details, apply_loaded, apply_sizes, request_sizes, show_loading_skeleton, spawn_load,
};
pub(crate) use preferences::save_soon as save_preferences;
pub use state::{
    ComputedView, DetailsReady, LazyPages, Loaded, Msg, Scope, State, Ui, ViewCache, ViewData,
    default_filter,
};
pub(crate) use view::apply_view;
pub(crate) use view::{current_query, refresh_view_data};
pub use view::{request_search, request_view};

pub fn activate(app: &Application) {
    trace::mark("activate: start");

    let (tx, rx) = unbounded::<Msg>();

    let window_builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/window.ui")));
    let window: ApplicationWindow = window_builder.object("window").unwrap();
    let toast: ToastOverlay = window_builder.object("toast_overlay").unwrap();
    let nav: NavigationView = window_builder.object("nav_view").unwrap();

    let main_builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/main.ui")));
    let main_page: NavigationPage = main_builder.object("main_page").unwrap();
    let tabs: ViewStack = main_builder.object("tabs").unwrap();
    tabs.set_property("enable-transitions", true);
    tabs.set_property("transition-duration", 220u32);
    let search_button: Button = main_builder.object("search_button").unwrap();

    let overview_builder =
        Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/overview.ui")));
    let overview_root: ScrolledWindow = overview_builder.object("overview_root").unwrap();
    let overview_view_all: Button = overview_builder.object("overview_view_all").unwrap();
    let overview_doctor: Button = overview_builder.object("overview_doctor").unwrap();
    let overview_ui = OverviewUi::from_builder(&overview_builder);

    let applications_host = Box::new(gtk::Orientation::Vertical, 0);
    let overrides_host = Box::new(gtk::Orientation::Vertical, 0);
    let doctor_host = Box::new(gtk::Orientation::Vertical, 0);
    applications_host.set_vexpand(true);
    overrides_host.set_vexpand(true);
    doctor_host.set_vexpand(true);

    tabs.add_titled_with_icon(
        &overview_root,
        Some("overview"),
        "Overview",
        "go-home-symbolic",
    );
    tabs.add_titled_with_icon(
        &applications_host,
        Some("applications"),
        "Applications",
        "view-grid-symbolic",
    );
    tabs.add_titled_with_icon(
        &overrides_host,
        Some("overrides"),
        "Overrides",
        "emblem-system-symbolic",
    );
    tabs.add_titled_with_icon(
        &doctor_host,
        Some("doctor"),
        "Problems",
        "emblem-important-symbolic",
    );

    let doctor_placeholder = DoctorUi::placeholder();
    doctor_placeholder.set_tab_page(tabs.page(&doctor_host));

    nav.push(&main_page);

    let watcher = AppWatcher::watch().ok().map(|(watcher, changes)| {
        let tx = tx.clone();

        std::thread::spawn(move || {
            while changes.recv().is_ok() {
                if tx.send_blocking(Msg::ExternalChange).is_err() {
                    break;
                }
            }
        });

        Rc::new(watcher)
    });

    let ui = Ui {
        state: Rc::new(RefCell::new(State::new())),
        tx,
        window: window.downgrade(),
        toast: toast.downgrade(),
        nav: nav.downgrade(),
        tabs: tabs.downgrade(),
        overview: overview_ui,
        applications: Rc::new(RefCell::new(ApplicationsUi::placeholder())),
        search: Rc::new(RefCell::new(SearchUi::placeholder())),
        overrides: Rc::new(RefCell::new(OverridesUi::placeholder())),
        doctor: Rc::new(RefCell::new(doctor_placeholder)),
        preferences: Rc::new(RefCell::new(PreferencesUi::placeholder())),
        pages: LazyPages {
            applications_host,
            overrides_host,
            doctor_host,
        },
        filters: FiltersUi::default(),
        details: DetailsUi::default(),
        _watcher: watcher,
    };

    if let Some(settings) = gtk::Settings::default() {
        let ui_theme = ui.clone();

        settings.connect_notify_local(Some("gtk-icon-theme-name"), move |_, _| {
            crate::widgets::clear_icon_caches();
            applist_core::desktop::clear_icon_caches();
            spawn_load(&ui_theme);
        });
    }

    apply_visibility(&ui);
    connect_header(&ui, &search_button, &overview_view_all, &overview_doctor);
    connect_menu(app, &ui);

    let ui_loop = ui.clone();
    MainContext::default().spawn_local(async move {
        while let Ok(message) = rx.recv().await {
            handle_message(&ui_loop, message);
        }
    });

    window.set_application(Some(app));
    spawn_load(&ui);
    window.present();
    trace::mark("window presented");

    // Keep warm starts free of a skeleton flash while still showing progress on
    // slow first loads.
    let ui_skeleton = ui.clone();
    timeout_add_local_once(Duration::from_millis(70), move || {
        if !ui_skeleton.state.borrow().loaded {
            show_loading_skeleton(&ui_skeleton);
            trace::mark("skeleton shown");
        }
    });
    trace::mark("activate: done");
}

/// Builds the applications tab on first use and wires its filter controls.
pub(crate) fn ensure_applications(ui: &Ui) {
    if ui.applications().is_built() {
        return;
    }

    trace::mark("lazy: build applications");

    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/applications.ui")));
    let root: Box = builder.object("applications_root").unwrap();
    let filter: ToggleButton = builder.object("applications_filter").unwrap();
    let filter_toggle: ToggleButton = builder.object("applications_filter_toggle").unwrap();
    let filter_revealer: Revealer = builder.object("applications_filter_revealer").unwrap();
    let empty = crate::widgets::empty_applications_card(ui);

    ui.set_applications(ApplicationsUi::from_builder(&builder, empty));
    ui.pages.applications_host.append(&root);
    connect_applications(ui);
    attach(
        ui,
        Scope::Applications,
        &filter,
        &filter_toggle,
        &filter_revealer,
    );

    if ui.state.borrow().loaded {
        refresh_applications(ui);
    } else {
        if let Some(subtitle) = ui.applications().subtitle.upgrade() {
            subtitle.set_label("Loading applications…");
        }

        show_applications_loading(ui);
    }
}

/// Builds the search page on first use.
pub(crate) fn ensure_search(ui: &Ui) {
    if ui.search().is_built() {
        return;
    }

    trace::mark("lazy: build search");

    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/search.ui")));
    let filter: ToggleButton = builder.object("search_filter").unwrap();
    let filter_toggle: ToggleButton = builder.object("search_filter_toggle").unwrap();
    let filter_revealer: Revealer = builder.object("search_filter_revealer").unwrap();

    ui.set_search(SearchUi::from_builder(&builder));
    connect_search(ui);
    attach(
        ui,
        Scope::Applications,
        &filter,
        &filter_toggle,
        &filter_revealer,
    );

    if ui.state.borrow().loaded {
        refresh_search(ui);
    } else {
        show_search_loading(ui);
    }
}

/// Builds the overrides tab on first use.
pub(crate) fn ensure_overrides(ui: &Ui) {
    if ui.overrides().is_built() {
        return;
    }

    trace::mark("lazy: build overrides");

    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/overrides.ui")));
    let root: Box = builder.object("overrides_root").unwrap();

    ui.set_overrides(OverridesUi::from_builder(&builder));
    ui.pages.overrides_host.append(&root);
    connect_overrides(ui);

    if ui.state.borrow().loaded {
        refresh_overrides(ui);
    } else {
        show_overrides_loading(ui);
    }
}

/// Builds the doctor tab on first use.
pub(crate) fn ensure_doctor(ui: &Ui) {
    if ui.doctor().is_built() {
        return;
    }

    trace::mark("lazy: build doctor");

    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/doctor.ui")));
    let root: Box = builder.object("doctor_root").unwrap();
    let doctor = DoctorUi::from_builder(&builder);

    if let Some(tabs) = ui.tabs.upgrade() {
        doctor.set_tab_page(tabs.page(&ui.pages.doctor_host));
    }

    ui.set_doctor(doctor);
    ui.pages.doctor_host.append(&root);
    connect_doctor(ui);

    if ui.state.borrow().loaded {
        refresh_doctor(ui);
    } else {
        show_doctor_loading(ui);
    }
}

/// Builds the preferences page on first use.
pub(crate) fn ensure_preferences(ui: &Ui) {
    if ui.preferences().is_built() {
        return;
    }

    trace::mark("lazy: build preferences");

    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/preferences.ui")));

    ui.set_preferences(PreferencesUi::from_builder(&builder));
    connect_preferences(ui);
    sync_preferences(ui);
}

pub(crate) fn ensure_tab(ui: &Ui, name: &str) {
    match name {
        "applications" => ensure_applications(ui),
        "overrides" => ensure_overrides(ui),
        "doctor" => ensure_doctor(ui),
        _ => {}
    }
}

fn handle_message(ui: &Ui, message: Msg) {
    match message {
        Msg::Loaded { load_id, loaded } => apply_loaded(ui, load_id, loaded),
        Msg::DetailsReady { load_id, details } => apply_details(ui, load_id, details),
        Msg::ViewReady {
            load_id,
            generation,
            view,
            cache,
        } => apply_view(ui, load_id, generation, view, cache),
        Msg::SizesReady { load_id, sizes } => apply_sizes(ui, load_id, sizes),
        Msg::DetailsMetadata { app_id, metadata } => {
            {
                let mut state = ui.state.borrow_mut();
                state.metadata_pending.remove(&app_id);
                state.metadata.insert(app_id.clone(), metadata);
            }

            if ui
                .details
                .current
                .borrow()
                .as_ref()
                .is_some_and(|refs| refs.app_id == app_id)
            {
                refresh_open_details(ui);
            }
        }
        Msg::ActionDone { message, reload } => {
            toast(ui, &message);

            if reload {
                spawn_load(ui);
            }
        }
        Msg::ExternalChange => spawn_load(ui),
        Msg::UninstallReady { app, plan, command } => show_uninstall_dialog(ui, app, plan, command),
        Msg::DoctorFixed { message } => {
            toast(ui, &message);
            spawn_load(ui);
        }
        Msg::VisibilityChanged {
            app_id,
            hidden,
            message,
        } => {
            toast(ui, &message);

            {
                let mut state = ui.state.borrow_mut();
                state.data_generation = state.data_generation.wrapping_add(1);

                if let Some(app) = Arc::make_mut(&mut state.apps)
                    .iter_mut()
                    .find(|app| app.id == app_id)
                {
                    app.no_display = hidden;
                }
            }

            request_view(ui);
            refresh_open_details(ui);
            spawn_load(ui);
        }
    }
}
