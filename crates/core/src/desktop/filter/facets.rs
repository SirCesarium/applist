use std::collections::BTreeMap;

use serde::Serialize;

use super::super::diagnose::Health;
use super::super::entry::DesktopEntry;
use super::super::kind::kind_label;
use super::super::process::executable_exists;
use super::super::source::{PackageManager, Source};
use super::{AppFilter, MenuStatus};

/// Dimensions available for faceted filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FacetKind {
    Source,
    Kind,
    Type,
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
    pub const ALL: [Self; 11] = [
        Self::Source,
        Self::Kind,
        Self::Type,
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
            Self::Type => "Type",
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

pub(super) struct EntryFacets {
    pub(super) source: String,
    pub(super) kind: String,
    pub(super) type_value: String,
    pub(super) status: MenuStatus,
    try_exec: TryExecState,
    pub(super) health: Health,
    has_only_show_in: bool,
    has_not_show_in: bool,
    has_overrides: bool,
    no_display: bool,
    is_hidden: bool,
}

impl EntryFacets {
    pub(super) fn new(entry: &DesktopEntry, desktops: &[String], health: Health) -> Self {
        Self {
            source: entry.source.as_str().to_string(),
            kind: entry.kind.clone(),
            type_value: unified_type(entry.source, &entry.kind),
            status: MenuStatus::for_entry(entry, desktops),
            try_exec: try_exec_state(entry),
            health,
            has_only_show_in: !entry.only_show_in.is_empty(),
            has_not_show_in: !entry.not_show_in.is_empty(),
            has_overrides: !entry.overrides.is_empty(),
            no_display: entry.no_display,
            is_hidden: entry.is_hidden,
        }
    }

    pub(super) fn matches(&self, filter: &AppFilter) -> bool {
        filter.selections.iter().all(|(&kind, selection)| {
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
            FacetKind::Type => self.type_value.eq_ignore_ascii_case(wanted),
            FacetKind::Status => self.status.as_str().eq_ignore_ascii_case(wanted),
            FacetKind::NoDisplay => bool_str(self.no_display).eq_ignore_ascii_case(wanted),
            FacetKind::Hidden => bool_str(self.is_hidden).eq_ignore_ascii_case(wanted),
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
            FacetKind::Source => self.source.clone(),
            FacetKind::Kind => self.kind.clone(),
            FacetKind::Type => self.type_value.clone(),
            FacetKind::Status => self.status.as_str().to_string(),
            FacetKind::NoDisplay => bool_str(self.no_display).to_string(),
            FacetKind::Hidden => bool_str(self.is_hidden).to_string(),
            FacetKind::OnlyShowIn => presence_str(self.has_only_show_in).to_string(),
            FacetKind::NotShowIn => presence_str(self.has_not_show_in).to_string(),
            FacetKind::TryExec => self.try_exec.as_str().to_string(),
            FacetKind::Overrides => presence_str(self.has_overrides).to_string(),
            FacetKind::Health => self.health.as_str().to_string(),
        }
    }
}

fn unified_type(source: Source, kind: &str) -> String {
    let kind = kind.trim().to_ascii_lowercase();

    match kind.as_str() {
        "appimage" | "wine" | "flatpak" | "snap" | "nix" => kind,
        _ => match source {
            Source::Package(PackageManager::Flatpak)
            | Source::Package(PackageManager::Snap)
            | Source::Package(PackageManager::Nix)
            | Source::Local => source.as_str().to_string(),
            Source::Unknown => {
                if kind.is_empty() {
                    "unknown".to_string()
                } else {
                    kind
                }
            }
            Source::Package(_) | Source::System => source.as_str().to_string(),
        },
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
        FacetKind::Source | FacetKind::Kind | FacetKind::Type => None,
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

pub(super) fn is_selected_value(selection: &[String], value: &str) -> bool {
    selection
        .iter()
        .any(|wanted| wanted.trim().eq_ignore_ascii_case(value))
}

/// Precomputed facet data for a slice of applications and desktops.
///
/// Building the index is the only step that inspects menu rules, executables and
/// precomputed health. Repeated filtering and facet counting then stay in memory.

pub(super) fn build_facet(kind: FacetKind, entries: &[&EntryFacets], filter: &AppFilter) -> Facet {
    let selection = filter.selections(kind);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();

    for item in entries {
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
    if let Ok(source) = value.parse::<Source>() {
        return source.label().to_string();
    }

    match value.trim().to_ascii_lowercase().as_str() {
        "native" | "appimage" | "wine" => kind_label(value),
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
