#![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    AppFilter, FacetKind, FacetOption, FilterIndex, FilterResult, Health, MenuStatus, SortKey,
    filter_apps,
};
use crate::desktop::DesktopEntry;

fn entry(id: &str, name: &str, source: &str, kind: &str) -> DesktopEntry {
    DesktopEntry {
        path: PathBuf::from(format!("/tmp/{id}.desktop")),
        id: id.to_string(),
        name: Some(name.to_string()),
        generic_name: None,
        comment: None,
        categories: Vec::new(),
        keywords: Vec::new(),
        is_hidden: false,
        no_display: false,
        only_show_in: Vec::new(),
        not_show_in: Vec::new(),
        icon: None,
        exec: None,
        try_exec: None,
        source: source.parse().unwrap(),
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
    assert_eq!(facet(&result, FacetKind::Source)[0].value, "apt");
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

    // Counts reflect the other active facets.
    assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(3));
    assert_eq!(option(&result, FacetKind::Source, "local"), Some((0, true)));
    assert_eq!(option_count(&result, FacetKind::Source, "apt"), None);
    assert_eq!(option_count(&result, FacetKind::Kind, "flatpak"), Some(3));
    assert_eq!(option_count(&result, FacetKind::Kind, "native"), Some(1));
}

#[test]
fn facet_counts_reflect_other_selections() {
    let apps = sample();
    let filter = AppFilter::new()
        .with_sources(["flatpak"])
        .with_statuses([MenuStatus::Visible]);
    let result = filter_apps(&apps, &[], &filter);

    assert_eq!(ids(&result), ["org.gimp.GIMP", "org.kde.krita"]);

    assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(2));
    assert_eq!(option_count(&result, FacetKind::Source, "apt"), Some(2));
    assert_eq!(option_count(&result, FacetKind::Source, "local"), Some(1));
    assert_eq!(option_count(&result, FacetKind::Kind, "flatpak"), Some(2));
    assert_eq!(option_count(&result, FacetKind::Kind, "native"), None);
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

    // Fixed-option facets keep their options with counts from the other facets.
    assert_eq!(
        option(&filtered, FacetKind::NoDisplay, "false"),
        Some((1, true))
    );
    assert_eq!(
        option(&filtered, FacetKind::NoDisplay, "true"),
        Some((0, false))
    );

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn type_facet_merges_source_and_kind_without_duplicates() {
    let apps = sample();
    let result = filter_apps(&apps, &[], &AppFilter::new());

    assert_eq!(option_count(&result, FacetKind::Type, "flatpak"), Some(3));
    assert_eq!(option_count(&result, FacetKind::Type, "apt"), Some(2));
    assert_eq!(option_count(&result, FacetKind::Type, "local"), Some(1));

    let values: Vec<&str> = facet(&result, FacetKind::Type)
        .iter()
        .map(|option| option.value.as_str())
        .collect();
    let labels: Vec<&str> = facet(&result, FacetKind::Type)
        .iter()
        .map(|option| option.label.as_str())
        .collect();
    assert_eq!(values, ["apt", "flatpak", "local"]);
    assert_eq!(labels, ["APT", "Flatpak", "Local"]);

    let filter = AppFilter::new().with_facet(FacetKind::Type, ["flatpak"]);
    let filtered = filter_apps(&apps, &[], &filter);
    assert_eq!(filtered.apps.len(), 3);
}

#[test]
fn type_facet_prefers_appimage_and_wine_formats() {
    let apps = vec![
        entry("image", "Image", "local", "appimage"),
        entry("wine", "Wine", "local", "wine"),
        entry("flatpak", "Flatpak", "flatpak", "flatpak"),
        entry("system", "System", "pacman", "native"),
    ];
    let result = filter_apps(&apps, &[], &AppFilter::new());

    let values: Vec<&str> = facet(&result, FacetKind::Type)
        .iter()
        .map(|option| option.value.as_str())
        .collect();
    assert_eq!(values, ["appimage", "flatpak", "pacman", "wine"]);
}

#[test]
fn select_replaces_clears_and_deduplicates_values() {
    let mut filter = AppFilter::new();
    filter.select(FacetKind::Kind, [" native ", "NATIVE", "", "flatpak"]);
    assert_eq!(filter.selections(FacetKind::Kind), ["native", "flatpak"]);
    assert!(filter.is_selected(FacetKind::Kind, "Native"));
    assert!(!filter.is_empty());

    filter.clear(FacetKind::Kind);
    assert_eq!(filter.selections(FacetKind::Kind).len(), 0);
    assert!(filter.is_empty());
}

#[test]
fn empty_filter_reports_empty_state() {
    assert!(AppFilter::new().is_empty());
    assert!(AppFilter::new().with_query("   ").is_empty());
    assert!(!AppFilter::new().with_kinds(["native"]).is_empty());
}

#[test]
fn filter_index_uses_supplied_health_without_diagnostics() {
    let apps = vec![
        entry("healthy", "Healthy", "apt", "native"),
        entry("warning", "Warning", "apt", "native"),
        entry("broken", "Broken", "apt", "native"),
    ];
    let health = [Health::Ok, Health::Warning, Health::Error];
    let index = FilterIndex::new(&apps, &[], &health);

    let filter = AppFilter::new().with_facet(FacetKind::Health, ["warning"]);
    let (indices, facets) = index.indices_and_facets(&filter, &[FacetKind::Health]);

    assert_eq!(indices, [1]);
    assert_eq!(facets[0].options[1].count, 1);
    assert!(facets[0].options[1].selected);
}

#[test]
fn sorts_by_text_keys_in_both_directions() {
    let mut nameless = entry("zeta", "Zeta", "apt", "native");
    nameless.name = None;

    let apps = vec![
        entry("vim", "Vim", "apt", "native"),
        nameless,
        entry("org.gimp.GIMP", "gimp", "flatpak", "flatpak"),
        entry("firefox", "Firefox", "pacman", "native"),
    ];

    let by_name = filter_apps(
        &apps,
        &[],
        &AppFilter::new().with_sort(SortKey::Name, false),
    );
    assert_eq!(ids(&by_name), ["firefox", "org.gimp.GIMP", "vim", "zeta"]);

    let descending = AppFilter::new().with_sort(SortKey::Name, true);
    let by_name_desc = filter_apps(&apps, &[], &descending);
    assert_eq!(
        ids(&by_name_desc),
        ["vim", "org.gimp.GIMP", "firefox", "zeta"]
    );

    let by_id = filter_apps(&apps, &[], &AppFilter::new().with_sort(SortKey::Id, false));
    assert_eq!(ids(&by_id), ["firefox", "org.gimp.GIMP", "vim", "zeta"]);

    let by_source = filter_apps(
        &apps,
        &[],
        &AppFilter::new().with_sort(SortKey::Source, false),
    );
    assert_eq!(ids(&by_source), ["vim", "zeta", "org.gimp.GIMP", "firefox"]);

    let by_kind = filter_apps(
        &apps,
        &[],
        &AppFilter::new().with_sort(SortKey::Kind, false),
    );
    assert_eq!(ids(&by_kind), ["org.gimp.GIMP", "firefox", "vim", "zeta"]);
}

#[test]
fn sorts_by_status_health_and_derived_type() {
    let mut hidden = entry("a", "Alpha", "apt", "native");
    hidden.is_hidden = true;

    let apps = vec![
        entry("b", "Beta", "flatpak", "flatpak"),
        hidden,
        entry("c", "Gamma", "local", "appimage"),
        entry("d", "Delta", "apt", "native"),
    ];
    let health = [Health::Ok, Health::Error, Health::Warning, Health::Ok];
    let index = FilterIndex::new(&apps, &[], &health);

    let by_status = index.filter(&AppFilter::new().with_sort(SortKey::Status, false));
    assert_eq!(ids(&by_status), ["b", "c", "d", "a"]);

    let status_desc = AppFilter::new().with_sort(SortKey::Status, true);
    let by_status_desc = index.filter(&status_desc);
    assert_eq!(ids(&by_status_desc), ["a", "b", "c", "d"]);

    let by_health = index.filter(&AppFilter::new().with_sort(SortKey::Health, false));
    assert_eq!(ids(&by_health), ["b", "d", "c", "a"]);

    let health_desc = AppFilter::new().with_sort(SortKey::Health, true);
    let by_health_desc = index.filter(&health_desc);
    assert_eq!(ids(&by_health_desc), ["a", "c", "b", "d"]);

    let by_type = index.filter(&AppFilter::new().with_sort(SortKey::Type, false));
    assert_eq!(ids(&by_type), ["c", "a", "d", "b"]);

    let type_desc = AppFilter::new().with_sort(SortKey::Type, true);
    let by_type_desc = index.filter(&type_desc);
    assert_eq!(ids(&by_type_desc), ["b", "a", "d", "c"]);
}

#[test]
fn sorts_by_size_keeping_missing_values_last() {
    let apps = vec![
        entry("small", "Small", "apt", "native"),
        entry("unknown", "Unknown", "snap", "snap"),
        entry("large", "Large", "pacman", "native"),
        entry("medium", "Medium", "flatpak", "flatpak"),
    ];
    let health = vec![Health::Ok; apps.len()];
    let sizes = [
        ("small".to_string(), 10),
        ("large".to_string(), 300),
        ("medium".to_string(), 100),
    ]
    .into_iter()
    .collect();
    let index = FilterIndex::new(&apps, &[], &health).with_sizes(&sizes);

    let ascending = index.filter(&AppFilter::new().with_sort(SortKey::Size, false));
    assert_eq!(ids(&ascending), ["small", "medium", "large", "unknown"]);

    let descending = index.filter(&AppFilter::new().with_sort(SortKey::Size, true));
    assert_eq!(ids(&descending), ["large", "medium", "small", "unknown"]);
}

#[test]
fn sorting_preserves_facet_counts_and_selection_equality() {
    let apps = sample();
    let filter = AppFilter::new()
        .with_sources(["flatpak"])
        .with_sort(SortKey::Name, true);
    let result = filter_apps(&apps, &[], &filter);

    assert_eq!(
        ids(&result),
        ["org.kde.krita", "org.gimp.GIMP", "org.example.Calculator"]
    );
    assert_eq!(option_count(&result, FacetKind::Source, "flatpak"), Some(3));
    assert_eq!(option_count(&result, FacetKind::Source, "apt"), Some(2));

    let plain = AppFilter::new().with_sources(["flatpak"]);
    assert!(plain.same_selection(&filter));
    assert!(!plain.same_selection(&AppFilter::new()));
    assert!(!filter.is_empty());
}

#[test]
fn filter_index_handles_thousands_of_entries() {
    let apps: Vec<DesktopEntry> = (0..3000)
        .map(|index| {
            let source = if index % 3 == 0 { "flatpak" } else { "apt" };
            let kind = if source == "flatpak" {
                "flatpak"
            } else {
                "native"
            };

            entry(
                &format!("app{index}"),
                &format!("Application {index}"),
                source,
                kind,
            )
        })
        .collect();
    let health = vec![Health::Ok; apps.len()];
    let index = FilterIndex::new(&apps, &[], &health);

    let expected: Vec<usize> = (0..3000).step_by(3).collect();

    for _ in 0..25 {
        let filter = AppFilter::new().with_facet(FacetKind::Type, ["flatpak"]);
        let (indices, facets) = index.indices_and_facets(&filter, &[FacetKind::Type]);

        let flatpak = facets[0]
            .options
            .iter()
            .find(|option| option.value == "flatpak")
            .expect("flatpak option");

        assert_eq!(indices, expected);
        assert_eq!(flatpak.count, expected.len());
    }
}
