use std::sync::Arc;
use std::thread::spawn;

use adw::prelude::*;
use applist_core::desktop::{
    AppFilter, AppSizes, DesktopEntry, DoctorReport, FacetKind, Health, OwnedFilterIndex,
};

use crate::app::{ComputedView, Msg, Scope, Ui, ViewCache, ViewData};
use crate::features::applications::refresh_applications;
use crate::features::filters::{active_facet_kinds, refresh_panels};
use crate::features::overview::refresh_overview;
use crate::features::search::refresh_search_if_visible;

/// Builds the reusable index and the filter-independent overview data.
pub(crate) fn build_view_cache(
    generation: u64,
    apps: Arc<Vec<DesktopEntry>>,
    desktops: &[String],
    health: &[Health],
    sizes: Arc<AppSizes>,
) -> ViewCache {
    let index = OwnedFilterIndex::new(apps.clone(), desktops, health).with_sizes(sizes);
    // The panel can surface any facet with an active selection, so the cache
    // keeps base options for every facet up front.
    let base_facets = index.facets(&AppFilter::new(), &FacetKind::ALL);
    // Count only applist-hidden entries: NoDisplay set without a package Hidden flag.
    let overview_hidden = apps
        .iter()
        .filter(|app| app.no_display && !app.is_hidden)
        .count();

    ViewCache {
        generation,
        apps,
        index,
        base_facets,
        overview_hidden,
    }
}

/// Computes filtered lists, search matches and facet counts from a cached index.
pub(crate) fn compute_view(
    cache: &ViewCache,
    filter: &AppFilter,
    overview_filter: &AppFilter,
    query: &str,
) -> ComputedView {
    let (app_indices, facets) = cache
        .index
        .indices_and_facets(filter, &active_facet_kinds(filter));
    let total = app_indices.len();

    let mut search_filter = filter.clone();
    search_filter.query = query.trim().to_string();
    let search_indices = cache.index.matching_indices(&search_filter);
    let search_total = search_indices.len();

    let overview_indices: Vec<usize> = cache
        .index
        .matching_indices(overview_filter)
        .into_iter()
        .filter(|&index| !cache.apps[index].is_self())
        .collect();

    ComputedView {
        app_indices: Arc::new(app_indices),
        total,
        search_indices: Arc::new(search_indices),
        search_total,
        facets,
        base_facets: cache.base_facets.clone(),
        overview_indices: Arc::new(overview_indices),
        overview_hidden: cache.overview_hidden,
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
        load_id,
        generation,
        filter_revision,
        data_generation,
        index_generation,
        apps,
        desktops,
        health,
        sizes,
        filter,
        overview_filter,
        query,
        problem_count,
        cache,
    ) = {
        let mut state = ui.state.borrow_mut();

        if !state.loaded {
            return;
        }

        state.view_generation = state.view_generation.wrapping_add(1);
        let generation = state.view_generation;
        let filter = state.effective_filter(Scope::Applications);
        let overview_filter = state.effective_filter(Scope::Overview);
        let cache = state
            .view_cache
            .as_ref()
            .filter(|cache| cache.generation == state.index_generation)
            .cloned();

        (
            state.load_generation,
            generation,
            state.filter_revision,
            state.data_generation,
            state.index_generation,
            state.apps.clone(),
            state.desktops.clone(),
            state.health.clone(),
            state.sizes.clone(),
            filter,
            overview_filter,
            current_query(ui),
            collect_problem_count(state.report.as_deref()),
            cache,
        )
    };
    let tx = ui.tx.clone();

    spawn(move || {
        let cache = cache.unwrap_or_else(|| {
            Arc::new(build_view_cache(
                index_generation,
                apps,
                &desktops,
                &health,
                sizes,
            ))
        });
        let computed = compute_view(&cache, &filter, &overview_filter, &query);
        let view = ViewData {
            filter_revision,
            data_generation,
            apps: cache.apps.clone(),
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

        let _ = tx.send_blocking(Msg::ViewReady {
            load_id,
            generation,
            view,
            cache: Some(cache),
        });
    });
}

/// Recompute the views after an application or filter mutation.
pub fn request_view(ui: &Ui) {
    crate::app::request_sizes(ui);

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

pub fn apply_view(
    ui: &Ui,
    load_id: u64,
    generation: u64,
    view: ViewData,
    cache: Option<Arc<ViewCache>>,
) {
    let (refresh_apps, refresh_overview_page) = {
        let mut state = ui.state.borrow_mut();

        if !state.is_current_view(load_id, generation) {
            return;
        }

        if let Some(cache) = cache {
            if cache.generation != state.index_generation {
                return;
            }

            state.view_cache = Some(cache);
        }

        let refresh_apps = state.rendered_apps_revision != view.filter_revision;
        let overview_order_changed = state
            .view
            .as_ref()
            .is_none_or(|current| current.overview_indices != view.overview_indices);
        let refresh_overview_page =
            state.rendered_overview_generation != view.data_generation || overview_order_changed;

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

    crate::features::preferences::sync_if_built(ui);
}

fn collect_problem_count(report: Option<&DoctorReport>) -> usize {
    report.map_or(0, DoctorReport::problem_count)
}
