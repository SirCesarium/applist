use std::path::Path;

fn exec_program(exec: &str) -> &str {
    let mut parts = exec.split_whitespace().peekable();

    while let Some(part) = parts.next() {
        if part == "env" {
            while let Some(next) = parts.peek() {
                if next.contains('=') {
                    parts.next();
                } else {
                    break;
                }
            }
        } else {
            return part.trim_matches('"');
        }
    }

    ""
}

/// Classifies how the application behind a .desktop entry is executed.
pub fn kind_for(path: &Path, exec: Option<&str>, source: &str) -> String {
    let program = exec.map(exec_program).unwrap_or_default();
    let lower = program.to_lowercase();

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
