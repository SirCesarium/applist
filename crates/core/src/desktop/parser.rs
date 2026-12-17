use std::path::Path;

use freedesktop_desktop_entry::{DesktopEntry as FreedesktopEntry, get_languages_from_env};

use super::entry::DesktopEntry;

/// Parses a .desktop file into the applist entry model.
pub fn parse_desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let entry = FreedesktopEntry::from_path(path, None::<&[String]>).ok()?;

    if entry.type_() != Some("Application") {
        return None;
    }

    let locales = get_languages_from_env();
    let name = entry.name(&locales).map(|name| name.into_owned());

    Some(DesktopEntry {
        path: path.to_path_buf(),
        id: entry.id().to_string(),
        name,
        is_hidden: entry.hidden(),
        no_display: entry.no_display(),
        icon: entry.icon().map(str::to_string),
        exec: entry.exec().map(str::to_string),
        try_exec: entry.try_exec().map(str::to_string),
        source: String::new(),
        package_name: None,
        kind: String::new(),
        overrides: Vec::new(),
    })
}
