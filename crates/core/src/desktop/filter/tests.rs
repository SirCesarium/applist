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
