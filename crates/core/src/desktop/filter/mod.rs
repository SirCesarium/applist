use std::collections::BTreeMap;

use serde::Serialize;

use super::diagnose::{IssueSeverity, diagnose_app};
use super::entry::DesktopEntry;
use super::process::executable_exists;
use super::menu::menu_hide_reason;
use super::registry::search;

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

    fn for_entry(entry: &DesktopEntry, desktops: &[String]) -> Self {
        if menu_hide_reason(entry, desktops).is_some() {
            Self::Hidden
        } else {
            Self::Visible
        }
    }
}

/// Dimensions available for faceted filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FacetKind {
    Source,
    Kind,
    Status,
    NoDisplay,
    Hidden,
    OnlyShowIn,
    NotShowIn,
    TryExec,
    Overrides,
    Health,
}

impl FacetKind {
    /// Every facet in the order returned by [`filter_apps`].
    pub const ALL: [Self; 10] = [
        Self::Source,
        Self::Kind,
        Self::Status,
        Self::NoDisplay,
        Self::Hidden,
        Self::OnlyShowIn,
        Self::NotShowIn,
        Self::TryExec,
        Self::Overrides,
        Self::Health,
    ];

    /// Human-readable facet title.
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Kind => "Kind",
            Self::Status => "Status",
            Self::NoDisplay => "NoDisplay",
            Self::Hidden => "Hidden",
            Self::OnlyShowIn => "OnlyShowIn",
            Self::NotShowIn => "NotShowIn",
            Self::TryExec => "TryExec",
            Self::Overrides => "Overrides",
            Self::Health => "Health",
        }
    }
}

/// One selectable value in a facet along with its count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FacetOption {
    pub value: String,
    pub label: String,
    pub count: usize,
    pub selected: bool,
}

/// All options for one filter dimension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Facet {
    pub kind: FacetKind,
    pub label: &'static str,
    pub options: Vec<FacetOption>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TryExecState {
    Unset,
    Present,
    Missing,
}

impl TryExecState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unset => "unset",
            Self::Present => "present",
            Self::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Health {
    Ok,
    Warning,
    Error,
}

impl Health {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

struct EntryFacets<'a> {
    entry: &'a DesktopEntry,
    source: &'a str,
    kind: &'a str,
    status: MenuStatus,
    try_exec: TryExecState,
    health: Health,
    has_only_show_in: bool,
    has_not_show_in: bool,
    has_overrides: bool,
}

impl<'a> EntryFacets<'a> {
    fn new(entry: &'a DesktopEntry, desktops: &[String]) -> Self {
        Self {
            entry,
            source: entry.source.as_str(),
            kind: entry.kind.as_str(),
            status: MenuStatus::for_entry(entry, desktops),
            try_exec: try_exec_state(entry),
            health: health_for(entry, desktops),
            has_only_show_in: !entry.only_show_in.is_empty(),
            has_not_show_in: !entry.not_show_in.is_empty(),
            has_overrides: !entry.overrides.is_empty(),
        }
    }

    fn matches(&self, filter: &AppFilter, skip: Option<FacetKind>) -> bool {
        FacetKind::ALL.iter().all(|&kind| {
            if skip == Some(kind) {
                return true;
            }

            let selection = filter.selections(kind);

            selection.is_empty()
                || selection
                    .iter()
                    .any(|wanted| self.matches_value(kind, wanted))
        })
    }

    fn matches_value(&self, kind: FacetKind, wanted: &str) -> bool {
        let wanted = wanted.trim();

        match kind {
            FacetKind::Source => self.source.eq_ignore_ascii_case(wanted),
            FacetKind::Kind => self.kind.eq_ignore_ascii_case(wanted),
            FacetKind::Status => self.status.as_str().eq_ignore_ascii_case(wanted),
            FacetKind::NoDisplay => bool_str(self.entry.no_display).eq_ignore_ascii_case(wanted),
            FacetKind::Hidden => bool_str(self.entry.is_hidden).eq_ignore_ascii_case(wanted),
            FacetKind::OnlyShowIn => {
                presence_str(self.has_only_show_in).eq_ignore_ascii_case(wanted)
            }
            FacetKind::NotShowIn => presence_str(self.has_not_show_in).eq_ignore_ascii_case(wanted),
            FacetKind::TryExec => self.try_exec.as_str().eq_ignore_ascii_case(wanted),
            FacetKind::Overrides => presence_str(self.has_overrides).eq_ignore_ascii_case(wanted),
            FacetKind::Health => self.health.as_str().eq_ignore_ascii_case(wanted),
        }
    }

    fn facet_value(&self, kind: FacetKind) -> String {
        match kind {
            FacetKind::Source => self.source.to_string(),
            FacetKind::Kind => self.kind.to_string(),
            FacetKind::Status => self.status.as_str().to_string(),
            FacetKind::NoDisplay => bool_str(self.entry.no_display).to_string(),
            FacetKind::Hidden => bool_str(self.entry.is_hidden).to_string(),
            FacetKind::OnlyShowIn => presence_str(self.has_only_show_in).to_string(),
            FacetKind::NotShowIn => presence_str(self.has_not_show_in).to_string(),
            FacetKind::TryExec => self.try_exec.as_str().to_string(),
            FacetKind::Overrides => presence_str(self.has_overrides).to_string(),
            FacetKind::Health => self.health.as_str().to_string(),
        }
    }
}

const STATUS_VALUES: &[(&str, &str)] = &[("visible", "Visible"), ("hidden", "Hidden")];
const BOOL_VALUES: &[(&str, &str)] = &[("false", "False"), ("true", "True")];
const PRESENCE_VALUES: &[(&str, &str)] = &[("none", "None"), ("present", "Present")];
const TRY_EXEC_VALUES: &[(&str, &str)] = &[
    ("unset", "Not set"),
    ("present", "Present"),
    ("missing", "Missing"),
];
const HEALTH_VALUES: &[(&str, &str)] = &[
    ("ok", "Healthy"),
    ("warning", "Warning"),
    ("error", "Error"),
];

fn fixed_values(kind: FacetKind) -> Option<&'static [(&'static str, &'static str)]> {
    match kind {
        FacetKind::Source | FacetKind::Kind => None,
        FacetKind::Status => Some(STATUS_VALUES),
        FacetKind::NoDisplay | FacetKind::Hidden => Some(BOOL_VALUES),
        FacetKind::OnlyShowIn | FacetKind::NotShowIn | FacetKind::Overrides => {
            Some(PRESENCE_VALUES)
        }
        FacetKind::TryExec => Some(TRY_EXEC_VALUES),
        FacetKind::Health => Some(HEALTH_VALUES),
    }
}

fn bool_str(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn presence_str(present: bool) -> &'static str {
    if present { "present" } else { "none" }
}

fn try_exec_state(entry: &DesktopEntry) -> TryExecState {
    let program = entry
        .try_exec
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    match program {
        None => TryExecState::Unset,
        Some(program) if executable_exists(program) => TryExecState::Present,
        Some(_) => TryExecState::Missing,
    }
}

fn health_for(entry: &DesktopEntry, desktops: &[String]) -> Health {
    let mut warning = false;

    for issue in diagnose_app(entry, desktops).issues {
        match issue.severity {
            IssueSeverity::Error => return Health::Error,
            IssueSeverity::Warning => warning = true,
            IssueSeverity::Info => {}
        }
    }

    if warning { Health::Warning } else { Health::Ok }
}

fn is_selected_value(selection: &[String], value: &str) -> bool {
    selection
        .iter()
        .any(|wanted| wanted.trim().eq_ignore_ascii_case(value))
}

/// Filters applications and computes facet counts for the current selection.
///
/// Each facet's counts respect the query and all other facets but ignore its
/// own selection, so alternative options remain visible while filtering by one
/// value. Selected values with zero matches and every value of fixed-option
/// facets are kept with a zero count.
pub fn filter_apps<'a>(
    apps: &'a [DesktopEntry],
    desktops: &[String],
    filter: &AppFilter,
) -> FilterResult<'a> {
    let query = filter.query.trim();
    let base: Vec<&'a DesktopEntry> = if query.is_empty() {
        apps.iter().collect()
    } else {
        search(apps, query, usize::MAX)
    };

    let entries: Vec<EntryFacets<'a>> = base
        .into_iter()
        .map(|entry| EntryFacets::new(entry, desktops))
        .collect();
    let matched = entries
        .iter()
        .filter(|item| item.matches(filter, None))
        .map(|item| item.entry)
        .collect();
    let facets = FacetKind::ALL
        .into_iter()
        .map(|kind| build_facet(kind, &entries, filter))
        .collect();

    FilterResult {
        apps: matched,
        facets,
    }
}

fn build_facet(kind: FacetKind, entries: &[EntryFacets<'_>], filter: &AppFilter) -> Facet {
    let selection = filter.selections(kind);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();

    for item in entries
        .iter()
        .filter(|item| item.matches(filter, Some(kind)))
    {
        *counts.entry(item.facet_value(kind)).or_default() += 1;
    }

    for wanted in selection {
        let wanted = wanted.trim();

        if wanted.is_empty()
            || counts
                .keys()
                .any(|value| value.eq_ignore_ascii_case(wanted))
        {
            continue;
        }

        counts.insert(wanted.to_string(), 0);
    }

    let options = match fixed_values(kind) {
        Some(fixed) => {
            let mut options: Vec<FacetOption> = fixed
                .iter()
                .map(|&(value, label)| FacetOption {
                    value: value.to_string(),
                    label: label.to_string(),
                    count: counts.get(value).copied().unwrap_or(0),
                    selected: is_selected_value(selection, value),
                })
                .collect();

            for (value, count) in &counts {
                if fixed
                    .iter()
                    .any(|(fixed_value, _)| fixed_value.eq_ignore_ascii_case(value))
                {
                    continue;
                }

                options.push(FacetOption {
                    value: value.clone(),
                    label: facet_label(value),
                    count: *count,
                    selected: is_selected_value(selection, value),
                });
            }

            options
        }
        None => counts
            .into_iter()
            .map(|(value, count)| FacetOption {
                selected: is_selected_value(selection, &value),
                label: facet_label(&value),
                value,
                count,
            })
            .collect(),
    };

    Facet {
        kind,
        label: kind.label(),
        options,
    }
}

fn facet_label(value: &str) -> String {
    match value.to_ascii_lowercase().as_str() {
        "appimage" => "AppImage".to_string(),
        "flatpak" => "Flatpak".to_string(),
        "native" => "Native".to_string(),
        "local" => "Local".to_string(),
        "nix" => "Nix".to_string(),
        "snap" => "Snap".to_string(),
        "wine" => "Wine".to_string(),
        "apt" => "APT".to_string(),
        "pacman" => "Pacman".to_string(),
        "dnf" => "DNF".to_string(),
        "zypper" => "Zypper".to_string(),
        "apk" => "APK".to_string(),
        "xbps" => "XBPS".to_string(),
        "portage" => "Portage".to_string(),
        "system" => "System".to_string(),
        "unknown" => "Unknown".to_string(),
        _ => capitalize(value),
    }
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };

    first.to_uppercase().chain(chars).collect()
}

#[cfg(test)]
mod tests;
