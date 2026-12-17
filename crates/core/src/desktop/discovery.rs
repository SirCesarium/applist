use std::fs;
use std::path::Path;

use super::entry::DesktopEntry;
use super::parser::parse_desktop_entry;

pub fn applications_in_dir(dir: &Path) -> Vec<DesktopEntry> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "desktop"))
        .filter_map(|p| parse_desktop_entry(&p))
        .filter(|entry| entry.is_application)
        .collect()
}
