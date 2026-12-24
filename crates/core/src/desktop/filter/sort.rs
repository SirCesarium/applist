use std::cmp::Ordering;
use std::str::FromStr;

use serde::Serialize;

use super::super::diagnose::Health;
use super::super::entry::DesktopEntry;
use super::super::size::AppSizes;
use super::MenuStatus;
use super::facets::EntryFacets;

/// Dimensions available for ordering applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortKey {
    Name,
    Id,
    Source,
    Kind,
    Type,
    Status,
    Health,
    Size,
}

impl SortKey {
    /// Every sort key in display order.
    pub const ALL: [Self; 8] = [
        Self::Name,
        Self::Id,
        Self::Source,
        Self::Kind,
        Self::Type,
        Self::Status,
        Self::Health,
        Self::Size,
    ];

    /// Stable, lowercase identifier used in flags and serialized output.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Id => "id",
            Self::Source => "source",
            Self::Kind => "kind",
            Self::Type => "type",
            Self::Status => "status",
            Self::Health => "health",
            Self::Size => "size",
        }
    }

    /// Human-readable label for menus and CLI help.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Id => "ID",
            Self::Source => "Source",
            Self::Kind => "Kind",
            Self::Type => "Type",
            Self::Status => "Status",
            Self::Health => "Health",
            Self::Size => "Size",
        }
    }
}

impl FromStr for SortKey {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = value.trim().to_ascii_lowercase();

        Self::ALL
            .into_iter()
            .find(|key| key.as_str() == normalized)
            .ok_or_else(|| format!("unknown sort key '{value}'"))
    }
}

/// Ordering applied to filtered applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct AppSort {
    pub key: SortKey,
    pub descending: bool,
}

impl AppSort {
    #[must_use]
    pub fn new(key: SortKey, descending: bool) -> Self {
        Self { key, descending }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortValue {
    Missing,
    Text(String),
    Status(MenuStatus),
    Health(Health),
    Size(u64),
}

fn text_value(value: Option<&str>) -> SortValue {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return SortValue::Missing;
    };

    SortValue::Text(value.to_lowercase())
}

fn sort_value(
    app: &DesktopEntry,
    facets: &EntryFacets,
    sizes: Option<&AppSizes>,
    key: SortKey,
) -> SortValue {
    match key {
        SortKey::Name => text_value(app.name.as_deref()),
        SortKey::Id => text_value(Some(app.id.as_str())),
        SortKey::Source => text_value(Some(facets.source.as_str())),
        SortKey::Kind => text_value(Some(facets.kind.as_str())),
        SortKey::Type => text_value(Some(facets.type_value.as_str())),
        SortKey::Status => SortValue::Status(facets.status),
        SortKey::Health => SortValue::Health(facets.health),
        SortKey::Size => sizes
            .and_then(|sizes| sizes.get(&app.id))
            .copied()
            .map_or(SortValue::Missing, SortValue::Size),
    }
}

/// Orders matching indices in place, keeping missing values last and breaking ties by ID.
pub(super) fn sort_indices(
    apps: &[DesktopEntry],
    entries: &[EntryFacets],
    sizes: Option<&AppSizes>,
    indices: &mut [usize],
    sort: AppSort,
) {
    let mut keyed: Vec<(SortValue, usize)> = indices
        .iter()
        .map(|&index| {
            (
                sort_value(&apps[index], &entries[index], sizes, sort.key),
                index,
            )
        })
        .collect();

    keyed.sort_by(|(left_value, left_index), (right_value, right_index)| {
        compare_values(left_value, right_value, sort.descending)
            .then_with(|| apps[*left_index].id.cmp(&apps[*right_index].id))
    });

    for (slot, (_, index)) in indices.iter_mut().zip(keyed) {
        *slot = index;
    }
}

fn compare_values(left: &SortValue, right: &SortValue, descending: bool) -> Ordering {
    match (left, right) {
        (SortValue::Missing, SortValue::Missing) => Ordering::Equal,
        (SortValue::Missing, _) => Ordering::Greater,
        (_, SortValue::Missing) => Ordering::Less,
        _ => {
            let order = left.cmp(right);

            if descending { order.reverse() } else { order }
        }
    }
}
