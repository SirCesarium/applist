use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use freedesktop_desktop_entry::{
    DecodeError, DesktopEntry as FreedesktopEntry, ExecError, get_languages_from_env,
};
use thiserror::Error;

use super::entry::DesktopEntry;
use super::process::{command_line, executable_exists, find_program};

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
    #[error("{0} requires a terminal but no terminal emulator was found")]
    NoTerminal(String),
    #[error("failed to spawn {}: {source}", program.display())]
    Spawn {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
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

const TERMINALS: [&str; 8] = [
    "x-terminal-emulator",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "gnome-terminal",
    "konsole",
    "xterm",
];

/// Fully resolved command ready to spawn, including terminal emulator wrapping.
#[derive(Debug, Clone)]
pub struct LaunchCommand {
    pub id: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub terminal_wrapped: bool,
}

impl LaunchCommand {
    /// Shell-quoted representation for display and dry-run output.
    #[must_use]
    pub fn command_line(&self) -> String {
        command_line(&self.program, &self.args)
    }
}

/// Spawns a resolved command. Implementations must not block waiting for exit.
pub trait LaunchRunner {
    /// Starts the program and returns once the process has been spawned.
    ///
    /// # Errors
    ///
    /// Returns the underlying I/O error when the process cannot be started.
    fn spawn(&self, program: &Path, args: &[String], working_dir: Option<&Path>) -> io::Result<()>;
}

/// Runner that spawns processes on the current system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemLaunchRunner;

impl LaunchRunner for SystemLaunchRunner {
    fn spawn(&self, program: &Path, args: &[String], working_dir: Option<&Path>) -> io::Result<()> {
        let mut command = Command::new(program);
        command.args(args);

        if let Some(dir) = working_dir {
            command.current_dir(dir);
        }

        command.spawn().map(|_| ())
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

fn locales() -> &'static [String] {
    static LOCALES: OnceLock<Vec<String>> = OnceLock::new();

    LOCALES.get_or_init(get_languages_from_env)
}

fn parse_desktop(entry: &DesktopEntry) -> Result<FreedesktopEntry, LaunchError> {
    FreedesktopEntry::from_path(&entry.path, Some(locales())).map_err(|source| LaunchError::Parse {
        path: entry.path.clone(),
        source,
    })
}

fn parse_desktop_content(
    entry: &DesktopEntry,
    content: &str,
) -> Result<FreedesktopEntry, LaunchError> {
    FreedesktopEntry::from_str(&entry.path, content, Some(locales())).map_err(|source| {
        LaunchError::Parse {
            path: entry.path.clone(),
            source,
        }
    })
}

/// Lists the desktop actions declared by an entry.
///
/// # Errors
///
/// Returns [`LaunchError::Parse`] when the desktop entry cannot be parsed.
pub fn launch_actions(entry: &DesktopEntry) -> Result<Vec<LaunchAction>, LaunchError> {
    let locales = locales();
    let desktop = parse_desktop(entry)?;
    let actions = desktop.actions().unwrap_or_default();
    let mut result = Vec::new();

    for action in actions {
        if action.trim().is_empty() {
            continue;
        }

        let name = desktop
            .action_name(action, locales)
            .map(std::borrow::Cow::into_owned);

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

    if let Some(try_exec) = desktop.try_exec()
        && !executable_exists(try_exec)
    {
        return Err(LaunchError::MissingTryExec(try_exec.to_string()));
    }

    if !executable_exists(&program) {
        return Err(LaunchError::MissingProgram(program));
    }

    Ok((program, args.collect()))
}

/// Builds a launch command with an optional desktop action and URI arguments.
///
/// # Errors
///
/// Returns an error when the desktop entry cannot be parsed or the requested
/// exec command, action or program is missing or invalid.
pub fn plan_launch_with(
    entry: &DesktopEntry,
    request: &LaunchRequest,
) -> Result<LaunchPlan, LaunchError> {
    let desktop = parse_desktop(entry)?;

    plan_launch_from_desktop(entry, request, desktop)
}

/// Validates a launch plan from a desktop file whose text is already in memory.
pub(crate) fn plan_launch_from_content(
    entry: &DesktopEntry,
    content: &str,
) -> Result<LaunchPlan, LaunchError> {
    let desktop = parse_desktop_content(entry, content)?;

    plan_launch_from_desktop(entry, &LaunchRequest::default(), desktop)
}

fn plan_launch_from_desktop(
    entry: &DesktopEntry,
    request: &LaunchRequest,
    mut desktop: FreedesktopEntry,
) -> Result<LaunchPlan, LaunchError> {
    let locales = locales();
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
            .parse_exec_action_with_uris(action, &uris, locales)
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
            .parse_exec_with_uris(&uris, locales)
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
///
/// # Errors
///
/// Returns an error when the desktop entry cannot be parsed or its exec command
/// or program is missing or invalid.
pub fn plan_launch(entry: &DesktopEntry) -> Result<LaunchPlan, LaunchError> {
    plan_launch_with(entry, &LaunchRequest::default())
}

fn terminal_command<F>(
    terminal_env: Option<&str>,
    lookup: &F,
    program: &str,
    args: &[String],
) -> Option<(PathBuf, Vec<String>)>
where
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let terminal = terminal_env
        .and_then(lookup)
        .or_else(|| TERMINALS.iter().find_map(|candidate| lookup(candidate)))?;

    let name = terminal.file_name()?.to_string_lossy().to_string();
    let mut command_args: Vec<String> = match name.as_str() {
        "gnome-terminal" | "konsole" => vec!["--".to_string()],
        "wezterm" => vec!["start".to_string(), "--".to_string()],
        _ => vec!["-e".to_string()],
    };

    command_args.push(program.to_string());
    command_args.extend(args.iter().cloned());

    Some((terminal, command_args))
}

/// Resolves the concrete command for a plan using a custom program lookup and
/// terminal override (useful for tests and frontends with their own PATH).
///
/// # Errors
///
/// Returns [`LaunchError::NoTerminal`] when the plan requires a terminal and no
/// terminal emulator can be found.
pub fn resolve_launch_with<F>(
    plan: &LaunchPlan,
    terminal_env: Option<&str>,
    lookup: &F,
) -> Result<LaunchCommand, LaunchError>
where
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let (program, args, terminal_wrapped) = if plan.terminal {
        let (terminal, args) = terminal_command(terminal_env, lookup, &plan.program, &plan.args)
            .ok_or_else(|| LaunchError::NoTerminal(plan.id.clone()))?;

        (terminal, args, true)
    } else {
        let program = lookup(&plan.program).unwrap_or_else(|| PathBuf::from(&plan.program));

        (program, plan.args.clone(), false)
    };

    Ok(LaunchCommand {
        id: plan.id.clone(),
        program,
        args,
        working_dir: plan.working_dir.clone(),
        terminal_wrapped,
    })
}

/// Resolves the concrete command for a plan using the current environment.
///
/// # Errors
///
/// Returns [`LaunchError::NoTerminal`] when the plan requires a terminal and no
/// terminal emulator can be found.
pub fn resolve_launch(plan: &LaunchPlan) -> Result<LaunchCommand, LaunchError> {
    let terminal_env = env::var("TERMINAL").ok().filter(|value| !value.is_empty());

    resolve_launch_with(plan, terminal_env.as_deref(), &find_program)
}

/// Spawns a resolved command using a custom runner.
///
/// # Errors
///
/// Returns [`LaunchError::Spawn`] when the runner cannot start the process.
pub fn execute_launch_with<R>(command: &LaunchCommand, runner: &R) -> Result<(), LaunchError>
where
    R: LaunchRunner + ?Sized,
{
    runner
        .spawn(
            &command.program,
            &command.args,
            command.working_dir.as_deref(),
        )
        .map_err(|source| LaunchError::Spawn {
            program: command.program.clone(),
            source,
        })
}

/// Spawns a resolved command on the current system.
///
/// # Errors
///
/// Returns [`LaunchError::Spawn`] when the process cannot be started.
pub fn execute_launch(command: &LaunchCommand) -> Result<(), LaunchError> {
    execute_launch_with(command, &SystemLaunchRunner)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use std::cell::RefCell;
    use std::io;
    use std::path::Path;

    use super::{
        LaunchCommand, LaunchRequest, LaunchRunner, execute_launch_with, launch_actions,
        plan_launch, plan_launch_with, resolve_launch_with,
    };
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

    fn entry_for(path: &Path) -> DesktopEntry {
        DesktopEntry {
            path: path.to_path_buf(),
            id: "test".to_string(),
            name: Some("Test".to_string()),
            generic_name: None,
            comment: None,
            categories: Vec::new(),
            keywords: Vec::new(),
            is_hidden: false,
            no_display: false,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            icon: Some("test-icon".to_string()),
            exec: None,
            try_exec: None,
            source: crate::desktop::source::Source::Local,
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

    fn plan(terminal: bool) -> super::LaunchPlan {
        super::LaunchPlan {
            id: "demo".to_string(),
            program: "demo-bin".to_string(),
            args: vec!["--flag".to_string(), "a b".to_string()],
            terminal,
            working_dir: Some(PathBuf::from("/tmp")),
            action: None,
        }
    }

    fn lookup(program: &str) -> Option<PathBuf> {
        match program {
            "demo-bin" => Some(PathBuf::from("/usr/bin/demo-bin")),
            "kitty" => Some(PathBuf::from("/usr/bin/kitty")),
            "konsole" => Some(PathBuf::from("/usr/bin/konsole")),
            "gnome-terminal" => Some(PathBuf::from("/usr/bin/gnome-terminal")),
            "wezterm" => Some(PathBuf::from("/usr/bin/wezterm")),
            _ => None,
        }
    }

    #[test]
    fn resolves_plain_and_terminal_commands() {
        let plain = resolve_launch_with(&plan(false), None, &lookup).unwrap();

        assert_eq!(plain.program, PathBuf::from("/usr/bin/demo-bin"));
        assert_eq!(plain.args, ["--flag", "a b"]);
        assert!(!plain.terminal_wrapped);
        assert_eq!(plain.command_line(), "/usr/bin/demo-bin --flag 'a b'");

        let terminal_env = resolve_launch_with(&plan(true), Some("kitty"), &lookup).unwrap();

        assert!(terminal_env.terminal_wrapped);
        assert_eq!(terminal_env.program, PathBuf::from("/usr/bin/kitty"));
        assert_eq!(terminal_env.args, ["-e", "demo-bin", "--flag", "a b"]);

        let konsole = resolve_launch_with(&plan(true), Some("konsole"), &lookup).unwrap();

        assert_eq!(konsole.args[0], "--");
        assert_eq!(konsole.args[1], "demo-bin");

        let wezterm = resolve_launch_with(&plan(true), Some("wezterm"), &lookup).unwrap();

        assert_eq!(wezterm.args[..2], ["start", "--"]);

        let fallback = resolve_launch_with(&plan(true), None, &lookup).unwrap();

        assert_eq!(fallback.program, PathBuf::from("/usr/bin/kitty"));
    }

    #[test]
    fn errors_when_terminal_is_required_but_missing() {
        let error = resolve_launch_with(&plan(true), None, &|_: &str| None).unwrap_err();

        assert!(matches!(error, super::LaunchError::NoTerminal(id) if id == "demo"));
    }

    type SpawnCall = (PathBuf, Vec<String>, Option<PathBuf>);

    struct FakeRunner {
        calls: RefCell<Vec<SpawnCall>>,
        fail: bool,
    }

    impl LaunchRunner for FakeRunner {
        fn spawn(
            &self,
            program: &Path,
            args: &[String],
            working_dir: Option<&Path>,
        ) -> io::Result<()> {
            self.calls.borrow_mut().push((
                program.to_path_buf(),
                args.to_vec(),
                working_dir.map(Path::to_path_buf),
            ));

            if self.fail {
                Err(io::Error::other("boom"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn executes_launch_through_runner() {
        let command = LaunchCommand {
            id: "demo".to_string(),
            program: PathBuf::from("/usr/bin/demo-bin"),
            args: vec!["--flag".to_string()],
            working_dir: Some(PathBuf::from("/tmp")),
            terminal_wrapped: false,
        };
        let runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            fail: false,
        };

        execute_launch_with(&command, &runner).unwrap();

        let calls = runner.calls.borrow();

        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, PathBuf::from("/usr/bin/demo-bin"));
        assert_eq!(calls[0].1, ["--flag"]);
        assert_eq!(calls[0].2, Some(PathBuf::from("/tmp")));

        let failing = FakeRunner {
            calls: RefCell::new(Vec::new()),
            fail: true,
        };
        let error = execute_launch_with(&command, &failing).unwrap_err();

        assert!(matches!(error, super::LaunchError::Spawn { .. }));
        assert!(error.to_string().contains("boom"));
    }
}
