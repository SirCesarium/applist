use std::path::Path;

use freedesktop_desktop_entry::DesktopEntry as FreedesktopEntry;

use super::source::{PackageManager, Source};

pub(crate) fn exec_program(exec: &str) -> Option<String> {
    let mut entry = FreedesktopEntry::from_appid(String::new());
    entry.add_desktop_entry("Exec".to_string(), exec.to_string());
    let args = entry.parse_exec().ok()?;
    let mut args = args.into_iter();
    let first = args.next()?;

    if first == "env" {
        args.find(|arg| !arg.contains('='))
    } else {
        Some(first)
    }
}

/// Classifies how the application behind a .desktop entry is executed.
pub fn kind_for(path: &Path, exec: Option<&str>, source: Source) -> String {
    let program = exec.and_then(exec_program);
    let lower = program.as_deref().unwrap_or_default().to_lowercase();

    if source == Source::Package(PackageManager::Flatpak) || lower.contains("flatpak") {
        return "flatpak".to_string();
    }

    if source == Source::Package(PackageManager::Snap) || lower.contains("snap") {
        return "snap".to_string();
    }

    if lower.ends_with(".appimage") || exec.is_some_and(|e| e.contains(".AppImage")) {
        return "appimage".to_string();
    }

    if source == Source::Package(PackageManager::Nix) || lower.starts_with("/nix/store") {
        return "nix".to_string();
    }

    if path
        .components()
        .any(|component| component.as_os_str() == "wine")
    {
        return "wine".to_string();
    }

    if source == Source::Local {
        return "local".to_string();
    }

    "native".to_string()
}

/// Humanizes a free-form identifier for display.
#[must_use]
pub fn humanize(value: &str) -> String {
    let cleaned = value.trim().replace(['-', '_'], " ");
    let mut chars = cleaned.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };

    first.to_uppercase().chain(chars).collect()
}

/// Short display label for an application kind.
#[must_use]
pub fn kind_label(kind: &str) -> String {
    match kind.trim().to_ascii_lowercase().as_str() {
        "native" => "Native".to_string(),
        "flatpak" => "Flatpak".to_string(),
        "appimage" => "AppImage".to_string(),
        "snap" => "Snap".to_string(),
        "wine" => "Wine".to_string(),
        "local" => "Local".to_string(),
        "nix" => "Nix".to_string(),
        other => humanize(other),
    }
}

/// Longer description of an application kind for detail views.
#[must_use]
pub fn kind_description(kind: &str) -> String {
    match kind.trim().to_ascii_lowercase().as_str() {
        "native" => "System application".to_string(),
        "flatpak" => "Flatpak application".to_string(),
        "appimage" => "AppImage bundle".to_string(),
        "snap" => "Snap application".to_string(),
        "wine" => "Windows app (Wine)".to_string(),
        "local" => "Local desktop entry".to_string(),
        "nix" => "Nix package".to_string(),
        other => humanize(other),
    }
}
