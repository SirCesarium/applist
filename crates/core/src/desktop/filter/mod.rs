use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::Serialize;

use super::diagnose::{Health, diagnose_issues, health_from_issues};
use super::entry::DesktopEntry;
use super::menu::menu_hide_reason;
use super::registry::search;
use super::size::AppSizes;

mod facets;
mod sort;
#[cfg(test)]
mod tests;

use facets::{EntryFacets, build_facet, is_selected_value};
pub use facets::{Facet, FacetKind, FacetOption};
pub use sort::{AppSort, SortKey};

/// Whether an application appears in the menu on the current desktops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuStatus {
    Visible,
    Hidden,
}

impl MenuStatus {
    /// Stable, lowercase identifier used in filters and serialized output.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
        }
    }

    /// Human-readable label for facet options.
    #[must_use]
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
    sort: Option<AppSort>,
    selections: BTreeMap<FacetKind, Vec<String>>,
}

impl AppFilter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_query(mut self, query: impl Into<String>) -> Self {
        self.query = query.into();
        self
    }

    #[must_use]
    pub fn with_sources<I, S>(self, sources: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.with_facet(FacetKind::Source, sources)
    }

    #[must_use]
    pub fn with_kinds<I, S>(self, kinds: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.with_facet(FacetKind::Kind, kinds)
    }

    #[must_use]
    pub fn with_statuses<I>(self, statuses: I) -> Self
    where
        I: IntoIterator<Item = MenuStatus>,
    {
        self.with_facet(
            FacetKind::Status,
            statuses.into_iter().map(MenuStatus::as_str),
        )
    }

    #[must_use]
    pub fn with_facet<I, S>(mut self, facet: FacetKind, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.select(facet, values);
        self
    }

    /// Sets the ordering applied to matching applications.
    #[must_use]
    pub fn with_sort(mut self, key: SortKey, descending: bool) -> Self {
        self.sort = Some(AppSort::new(key, descending));
        self
    }

    /// Replaces the ordering; `None` keeps the default order.
    pub fn set_sort(&mut self, sort: Option<AppSort>) {
        self.sort = sort;
    }

    #[must_use]
    pub fn sort(&self) -> Option<AppSort> {
        self.sort
    }

    /// Returns whether both filters select the same applications, ignoring ordering.
    #[must_use]
    pub fn same_selection(&self, other: &Self) -> bool {
        self.query == other.query && self.selections == other.selections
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
        self.selections.get(&facet).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn is_selected(&self, facet: FacetKind, value: &str) -> bool {
        is_selected_value(self.selections(facet), value)
    }

    #[must_use]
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
    entries: Vec<EntryFacets>,
    by_id: HashMap<String, usize>,
    sizes: Option<&'a AppSizes>,
}

impl<'a> FilterIndex<'a> {
    /// Builds the index using health values aligned with `apps`.
    ///
    /// Missing health entries default to [`Health::Ok`].
    #[must_use]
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
            .map(|(index, entry)| (entry.id.clone(), index))
            .collect();

        Self {
            apps,
            entries,
            by_id,
            sizes: None,
        }
    }

    /// Attaches installed sizes used when ordering by size.
    #[must_use]
    pub fn with_sizes(mut self, sizes: &'a AppSizes) -> Self {
        self.sizes = Some(sizes);
        self
    }

    /// Returns matching application indices and the requested facet counts.
    #[must_use]
    pub fn indices_and_facets(
        &self,
        filter: &AppFilter,
        kinds: &[FacetKind],
    ) -> (Vec<usize>, Vec<Facet>) {
        filter_indices(
            self.apps,
            &self.entries,
            &self.by_id,
            self.sizes,
            filter,
            kinds,
        )
    }

    /// Returns matching application indices only.
    #[must_use]
    pub fn matching_indices(&self, filter: &AppFilter) -> Vec<usize> {
        self.indices_and_facets(filter, &[]).0
    }

    /// Returns facet counts that reflect the query and the other active facets.
    #[must_use]
    pub fn facets(&self, filter: &AppFilter, kinds: &[FacetKind]) -> Vec<Facet> {
        self.indices_and_facets(filter, kinds).1
    }

    /// Filters applications and computes every facet.
    #[must_use]
    pub fn filter(&self, filter: &AppFilter) -> FilterResult<'a> {
        self.filter_with_facets(filter, &FacetKind::ALL)
    }

    /// Filters applications and computes only the requested facets.
    #[must_use]
    pub fn filter_with_facets(&self, filter: &AppFilter, kinds: &[FacetKind]) -> FilterResult<'a> {
        let (indices, facets) = self.indices_and_facets(filter, kinds);
        let apps = indices.into_iter().map(|index| &self.apps[index]).collect();

        FilterResult { apps, facets }
    }
}

/// Precomputed index that owns its application data and can be shared across threads.
pub struct OwnedFilterIndex {
    apps: Arc<Vec<DesktopEntry>>,
    entries: Vec<EntryFacets>,
    by_id: HashMap<String, usize>,
    sizes: Option<Arc<AppSizes>>,
}

impl OwnedFilterIndex {
    /// Builds an index from shared application data and aligned health values.
    #[must_use]
    pub fn new(apps: Arc<Vec<DesktopEntry>>, desktops: &[String], health: &[Health]) -> Self {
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
            .map(|(index, entry)| (entry.id.clone(), index))
            .collect();

        Self {
            apps,
            entries,
            by_id,
            sizes: None,
        }
    }

    /// Attaches installed sizes used when ordering by size.
    #[must_use]
    pub fn with_sizes(mut self, sizes: Arc<AppSizes>) -> Self {
        self.sizes = Some(sizes);
        self
    }

    /// Application data backing this index.
    #[must_use]
    pub fn apps(&self) -> &[DesktopEntry] {
        &self.apps
    }

    /// Returns matching application indices and the requested facet counts.
    #[must_use]
    pub fn indices_and_facets(
        &self,
        filter: &AppFilter,
        kinds: &[FacetKind],
    ) -> (Vec<usize>, Vec<Facet>) {
        filter_indices(
            &self.apps,
            &self.entries,
            &self.by_id,
            self.sizes.as_deref(),
            filter,
            kinds,
        )
    }

    /// Returns matching application indices only.
    #[must_use]
    pub fn matching_indices(&self, filter: &AppFilter) -> Vec<usize> {
        self.indices_and_facets(filter, &[]).0
    }

    /// Returns facet counts that reflect the query and the other active facets.
    #[must_use]
    pub fn facets(&self, filter: &AppFilter, kinds: &[FacetKind]) -> Vec<Facet> {
        self.indices_and_facets(filter, kinds).1
    }
}

fn filter_indices(
    apps: &[DesktopEntry],
    entries: &[EntryFacets],
    by_id: &HashMap<String, usize>,
    sizes: Option<&AppSizes>,
    filter: &AppFilter,
    kinds: &[FacetKind],
) -> (Vec<usize>, Vec<Facet>) {
    let query = filter.query.trim();
    let base: Vec<usize> = if query.is_empty() {
        (0..apps.len()).collect()
    } else {
        search(apps, query, usize::MAX)
            .into_iter()
            .filter_map(|entry| by_id.get(entry.id.as_str()).copied())
            .collect()
    };
    let mut matched: Vec<usize> = base
        .iter()
        .copied()
        .filter(|&index| entries[index].matches(filter))
        .collect();

    if let Some(sort) = filter.sort {
        sort::sort_indices(apps, entries, sizes, &mut matched, sort);
    }

    let facets = if kinds.is_empty() {
        Vec::new()
    } else {
        // Each facet counts the applications that survive the query and every
        // other selection, so an option's count predicts the result of picking it.
        kinds
            .iter()
            .map(|&kind| {
                let mut scoped = filter.clone();
                scoped.clear(kind);

                let scoped_entries: Vec<&EntryFacets> = base
                    .iter()
                    .copied()
                    .filter(|&index| entries[index].matches(&scoped))
                    .map(|index| &entries[index])
                    .collect();

                build_facet(kind, &scoped_entries, filter)
            })
            .collect()
    };

    (matched, facets)
}

/// Filters applications and computes facet counts for the current selection.
///
/// Each facet's counts reflect the query and every other facet selection, so an
/// option's count predicts the result of picking it. Selected values with zero
/// matches and every value of fixed-option facets are kept with a zero count.
#[must_use]
pub fn filter_apps<'a>(
    apps: &'a [DesktopEntry],
    desktops: &[String],
    filter: &AppFilter,
) -> FilterResult<'a> {
    let health = computed_health(apps, desktops);

    FilterIndex::new(apps, desktops, &health).filter(filter)
}

/// Like [`filter_apps`], but orders by size using precomputed installed sizes.
#[must_use]
pub fn filter_apps_with_sizes<'a>(
    apps: &'a [DesktopEntry],
    desktops: &[String],
    filter: &AppFilter,
    sizes: &'a AppSizes,
) -> FilterResult<'a> {
    let health = computed_health(apps, desktops);

    FilterIndex::new(apps, desktops, &health)
        .with_sizes(sizes)
        .filter(filter)
}

fn computed_health(apps: &[DesktopEntry], desktops: &[String]) -> Vec<Health> {
    apps.iter()
        .map(|entry| health_from_issues(&diagnose_issues(entry, desktops)))
        .collect()
}

/// Like [`filter_apps`], but reuses precomputed per-application health.
#[must_use]
pub fn filter_apps_with_health<'a>(
    apps: &'a [DesktopEntry],
    desktops: &[String],
    filter: &AppFilter,
    health: &[Health],
) -> FilterResult<'a> {
    FilterIndex::new(apps, desktops, health).filter(filter)
}
