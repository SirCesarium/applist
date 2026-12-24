use std::fs;
use std::path::{Path, PathBuf};

use super::discovery::data_home;
use super::edit::{
    APPLIST_KEY, OVERRIDE_KEY, PREV_NODISPLAY_KEY, effective_no_display, entry_key,
    is_override_file, original_no_display_value, read_file, remove_entry_key, restore_no_display,
    set_entry_key, set_no_display, write_file, write_if_changed,
};
use super::entry::DesktopEntry;

pub use super::edit::VisibilityError;

/// Desired visibility for an application entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Hidden,
    Visible,
}

impl Visibility {
    #[must_use]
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
///
/// # Errors
///
/// Returns an error when reading or writing a desktop entry or override fails.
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
///
/// # Errors
///
/// Returns an error when the local applications directory cannot be determined
/// or when reading or writing a desktop entry or override fails.
pub fn set_visibility(
    entry: &DesktopEntry,
    visibility: Visibility,
) -> Result<VisibilityOutcome, VisibilityError> {
    let apps_dir = local_apps_dir()?;

    set_visibility_in(&apps_dir, entry, visibility)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{Visibility, VisibilityAction, set_visibility_in};
    use crate::desktop::DesktopEntry;
    use crate::desktop::edit::{entry_key, remove_entry_key, set_entry_key, write_file};
    use crate::desktop::source::Source;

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
            source: Source::Local,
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
            content.push_str("NoDisplay=");
            content.push_str(value);
            content.push('\n');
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
