use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::thread::spawn;

use crate::app::{Loaded, Msg, Ui, request_view};
use crate::features::applications::show_loading as show_applications_loading;
use crate::features::details::refresh_open_details;
use crate::features::doctor::{refresh_doctor, show_loading as show_doctor_loading};
use crate::features::overrides::{refresh_overrides, show_loading as show_overrides_loading};
use crate::features::search::show_loading as show_search_loading;
use crate::widgets::{
    clear_box, clear_grid, skeleton_overview_card, skeleton_problem_row,
};
use adw::prelude::*;
use applist_core::desktop::{
    applications, current_desktops, doctor_report_with_health, list_overrides,
};

pub fn show_loading_skeleton(ui: &Ui) {
    if let Some(label) = ui.applications.subtitle.upgrade() {
        label.set_label("Loading applications…");
    }

    if let Some(label) = ui.search.count.upgrade() {
        label.set_label("Loading applications…");
    }

    show_applications_loading(ui);
    show_search_loading(ui);
    show_overrides_loading(ui);
    show_doctor_loading(ui);

    if let Some(grid) = ui.overview.grid.upgrade() {
        clear_grid(&grid);

        for index in 0..12 {
            grid.attach(
                &skeleton_overview_card(),
                (index % 3) as i32,
                (index / 3) as i32,
                1,
                1,
            );
        }
    }

    if let Some(box_) = ui.overview.problems_box.upgrade() {
        clear_box(&box_);

        for _ in 0..3 {
            box_.append(&skeleton_problem_row());
        }
    }
}

pub fn spawn_load(ui: &Ui) {
    let tx = ui.tx.clone();

    spawn(move || {
        let loaded = load_snapshot();

        let _ = tx.send_blocking(Msg::Loaded(loaded));
    });
}

fn load_snapshot() -> Loaded {
    let apps = applications();
    let desktops = current_desktops();
    let overrides = list_overrides();
    let (report, health) = doctor_report_with_health(&apps, &desktops, &overrides);
    let mut icons = HashMap::new();

    for app in &apps {
        let Some(icon) = app.icon.as_deref().map(|value| value.trim()) else {
            continue;
        };
        let path = Path::new(icon);

        if path.is_absolute() && path.is_file() {
            icons.insert(app.id.clone(), path.to_path_buf());
        }
    }

    Loaded {
        apps,
        desktops,
        overrides,
        report,
        health,
        icons,
    }
}

pub fn apply_loaded(ui: &Ui, loaded: Loaded) {
    let apps = Arc::new(loaded.apps);
    let app_index = apps
        .iter()
        .enumerate()
        .map(|(index, app)| (app.id.clone(), index))
        .collect();

    {
        let mut state = ui.state.borrow_mut();
        state.apps = apps;
        state.app_index = app_index;
        state.desktops = loaded.desktops;
        state.overrides = Arc::new(loaded.overrides);
        state.report = Some(Arc::new(loaded.report));
        state.health = loaded.health;
        state.icons = loaded.icons;
        state.loaded = true;
        state.data_generation = state.data_generation.wrapping_add(1);
        state.filter_revision = state.filter_revision.wrapping_add(1);
    }

    request_view(ui);
    refresh_overrides(ui);
    refresh_doctor(ui);
    refresh_open_details(ui);
}
