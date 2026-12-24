use applist_core::desktop::{AppFilter, Facet, FacetKind};

use crate::facets::{UI_FACETS, active_facet_kinds, facet_title, option_text};
use crate::state::{Scope, State, default_filter};

pub struct FilterOption {
    pub kind: FacetKind,
    pub value: String,
    pub text: String,
    pub count: usize,
    pub selected: bool,
}

pub struct FilterGroup {
    pub title: &'static str,
    pub options: Vec<FilterOption>,
}

pub struct PreferenceOption {
    pub value: String,
    pub text: String,
    pub selected: bool,
}

pub struct PreferenceFacet {
    pub kind: FacetKind,
    pub title: &'static str,
    pub options: Vec<PreferenceOption>,
}

// View flags mirror independent readiness, linking and filtering states.
#[allow(clippy::struct_excessive_bools)]
pub struct PanelState {
    pub loaded: bool,
    pub filters_enabled: bool,
    pub following: bool,
    pub is_default: bool,
    pub filter: AppFilter,
    pub facets: Vec<Facet>,
    pub base_facets: Vec<Facet>,
}

#[must_use]
pub fn current_count(facets: &[Facet], kind: FacetKind, value: &str) -> usize {
    facets
        .iter()
        .find(|facet| facet.kind == kind)
        .and_then(|facet| {
            facet
                .options
                .iter()
                .find(|option| option.value.eq_ignore_ascii_case(value))
        })
        .map_or(0, |option| option.count)
}

/// Builds the options shown in an inline filter panel.
#[must_use]
pub fn collect_filter_groups(
    facets: &[Facet],
    base_facets: &[Facet],
    filter: &AppFilter,
) -> Vec<FilterGroup> {
    let mut desired = Vec::new();

    for kind in active_facet_kinds(filter) {
        let Some(base) = base_facets.iter().find(|facet| facet.kind == kind) else {
            continue;
        };

        let mut options: Vec<FilterOption> = base
            .options
            .iter()
            .filter(|option| option.count > 0 || filter.is_selected(kind, &option.value))
            .map(|option| FilterOption {
                kind,
                value: option.value.clone(),
                text: option_text(kind, &option.value, &option.label),
                count: current_count(facets, kind, &option.value),
                selected: filter.is_selected(kind, &option.value),
            })
            .collect();

        // Selections whose value left the dataset must stay visible so they can
        // be cleared instead of filtering silently.
        for value in filter.selections(kind) {
            if options
                .iter()
                .any(|option| option.value.eq_ignore_ascii_case(value))
            {
                continue;
            }

            options.push(FilterOption {
                kind,
                value: value.clone(),
                text: option_text(kind, value, value),
                count: current_count(facets, kind, value),
                selected: true,
            });
        }

        // A facet with a single possible value is not a real choice, unless it
        // carries a selection that needs a way out.
        if options.len() < 2 && filter.selections(kind).is_empty() {
            continue;
        }

        desired.push(FilterGroup {
            title: facet_title(kind),
            options,
        });
    }

    desired
}

/// Builds the overview preference facets shown in the preferences page.
#[must_use]
pub fn collect_preference_facets(
    base_facets: &[Facet],
    filter: &AppFilter,
) -> Vec<PreferenceFacet> {
    let mut desired = Vec::new();

    for kind in UI_FACETS {
        let Some(base) = base_facets.iter().find(|facet| facet.kind == kind) else {
            continue;
        };

        let base_options: Vec<_> = base
            .options
            .iter()
            .filter(|option| option.count > 0 || filter.is_selected(kind, &option.value))
            .collect();

        if base_options.len() < 2 {
            continue;
        }

        let options = base_options
            .iter()
            .map(|option| PreferenceOption {
                value: option.value.clone(),
                text: option_text(kind, &option.value, &option.label),
                selected: filter.is_selected(kind, &option.value),
            })
            .collect();

        desired.push(PreferenceFacet {
            kind,
            title: facet_title(kind),
            options,
        });
    }

    desired
}

#[must_use]
pub fn panel_state(state: &State, scope: Scope) -> PanelState {
    let filter = state.effective_filter(scope);
    let filters_enabled = state.effective_filters_enabled(scope);
    let following = state.follows_other_filter(scope);
    let is_default = filter.same_selection(&default_filter()) && filters_enabled;
    let diagnostics_ready = state.diagnostics_ready;
    let facets = state
        .view
        .as_ref()
        .map_or_default(|view| view.facets.clone());
    let base_facets = state
        .view
        .as_ref()
        .map_or_default(|view| view.base_facets.clone());

    PanelState {
        loaded: state.loaded && state.view.is_some() && diagnostics_ready,
        filters_enabled,
        following,
        is_default,
        filter,
        facets,
        base_facets,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use applist_core::desktop::FacetOption;

    use super::*;

    fn facet(kind: FacetKind, options: &[(&str, &str, usize)]) -> Facet {
        Facet {
            kind,
            label: kind.label(),
            options: options
                .iter()
                .map(|(value, label, count)| FacetOption {
                    value: (*value).to_string(),
                    label: (*label).to_string(),
                    count: *count,
                    selected: false,
                })
                .collect(),
        }
    }

    #[test]
    fn filter_groups_keep_selected_values_missing_from_the_dataset() {
        let base = [facet(
            FacetKind::Status,
            &[("visible", "Visible", 2), ("hidden", "Hidden", 1)],
        )];
        let current = [facet(FacetKind::Status, &[("visible", "Visible", 2)])];
        let filter = AppFilter::new().with_facet(FacetKind::Status, ["hidden"]);

        let groups = collect_filter_groups(&current, &base, &filter);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].options.len(), 2);
        assert_eq!(groups[0].options[1].value, "hidden");
        assert_eq!(groups[0].options[1].count, 0);
        assert!(groups[0].options[1].selected);
    }

    #[test]
    fn preference_facets_hide_single_option_facets() {
        let base = [
            facet(
                FacetKind::Status,
                &[("visible", "Visible", 2), ("hidden", "Hidden", 1)],
            ),
            facet(FacetKind::Type, &[("Application", "Application", 2)]),
        ];

        let facets = collect_preference_facets(&base, &AppFilter::new());

        assert_eq!(facets.len(), 1);
        assert_eq!(facets[0].kind, FacetKind::Status);
    }
}
