use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use freedesktop_desktop_entry::{DesktopEntry as FreedesktopEntry, get_languages_from_env};

use super::entry::DesktopEntry;
use super::source::Source;

fn locales() -> &'static [String] {
    static LOCALES: OnceLock<Vec<String>> = OnceLock::new();

    LOCALES.get_or_init(get_languages_from_env)
}

fn split_list(values: Option<Vec<&str>>) -> Vec<String> {
    values
        .unwrap_or_default()
        .into_iter()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parses a .desktop file from text that was already read from disk.
pub fn parse_desktop_entry_content(path: &Path, content: &str) -> Option<DesktopEntry> {
    let entry = FreedesktopEntry::from_str(path, content, Some(locales())).ok()?;

    if entry.type_() != Some("Application") {
        return None;
    }

    let locales = locales();
    let name = entry.name(locales).map(std::borrow::Cow::into_owned);
    let generic_name = entry
        .generic_name(locales)
        .map(std::borrow::Cow::into_owned);
    let comment = entry.comment(locales).map(std::borrow::Cow::into_owned);
    let categories = split_list(entry.categories());
    let keywords = entry
        .keywords(locales)
        .unwrap_or_default()
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect();

    Some(DesktopEntry {
        path: path.to_path_buf(),
        id: entry.id().to_string(),
        name,
        generic_name,
        comment,
        categories,
        keywords,
        is_hidden: entry.hidden(),
        no_display: entry.no_display(),
        only_show_in: split_list(entry.only_show_in()),
        not_show_in: split_list(entry.not_show_in()),
        icon: entry.icon().map(str::to_string),
        exec: entry.exec().map(str::to_string),
        try_exec: entry.try_exec().map(str::to_string),
        source: Source::Unknown,
        package_name: None,
        kind: String::new(),
        overrides: Vec::new(),
    })
}

/// Reads a key from the `[Desktop Entry]` group of a .desktop file.
///
/// Action groups are ignored. Returns `None` when the key is missing, empty, or
/// repeated with conflicting values.
#[must_use]
pub fn desktop_entry_key(content: &str, key: &str) -> Option<String> {
    let mut group = "";
    let mut value: Option<&str> = None;

    for raw in content.lines() {
        let line = raw.trim();

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            group = name;
            continue;
        }

        if group != "Desktop Entry" {
            continue;
        }

        let Some((name, raw_value)) = line.split_once('=') else {
            continue;
        };

        if name.trim() != key {
            continue;
        }

        let candidate = raw_value.trim();

        match value {
            None => value = Some(candidate),
            Some(previous) if previous == candidate => {}
            Some(_) => return None,
        }
    }

    value.filter(|value| !value.is_empty()).map(str::to_string)
}

/// Parses a .desktop file into the applist entry model.
#[must_use]
pub fn parse_desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let content = fs::read_to_string(path).ok()?;

    parse_desktop_entry_content(path, &content)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use super::desktop_entry_key;

    #[test]
    fn reads_extension_keys_only_from_desktop_entry_group() {
        let snap = include_str!("../../tests/fixtures/desktop_snap.desktop");
        let flatpak = include_str!("../../tests/fixtures/desktop_flatpak.desktop");

        assert_eq!(
            desktop_entry_key(snap, "X-SnapInstanceName").as_deref(),
            Some("steam_beta")
        );
        assert_eq!(
            desktop_entry_key(snap, "X-SnapAppName").as_deref(),
            Some("steam")
        );
        assert_eq!(
            desktop_entry_key(flatpak, "X-Flatpak").as_deref(),
            Some("org.vinegarhq.Sober")
        );
        assert_eq!(desktop_entry_key(snap, "X-Flatpak"), None);
    }

    #[test]
    fn rejects_conflicting_duplicate_keys() {
        let content = "[Desktop Entry]\nX-Flatpak=org.example.One\nX-Flatpak=org.example.Two\n";

        assert_eq!(desktop_entry_key(content, "X-Flatpak"), None);
    }
}
