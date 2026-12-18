use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use freedesktop_desktop_entry::{
    DecodeError, DesktopEntry as FreedesktopEntry, ExecError, get_languages_from_env,
};
use thiserror::Error;

use super::entry::DesktopEntry;

/// Errors produced while resolving an application's launch command.
#[derive(Debug, Error)]
pub enum LaunchError {
    #[error("failed to parse {}: {source}", path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: DecodeError,
    },
    #[error("{0} has no Exec entry")]
    MissingExec(String),
    #[error("invalid Exec for {id}: {source}")]
    InvalidExec {
        id: String,
        #[source]
        source: ExecError,
    },
    #[error("{0} has an empty Exec entry")]
    EmptyExec(String),
    #[error("TryExec not found or not executable: {0}")]
    MissingTryExec(String),
    #[error("Exec program not found or not executable: {0}")]
    MissingProgram(String),
    #[error("{id} has no desktop action '{action}'")]
    UnknownAction { id: String, action: String },
}

/// Optional launch parameters: a desktop action and URI/file arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    pub action: Option<String>,
    pub uris: Vec<String>,
}

/// A desktop action exposed by an application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchAction {
    pub id: String,
    pub name: Option<String>,
}

/// Resolved command needed to launch a desktop application.
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    pub terminal: bool,
    pub working_dir: Option<PathBuf>,
    pub action: Option<String>,
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };

    if !metadata.is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;

    env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| is_executable_file(candidate))
}

pub(crate) fn executable_exists(program: &str) -> bool {
    let path = Path::new(program);

    if path.components().count() > 1 || path.is_absolute() {
        is_executable_file(path)
    } else {
        find_in_path(program).is_some()
    }
}

/// Expands the `%i` field code to `--icon <icon>` as required by the desktop spec.
fn expand_icon_field(exec: &str) -> String {
    let chars: Vec<char> = exec.chars().collect();
    let mut output = String::with_capacity(exec.len());
    let mut in_quotes = false;
    let mut escaped = false;
    let mut index = 0;

    while index < chars.len() {
        let ch = chars[index];

        if escaped {
            output.push(ch);
            escaped = false;
            index += 1;
            continue;
        }

        if in_quotes && ch == '\\' {
            output.push(ch);
            escaped = true;
            index += 1;
            continue;
        }

        if ch == '"' {
            in_quotes = !in_quotes;
            output.push(ch);
            index += 1;
            continue;
        }

        if !in_quotes
            && ch == '%'
            && chars.get(index + 1) == Some(&'i')
            && (index == 0 || chars[index - 1].is_whitespace())
            && (chars.get(index + 2).is_none_or(|next| next.is_whitespace()))
        {
            output.push_str("--icon %i");
            index += 2;
            continue;
        }

        output.push(ch);
        index += 1;
    }

    output
}

fn parse_desktop(entry: &DesktopEntry) -> Result<FreedesktopEntry, LaunchError> {
    let locales = get_languages_from_env();

    FreedesktopEntry::from_path(&entry.path, Some(&locales)).map_err(|source| LaunchError::Parse {
        path: entry.path.clone(),
        source,
    })
}

/// Lists the desktop actions declared by an entry.
pub fn launch_actions(entry: &DesktopEntry) -> Result<Vec<LaunchAction>, LaunchError> {
    let locales = get_languages_from_env();
    let desktop = parse_desktop(entry)?;
    let actions = desktop.actions().unwrap_or_default();
    let mut result = Vec::new();

    for action in actions {
        if action.trim().is_empty() {
            continue;
        }

        let name = desktop
            .action_name(action, &locales)
            .map(|name| name.into_owned());

        result.push(LaunchAction {
            id: action.to_string(),
            name,
        });
    }

    Ok(result)
}

fn validate_program(
    desktop: &FreedesktopEntry,
    args: Vec<String>,
    id: &str,
) -> Result<(String, Vec<String>), LaunchError> {
    let mut args = args.into_iter();
    let program = args
        .next()
        .ok_or_else(|| LaunchError::EmptyExec(id.to_string()))?;

    if let Some(try_exec) = desktop.try_exec() {
        if !executable_exists(try_exec) {
            return Err(LaunchError::MissingTryExec(try_exec.to_string()));
        }
    }

    if !executable_exists(&program) {
        return Err(LaunchError::MissingProgram(program));
    }

    Ok((program, args.collect()))
}

/// Builds a launch command with an optional desktop action and URI arguments.
pub fn plan_launch_with(
    entry: &DesktopEntry,
    request: &LaunchRequest,
) -> Result<LaunchPlan, LaunchError> {
    let locales = get_languages_from_env();
    let mut desktop = parse_desktop(entry)?;
    let uris: Vec<&str> = request.uris.iter().map(String::as_str).collect();

    let (program, args) = if let Some(action) = &request.action {
        let actions = desktop.actions().unwrap_or_default();

        if !actions.iter().any(|available| available == action) {
            return Err(LaunchError::UnknownAction {
                id: entry.id.clone(),
                action: action.clone(),
            });
        }

        let args = desktop
            .parse_exec_action_with_uris(action, &uris, &locales)
            .map_err(|source| LaunchError::InvalidExec {
                id: entry.id.clone(),
                source,
            })?;

        validate_program(&desktop, args, &entry.id)?
    } else {
        let raw_exec = desktop
            .exec()
            .ok_or_else(|| LaunchError::MissingExec(entry.id.clone()))?
            .to_string();
        let expanded_exec = if desktop.icon().is_some() {
            expand_icon_field(&raw_exec)
        } else {
            raw_exec.clone()
        };

        if expanded_exec != raw_exec {
            desktop.add_desktop_entry("Exec".to_string(), expanded_exec);
        }

        let args = desktop
            .parse_exec_with_uris(&uris, &locales)
            .map_err(|source| LaunchError::InvalidExec {
                id: entry.id.clone(),
                source,
            })?;

        validate_program(&desktop, args, &entry.id)?
    };

    Ok(LaunchPlan {
        id: entry.id.clone(),
        program,
        args,
        terminal: desktop.terminal(),
        working_dir: desktop.path().map(PathBuf::from),
        action: request.action.clone(),
    })
}

/// Builds a launch command from a desktop entry without executing it.
pub fn plan_launch(entry: &DesktopEntry) -> Result<LaunchPlan, LaunchError> {
    plan_launch_with(entry, &LaunchRequest::default())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{LaunchRequest, launch_actions, plan_launch, plan_launch_with};
    use crate::desktop::DesktopEntry;

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("applist-launch-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry_for(path: &PathBuf) -> DesktopEntry {
        DesktopEntry {
            path: path.clone(),
            id: "test".to_string(),
            name: Some("Test".to_string()),
            is_hidden: false,
            no_display: false,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            icon: Some("test-icon".to_string()),
            exec: None,
            try_exec: None,
            source: "local".to_string(),
            package_name: None,
            kind: "local".to_string(),
            overrides: Vec::new(),
        }
    }

    #[test]
    fn expands_field_codes_and_reads_terminal_path() {
        let dir = temp_dir();
        let path = dir.join("test.desktop");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=Test App\nIcon=test-icon\nExec=echo %i %c %k %f\nTerminal=true\nPath=/tmp\n",
        )
        .unwrap();

        let plan = plan_launch(&entry_for(&path)).unwrap();

        assert_eq!(plan.program, "echo");
        assert_eq!(plan.args[0], "--icon");
        assert_eq!(plan.args[1], "test-icon");
        assert_eq!(plan.args[2], "Test App");
        assert_eq!(plan.args[3], path.to_string_lossy());
        assert_eq!(plan.args.len(), 4);
        assert!(plan.terminal);
        assert_eq!(plan.working_dir, Some(PathBuf::from("/tmp")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_missing_try_exec() {
        let dir = temp_dir();
        let path = dir.join("test.desktop");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=Test\nExec=echo\nTryExec=applist-missing-tryexec\n",
        )
        .unwrap();

        let error = plan_launch(&entry_for(&path)).unwrap_err();

        assert!(error.to_string().contains("TryExec"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn drops_icon_field_without_icon_key() {
        let dir = temp_dir();
        let path = dir.join("test.desktop");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=Test\nExec=echo %i --flag\n",
        )
        .unwrap();

        let plan = plan_launch(&entry_for(&path)).unwrap();

        assert_eq!(plan.args, ["--flag"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn passes_uris_and_reads_desktop_actions() {
        let dir = temp_dir();
        let path = dir.join("test.desktop");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=Test App\nIcon=test-icon\nExec=echo %U %i\nActions=open;edit;\n\n[Desktop Action open]\nName=Open\nExec=echo open %u\n\n[Desktop Action edit]\nName=Edit\nExec=echo edit %f\n",
        )
        .unwrap();
        let app = entry_for(&path);

        let request = LaunchRequest {
            action: None,
            uris: vec!["file:///tmp/a b".to_string()],
        };
        let plan = plan_launch_with(&app, &request).unwrap();

        assert_eq!(plan.args, ["file:///tmp/a b", "--icon", "test-icon"]);
        assert_eq!(plan.action, None);

        let action_request = LaunchRequest {
            action: Some("open".to_string()),
            uris: vec!["file:///tmp/doc".to_string()],
        };
        let action_plan = plan_launch_with(&app, &action_request).unwrap();

        assert_eq!(action_plan.program, "echo");
        assert_eq!(action_plan.args, ["open", "file:///tmp/doc"]);
        assert_eq!(action_plan.action.as_deref(), Some("open"));

        let actions = launch_actions(&app).unwrap();

        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].id, "open");
        assert_eq!(actions[0].name.as_deref(), Some("Open"));

        let unknown = plan_launch_with(
            &app,
            &LaunchRequest {
                action: Some("missing".to_string()),
                uris: Vec::new(),
            },
        )
        .unwrap_err();

        assert!(unknown.to_string().contains("missing"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn leaves_other_field_codes_alone() {
        assert_eq!(
            super::expand_icon_field("app %i --flag"),
            "app --icon %i --flag"
        );
        assert_eq!(
            super::expand_icon_field(r#"app "%i" --flag"#),
            r#"app "%i" --flag"#
        );
    }
}
