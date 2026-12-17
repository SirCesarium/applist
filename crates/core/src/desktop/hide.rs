use std::fs;
use std::path::{Path, PathBuf};

use xdg::BaseDirectories;

use super::entry::DesktopEntry;

fn apply_no_display(content: &str, hidden: bool) -> Result<String, String> {
    let value = if hidden { "NoDisplay=true" } else { "NoDisplay=false" };
    let mut output = Vec::new();
    let mut in_desktop_entry = false;
    let mut found_section = false;
    let mut found_key = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_desktop_entry && !found_key {
                output.push(value.to_string());
                found_key = true;
            }

            in_desktop_entry = trimmed == "[Desktop Entry]";
            found_section |= in_desktop_entry;
            output.push(line.to_string());
            continue;
        }

        if in_desktop_entry && trimmed.starts_with("NoDisplay=") {
            output.push(value.to_string());
            found_key = true;
            continue;
        }

        output.push(line.to_string());
    }

    if in_desktop_entry && !found_key {
        output.push(value.to_string());
    }

    if !found_section {
        return Err("missing [Desktop Entry] section".to_string());
    }

    let mut result = output.join("\n");
    if content.ends_with('\n') {
        result.push('\n');
    }

    Ok(result)
}

fn local_apps_dir() -> Result<PathBuf, String> {
    let data_home = BaseDirectories::new()
        .get_data_home()
        .ok_or_else(|| "cannot determine XDG data home".to_string())?;

    Ok(data_home.join("applications"))
}

fn is_local_entry(path: &Path, apps_dir: &Path) -> bool {
    if path.starts_with(apps_dir) {
        return true;
    }

    let canonical_dir = apps_dir.canonicalize().unwrap_or_else(|_| apps_dir.to_path_buf());

    path.starts_with(canonical_dir)
}

fn write_visibility(target: &Path, content: &str, hidden: bool) -> Result<(), String> {
    let updated = apply_no_display(content, hidden)?;

    if updated == content {
        return Ok(());
    }

    fs::write(target, updated).map_err(|error| format!("failed to write {}: {error}", target.display()))
}

fn set_entry_visibility(entry: &DesktopEntry, hidden: bool) -> Result<PathBuf, String> {
    let apps_dir = local_apps_dir()?;

    if is_local_entry(&entry.path, &apps_dir) {
        let content = fs::read_to_string(&entry.path)
            .map_err(|error| format!("failed to read {}: {error}", entry.path.display()))?;
        write_visibility(&entry.path, &content, hidden)?;

        return Ok(entry.path.clone());
    }

    fs::create_dir_all(&apps_dir)
        .map_err(|error| format!("failed to create {}: {error}", apps_dir.display()))?;

    let target = apps_dir.join(format!("{}.desktop", entry.id));
    let content = if target.exists() {
        fs::read_to_string(&target)
            .map_err(|error| format!("failed to read {}: {error}", target.display()))?
    } else {
        fs::read_to_string(&entry.path)
            .map_err(|error| format!("failed to read {}: {error}", entry.path.display()))?
    };
    write_visibility(&target, &content, hidden)?;

    Ok(target)
}

/// Marks a desktop entry as hidden (`NoDisplay=true`).
///
/// User-owned entries are edited in place. System entries get a local override
/// in `$XDG_DATA_HOME/applications/<id>.desktop`, so no root access is needed.
pub fn hide_entry(entry: &DesktopEntry) -> Result<PathBuf, String> {
    set_entry_visibility(entry, true)
}

/// Makes a desktop entry visible again (`NoDisplay=false`).
pub fn show_entry(entry: &DesktopEntry) -> Result<PathBuf, String> {
    set_entry_visibility(entry, false)
}

#[cfg(test)]
mod tests {
    use super::apply_no_display;

    #[test]
    fn replaces_existing_value() {
        let content = "[Desktop Entry]\nType=Application\nNoDisplay=false\nName=Foo\n";

        assert_eq!(
            apply_no_display(content, true).unwrap(),
            "[Desktop Entry]\nType=Application\nNoDisplay=true\nName=Foo\n"
        );
    }

    #[test]
    fn inserts_missing_key_before_next_section() {
        let content = "[Desktop Entry]\nType=Application\nName=Foo\n\n[Desktop Action]\nName=Bar\n";

        assert_eq!(
            apply_no_display(content, true).unwrap(),
            "[Desktop Entry]\nType=Application\nName=Foo\n\nNoDisplay=true\n[Desktop Action]\nName=Bar\n"
        );
    }

    #[test]
    fn clears_existing_value() {
        let content = "[Desktop Entry]\nType=Application\nNoDisplay=true\nName=Foo\n";

        assert_eq!(
            apply_no_display(content, false).unwrap(),
            "[Desktop Entry]\nType=Application\nNoDisplay=false\nName=Foo\n"
        );
    }

    #[test]
    fn rejects_missing_desktop_entry_section() {
        assert!(apply_no_display("[Other]\nName=Foo\n", true).is_err());
    }
}
