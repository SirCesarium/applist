use std::path::Path;

use freedesktop_desktop_entry::DesktopEntry as FreedesktopEntry;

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
pub fn kind_for(path: &Path, exec: Option<&str>, source: &str) -> String {
    let program = exec.and_then(exec_program);
    let lower = program.as_deref().unwrap_or_default().to_lowercase();

    if source == "flatpak" || lower.contains("flatpak") {
        return "flatpak".to_string();
    }

    if source == "snap" || lower.contains("snap") {
        return "snap".to_string();
    }

    if lower.ends_with(".appimage") || exec.is_some_and(|e| e.contains(".AppImage")) {
        return "appimage".to_string();
    }

    if source == "nix" || lower.starts_with("/nix/store") {
        return "nix".to_string();
    }

    if path
        .components()
        .any(|component| component.as_os_str() == "wine")
    {
        return "wine".to_string();
    }

    if source == "local" {
        return "local".to_string();
    }

    "native".to_string()
}
