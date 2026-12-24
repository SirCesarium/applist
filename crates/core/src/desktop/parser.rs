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

/// Parses a .desktop file into the applist entry model.
#[must_use]
pub fn parse_desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let content = fs::read_to_string(path).ok()?;

    parse_desktop_entry_content(path, &content)
}
