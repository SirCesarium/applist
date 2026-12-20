use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use super::discovery::data_home;
use super::entry::DesktopEntry;

pub(crate) const APPLIST_KEY: &str = "X-APPLIST";
pub(crate) const PREV_NODISPLAY_KEY: &str = "X-APPLIST-PREV-NODISPLAY";
pub(crate) const OVERRIDE_KEY: &str = "X-APPLIST-OVERRIDE";
const NODISPLAY_KEY: &str = "NoDisplay";

/// Errors produced while changing or restoring desktop entry visibility.
#[derive(Debug, Error)]
pub enum VisibilityError {
    #[error("cannot determine XDG data home")]
    DataHome,
    #[error("missing [Desktop Entry] section")]
    MissingSection,
    #[error("failed to read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to write {}: {source}", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to remove {}: {source}", path.display())]
    Remove {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to create {}: {source}", path.display())]
    Create {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

pub(crate) fn read_file(path: &Path) -> Result<String, VisibilityError> {
    fs::read_to_string(path).map_err(|source| VisibilityError::Read {
        path: path.to_path_buf(),
        source,
    })
}

/// Writes a file through a synced temporary file and an atomic rename.
///
/// A power loss either leaves the previous file intact or the complete new one,
/// never a half-written `.desktop` entry.
pub(crate) fn write_file(path: &Path, content: &str) -> Result<(), VisibilityError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let temp = parent.join(format!(
        ".{}.{}.{nanos}.tmp",
        name.as_deref().unwrap_or("applist"),
        std::process::id()
    ));

    let result = (|| -> io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;

        if let Ok(metadata) = fs::metadata(path) {
            let _ = fs::set_permissions(&temp, metadata.permissions());
        }

        fs::rename(&temp, path)?;

        // Best effort: make the directory entry durable as well.
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }

        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }

    result.map_err(|source| VisibilityError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Desired visibility for an application entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Hidden,
    Visible,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Hidden => "hidden",
            Visibility::Visible => "visible",
        }
    }
}

/// What applist actually did to satisfy a visibility request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibilityAction {
    NoChange,
    EditedInPlace,
    OverrideCreated,
    OverrideEdited,
    OverrideRemoved,
}

/// Result of a visibility change, including the affected files.
#[derive(Debug, Clone)]
pub struct VisibilityOutcome {
    pub id: String,
    pub path: PathBuf,
    pub action: VisibilityAction,
    pub visibility: Visibility,
    pub shadows: Option<PathBuf>,
}

pub(crate) fn local_apps_dir() -> Result<PathBuf, VisibilityError> {
    let data_home = data_home().ok_or(VisibilityError::DataHome)?;

    Ok(data_home.join("applications"))
}

pub(crate) fn is_local_entry(path: &Path, apps_dir: &Path) -> bool {
    if path.starts_with(apps_dir) {
        return true;
    }

    let canonical_dir = apps_dir
        .canonicalize()
        .unwrap_or_else(|_| apps_dir.to_path_buf());

    path.starts_with(canonical_dir)
}

fn is_override_file(content: &str) -> bool {
    entry_key(content, OVERRIDE_KEY).as_deref() == Some("1")
}

/// Reads a key from the `[Desktop Entry]` section.
pub(crate) fn entry_key(content: &str, key: &str) -> Option<String> {
    let mut in_desktop_entry = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            continue;
        }

        if !in_desktop_entry {
            continue;
        }

        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == key {
                return Some(value.trim().to_string());
            }
        }
    }

    None
}

fn rewrite_with_newline(content: &str, lines: Vec<String>) -> String {
    let mut result = lines.join("\n");

    if content.ends_with('\n') {
        result.push('\n');
    }

    result
}

/// Sets or updates a key in the `[Desktop Entry]` section.
pub(crate) fn set_entry_key(
    content: &str,
    key: &str,
    value: &str,
) -> Result<String, VisibilityError> {
    let mut output = Vec::new();
    let mut in_desktop_entry = false;
    let mut found_section = false;
    let mut found_key = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            found_section |= in_desktop_entry;
            output.push(line.to_string());
            continue;
        }

        if in_desktop_entry {
            if let Some((name, _)) = trimmed.split_once('=') {
                if name.trim() == key {
                    if !found_key {
                        output.push(format!("{key}={value}"));
                        found_key = true;
                    }

                    continue;
                }
            }
        }

        output.push(line.to_string());
    }

    if !found_section {
        return Err(VisibilityError::MissingSection);
    }

    if !found_key {
        if let Some(position) = output
            .iter()
            .position(|line| line.trim() == "[Desktop Entry]")
        {
            output.insert(position + 1, format!("{key}={value}"));
        }
    }

    Ok(rewrite_with_newline(content, output))
}

/// Removes every occurrence of a key from the `[Desktop Entry]` section.
pub(crate) fn remove_entry_key(content: &str, key: &str) -> Result<String, VisibilityError> {
    let mut output = Vec::new();
    let mut in_desktop_entry = false;
    let mut found_section = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            found_section |= in_desktop_entry;
            output.push(line.to_string());
            continue;
        }

        if in_desktop_entry {
            if let Some((name, _)) = trimmed.split_once('=') {
                if name.trim() == key {
                    continue;
                }
            }
        }

        output.push(line.to_string());
    }

    if !found_section {
        return Err(VisibilityError::MissingSection);
    }

    Ok(rewrite_with_newline(content, output))
}

fn set_no_display(content: &str, hidden: bool) -> Result<String, VisibilityError> {
    let value = if hidden { "true" } else { "false" };

    set_entry_key(content, NODISPLAY_KEY, value)
}

pub(crate) fn restore_no_display(content: &str, previous: &str) -> Result<String, VisibilityError> {
    match previous {
        "true" => set_entry_key(content, NODISPLAY_KEY, "true"),
        "false" => set_entry_key(content, NODISPLAY_KEY, "false"),
        _ => remove_entry_key(content, NODISPLAY_KEY),
    }
}

fn original_no_display_value(content: &str) -> &'static str {
    match entry_key(content, NODISPLAY_KEY).as_deref() {
        Some("true") => "true",
        Some("false") => "false",
        _ => "unset",
    }
}

fn effective_no_display(content: &str) -> bool {
    entry_key(content, NODISPLAY_KEY).as_deref() == Some("true")
}

fn write_if_changed(path: &Path, content: &str) -> Result<bool, VisibilityError> {
    let current = read_file(path)?;

    if current == content {
        return Ok(false);
    }

    write_file(path, content)?;

    Ok(true)
}

fn mark_in_place(content: &str, visibility: Visibility) -> Result<String, VisibilityError> {
    let previous = entry_key(content, PREV_NODISPLAY_KEY)
        .unwrap_or_else(|| original_no_display_value(content).to_string());
    let content = set_entry_key(content, PREV_NODISPLAY_KEY, &previous)?;
    let content = set_entry_key(&content, APPLIST_KEY, visibility.as_str())?;

    set_no_display(&content, visibility == Visibility::Hidden)
}

fn clear_in_place_marks(content: &str, restore_previous: bool) -> Result<String, VisibilityError> {
    let content = if restore_previous {
        let previous =
            entry_key(content, PREV_NODISPLAY_KEY).unwrap_or_else(|| "unset".to_string());

        restore_no_display(content, &previous)?
    } else {
        content.to_string()
    };
    let content = remove_entry_key(&content, APPLIST_KEY)?;
    let content = remove_entry_key(&content, PREV_NODISPLAY_KEY)?;
    let content = remove_entry_key(&content, OVERRIDE_KEY)?;

    Ok(content)
}

fn set_in_place_visibility(
    id: &str,
    path: &Path,
    visibility: Visibility,
) -> Result<VisibilityOutcome, VisibilityError> {
    let content = read_file(path)?;
    let managed = entry_key(&content, APPLIST_KEY).is_some();
    let previously_hidden = effective_no_display(&content);
    let desired_hidden = visibility == Visibility::Hidden;

    if !managed && previously_hidden == desired_hidden {
        return Ok(VisibilityOutcome {
            id: id.to_string(),
            path: path.to_path_buf(),
            action: VisibilityAction::NoChange,
            visibility,
            shadows: None,
        });
    }

    let updated = if visibility == Visibility::Visible && managed {
        let previous =
            entry_key(&content, PREV_NODISPLAY_KEY).unwrap_or_else(|| "unset".to_string());
        let original_hidden = previous == "true";

        if original_hidden {
            mark_in_place(&content, visibility)?
        } else {
            clear_in_place_marks(&content, true)?
        }
    } else {
        mark_in_place(&content, visibility)?
    };

    let changed = write_if_changed(path, &updated)?;

    Ok(VisibilityOutcome {
        id: id.to_string(),
        path: path.to_path_buf(),
        action: if changed {
            VisibilityAction::EditedInPlace
        } else {
            VisibilityAction::NoChange
        },
        visibility,
        shadows: None,
    })
}

fn set_generated_override_visibility(
    id: &str,
    path: &Path,
    visibility: Visibility,
    shadows: Option<PathBuf>,
) -> Result<VisibilityOutcome, VisibilityError> {
    let content = read_file(path)?;

    if visibility == Visibility::Visible {
        let original_visible = shadows
            .as_deref()
            .and_then(|shadow| fs::read_to_string(shadow).ok())
            .is_some_and(|shadow_content| !effective_no_display(&shadow_content));

        if original_visible {
            fs::remove_file(path).map_err(|source| VisibilityError::Remove {
                path: path.to_path_buf(),
                source,
            })?;

            return Ok(VisibilityOutcome {
                id: id.to_string(),
                path: path.to_path_buf(),
                action: VisibilityAction::OverrideRemoved,
                visibility,
                shadows,
            });
        }
    }

    let updated = set_no_display(&content, visibility == Visibility::Hidden)?;
    let updated = set_entry_key(&updated, APPLIST_KEY, visibility.as_str())?;
    let changed = write_if_changed(path, &updated)?;

    Ok(VisibilityOutcome {
        id: id.to_string(),
        path: path.to_path_buf(),
        action: if changed {
            VisibilityAction::OverrideEdited
        } else {
            VisibilityAction::NoChange
        },
        visibility,
        shadows,
    })
}

fn create_override(
    id: &str,
    source: &Path,
    target: &Path,
    visibility: Visibility,
) -> Result<VisibilityOutcome, VisibilityError> {
    let content = read_file(source)?;
    let content = set_no_display(&content, visibility == Visibility::Hidden)?;
    let content = set_entry_key(&content, APPLIST_KEY, visibility.as_str())?;
    let content = set_entry_key(&content, OVERRIDE_KEY, "1")?;

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| VisibilityError::Create {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    write_file(target, &content)?;

    Ok(VisibilityOutcome {
        id: id.to_string(),
        path: target.to_path_buf(),
        action: VisibilityAction::OverrideCreated,
        visibility,
        shadows: Some(source.to_path_buf()),
    })
}

/// Applies a visibility change using the given local applications directory.
pub fn set_visibility_in(
    apps_dir: &Path,
    entry: &DesktopEntry,
    visibility: Visibility,
) -> Result<VisibilityOutcome, VisibilityError> {
    let local = is_local_entry(&entry.path, apps_dir);

    if local {
        let content = read_file(&entry.path)?;

        if is_override_file(&content) {
            let shadows = entry.overrides.first().cloned();

            return set_generated_override_visibility(&entry.id, &entry.path, visibility, shadows);
        }

        return set_in_place_visibility(&entry.id, &entry.path, visibility);
    }

    let target = apps_dir.join(format!("{}.desktop", entry.id));

    if target.exists() {
        let content = read_file(&target)?;

        if is_override_file(&content) {
            return set_generated_override_visibility(
                &entry.id,
                &target,
                visibility,
                Some(entry.path.clone()),
            );
        }

        return set_in_place_visibility(&entry.id, &target, visibility);
    }

    let source_content = read_file(&entry.path)?;
    let original_hidden = effective_no_display(&source_content);

    if visibility == Visibility::Hidden && original_hidden {
        return Ok(VisibilityOutcome {
            id: entry.id.clone(),
            path: entry.path.clone(),
            action: VisibilityAction::NoChange,
            visibility,
            shadows: None,
        });
    }

    if visibility == Visibility::Visible && !original_hidden {
        return Ok(VisibilityOutcome {
            id: entry.id.clone(),
            path: entry.path.clone(),
            action: VisibilityAction::NoChange,
            visibility,
            shadows: None,
        });
    }

    create_override(&entry.id, &entry.path, &target, visibility)
}

/// Changes an entry's visibility, creating or editing a marked override when needed.
pub fn set_visibility(
    entry: &DesktopEntry,
    visibility: Visibility,
) -> Result<VisibilityOutcome, VisibilityError> {
    let apps_dir = local_apps_dir()?;

    set_visibility_in(&apps_dir, entry, visibility)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{
        Visibility, VisibilityAction, entry_key, remove_entry_key, set_entry_key,
        set_visibility_in, write_file,
    };
    use crate::desktop::DesktopEntry;

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applist-vis-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(id: &str, path: &Path, systems: Vec<PathBuf>) -> DesktopEntry {
        DesktopEntry {
            path: path.to_path_buf(),
            id: id.to_string(),
            name: Some(id.to_string()),
            is_hidden: false,
            no_display: false,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            icon: None,
            exec: None,
            try_exec: None,
            source: crate::desktop::source::Source::Local,
            package_name: None,
            kind: "local".to_string(),
            overrides: systems,
        }
    }

    fn system_file(root: &Path, id: &str, no_display: Option<&str>) -> PathBuf {
        let dir = root.join("system");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.desktop"));
        let mut content = format!("[Desktop Entry]\nType=Application\nName={id}\nExec=true\n");

        if let Some(value) = no_display {
            content.push_str(&format!("NoDisplay={value}\n"));
        }

        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn updates_and_removes_keys_in_desktop_section() {
        let content = "[Desktop Entry]\nName=Foo\n\n[Desktop Action]\nNoDisplay=true\n";
        let updated = set_entry_key(content, "NoDisplay", "true").unwrap();

        assert_eq!(
            updated,
            "[Desktop Entry]\nNoDisplay=true\nName=Foo\n\n[Desktop Action]\nNoDisplay=true\n"
        );

        let removed = remove_entry_key(&updated, "NoDisplay").unwrap();

        assert_eq!(
            removed,
            "[Desktop Entry]\nName=Foo\n\n[Desktop Action]\nNoDisplay=true\n"
        );
    }

    #[test]
    fn hides_system_entry_with_marked_override_and_removes_it_on_visible() {
        let root = temp_dir();
        let apps = root.join("applications");
        let system = system_file(&root, "demo", None);
        let app = entry("demo", &system, Vec::new());

        let hidden = set_visibility_in(&apps, &app, Visibility::Hidden).unwrap();

        assert_eq!(hidden.action, VisibilityAction::OverrideCreated);
        assert_eq!(hidden.path, apps.join("demo.desktop"));

        let content = fs::read_to_string(&hidden.path).unwrap();

        assert_eq!(entry_key(&content, "NoDisplay").as_deref(), Some("true"));
        assert_eq!(entry_key(&content, "X-APPLIST").as_deref(), Some("hidden"));
        assert_eq!(
            entry_key(&content, "X-APPLIST-OVERRIDE").as_deref(),
            Some("1")
        );

        let local_entry = entry("demo", &hidden.path, vec![system]);
        let shown = set_visibility_in(&apps, &local_entry, Visibility::Visible).unwrap();

        assert_eq!(shown.action, VisibilityAction::OverrideRemoved);
        assert!(!apps.join("demo.desktop").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn edits_user_owned_entry_in_place_and_reverses_it() {
        let root = temp_dir();
        let apps = root.join("applications");
        fs::create_dir_all(&apps).unwrap();
        let path = apps.join("mine.desktop");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=Mine\nExec=true\n",
        )
        .unwrap();
        let app = entry("mine", &path, Vec::new());

        let hidden = set_visibility_in(&apps, &app, Visibility::Hidden).unwrap();

        assert_eq!(hidden.action, VisibilityAction::EditedInPlace);

        let content = fs::read_to_string(&path).unwrap();

        assert_eq!(entry_key(&content, "NoDisplay").as_deref(), Some("true"));
        assert_eq!(
            entry_key(&content, "X-APPLIST-PREV-NODISPLAY").as_deref(),
            Some("unset")
        );

        let shown = set_visibility_in(&apps, &app, Visibility::Visible).unwrap();

        assert_eq!(shown.action, VisibilityAction::EditedInPlace);

        let content = fs::read_to_string(&path).unwrap();

        assert_eq!(entry_key(&content, "NoDisplay"), None);
        assert_eq!(entry_key(&content, "X-APPLIST"), None);
        assert_eq!(entry_key(&content, "X-APPLIST-PREV-NODISPLAY"), None);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn forces_upstream_hidden_system_entry_visible_with_override() {
        let root = temp_dir();
        let apps = root.join("applications");
        let system = system_file(&root, "hidden-app", Some("true"));
        let app = entry("hidden-app", &system, Vec::new());

        let shown = set_visibility_in(&apps, &app, Visibility::Visible).unwrap();

        assert_eq!(shown.action, VisibilityAction::OverrideCreated);

        let content = fs::read_to_string(&shown.path).unwrap();

        assert_eq!(entry_key(&content, "NoDisplay").as_deref(), Some("false"));
        assert_eq!(entry_key(&content, "X-APPLIST").as_deref(), Some("visible"));
        assert_eq!(
            entry_key(&content, "X-APPLIST-OVERRIDE").as_deref(),
            Some("1")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn visible_edits_override_when_system_entry_is_hidden() {
        let root = temp_dir();
        let apps = root.join("applications");
        fs::create_dir_all(&apps).unwrap();
        let system = system_file(&root, "hidden-app", Some("true"));
        let override_path = apps.join("hidden-app.desktop");
        fs::write(
            &override_path,
            "[Desktop Entry]\nType=Application\nName=hidden-app\nExec=true\nNoDisplay=true\nX-APPLIST=hidden\nX-APPLIST-OVERRIDE=1\n",
        )
        .unwrap();
        let local = entry("hidden-app", &override_path, vec![system.clone()]);

        let shown = set_visibility_in(&apps, &local, Visibility::Visible).unwrap();

        assert_eq!(shown.action, VisibilityAction::OverrideEdited);
        assert_eq!(shown.shadows.as_deref(), Some(system.as_path()));

        let content = fs::read_to_string(&override_path).unwrap();

        assert_eq!(entry_key(&content, "NoDisplay").as_deref(), Some("false"));
        assert_eq!(entry_key(&content, "X-APPLIST").as_deref(), Some("visible"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn visible_removes_hiding_override_for_visible_system_entry() {
        let root = temp_dir();
        let apps = root.join("applications");
        fs::create_dir_all(&apps).unwrap();
        let system = system_file(&root, "demo", None);
        let override_path = apps.join("demo.desktop");
        fs::write(
            &override_path,
            "[Desktop Entry]\nType=Application\nName=demo\nExec=true\nNoDisplay=true\nX-APPLIST=hidden\nX-APPLIST-OVERRIDE=1\n",
        )
        .unwrap();
        let local = entry("demo", &override_path, vec![system]);

        let shown = set_visibility_in(&apps, &local, Visibility::Visible).unwrap();

        assert_eq!(shown.action, VisibilityAction::OverrideRemoved);
        assert!(!override_path.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn writes_files_atomically_without_leftover_temp_files() {
        let dir = temp_dir();
        let path = dir.join("demo.desktop");

        write_file(&path, "first").unwrap();
        write_file(&path, "second").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "second");

        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();

        assert_eq!(names, ["demo.desktop"]);

        let _ = fs::remove_dir_all(&dir);
    }
}
