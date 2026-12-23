use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::spawn;

use adw::prelude::*;
use applist_core::desktop::{AppSizes, DesktopEntry};
use applist_shell::tasks::{self, IconPrewarmer};

use crate::app::{DetailsReady, Loaded, Ui, current_query, refresh_view_data, request_view};
use crate::features::applications::show_loading as show_applications_loading;
use crate::features::details::refresh_open_details;
use crate::features::doctor::{refresh_doctor, show_loading as show_doctor_loading};
use crate::features::filters::refresh_panels;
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

    if ui.state.borrow().show_problems
        && let Some(box_) = ui.overview.problems_box.upgrade()
    {
        clear_box(&box_);

        for _ in 0..3 {
            box_.append(&skeleton_problem_row());
        }
    }
}

pub fn spawn_load(ui: &Ui) {
    let query = current_query(ui);
    let job = tasks::begin_load(&mut ui.state.borrow_mut(), query);
    let tx = ui.tx.clone();
    let prewarm_icons: IconPrewarmer = Arc::new(|paths, size| predecode_icons(paths, size));

    trace::mark("load: start");
    tasks::spawn_load(tx, job, prewarm_icons);
}

fn resolve_gtk_icons(apps: &[DesktopEntry], icons: &mut HashMap<String, PathBuf>) {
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

pub fn apply_loaded(ui: &Ui, load_id: u64, mut loaded: Loaded) {
    resolve_gtk_icons(&loaded.apps, &mut loaded.icons);

    let overview_icons: Vec<PathBuf> = loaded
        .view
        .overview_indices
        .iter()
        .take(12)
        .filter_map(|&index| loaded.icons.get(&loaded.apps[index].id).cloned())
        .collect();
    predecode_icons(overview_icons, 54);

    let all_icons: Vec<PathBuf> = loaded.icons.values().cloned().collect();
    spawn(move || predecode_icons(all_icons, 64));

    let query = current_query(ui);
    let applied = tasks::apply_loaded(&mut ui.state.borrow_mut(), load_id, loaded, &query);

    trace::mark("ui: loaded applied");

    let Some(applied) = applied else {
        return;
    };

    if !applied {
        refresh_open_details(ui);
        request_view(ui);
        return;
    }

    refresh_overview(ui);
    crate::features::applications::refresh_applications(ui);
    refresh_panels(ui);
    crate::features::preferences::sync_if_built(ui);
    crate::features::search::refresh_search_if_visible(ui);
    refresh_doctor(ui);
    refresh_open_details(ui);
    trace::mark("ui: fast view rendered");
}

/// Resolves installed sizes in the background for size badges and ordering.
pub fn request_sizes(ui: &Ui) {
    tasks::request_sizes(ui.tx.clone(), &mut ui.state.borrow_mut());
}

pub fn apply_sizes(ui: &Ui, load_id: u64, sizes: AppSizes) {
    if !tasks::apply_sizes(&mut ui.state.borrow_mut(), load_id, sizes) {
        return;
    }

    // Overview cards are cached, and size badges are only created with the card.
    ui.overview.cards.borrow_mut().clear();
    request_view(ui);
}

pub fn apply_details(ui: &Ui, load_id: u64, details: DetailsReady) {
    if !tasks::apply_details(&mut ui.state.borrow_mut(), load_id, details) {
        return;
    }

    trace::mark("ui: details applied");

    request_sizes(ui);
    refresh_view_data(ui);
    refresh_overrides(ui);
    refresh_doctor(ui);
    refresh_overview_diagnostics(ui);
    refresh_open_details(ui);
}
