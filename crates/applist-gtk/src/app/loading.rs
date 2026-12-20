use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::spawn;

use adw::prelude::*;
use applist_core::desktop::{
    applications_without_packages, current_desktops, doctor_report_with_health, list_overrides,
    package_names_for,
};

use crate::app::view::compute_view;
use crate::app::{DetailsReady, Loaded, Msg, Ui, ViewData, current_query, refresh_view_data};
use crate::features::applications::show_loading as show_applications_loading;
use crate::features::details::refresh_open_details;
use crate::features::doctor::{refresh_doctor, show_loading as show_doctor_loading};
use crate::features::overrides::{refresh_overrides, show_loading as show_overrides_loading};
use crate::features::overview::{refresh_overview, refresh_overview_diagnostics};
use crate::features::search::show_loading as show_search_loading;
use crate::trace;
use crate::widgets::{
    clear_box, clear_grid, predecode_icons, skeleton_overview_card, skeleton_problem_row,
};

pub fn show_loading_skeleton(ui: &Ui) {
    let applications = ui.applications();
    let search = ui.search();

    if applications.is_built()
        && let Some(label) = applications.subtitle.upgrade()
    {
        label.set_label("Loading applications…");
    }

    if search.is_built()
        && let Some(label) = search.count.upgrade()
    {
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
    let (load_id, filter, query) = {
        let mut state = ui.state.borrow_mut();

        state.load_generation = state.load_generation.wrapping_add(1);
        state.loaded = false;
        state.diagnostics_ready = false;
        state.report = None;
        state.health.clear();

        let filter = if state.filters_enabled {
            state.filter.clone()
        } else {
            applist_core::desktop::AppFilter::new()
        };

        (state.load_generation, filter, current_query(ui))
    };

    spawn(move || {
        trace::mark("load: start");

        let mut apps = applications_without_packages();
        let desktops = current_desktops();
        let icons = collect_icons(&apps);
        let computed = compute_view(&apps, &desktops, &[], &filter, &query);
        let overview_icons: Vec<PathBuf> = computed
            .overview_indices
            .iter()
            .take(12)
            .filter_map(|&index| icons.get(&apps[index].id).cloned())
            .collect();

        predecode_icons(overview_icons, 54);
        let all_icons: Vec<PathBuf> = icons.values().cloned().collect();

        trace::mark("load: fast snapshot ready");

        let loaded = Loaded {
            apps: apps.clone(),
            desktops: desktops.clone(),
            icons,
            view: computed,
        };

        if tx.send_blocking(Msg::Loaded { load_id, loaded }).is_err() {
            return;
        }

        trace::mark("load: fast snapshot sent");

        spawn(move || predecode_icons(all_icons, 64));

        let packages = package_names_for(&apps);
        trace::mark("load: packages ready");

        for app in &mut apps {
            app.package_name = packages.get(&app.path).cloned();
        }

        let overrides = list_overrides();
        let (report, health) = doctor_report_with_health(&apps, &desktops, &overrides);
        let details = DetailsReady {
            packages,
            overrides,
            report,
            health,
        };

        let _ = tx.send_blocking(Msg::DetailsReady { load_id, details });
        trace::mark("load: details sent");
    });
}

fn collect_icons(apps: &[applist_core::desktop::DesktopEntry]) -> HashMap<String, PathBuf> {
    let mut icons = HashMap::new();

    for app in apps {
        let Some(icon) = app.icon.as_deref().map(|value| value.trim()) else {
            continue;
        };
        let path = Path::new(icon);

        if path.is_absolute() && path.is_file() {
            icons.insert(app.id.clone(), path.to_path_buf());
        }
    }

    icons
}

pub fn apply_loaded(ui: &Ui, load_id: u64, loaded: Loaded) {
    let apps = Arc::new(loaded.apps);
    let app_index = apps
        .iter()
        .enumerate()
        .map(|(index, app)| (app.id.clone(), index))
        .collect();

    {
        let mut state = ui.state.borrow_mut();

        if state.load_generation != load_id {
            return;
        }

        let filter_revision = state.filter_revision.wrapping_add(1);
        let data_generation = state.data_generation.wrapping_add(1);
        let view_generation = state.view_generation.wrapping_add(1);

        state.apps = apps.clone();
        state.app_index = app_index;
        state.desktops = loaded.desktops;
        state.overrides = Arc::new(Vec::new());
        state.report = None;
        state.health.clear();
        state.icons = loaded.icons;
        state.loaded = true;
        state.diagnostics_ready = false;
        state.filter_revision = filter_revision;
        state.data_generation = data_generation;
        state.view_generation = view_generation;
        state.rendered_apps_revision = filter_revision;
        state.rendered_overview_generation = data_generation;
        state.view = Some(ViewData {
            filter_revision,
            data_generation,
            apps,
            app_indices: loaded.view.app_indices,
            total: loaded.view.total,
            search_indices: loaded.view.search_indices,
            search_total: loaded.view.search_total,
            facets: loaded.view.facets,
            base_facets: loaded.view.base_facets,
            overview_indices: loaded.view.overview_indices,
            overview_hidden: loaded.view.overview_hidden,
            problem_count: 0,
        });
    }

    trace::mark("ui: loaded applied");

    refresh_overview(ui);
    crate::features::applications::refresh_applications(ui);
    crate::features::search::refresh_search_if_visible(ui);
    refresh_doctor(ui);
    refresh_open_details(ui);
    trace::mark("ui: fast view rendered");
}

pub fn apply_details(ui: &Ui, load_id: u64, details: DetailsReady) {
    let problem_count = details.report.problem_count();

    {
        let mut state = ui.state.borrow_mut();

        if state.load_generation != load_id {
            return;
        }

        let apps = Arc::make_mut(&mut state.apps);

        for app in apps.iter_mut() {
            app.package_name = details.packages.get(&app.path).cloned();
        }

        state.overrides = Arc::new(details.overrides);
        state.report = Some(Arc::new(details.report));
        state.health = details.health;
        state.diagnostics_ready = true;

        let apps = state.apps.clone();

        if let Some(view) = state.view.as_mut() {
            view.apps = apps;
            view.problem_count = problem_count;
        }
    }

    trace::mark("ui: details applied");

    refresh_view_data(ui);
    refresh_overrides(ui);
    refresh_doctor(ui);
    refresh_overview_diagnostics(ui);
    refresh_open_details(ui);
}
