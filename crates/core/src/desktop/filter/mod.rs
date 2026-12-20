use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::diagnose::{Health, diagnose_issues, health_from_issues};
use super::entry::DesktopEntry;
use super::menu::menu_hide_reason;
use super::registry::search;

mod facets;
#[cfg(test)]
mod tests;

use facets::{EntryFacets, build_facet, is_selected_value};
pub use facets::{Facet, FacetKind, FacetOption};

/// Whether an application appears in the menu on the current desktops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuStatus {
    Visible,
    Hidden,
}

impl MenuStatus {
    /// Stable, lowercase identifier used in filters and serialized output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
        }
    }

    /// Human-readable label for facet options.
    pub fn label(self) -> &'static str {
        match self {
            Self::Visible => "Visible",
            Self::Hidden => "Hidden",
        }
    }

    pub(super) fn for_entry(entry: &DesktopEntry, desktops: &[String]) -> Self {
        if menu_hide_reason(entry, desktops).is_some() {
            Self::Hidden
        } else {
            Self::Visible
        }
    }
}

/// Filter applied to applications.
///
/// Values within a facet are OR'ed and different facets are AND'ed. An empty
/// selection disables that facet. The query is fuzzy-matched against name, ID
/// and package before the facet filters are applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppFilter {
    pub query: String,
    selections: BTreeMap<FacetKind, Vec<String>>,
}

impl AppFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_query(mut self, query: impl Into<String>) -> Self {
        self.query = query.into();
        self
    }

    pub fn with_sources<I, S>(self, sources: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.with_facet(FacetKind::Source, sources)
    }

    pub fn with_kinds<I, S>(self, kinds: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.with_facet(FacetKind::Kind, kinds)
    }

    pub fn with_statuses<I>(self, statuses: I) -> Self
    where
        I: IntoIterator<Item = MenuStatus>,
    {
        self.with_facet(
            FacetKind::Status,
            statuses.into_iter().map(MenuStatus::as_str),
        )
    }

    pub fn with_facet<I, S>(mut self, facet: FacetKind, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.select(facet, values);
        self
    }

    /// Replaces the selected values for one facet, ignoring blanks and duplicates.
    pub fn select<I, S>(&mut self, facet: FacetKind, values: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut selected: Vec<String> = Vec::new();

        for value in values {
            let value = value.into();
            let value = value.trim();

            if value.is_empty()
                || selected
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(value))
            {
                continue;
            }

            selected.push(value.to_string());
        }

        if selected.is_empty() {
            self.selections.remove(&facet);
        } else {
            self.selections.insert(facet, selected);
        }
    }

    pub fn clear(&mut self, facet: FacetKind) {
        self.selections.remove(&facet);
    }

    pub fn selections(&self, facet: FacetKind) -> &[String] {
        self.selections
            .get(&facet)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn is_selected(&self, facet: FacetKind, value: &str) -> bool {
        is_selected_value(self.selections(facet), value)
    }

    pub fn is_empty(&self) -> bool {
        self.query.trim().is_empty() && self.selections.is_empty()
    }
}

/// Applications matching a filter plus counts for every facet.
#[derive(Debug, Clone, Serialize)]
pub struct FilterResult<'a> {
    pub apps: Vec<&'a DesktopEntry>,
    pub facets: Vec<Facet>,
}

/// Precomputed facet data for a slice of applications and desktops.
pub struct FilterIndex<'a> {
    apps: &'a [DesktopEntry],
    entries: Vec<EntryFacets<'a>>,
    by_id: HashMap<&'a str, usize>,
}

impl<'a> FilterIndex<'a> {
    /// Builds the index using health values aligned with `apps`.
    ///
    /// Missing health entries default to [`Health::Ok`].
    pub fn new(apps: &'a [DesktopEntry], desktops: &[String], health: &[Health]) -> Self {
        let entries = apps
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                EntryFacets::new(
                    entry,
                    desktops,
                    health.get(index).copied().unwrap_or_default(),
                )
            })
            .collect();
        let by_id = apps
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id.as_str(), index))
            .collect();

        Self {
            apps,
            entries,
            by_id,
        }
    }

    fn base_indices(&self, filter: &AppFilter) -> Vec<usize> {
        let query = filter.query.trim();

        if query.is_empty() {
            return (0..self.apps.len()).collect();
        }

        search(self.apps, query, usize::MAX)
            .into_iter()
            .filter_map(|entry| self.by_id.get(entry.id.as_str()).copied())
            .collect()
    }

    /// Returns matching application indices and the requested facet counts.
    pub fn indices_and_facets(
        &self,
        filter: &AppFilter,
        kinds: &[FacetKind],
    ) -> (Vec<usize>, Vec<Facet>) {
        let base = self.base_indices(filter);
        let matched: Vec<usize> = base
            .iter()
            .copied()
            .filter(|&index| self.entries[index].matches(filter))
            .collect();
        let facets = if kinds.is_empty() {
            Vec::new()
        } else {
            let base_entries: Vec<&EntryFacets<'_>> =
                base.iter().map(|&index| &self.entries[index]).collect();

            kinds
                .iter()
                .map(|&kind| build_facet(kind, &base_entries, filter))
                .collect()
        };

        (matched, facets)
    }

    /// Returns matching application indices only.
    pub fn matching_indices(&self, filter: &AppFilter) -> Vec<usize> {
        self.indices_and_facets(filter, &[]).0
    }

    /// Returns facet counts for the query in `filter`, ignoring facet selections.
    pub fn facets(&self, filter: &AppFilter, kinds: &[FacetKind]) -> Vec<Facet> {
        self.indices_and_facets(filter, kinds).1
    }

    /// Filters applications and computes every facet.
    pub fn filter(&self, filter: &AppFilter) -> FilterResult<'a> {
        self.filter_with_facets(filter, &FacetKind::ALL)
    }

    /// Filters applications and computes only the requested facets.
    pub fn filter_with_facets(&self, filter: &AppFilter, kinds: &[FacetKind]) -> FilterResult<'a> {
        let (indices, facets) = self.indices_and_facets(filter, kinds);
        let apps = indices.into_iter().map(|index| &self.apps[index]).collect();

        FilterResult { apps, facets }
    }
}

/// Filters applications and computes facet counts for the current selection.
///
/// Each facet's counts respect the query but ignore every facet selection, so
/// counts stay stable while filters are toggled. Selected values with zero
/// matches and every value of fixed-option facets are kept with a zero count.
pub fn filter_apps<'a>(
    apps: &'a [DesktopEntry],
    desktops: &[String],
    filter: &AppFilter,
) -> FilterResult<'a> {
    let health: Vec<Health> = apps
        .iter()
        .map(|entry| health_from_issues(&diagnose_issues(entry, desktops)))
        .collect();

    FilterIndex::new(apps, desktops, &health).filter(filter)
}

/// Like [`filter_apps`], but reuses precomputed per-application health.
pub fn filter_apps_with_health<'a>(
    apps: &'a [DesktopEntry],
    desktops: &[String],
    filter: &AppFilter,
    health: &[Health],
) -> FilterResult<'a> {
    FilterIndex::new(apps, desktops, health).filter(filter)
}
