use std::collections::BTreeMap;

use serde::Serialize;

use super::diagnose::{IssueSeverity, diagnose_app};
use super::entry::DesktopEntry;
use super::launch::executable_exists;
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
mod tests {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{AppFilter, FacetKind, FacetOption, FilterResult, MenuStatus, filter_apps};
    use crate::desktop::DesktopEntry;

    fn entry(id: &str, name: &str, source: &str, kind: &str) -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from(format!("/tmp/{id}.desktop")),
            id: id.to_string(),
            name: Some(name.to_string()),
            is_hidden: false,
            no_display: false,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            icon: None,
            exec: None,
            try_exec: None,
            source: source.parse::<crate::desktop::source::Source>().unwrap(),
            package_name: None,
            kind: kind.to_string(),
            overrides: Vec::new(),
        }
    }

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!("applist-filter-{}-{nanos}", process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_desktop(dir: &Path, id: &str, body: &str) -> PathBuf {
        let path = dir.join(format!("{id}.desktop"));
        fs::write(&path, body).unwrap();
        path
    }

    fn sample() -> Vec<DesktopEntry> {
        let mut hidden = entry("org.example.Calculator", "Calculator", "flatpak", "flatpak");
        hidden.is_hidden = true;

        vec![
            entry("firefox", "Firefox", "apt", "native"),
            entry("org.gimp.GIMP", "GIMP", "flatpak", "flatpak"),
            entry("org.kde.krita", "Krita", "flatpak", "flatpak"),
            entry("vim", "Vim", "apt", "native"),
            entry("nvim", "Neovim", "local", "native"),
            hidden,
        ]
    }

    fn facet<'a>(result: &'a FilterResult<'_>, kind: FacetKind) -> &'a [FacetOption] {
        &result
            .facets
            .iter()
            .find(|facet| facet.kind == kind)
            .expect("facet present")
            .options
    }

    fn option(result: &FilterResult<'_>, kind: FacetKind, value: &str) -> Option<(usize, bool)> {
        facet(result, kind)
            .iter()
            .find(|option| option.value == value)
            .map(|option| (option.count, option.selected))
    }

    fn option_count(result: &FilterResult<'_>, kind: FacetKind, value: &str) -> Option<usize> {
        option(result, kind, value).map(|(count, _)| count)
    }

    fn ids<'a>(result: &'a FilterResult<'a>) -> Vec<&'a str> {
        result.apps.iter().map(|app| app.id.as_str()).collect()
    }

    #[test]
    fn empty_filter_returns_all_apps_and_facet_counts() {
        let apps = sample();
        let result = filter_apps(&apps, &["GNOME".to_string()], &AppFilter::new());

        assert_eq!(result.apps.len(), apps.len());
        assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(3));
        assert_eq!(option_count(&result, FacetKind::Source, "apt"), Some(2));
        assert_eq!(option_count(&result, FacetKind::Kind, "native"), Some(3));
        assert_eq!(option_count(&result, FacetKind::Status, "hidden"), Some(1));
        assert_eq!(option_count(&result, FacetKind::Status, "visible"), Some(5));

        let statuses: Vec<&str> = facet(&result, FacetKind::Status)
            .iter()
            .map(|option| option.value.as_str())
            .collect();
        assert_eq!(statuses, ["visible", "hidden"]);
        assert_eq!(facet(&result, FacetKind::Source)[0].label, "APT");
        assert!(facet(&result, FacetKind::Source)[0].value == "apt");
    }

    #[test]
    fn combines_facets_with_or_within_and_and_across() {
        let apps = sample();
        let filter = AppFilter::new()
            .with_sources(["flatpak", "local"])
            .with_kinds(["flatpak"]);
        let result = filter_apps(&apps, &[], &filter);

        assert_eq!(
            ids(&result),
            ["org.gimp.GIMP", "org.kde.krita", "org.example.Calculator"]
        );

        // The source facet ignores its own selection but respects kind=flatpak.
        assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(3));
        assert_eq!(option(&result, FacetKind::Source, "local"), Some((0, true)));
        assert_eq!(option_count(&result, FacetKind::Source, "apt"), None);

        // The kind facet ignores kind=flatpak and applies the sources selection.
        assert_eq!(option_count(&result, FacetKind::Kind, "flatpak"), Some(3));
        assert_eq!(option_count(&result, FacetKind::Kind, "native"), Some(1));
    }

    #[test]
    fn facet_counts_ignore_own_selection_but_respect_others() {
        let apps = sample();
        let filter = AppFilter::new()
            .with_sources(["flatpak"])
            .with_statuses([MenuStatus::Visible]);
        let result = filter_apps(&apps, &[], &filter);

        assert_eq!(ids(&result), ["org.gimp.GIMP", "org.kde.krita"]);

        // Source facet ignores the flatpak selection so alternatives keep counts.
        assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(2));
        assert_eq!(option_count(&result, FacetKind::Source, "apt"), Some(2));
        assert_eq!(option_count(&result, FacetKind::Source, "local"), Some(1));

        // Kind facet respects source=flatpak and status=visible.
        assert_eq!(option_count(&result, FacetKind::Kind, "flatpak"), Some(2));
        assert_eq!(option_count(&result, FacetKind::Kind, "native"), None);

        // Status facet respects source=flatpak and shows the hidden flatpak entry.
        assert_eq!(option_count(&result, FacetKind::Status, "visible"), Some(2));
        assert_eq!(option_count(&result, FacetKind::Status, "hidden"), Some(1));
    }

    #[test]
    fn query_narrows_apps_and_facet_counts() {
        let apps = sample();
        let filter = AppFilter::new().with_query("gimp");
        let result = filter_apps(&apps, &[], &filter);

        assert_eq!(ids(&result), ["org.gimp.GIMP"]);
        assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(1));
        assert_eq!(option_count(&result, FacetKind::Source, "apt"), None);
        assert_eq!(option_count(&result, FacetKind::Status, "hidden"), Some(0));
    }

    #[test]
    fn matches_selection_case_insensitively() {
        let apps = sample();
        let filter = AppFilter::new().with_sources([" FLATPAK "]);
        let result = filter_apps(&apps, &[], &filter);

        assert_eq!(result.apps.len(), 3);
        assert!(
            facet(&result, FacetKind::Source)
                .iter()
                .any(|option| option.value == "flatpak" && option.selected)
        );
    }

    #[test]
    fn keeps_selected_values_without_matches() {
        let apps = sample();
        let filter = AppFilter::new().with_sources(["missing"]);
        let result = filter_apps(&apps, &[], &filter);

        assert!(result.apps.is_empty());
        let option = facet(&result, FacetKind::Source)
            .iter()
            .find(|option| option.value == "missing")
            .expect("selected value remains visible");
        assert_eq!(option.count, 0);
        assert!(option.selected);
    }

    #[test]
    fn status_facet_reports_hidden_entries() {
        let apps = sample();
        let filter = AppFilter::new().with_statuses([MenuStatus::Hidden]);
        let result = filter_apps(&apps, &[], &filter);

        assert_eq!(ids(&result), ["org.example.Calculator"]);
        assert_eq!(
            option(&result, FacetKind::Status, "hidden"),
            Some((1, true))
        );
        assert_eq!(
            option(&result, FacetKind::Status, "visible"),
            Some((5, false))
        );
    }

    #[test]
    fn reports_field_rule_and_health_facets() {
        let dir = temp_dir();

        let mut no_display = entry("nodisplay", "No Display", "local", "native");
        no_display.no_display = true;
        no_display.exec = Some("/bin/sh".to_string());
        no_display.path = write_desktop(
            &dir,
            "nodisplay",
            "[Desktop Entry]\nType=Application\nName=No Display\nExec=/bin/sh\nNoDisplay=true\n",
        );

        let mut hidden = entry("hidden", "Hidden Entry", "local", "native");
        hidden.is_hidden = true;
        hidden.exec = Some("/bin/sh".to_string());
        hidden.try_exec = Some("applist-definitely-missing-binary".to_string());
        hidden.path = write_desktop(
            &dir,
            "hidden",
            "[Desktop Entry]\nType=Application\nName=Hidden Entry\nExec=/bin/sh\nHidden=true\n",
        );

        let mut rules = entry("rules", "Rules", "local", "native");
        rules.only_show_in = vec!["GNOME".to_string()];
        rules.not_show_in = vec!["KDE".to_string()];
        rules.try_exec = Some("/bin/sh".to_string());
        rules.exec = Some("/bin/sh".to_string());
        rules.overrides = vec![PathBuf::from("/tmp/rules-override.desktop")];
        rules.path = write_desktop(
            &dir,
            "rules",
            "[Desktop Entry]\nType=Application\nName=Rules\nExec=/bin/sh\nTryExec=/bin/sh\nOnlyShowIn=GNOME;\nNotShowIn=KDE;\n",
        );

        let mut warning = entry("warning", "Warning", "local", "native");
        warning.exec = Some("/bin/sh".to_string());
        warning.path = write_desktop(
            &dir,
            "warning",
            "[Desktop Entry]\nType=Application\nName=Warning\nExec=/bin/sh\n",
        );

        let mut error = entry("error", "Error", "local", "native");
        error.exec = Some("/definitely/missing/applist-binary".to_string());
        error.path = write_desktop(
            &dir,
            "error",
            "[Desktop Entry]\nType=Application\nName=Error\nExec=/definitely/missing/applist-binary\n",
        );

        let apps = vec![no_display, hidden, rules, warning, error];
        let desktops = ["GNOME".to_string()];
        let result = filter_apps(&apps, &desktops, &AppFilter::new());

        assert_eq!(
            option(&result, FacetKind::NoDisplay, "false"),
            Some((4, false))
        );
        assert_eq!(
            option(&result, FacetKind::NoDisplay, "true"),
            Some((1, false))
        );
        assert_eq!(
            option(&result, FacetKind::Hidden, "false"),
            Some((4, false))
        );
        assert_eq!(option(&result, FacetKind::Hidden, "true"), Some((1, false)));
        assert_eq!(
            option(&result, FacetKind::OnlyShowIn, "none"),
            Some((4, false))
        );
        assert_eq!(
            option(&result, FacetKind::OnlyShowIn, "present"),
            Some((1, false))
        );
        assert_eq!(
            option(&result, FacetKind::NotShowIn, "none"),
            Some((4, false))
        );
        assert_eq!(
            option(&result, FacetKind::NotShowIn, "present"),
            Some((1, false))
        );
        assert_eq!(
            option(&result, FacetKind::TryExec, "unset"),
            Some((3, false))
        );
        assert_eq!(
            option(&result, FacetKind::TryExec, "present"),
            Some((1, false))
        );
        assert_eq!(
            option(&result, FacetKind::TryExec, "missing"),
            Some((1, false))
        );
        assert_eq!(
            option(&result, FacetKind::Overrides, "none"),
            Some((4, false))
        );
        assert_eq!(
            option(&result, FacetKind::Overrides, "present"),
            Some((1, false))
        );
        assert_eq!(option(&result, FacetKind::Health, "ok"), Some((2, false)));
        assert_eq!(
            option(&result, FacetKind::Health, "warning"),
            Some((2, false))
        );
        assert_eq!(
            option(&result, FacetKind::Health, "error"),
            Some((1, false))
        );

        let filter = AppFilter::new()
            .with_facet(FacetKind::NoDisplay, ["false"])
            .with_facet(FacetKind::Hidden, ["false"])
            .with_facet(FacetKind::OnlyShowIn, ["present"])
            .with_facet(FacetKind::NotShowIn, ["present"])
            .with_facet(FacetKind::TryExec, ["present"])
            .with_facet(FacetKind::Overrides, ["present"])
            .with_facet(FacetKind::Health, ["warning"]);
        let filtered = filter_apps(&apps, &desktops, &filter);

        assert_eq!(ids(&filtered), ["rules"]);

        // The NoDisplay facet ignores its own selection but honours the others.
        assert_eq!(
            option(&filtered, FacetKind::NoDisplay, "false"),
            Some((1, true))
        );

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn select_replaces_clears_and_deduplicates_values() {
        let mut filter = AppFilter::new();
        filter.select(FacetKind::Kind, [" native ", "NATIVE", "", "flatpak"]);
        assert_eq!(filter.selections(FacetKind::Kind), ["native", "flatpak"]);
        assert!(filter.is_selected(FacetKind::Kind, "Native"));
        assert!(!filter.is_empty());

        filter.clear(FacetKind::Kind);
        assert!(filter.selections(FacetKind::Kind).is_empty());
        assert!(filter.is_empty());
    }

    #[test]
    fn empty_filter_reports_empty_state() {
        assert!(AppFilter::new().is_empty());
        assert!(AppFilter::new().with_query("   ").is_empty());
        assert!(!AppFilter::new().with_kinds(["native"]).is_empty());
    }
}
