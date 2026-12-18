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
}

/// Resolved command needed to launch a desktop application.
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    pub terminal: bool,
    pub working_dir: Option<PathBuf>,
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

fn executable_exists(program: &str) -> bool {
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

/// Builds a launch command from a desktop entry without executing it.
pub fn plan_launch(entry: &DesktopEntry) -> Result<LaunchPlan, LaunchError> {
    let locales = get_languages_from_env();
    let mut desktop =
        FreedesktopEntry::from_path(&entry.path, Some(&locales)).map_err(|source| {
            LaunchError::Parse {
                path: entry.path.clone(),
                source,
            }
        })?;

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

    let uris: &[&str] = &[];
    let args = desktop
        .parse_exec_with_uris(uris, &locales)
        .map_err(|source| LaunchError::InvalidExec {
            id: entry.id.clone(),
            source,
        })?;
    let mut args = args.into_iter();
    let program = args
        .next()
        .ok_or_else(|| LaunchError::EmptyExec(entry.id.clone()))?;

    if let Some(try_exec) = desktop.try_exec() {
        if !executable_exists(try_exec) {
            return Err(LaunchError::MissingTryExec(try_exec.to_string()));
        }
    }

    if !executable_exists(&program) {
        return Err(LaunchError::MissingProgram(program));
    }

    Ok(LaunchPlan {
        id: entry.id.clone(),
        program,
        args: args.collect(),
        terminal: desktop.terminal(),
        working_dir: desktop.path().map(PathBuf::from),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::plan_launch;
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
