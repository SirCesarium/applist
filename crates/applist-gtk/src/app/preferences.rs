use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use applist_core::desktop::{AppFilter, AppSort, FacetKind, SortKey};
use gtk::glib::timeout_add_local_once;
use serde::{Deserialize, Serialize};

use super::{Scope, State, Ui, default_filter};
use crate::features::applications::SORT_KEYS;
use crate::features::filters::UI_FACETS;

const SAVE_DELAY: Duration = Duration::from_millis(300);
const PREFERENCES_VERSION: u32 = 4;
const SCOPES_VERSION: u32 = 3;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct SavedSort {
    key: String,
    descending: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct SavedScope {
    #[serde(default)]
    sort: Option<SavedSort>,
    #[serde(default)]
    filters: Option<BTreeMap<String, Vec<String>>>,
    #[serde(default = "default_true")]
    filters_enabled: bool,
    #[serde(default)]
    sort_same_as_other: bool,
    #[serde(default)]
    filter_same_as_other: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Preferences {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    show_overrides: bool,
    #[serde(default)]
    show_problems: bool,
    #[serde(default, skip_serializing)]
    show_overrides_tab: bool,
    #[serde(default, skip_serializing)]
    show_problems_tab: bool,
    #[serde(default, skip_serializing)]
    show_overview_issues: bool,
    #[serde(default, skip_serializing)]
    show_overview_problems: bool,
    #[serde(default, skip_serializing)]
    advanced_mode: Option<bool>,
    #[serde(default)]
    applications: Option<SavedScope>,
    #[serde(default)]
    overview: Option<SavedScope>,
    // Single-scope fields written by earlier builds; read-only migration path.
    #[serde(default, skip_serializing)]
    sort: Option<SavedSort>,
    #[serde(default, skip_serializing)]
    filters: Option<BTreeMap<String, Vec<String>>>,
    #[serde(default = "default_true", skip_serializing)]
    filters_enabled: bool,
}

pub(crate) struct LoadedPreferences {
    pub show_overrides: bool,
    pub show_problems: bool,
    pub applications: AppFilter,
    pub overview: AppFilter,
    pub applications_filters_enabled: bool,
    pub overview_filters_enabled: bool,
    pub applications_sort_same: bool,
    pub overview_sort_same: bool,
    pub applications_filter_same: bool,
    pub overview_filter_same: bool,
}

fn default_true() -> bool {
    true
}

fn empty_preferences() -> Preferences {
    Preferences {
        version: PREFERENCES_VERSION,
        show_overrides: false,
        show_problems: false,
        show_overrides_tab: false,
        show_problems_tab: false,
        show_overview_issues: false,
        show_overview_problems: false,
        advanced_mode: None,
        applications: None,
        overview: None,
        sort: None,
        filters: None,
        filters_enabled: true,
    }
}

fn facet_name(kind: FacetKind) -> Option<&'static str> {
    match kind {
        FacetKind::Status => Some("status"),
        FacetKind::Type => Some("type"),
        FacetKind::Health => Some("health"),
        _ => None,
    }
}

fn parse_facet(name: &str) -> Option<FacetKind> {
    match name {
        "status" => Some(FacetKind::Status),
        "type" => Some(FacetKind::Type),
        "health" => Some(FacetKind::Health),
        _ => None,
    }
}

fn config_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })?;

    Some(base.join("applist").join("preferences.json"))
}

fn filter_from_scope(scope: &SavedScope) -> AppFilter {
    let mut filter = default_filter();

    if let Some(saved) = &scope.filters {
        for kind in UI_FACETS {
            filter.clear(kind);
        }

        for (name, values) in saved {
            let Some(kind) = parse_facet(name) else {
                continue;
            };

            filter.select(kind, values.iter().cloned());
        }
    }

    filter
}

fn sort_from_scope(scope: &SavedScope) -> AppSort {
    scope
        .sort
        .as_ref()
        .and_then(|sort| {
            let key = SortKey::from_str(&sort.key).ok()?;

            SORT_KEYS
                .contains(&key)
                .then(|| AppSort::new(key, sort.descending))
        })
        .unwrap_or(AppSort::new(SortKey::Name, false))
}

fn preferences_to_loaded(preferences: &Preferences) -> LoadedPreferences {
    let legacy = SavedScope {
        sort: preferences.sort.clone(),
        filters: preferences.filters.clone(),
        filters_enabled: preferences.filters_enabled,
        sort_same_as_other: false,
        filter_same_as_other: false,
    };
    let legacy_overview = SavedScope {
        sort: preferences.sort.clone(),
        filters: None,
        filters_enabled: true,
        sort_same_as_other: true,
        filter_same_as_other: true,
    };
    let applications = preferences.applications.as_ref().unwrap_or(&legacy);
    let overview = preferences.overview.as_ref().unwrap_or(&legacy_overview);

    let mut applications_filter = filter_from_scope(applications);
    applications_filter.set_sort(Some(sort_from_scope(applications)));
    let mut overview_filter = filter_from_scope(overview);
    overview_filter.set_sort(Some(sort_from_scope(overview)));

    let mut overview_sort_same = overview.sort_same_as_other;
    let mut overview_filter_same = overview.filter_same_as_other;

    // Files written before the combined Overview switch stored Overview as
    // custom even when it copied Applications. Treat an untouched Overview as
    // following Applications.
    if preferences.version < SCOPES_VERSION
        && preferences.overview.is_some()
        && sort_from_scope(applications) == sort_from_scope(overview)
        && applications_filter.same_selection(&overview_filter)
        && applications.filters_enabled == overview.filters_enabled
    {
        overview_sort_same = true;
        overview_filter_same = true;
    }

    let overview_same = overview_sort_same && overview_filter_same;
    overview_sort_same = overview_same;
    overview_filter_same = overview_same;

    let (show_overrides, show_problems) = match preferences.version {
        0..=2 => {
            let legacy = preferences.advanced_mode.unwrap_or(false);

            (legacy, legacy)
        }
        3 => (
            preferences.show_overrides_tab,
            preferences.show_problems_tab
                || preferences.show_overview_issues
                || preferences.show_overview_problems,
        ),
        _ => (preferences.show_overrides, preferences.show_problems),
    };

    LoadedPreferences {
        show_overrides,
        show_problems,
        applications: applications_filter,
        overview: overview_filter,
        applications_filters_enabled: applications.filters_enabled,
        overview_filters_enabled: true,
        applications_sort_same: false,
        overview_sort_same,
        applications_filter_same: false,
        overview_filter_same,
    }
}

/// Loads the persisted preferences, falling back to defaults on any read error.
pub(crate) fn load() -> LoadedPreferences {
    let Some(path) = config_path() else {
        return preferences_to_loaded(&empty_preferences());
    };
    let Ok(bytes) = fs::read(path) else {
        return preferences_to_loaded(&empty_preferences());
    };
    let Ok(preferences) = serde_json::from_slice::<Preferences>(&bytes) else {
        return preferences_to_loaded(&empty_preferences());
    };

    preferences_to_loaded(&preferences)
}

fn scope_from_state(state: &State, scope: Scope) -> SavedScope {
    let filter = state.own_filter(scope);
    let filters = UI_FACETS
        .into_iter()
        .filter_map(|kind| {
            let values = filter.selections(kind);

            if values.is_empty() {
                return None;
            }

            Some((facet_name(kind)?.to_string(), values.to_vec()))
        })
        .collect();
    let sort = state.own_sort(scope);

    SavedScope {
        sort: Some(SavedSort {
            key: sort.key.as_str().to_string(),
            descending: sort.descending,
        }),
        filters: Some(filters),
        filters_enabled: state.own_filters_enabled(scope),
        sort_same_as_other: state.follows_other_sort(scope),
        filter_same_as_other: state.follows_other_filter(scope),
    }
}

fn preferences_from_state(state: &State) -> Preferences {
    let mut applications = scope_from_state(state, Scope::Applications);
    applications.sort_same_as_other = false;
    applications.filter_same_as_other = false;

    let mut overview = scope_from_state(state, Scope::Overview);
    let overview_same =
        state.follows_other_sort(Scope::Overview) && state.follows_other_filter(Scope::Overview);

    overview.sort_same_as_other = overview_same;
    overview.filter_same_as_other = overview_same;
    overview.filters_enabled = true;

    Preferences {
        version: PREFERENCES_VERSION,
        show_overrides: state.show_overrides,
        show_problems: state.show_problems,
        show_overrides_tab: false,
        show_problems_tab: false,
        show_overview_issues: false,
        show_overview_problems: false,
        advanced_mode: None,
        applications: Some(applications),
        overview: Some(overview),
        sort: None,
        filters: None,
        filters_enabled: true,
    }
}

fn write_preferences(preferences: &Preferences) {
    let Some(path) = config_path() else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };

    if fs::create_dir_all(parent).is_err() {
        return;
    }

    let Ok(bytes) = serde_json::to_vec_pretty(preferences) else {
        return;
    };

    let temp = parent.join("preferences.json.tmp");

    if fs::write(&temp, bytes).is_ok() {
        let _ = fs::rename(temp, path);
    }
}

/// Saves the current preferences after a short debounce.
pub(crate) fn save_soon(ui: &Ui) {
    let (generation, preferences) = {
        let mut state = ui.state.borrow_mut();

        state.preferences_generation = state.preferences_generation.wrapping_add(1);
        (state.preferences_generation, preferences_from_state(&state))
    };
    let ui_later = ui.clone();

    timeout_add_local_once(SAVE_DELAY, move || {
        let current = ui_later.state.borrow().preferences_generation;

        if current == generation {
            write_preferences(&preferences);
        }
    });
}

#[cfg(test)]
mod tests {
    use applist_core::desktop::{FacetKind, SortKey};

    use super::{Preferences, empty_preferences, preferences_to_loaded};

    #[test]
    fn defaults_to_name_and_visible_status() {
        let preferences: Preferences = serde_json::from_str("{}").unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(!loaded.show_overrides);
        assert!(!loaded.show_problems);
        assert!(loaded.applications_filters_enabled);
        assert_eq!(loaded.applications.sort().unwrap().key, SortKey::Name);
        assert!(!loaded.applications.sort().unwrap().descending);
        assert_eq!(loaded.overview.sort().unwrap().key, SortKey::Name);
        assert_eq!(
            loaded.applications.selections(FacetKind::Status),
            ["visible"]
        );
        assert_eq!(loaded.overview.selections(FacetKind::Status), ["visible"]);
        assert!(!loaded.applications_sort_same);
        assert!(loaded.overview_sort_same);
        assert!(loaded.overview_filter_same);
    }

    #[test]
    fn migrates_legacy_single_scope_file() {
        let json = r#"{
            "sort": {"key": "size", "descending": true},
            "filters": {"status": ["visible"], "health": ["error"]},
            "filters_enabled": false
        }"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert_eq!(loaded.applications.sort().unwrap().key, SortKey::Size);
        assert!(loaded.applications.sort().unwrap().descending);
        assert_eq!(loaded.overview.sort().unwrap().key, SortKey::Size);
        assert_eq!(loaded.applications.selections(FacetKind::Health), ["error"]);
        assert_eq!(
            loaded.applications.selections(FacetKind::Status),
            ["visible"]
        );
        assert!(!loaded.applications_filters_enabled);
        assert_eq!(loaded.overview.selections(FacetKind::Status), ["visible"]);
        assert!(loaded.overview_sort_same);
        assert!(loaded.overview_filter_same);
    }

    #[test]
    fn migrates_legacy_advanced_mode_to_settings() {
        let json = r#"{"advanced_mode": true}"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(loaded.show_overrides);
        assert!(loaded.show_problems);
    }

    #[test]
    fn collapses_previous_visibility_flags_into_problems() {
        let json = r#"{
            "version": 3,
            "show_overrides_tab": true,
            "show_problems_tab": false,
            "show_overview_issues": true,
            "show_overview_problems": false
        }"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(loaded.show_overrides);
        assert!(loaded.show_problems);
    }

    #[test]
    fn keeps_cleared_filters_cleared() {
        let json = r#"{
            "version": 3,
            "applications": {
                "sort": {"key": "name", "descending": false},
                "filters": {},
                "filters_enabled": true
            }
        }"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(loaded.applications.selections(FacetKind::Status).is_empty());
    }

    #[test]
    fn overview_follows_only_when_both_settings_are_linked() {
        let json = r#"{
            "version": 3,
            "overview": {
                "sort_same_as_other": true,
                "filter_same_as_other": false
            }
        }"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(!loaded.overview_sort_same);
        assert!(!loaded.overview_filter_same);
    }

    #[test]
    fn roundtrips_scopes_and_settings() {
        let json = r#"{
            "version": 4,
            "show_overrides": true,
            "show_problems": false,
            "applications": {
                "sort": {"key": "size", "descending": true},
                "filters": {"status": ["visible"], "health": ["error", "warning"]},
                "filters_enabled": false
            },
            "overview": {
                "sort": {"key": "health", "descending": false},
                "filters": {"type": ["Application"]},
                "filters_enabled": true,
                "sort_same_as_other": false,
                "filter_same_as_other": false
            }
        }"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(loaded.show_overrides);
        assert!(!loaded.show_problems);
        assert!(!loaded.applications_sort_same);
        assert!(!loaded.overview_sort_same);
        assert_eq!(loaded.applications.sort().unwrap().key, SortKey::Size);
        assert_eq!(
            loaded.applications.selections(FacetKind::Health),
            ["error", "warning"]
        );
        assert_eq!(loaded.overview.sort().unwrap().key, SortKey::Health);
        assert_eq!(loaded.overview.selections(FacetKind::Type), ["Application"]);
        assert!(!loaded.applications_filters_enabled);

        let serialized = serde_json::to_string(&preferences).unwrap();
        let restored: Preferences = serde_json::from_str(&serialized).unwrap();
        let restored = preferences_to_loaded(&restored);

        assert!(restored.show_overrides);
        assert!(!restored.show_problems);
        assert!(!restored.overview_sort_same);
        assert_eq!(
            restored.overview.selections(FacetKind::Type),
            ["Application"]
        );
    }

    #[test]
    fn migrates_previous_two_scope_defaults_to_following_applications() {
        let json = r#"{
            "advanced_mode": false,
            "applications": {
                "sort": {"key": "size", "descending": true},
                "filters": {"status": ["visible"]},
                "filters_enabled": true
            },
            "overview": {
                "sort": {"key": "size", "descending": true},
                "filters": {"status": ["visible"]},
                "filters_enabled": true
            }
        }"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let loaded = preferences_to_loaded(&preferences);

        assert!(!loaded.applications_sort_same);
        assert!(loaded.overview_sort_same);
        assert!(!loaded.applications_filter_same);
        assert!(loaded.overview_filter_same);
    }

    #[test]
    fn writes_legacy_fields_as_absent() {
        let serialized = serde_json::to_string(&empty_preferences()).unwrap();

        assert!(!serialized.contains("\"sort\""));
        assert!(!serialized.contains("\"filters\""));
        assert!(!serialized.contains("\"filters_enabled\""));
        assert!(!serialized.contains("\"advanced_mode\""));
        assert!(!serialized.contains("\"show_overrides_tab\""));
        assert!(!serialized.contains("\"show_problems_tab\""));
        assert!(!serialized.contains("\"show_overview_issues\""));
        assert!(!serialized.contains("\"show_overview_problems\""));
        assert!(serialized.contains("\"version\":4"));
    }
}
