use std::sync::Arc;
use std::thread::spawn;

use adw::prelude::*;
use applist_core::desktop::{AppFilter, DesktopEntry, DoctorReport, FilterIndex, Health};

use crate::app::{ComputedView, Msg, Ui, ViewData, default_filter};
use crate::features::applications::refresh_applications;
use crate::features::filters::{UI_FACETS, refresh_panels};
use crate::features::overview::refresh_overview;
use crate::features::search::refresh_search_if_visible;

/// Computes filtered lists, search matches, overview entries and facet counts.
pub(crate) fn compute_view(
    apps: &[DesktopEntry],
    desktops: &[String],
    health: &[Health],
    filter: &AppFilter,
    query: &str,
) -> ComputedView {
    let index = FilterIndex::new(apps, desktops, health);
    let (app_indices, facets) = index.indices_and_facets(filter, &UI_FACETS);
    let total = app_indices.len();

    let mut search_filter = filter.clone();
    search_filter.query = query.trim().to_string();
    let search_indices = index.matching_indices(&search_filter);
    let search_total = search_indices.len();

    let base_facets = index.facets(&AppFilter::new(), &UI_FACETS);
    let overview_indices: Vec<usize> = index
        .matching_indices(&default_filter())
        .into_iter()
        .filter(|&index| !apps[index].is_self())
        .collect();
    // Count only applist-hidden entries: NoDisplay set without a package Hidden flag.
    let overview_hidden = apps
        .iter()
        .filter(|app| app.no_display && !app.is_hidden)
        .count();

    ComputedView {
        app_indices: Arc::new(app_indices),
        total,
        search_indices: Arc::new(search_indices),
        search_total,
        facets,
        base_facets,
        overview_indices: Arc::new(overview_indices),
        overview_hidden,
    }
}

pub(crate) fn current_query(ui: &Ui) -> String {
    ui.search()
        .entry
        .upgrade()
        .map(|entry| entry.text().to_string())
        .unwrap_or_default()
}

fn spawn_view(ui: &Ui) {
    let (
        generation,
        filter_revision,
        data_generation,
        apps,
        desktops,
        health,
        filter,
        query,
        problem_count,
    ) = {
        let mut state = ui.state.borrow_mut();

        if !state.loaded {
            return;
        }

        state.view_generation = state.view_generation.wrapping_add(1);
        let generation = state.view_generation;
        let filter = if state.filters_enabled {
            state.filter.clone()
        } else {
            AppFilter::new()
        };

        (
            generation,
            state.filter_revision,
            state.data_generation,
            state.apps.clone(),
            state.desktops.clone(),
            state.health.clone(),
            filter,
            current_query(ui),
            collect_problem_count(state.report.as_deref()),
        )
    };
    let tx = ui.tx.clone();

    spawn(move || {
        let computed = compute_view(&apps, &desktops, &health, &filter, &query);
        let view = ViewData {
            filter_revision,
            data_generation,
            apps,
            app_indices: computed.app_indices,
            total: computed.total,
            search_indices: computed.search_indices,
            search_total: computed.search_total,
            facets: computed.facets,
            base_facets: computed.base_facets,
            overview_indices: computed.overview_indices,
            overview_hidden: computed.overview_hidden,
            problem_count,
        };

        let _ = tx.send_blocking(Msg::ViewReady { generation, view });
    });
}

/// Recompute the views after an application or filter mutation.
pub fn request_view(ui: &Ui) {
    {
        let mut state = ui.state.borrow_mut();
        state.filter_revision = state.filter_revision.wrapping_add(1);
    }

    spawn_view(ui);
}

/// Recomputes facets and health-dependent views without rebuilding app cards.
pub(crate) fn refresh_view_data(ui: &Ui) {
    spawn_view(ui);
}

/// Recompute only the search results after the query text changed.
pub fn request_search(ui: &Ui) {
    spawn_view(ui);
}

pub fn apply_view(ui: &Ui, generation: u64, view: ViewData) {
    let (refresh_apps, refresh_overview_page) = {
        let mut state = ui.state.borrow_mut();

        if state.view_generation != generation {
            return;
        }

        let refresh_apps = state.rendered_apps_revision != view.filter_revision;
        let refresh_overview_page = state.rendered_overview_generation != view.data_generation;

        if refresh_apps {
            state.rendered_apps_revision = view.filter_revision;
        }

        if refresh_overview_page {
            state.rendered_overview_generation = view.data_generation;
        }

        state.view = Some(view);
        (refresh_apps, refresh_overview_page)
    };

    if refresh_apps {
        refresh_applications(ui);
    } else {
        refresh_panels(ui);
    }

    refresh_search_if_visible(ui);

    if refresh_overview_page {
        refresh_overview(ui);
    }
}

fn collect_problem_count(report: Option<&DoctorReport>) -> usize {
    report.map_or(0, DoctorReport::problem_count)
}
