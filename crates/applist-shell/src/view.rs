use std::sync::Arc;

use applist_core::desktop::{
    AppFilter, AppSizes, DesktopEntry, DoctorReport, FacetKind, Health, OwnedFilterIndex,
};

use crate::facets::active_facet_kinds;
use crate::state::{ComputedView, ViewCache};

/// Builds the reusable index and the filter-independent overview data.
#[must_use]
pub fn build_view_cache(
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
#[must_use]
pub fn compute_view(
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

pub fn collect_problem_count(report: Option<&DoctorReport>) -> usize {
    report.map_or(0, DoctorReport::problem_count)
}
