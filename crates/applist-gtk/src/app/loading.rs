use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::spawn;

use adw::prelude::*;
use applist_core::desktop::{
    applications_without_packages, current_desktops, doctor_report_with_health, list_overrides,
    package_names_for,
};

use crate::app::view::{build_view_cache, compute_view};
use crate::app::{
    DetailsReady, Loaded, Msg, Ui, ViewData, current_query, refresh_view_data, request_view,
};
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
    let (load_id, filter, query, filter_revision, index_generation) = {
        let mut state = ui.state.borrow_mut();

        state.load_generation = state.load_generation.wrapping_add(1);
        state.loaded = false;
        state.diagnostics_ready = false;
        state.report = None;
        state.health.clear();
        state.index_generation = state.index_generation.wrapping_add(1);
        state.view_generation = state.view_generation.wrapping_add(1);
        state.view_cache = None;

        let filter = if state.filters_enabled {
            state.filter.clone()
        } else {
            applist_core::desktop::AppFilter::new()
        };

        (
            state.load_generation,
            filter,
            current_query(ui),
            state.filter_revision,
            state.index_generation,
        )
    };

    spawn(move || {
        trace::mark("load: start");

        let mut apps = Arc::new(applications_without_packages());
        let desktops = current_desktops();
        let icons = collect_icons(&apps);
        let cache = Arc::new(build_view_cache(
            index_generation,
            apps.clone(),
            &desktops,
            &[],
        ));
        let computed = compute_view(&cache, &filter, &query);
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
            cache,
            filter_revision,
            query,
        };

        if tx.send_blocking(Msg::Loaded { load_id, loaded }).is_err() {
            return;
        }

        trace::mark("load: fast snapshot sent");

        spawn(move || predecode_icons(all_icons, 64));

        let packages = package_names_for(&apps);
        trace::mark("load: packages ready");

        for app in Arc::make_mut(&mut apps).iter_mut() {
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

fn resolve_gtk_icons(
    apps: &[applist_core::desktop::DesktopEntry],
    icons: &mut HashMap<String, PathBuf>,
) {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let theme = gtk::IconTheme::for_display(&display);
    let scale = display
        .monitors()
        .item(0)
        .and_then(|monitor| monitor.downcast::<gtk::gdk::Monitor>().ok())
        .map(|monitor| monitor.scale_factor())
        .unwrap_or(1);
    let mut resolved: HashMap<String, Option<PathBuf>> = HashMap::new();

    for app in apps {
        if icons.contains_key(&app.id) {
            continue;
        }

        let Some(name) = app
            .icon
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let path = resolved
            .entry(name.to_string())
            .or_insert_with(|| {
                theme
                    .lookup_icon(
                        name,
                        &[],
                        64,
                        scale,
                        gtk::TextDirection::None,
                        gtk::IconLookupFlags::FORCE_REGULAR,
                    )
                    .file()
                    .and_then(|file| file.path())
            })
            .clone();

        if let Some(path) = path {
            icons.insert(app.id.clone(), path);
        }
    }
}

pub fn apply_loaded(ui: &Ui, load_id: u64, loaded: Loaded) {
    let apps = loaded.apps;
    let mut icons = loaded.icons;
    resolve_gtk_icons(&apps, &mut icons);

    let overview_icons: Vec<PathBuf> = loaded
        .view
        .overview_indices
        .iter()
        .take(12)
        .filter_map(|&index| icons.get(&apps[index].id).cloned())
        .collect();
    predecode_icons(overview_icons, 54);

    let all_icons: Vec<PathBuf> = icons.values().cloned().collect();
    spawn(move || predecode_icons(all_icons, 64));

    let app_index = apps
        .iter()
        .enumerate()
        .map(|(index, app)| (app.id.clone(), index))
        .collect();
    let query = current_query(ui);
    let applied = {
        let mut state = ui.state.borrow_mut();

        if state.load_generation != load_id {
            return;
        }

        let filter_matches =
            state.filter_revision == loaded.filter_revision && query == loaded.query;
        let data_generation = state.data_generation.wrapping_add(1);

        state.apps = apps.clone();
        state.app_index = app_index;
        state.desktops = loaded.desktops;
        state.overrides = Arc::new(Vec::new());
        state.report = None;
        state.health.clear();
        state.icons = icons;
        state.loaded = true;
        state.diagnostics_ready = false;
        state.data_generation = data_generation;

        if loaded.cache.generation == state.index_generation {
            state.view_cache = Some(loaded.cache);
        }

        if !filter_matches {
            state.view = None;
            false
        } else {
            let filter_revision = state.filter_revision;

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
            true
        }
    };

    trace::mark("ui: loaded applied");

    if !applied {
        refresh_open_details(ui);
        request_view(ui);
        return;
    }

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
        state.index_generation = state.index_generation.wrapping_add(1);
        state.view_cache = None;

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
