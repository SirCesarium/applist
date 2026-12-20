mod loading;
mod state;
mod view;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use adw::{
    Application, ApplicationWindow, NavigationPage, NavigationView, ToastOverlay, ViewStack,
};
use async_channel::unbounded;
use gtk::glib::MainContext;
use gtk::{Box, Builder, Button, Revealer, ScrolledWindow, ToggleButton};

use crate::features::actions::{show_uninstall_dialog, toast};
use crate::features::applications::{ApplicationsUi, connect_applications};
use crate::features::details::{DetailsUi, refresh_open_details};
use crate::features::doctor::{DoctorUi, connect_doctor};
use crate::features::filters::{FiltersUi, attach};
use crate::features::navigation::{connect_header, connect_menu};
use crate::features::overrides::{OverridesUi, connect_overrides};
use crate::features::overview::OverviewUi;
use crate::features::search::{SearchUi, connect_search};

pub(crate) use loading::{apply_loaded, show_loading_skeleton, spawn_load};
pub use state::{Loaded, Msg, State, Ui, ViewData, default_filter};
pub(crate) use view::apply_view;
pub use view::{request_search, request_view};

pub fn activate(app: &Application) {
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

    let applications_builder =
        Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/applications.ui")));
    let applications_root: Box = applications_builder.object("applications_root").unwrap();
    let applications_filter: ToggleButton =
        applications_builder.object("applications_filter").unwrap();
    let applications_filter_toggle: ToggleButton = applications_builder
        .object("applications_filter_toggle")
        .unwrap();
    let applications_filter_revealer: Revealer = applications_builder
        .object("applications_filter_revealer")
        .unwrap();
    let applications_ui = ApplicationsUi::from_builder(&applications_builder);

    let search_builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/search.ui")));
    let search_filter: ToggleButton = search_builder.object("search_filter").unwrap();
    let search_filter_toggle: ToggleButton = search_builder.object("search_filter_toggle").unwrap();
    let search_filter_revealer: Revealer = search_builder.object("search_filter_revealer").unwrap();
    let search_ui = SearchUi::from_builder(&search_builder);

    let overrides_builder =
        Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/overrides.ui")));
    let overrides_root: Box = overrides_builder.object("overrides_root").unwrap();
    let overrides_ui = OverridesUi::from_builder(&overrides_builder);

    let doctor_builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/doctor.ui")));
    let doctor_root: Box = doctor_builder.object("doctor_root").unwrap();
    let doctor_ui = DoctorUi::from_builder(&doctor_builder);

    tabs.add_titled_with_icon(
        &overview_root,
        Some("overview"),
        "Overview",
        "go-home-symbolic",
    );
    tabs.add_titled_with_icon(
        &applications_root,
        Some("applications"),
        "Applications",
        "view-grid-symbolic",
    );
    tabs.add_titled_with_icon(
        &overrides_root,
        Some("overrides"),
        "Overrides",
        "emblem-system-symbolic",
    );
    tabs.add_titled_with_icon(
        &doctor_root,
        Some("doctor"),
        "Problems",
        "emblem-important-symbolic",
    );
    doctor_ui.set_tab_page(tabs.page(&doctor_root));
    nav.push(&main_page);

    let ui = Ui {
        state: Rc::new(RefCell::new(State::new())),
        tx,
        window: window.downgrade(),
        toast: toast.downgrade(),
        nav: nav.downgrade(),
        tabs: tabs.downgrade(),
        overview: overview_ui,
        applications: applications_ui,
        search: search_ui,
        overrides: overrides_ui,
        doctor: doctor_ui,
        filters: FiltersUi::default(),
        details: DetailsUi::default(),
    };

    connect_header(&ui, &search_button, &overview_view_all, &overview_doctor);
    connect_search(&ui);
    connect_doctor(&ui);
    connect_applications(&ui);
    connect_overrides(&ui);
    connect_menu(app, &ui);

    attach(
        &ui,
        &applications_filter,
        &applications_filter_toggle,
        &applications_filter_revealer,
    );
    attach(
        &ui,
        &search_filter,
        &search_filter_toggle,
        &search_filter_revealer,
    );

    let ui_loop = ui.clone();
    MainContext::default().spawn_local(async move {
        while let Ok(message) = rx.recv().await {
            handle_message(&ui_loop, message);
        }
    });

    window.set_application(Some(app));
    show_loading_skeleton(&ui);
    window.present();

    spawn_load(&ui);
}

fn handle_message(ui: &Ui, message: Msg) {
    match message {
        Msg::Loaded(loaded) => apply_loaded(ui, loaded),
        Msg::ViewReady { generation, view } => apply_view(ui, generation, view),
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
