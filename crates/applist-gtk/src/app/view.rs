use std::sync::Arc;

use adw::prelude::*;
use applist_shell::tasks;

use crate::app::{Ui, ViewCache, ViewData, request_sizes};
use crate::features::applications::refresh_applications;
use crate::features::filters::refresh_panels;
use crate::features::overview::refresh_overview;
use crate::features::preferences::sync_if_built;
use crate::features::search::refresh_search_if_visible;

pub(crate) fn current_query(ui: &Ui) -> String {
    ui.search()
        .entry
        .upgrade()
        .map_or_default(|entry| entry.text().to_string())
}

/// Recompute the views after an application or filter mutation.
pub fn request_view(ui: &Ui) {
    request_sizes(ui);

    let query = current_query(ui);
    tasks::request_view(ui.tx.clone(), &mut ui.state.borrow_mut(), query);
}

/// Recomputes facets and health-dependent views without rebuilding app cards.
pub(crate) fn refresh_view_data(ui: &Ui) {
    let query = current_query(ui);
    tasks::refresh_view_data(ui.tx.clone(), &mut ui.state.borrow_mut(), query);
}

/// Recompute only the search results after the query text changed.
pub fn request_search(ui: &Ui) {
    let query = current_query(ui);
    tasks::request_search(ui.tx.clone(), &mut ui.state.borrow_mut(), query);
}

pub fn apply_view(
    ui: &Ui,
    load_id: u64,
    generation: u64,
    view: ViewData,
    cache: Option<Arc<ViewCache>>,
) {
    let applied = tasks::apply_view(&mut ui.state.borrow_mut(), load_id, generation, view, cache);

    let Some(applied) = applied else {
        return;
    };

    if applied.refresh_apps {
        refresh_applications(ui);
    } else {
        refresh_panels(ui);
    }

    refresh_search_if_visible(ui);

    if applied.refresh_overview_page {
        refresh_overview(ui);
    }

    sync_if_built(ui);
}
