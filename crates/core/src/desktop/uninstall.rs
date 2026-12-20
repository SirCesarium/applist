use std::collections::HashMap;
use std::env;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use thiserror::Error;

use super::discovery::{data_home, home_dir};
use super::entry::DesktopEntry;
use super::kind::exec_program;
use super::source::{PackageManager, Source};

/// Errors produced while planning an uninstall.
#[derive(Debug, Error)]
pub enum UninstallError {
    #[error("could not determine the owning package for {id} ({source_name})")]
    MissingPackage { id: String, source_name: String },
    #[error("uninstalling from source '{0}' is not supported automatically")]
    UnsupportedSource(String),
    #[error("nix entry is not backed by a /nix/store path; remove it via NixOS or home-manager")]
    NixNotStore,
    #[error("failed to run nix-env: {0}")]
    NixEnv(#[source] io::Error),
    #[error(
        "nix-env query failed; this profile may be managed by NixOS, home-manager or nix profile"
    )]
    NixQuery,
    #[error(
        "package is not in nix-env or the current nix profile; remove it from NixOS or home-manager manually"
    )]
    NixNotInProfile,
    #[error("{} not found in PATH", .0)]
    ProgramNotFound(String),
    #[error("root privileges are required and neither pkexec nor sudo is available")]
    ElevationUnavailable,
    #[error("authentication was cancelled")]
    AuthenticationCancelled,
    #[error("pkexec could not authenticate and sudo fallback is disabled")]
    PkexecUnavailable,
    #[error("uninstall command exited with {0}")]
    CommandFailed(ProcessStatus),
    #[error("failed to run {}: {source}", program.display())]
    Spawn {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// A resolved package-manager command for uninstalling an application.
#[derive(Debug, Clone)]
pub struct UninstallPlan {
    pub id: String,
    pub package: String,
    pub program: String,
    pub args: Vec<String>,
    pub needs_root: bool,
    pub affected: Vec<String>,
    /// Human-readable summary of everything the command removes.
    pub removes: String,
}

fn package_of(entry: &DesktopEntry) -> Result<String, UninstallError> {
    entry
        .package_name
        .clone()
        .ok_or_else(|| UninstallError::MissingPackage {
            id: entry.id.clone(),
            source_name: entry.source.as_str().to_string(),
        })
}

fn flatpak_scope(path: &Path) -> &'static str {
    let user_data = data_home().is_some_and(|root| path.starts_with(root.join("flatpak")));
    let user_home =
        home_dir().is_some_and(|root| path.starts_with(root.join(".local/share/flatpak")));

    if user_data || user_home {
        "--user"
    } else {
        "--system"
    }
}

fn parse_nix_store_root(path: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix("/nix/store").ok()?;
    let first = relative.components().next()?;

    Some(Path::new("/nix/store").join(first.as_os_str()))
}

#[derive(Debug, Deserialize)]
struct NixProfileList {
    #[serde(default)]
    elements: HashMap<String, NixProfileElement>,
}

#[derive(Debug, Deserialize)]
struct NixProfileElement {
    #[serde(default, rename = "storePaths")]
    store_paths: Vec<String>,
}

fn parse_nix_profile(output: &[u8], store_root: &Path) -> Option<(String, Vec<String>, bool)> {
    let list: NixProfileList = serde_json::from_slice(output).ok()?;

    for (name, element) in list.elements {
        let belongs = element
            .store_paths
            .iter()
            .any(|path| Path::new(path) == store_root);

        if belongs {
            return Some((
                name.clone(),
                vec!["profile".to_string(), "remove".to_string(), name],
                false,
            ));
        }
    }

    None
}

fn nix_profile_uninstall(store_root: &Path) -> Option<(String, Vec<String>, bool)> {
    let output = Command::new("nix")
        .args(["profile", "list", "--json"])
        .env("LC_ALL", "C")
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    parse_nix_profile(&output.stdout, store_root)
}

fn nix_uninstall(entry: &DesktopEntry) -> Result<(String, Vec<String>, bool), UninstallError> {
    let canonical = std::fs::canonicalize(&entry.path).unwrap_or_else(|_| entry.path.clone());
    let store_root = parse_nix_store_root(&canonical).ok_or(UninstallError::NixNotStore)?;

    let output = Command::new("nix-env")
        .args(["-q", "--out-path"])
        .env("LC_ALL", "C")
        .output();

    if let Ok(output) = &output {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);

            for line in stdout.lines() {
                let mut tokens = line.split_whitespace();
                let Some(name) = tokens.next() else {
                    continue;
                };
                let belongs = tokens.any(|token| Path::new(token) == store_root);

                if belongs {
                    return Ok((
                        name.to_string(),
                        vec!["--uninstall".to_string(), name.to_string()],
                        false,
                    ));
                }
            }
        }
    }

    if let Some(plan) = nix_profile_uninstall(&store_root) {
        return Ok(plan);
    }

    match output {
        Err(source) => Err(UninstallError::NixEnv(source)),
        Ok(output) if !output.status.success() => Err(UninstallError::NixQuery),
        _ => Err(UninstallError::NixNotInProfile),
    }
}

fn local_uninstall(entry: &DesktopEntry) -> UninstallPlan {
    let mut files = vec![entry.path.clone()];

    if entry.kind == "appimage" {
        if let Some(program) = entry.exec.as_deref().and_then(exec_program) {
            let path = PathBuf::from(program);

            if path.is_absolute() && path != entry.path && path.exists() {
                files.push(path);
            }
        }
    }

    let removes = if files.len() > 1 {
        "the .desktop file and the AppImage binary (other files are kept)".to_string()
    } else {
        "only the .desktop file (the program it launches is kept)".to_string()
    };

    let mut args = vec!["-f".to_string(), "--".to_string()];
    args.extend(files.iter().map(|path| path.to_string_lossy().into_owned()));

    UninstallPlan {
        id: entry.id.clone(),
        package: entry.name.clone().unwrap_or_else(|| entry.id.clone()),
        program: "rm".to_string(),
        args,
        needs_root: false,
        affected: vec![entry.id.clone()],
        removes,
    }
}

/// Builds the uninstall command for an entry without executing it.
pub fn plan_uninstall(
    entry: &DesktopEntry,
    apps: &[DesktopEntry],
    keep_data: bool,
) -> Result<UninstallPlan, UninstallError> {
    if entry.source == Source::Package(PackageManager::Nix) {
        let (package, args, needs_root) = nix_uninstall(entry)?;

        return Ok(UninstallPlan {
            id: entry.id.clone(),
            package,
            program: "nix-env".to_string(),
            args,
            needs_root,
            affected: vec![entry.id.clone()],
            removes: "the package from the current Nix profile".to_string(),
        });
    }

    if entry.source == Source::Local {
        return Ok(local_uninstall(entry));
    }

    let package = package_of(entry)?;

    let (program, args, needs_root) = match entry.source.as_str() {
        "apt" => (
            "apt-get",
            vec!["remove".to_string(), "-y".to_string(), package.clone()],
            true,
        ),
        "pacman" => (
            "pacman",
            vec!["-R".to_string(), "--noconfirm".to_string(), package.clone()],
            true,
        ),
        "dnf" => (
            "dnf",
            vec!["remove".to_string(), "-y".to_string(), package.clone()],
            true,
        ),
        "zypper" => (
            "zypper",
            vec![
                "--non-interactive".to_string(),
                "remove".to_string(),
                package.clone(),
            ],
            true,
        ),
        "apk" => ("apk", vec!["del".to_string(), package.clone()], true),
        "xbps" => ("xbps-remove", vec!["-y".to_string(), package.clone()], true),
        "portage" => (
            "emerge",
            vec!["--unmerge".to_string(), package.clone()],
            true,
        ),
        "flatpak" => {
            let mut args = vec!["uninstall".to_string(), "-y".to_string()];

            if !keep_data {
                args.push("--delete-data".to_string());
            }

            args.push(flatpak_scope(&entry.path).to_string());
            args.push(package.clone());

            ("flatpak", args, false)
        }
        "snap" => ("snap", vec!["remove".to_string(), package.clone()], true),
        other => {
            return Err(UninstallError::UnsupportedSource(other.to_string()));
        }
    };

    let affected = apps
        .iter()
        .filter(|app| {
            app.source == entry.source && app.package_name.as_deref() == Some(package.as_str())
        })
        .map(|app| app.id.clone())
        .collect();

    let removes = if entry.source == Source::Package(PackageManager::Flatpak) {
        if keep_data {
            "the package (user data is kept)".to_string()
        } else {
            "the package and its user data".to_string()
        }
    } else {
        "the package and its installed files".to_string()
    };

    Ok(UninstallPlan {
        id: entry.id.clone(),
        package,
        program: program.to_string(),
        args,
        needs_root,
        affected,
        removes,
    })
}

/// How a package-manager command is elevated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevationKind {
    Direct,
    Pkexec,
    Sudo,
}

/// Policy controlling privilege escalation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElevationPolicy {
    pub graphical: bool,
    pub allow_sudo: bool,
}

impl ElevationPolicy {
    /// CLI policy: use pkexec when graphical, falling back to sudo is allowed.
    pub fn cli(graphical: bool) -> Self {
        Self {
            graphical,
            allow_sudo: true,
        }
    }

    /// GUI policy: pkexec only, never fall back to terminal sudo.
    pub fn gui() -> Self {
        Self {
            graphical: true,
            allow_sudo: false,
        }
    }
}

/// A fully resolved command ready to execute.
#[derive(Debug, Clone)]
pub struct ElevatedCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub elevation: ElevationKind,
}

fn shell_word(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_-./:=+@%".contains(ch))
    {
        return value.to_string();
    }

    format!("'{}'", value.replace('\'', "'\\''"))
}

impl ElevatedCommand {
    /// Shell-quoted representation for display and dry-run output.
    pub fn command_line(&self) -> String {
        let mut parts = vec![shell_word(&self.program.to_string_lossy())];
        parts.extend(self.args.iter().map(|arg| shell_word(arg)));

        parts.join(" ")
    }
}

/// Process exit information returned by a [`CommandRunner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessStatus {
    pub success: bool,
    pub code: Option<i32>,
}

impl fmt::Display for ProcessStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(formatter, "exit code {code}"),
            None => write!(formatter, "terminated by signal"),
        }
    }
}

/// Result of executing an uninstall command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionReport {
    pub status: ProcessStatus,
    pub elevation: ElevationKind,
    pub used_sudo_fallback: bool,
}

/// Abstraction over process spawning so frontends and tests can supply their own runner.
pub trait CommandRunner {
    fn run(&self, program: &Path, args: &[String]) -> io::Result<ProcessStatus>;
}

/// Runner that executes commands on the current system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &Path, args: &[String]) -> io::Result<ProcessStatus> {
        let status = Command::new(program).args(args).status()?;

        Ok(ProcessStatus {
            success: status.success(),
            code: status.code(),
        })
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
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
    if program.contains('/') {
        let path = Path::new(program);

        return is_executable_file(path).then(|| path.to_path_buf());
    }

    let path = env::var_os("PATH")?;

    env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| is_executable_file(candidate))
}

fn elevated_args(program: &Path, args: &[String]) -> Vec<String> {
    let mut elevated = vec![program.to_string_lossy().into_owned()];
    elevated.extend(args.iter().cloned());

    elevated
}

fn resolve_command_with<F>(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
    lookup: &F,
) -> Result<ElevatedCommand, UninstallError>
where
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let target = lookup(&plan.program)
        .ok_or_else(|| UninstallError::ProgramNotFound(plan.program.clone()))?;

    if !plan.needs_root {
        return Ok(ElevatedCommand {
            program: target,
            args: plan.args.clone(),
            elevation: ElevationKind::Direct,
        });
    }

    if policy.graphical {
        if let Some(pkexec) = lookup("pkexec") {
            return Ok(ElevatedCommand {
                program: pkexec,
                args: elevated_args(&target, &plan.args),
                elevation: ElevationKind::Pkexec,
            });
        }
    }

    if policy.allow_sudo {
        if let Some(sudo) = lookup("sudo") {
            return Ok(ElevatedCommand {
                program: sudo,
                args: elevated_args(&target, &plan.args),
                elevation: ElevationKind::Sudo,
            });
        }
    }

    Err(UninstallError::ElevationUnavailable)
}

/// Resolves the exact command that would be executed, respecting the elevation policy.
pub fn resolve_command(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
) -> Result<ElevatedCommand, UninstallError> {
    resolve_command_with(plan, policy, &find_in_path)
}

fn run_sudo<R, F>(
    plan: &UninstallPlan,
    runner: &R,
    lookup: &F,
) -> Result<ExecutionReport, UninstallError>
where
    R: CommandRunner + ?Sized,
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let sudo = lookup("sudo").ok_or(UninstallError::ElevationUnavailable)?;
    let target = lookup(&plan.program)
        .ok_or_else(|| UninstallError::ProgramNotFound(plan.program.clone()))?;
    let args = elevated_args(&target, &plan.args);
    let status = runner
        .run(&sudo, &args)
        .map_err(|source| UninstallError::Spawn {
            program: sudo.clone(),
            source,
        })?;

    if status.success {
        Ok(ExecutionReport {
            status,
            elevation: ElevationKind::Sudo,
            used_sudo_fallback: false,
        })
    } else {
        Err(UninstallError::CommandFailed(status))
    }
}

fn execute_with_lookup<R, F>(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
    runner: &R,
    lookup: &F,
) -> Result<ExecutionReport, UninstallError>
where
    R: CommandRunner + ?Sized,
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let command = resolve_command_with(plan, policy, lookup)?;

    match command.elevation {
        ElevationKind::Direct | ElevationKind::Sudo => {
            let status = runner
                .run(&command.program, &command.args)
                .map_err(|source| UninstallError::Spawn {
                    program: command.program.clone(),
                    source,
                })?;

            if status.success {
                Ok(ExecutionReport {
                    status,
                    elevation: command.elevation,
                    used_sudo_fallback: false,
                })
            } else {
                Err(UninstallError::CommandFailed(status))
            }
        }
        ElevationKind::Pkexec => {
            let result = runner.run(&command.program, &command.args);

            let needs_fallback = match &result {
                Ok(status) => status.code == Some(127),
                Err(_) => true,
            };

            if needs_fallback {
                if !policy.allow_sudo {
                    return match result {
                        Err(source) => Err(UninstallError::Spawn {
                            program: command.program,
                            source,
                        }),
                        Ok(_) => Err(UninstallError::PkexecUnavailable),
                    };
                }

                let mut report = run_sudo(plan, runner, lookup)?;
                report.used_sudo_fallback = true;

                return Ok(report);
            }

            match result {
                Ok(status) if status.success => Ok(ExecutionReport {
                    status,
                    elevation: ElevationKind::Pkexec,
                    used_sudo_fallback: false,
                }),
                Ok(status) if status.code == Some(126) => {
                    Err(UninstallError::AuthenticationCancelled)
                }
                Ok(status) => Err(UninstallError::CommandFailed(status)),
                Err(source) => Err(UninstallError::Spawn {
                    program: command.program,
                    source,
                }),
            }
        }
    }
}

/// Executes an uninstall command with the given runner.
pub fn execute_uninstall_with<R>(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
    runner: &R,
) -> Result<ExecutionReport, UninstallError>
where
    R: CommandRunner + ?Sized,
{
    execute_with_lookup(plan, policy, runner, &find_in_path)
}

/// Executes an uninstall command using the system process runner.
pub fn execute_uninstall(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
) -> Result<ExecutionReport, UninstallError> {
    execute_uninstall_with(plan, policy, &SystemRunner)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{UninstallPlan, plan_uninstall};
    use crate::desktop::DesktopEntry;

    fn entry(id: &str, source: &str, package: Option<&str>, path: &str) -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from(path),
            id: id.to_string(),
            name: Some(id.to_string()),
            is_hidden: false,
            no_display: false,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            icon: None,
            exec: None,
            try_exec: None,
            source: source.parse::<crate::desktop::source::Source>().unwrap(),
            package_name: package.map(str::to_string),
            kind: "native".to_string(),
            overrides: Vec::new(),
        }
    }

    #[test]
    fn builds_system_package_plan() {
        let app = entry(
            "vim",
            "pacman",
            Some("vim"),
            "/usr/share/applications/vim.desktop",
        );
        let plan = plan_uninstall(&app, &[app.clone()], false).unwrap();

        assert_eq!(plan.program, "pacman");
        assert_eq!(plan.args, ["-R", "--noconfirm", "vim"]);
        assert!(plan.needs_root);
        assert_eq!(plan.affected, ["vim"]);
    }

    #[test]
    fn uses_flatpak_scope_and_deletes_data() {
        let home = super::home_dir().unwrap();
        let user_path =
            home.join(".local/share/flatpak/exports/share/applications/org.example.App.desktop");
        let user = entry(
            "org.example.App",
            "flatpak",
            Some("org.example.App"),
            &user_path.to_string_lossy(),
        );
        let plan = plan_uninstall(&user, &[user.clone()], false).unwrap();
        let expected: Vec<String> = vec![
            "uninstall".to_string(),
            "-y".to_string(),
            "--delete-data".to_string(),
            "--user".to_string(),
            "org.example.App".to_string(),
        ];

        assert_eq!(plan.args, expected);
        assert!(!plan.needs_root);

        let system = entry(
            "org.example.App",
            "flatpak",
            Some("org.example.App"),
            "/var/lib/flatpak/exports/share/applications/org.example.App.desktop",
        );
        let plan = plan_uninstall(&system, &[system.clone()], false).unwrap();

        assert_eq!(plan.args[3], "--system");
    }

    #[test]
    fn keeps_flatpak_data_when_requested() {
        let path = "/var/lib/flatpak/exports/share/applications/org.example.App.desktop";
        let user = entry("org.example.App", "flatpak", Some("org.example.App"), path);
        let plan = plan_uninstall(&user, &[user.clone()], true).unwrap();

        assert!(!plan.args.contains(&"--delete-data".to_string()));
        assert!(plan.removes.contains("kept"));
    }

    #[test]
    fn removes_local_desktop_entries() {
        let app = entry(
            "mine",
            "local",
            None,
            "/home/user/.local/share/applications/mine.desktop",
        );
        let plan = plan_uninstall(&app, &[app.clone()], false).unwrap();

        assert_eq!(plan.program, "rm");
        assert_eq!(
            plan.args,
            [
                "-f",
                "--",
                "/home/user/.local/share/applications/mine.desktop"
            ]
        );
        assert!(!plan.needs_root);
        assert_eq!(plan.affected, ["mine"]);
        assert!(plan.removes.contains("only the .desktop file"));
    }

    #[test]
    fn removes_appimage_binary_and_desktop_file() {
        let dir = std::env::temp_dir().join(format!("applist-uninstall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let appimage = dir.join("Demo.AppImage");
        std::fs::write(&appimage, b"").unwrap();
        let desktop = dir.join("demo.desktop");
        let mut app = entry("demo", "local", None, &desktop.to_string_lossy());

        app.kind = "appimage".to_string();
        app.exec = Some(format!("{} %U", appimage.display()));

        let plan = plan_uninstall(&app, &[app.clone()], false).unwrap();

        assert_eq!(plan.program, "rm");
        assert!(plan.args.contains(&appimage.to_string_lossy().into_owned()));
        assert!(plan.args.contains(&desktop.to_string_lossy().into_owned()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_nix_profile_json() {
        let json = br#"{
            "version": 3,
            "elements": {
                "hello": {
                    "active": true,
                    "storePaths": ["/nix/store/aaa-hello-2.12"]
                },
                "other": {
                    "storePaths": ["/nix/store/bbb-other-1.0"]
                }
            }
        }"#;
        let plan = super::parse_nix_profile(json, std::path::Path::new("/nix/store/bbb-other-1.0"));

        assert_eq!(
            plan,
            Some((
                "other".to_string(),
                vec![
                    "profile".to_string(),
                    "remove".to_string(),
                    "other".to_string()
                ],
                false
            ))
        );
    }

    #[test]
    fn lists_all_entries_owned_by_the_same_package() {
        let one = entry(
            "vim",
            "pacman",
            Some("vim"),
            "/usr/share/applications/vim.desktop",
        );
        let two = entry(
            "gvim",
            "pacman",
            Some("vim"),
            "/usr/share/applications/gvim.desktop",
        );
        let plan: UninstallPlan = plan_uninstall(&one, &[one.clone(), two.clone()], false).unwrap();

        assert_eq!(plan.affected, ["vim", "gvim"]);
    }

    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io;
    use std::path::Path;

    use super::{
        CommandRunner, ElevationKind, ElevationPolicy, ProcessStatus, UninstallError,
        execute_with_lookup, resolve_command_with,
    };

    struct FakeRunner {
        responses: RefCell<VecDeque<io::Result<ProcessStatus>>>,
        calls: RefCell<Vec<(PathBuf, Vec<String>)>>,
    }

    impl FakeRunner {
        fn new(responses: Vec<io::Result<ProcessStatus>>) -> Self {
            Self {
                responses: RefCell::new(responses.into()),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, program: &Path, args: &[String]) -> io::Result<ProcessStatus> {
            self.calls
                .borrow_mut()
                .push((program.to_path_buf(), args.to_vec()));

            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(io::Error::other("no fake response")))
        }
    }

    fn lookup(program: &str) -> Option<PathBuf> {
        match program {
            "pacman" => Some(PathBuf::from("/bin/pacman")),
            "pkexec" => Some(PathBuf::from("/bin/pkexec")),
            "sudo" => Some(PathBuf::from("/bin/sudo")),
            _ => None,
        }
    }

    fn root_plan(needs_root: bool) -> super::UninstallPlan {
        super::UninstallPlan {
            id: "vim".to_string(),
            package: "vim".to_string(),
            program: "pacman".to_string(),
            args: vec!["-R".to_string(), "vim".to_string()],
            needs_root,
            affected: vec!["vim".to_string()],
            removes: "the package and its installed files".to_string(),
        }
    }

    fn ok() -> io::Result<ProcessStatus> {
        Ok(ProcessStatus {
            success: true,
            code: Some(0),
        })
    }

    #[test]
    fn resolves_direct_and_pkexec_commands() {
        let direct =
            resolve_command_with(&root_plan(false), ElevationPolicy::cli(false), &lookup).unwrap();

        assert_eq!(direct.elevation, ElevationKind::Direct);
        assert_eq!(direct.program, PathBuf::from("/bin/pacman"));
        assert_eq!(direct.command_line(), "/bin/pacman -R vim");

        let pkexec =
            resolve_command_with(&root_plan(true), ElevationPolicy::cli(true), &lookup).unwrap();

        assert_eq!(pkexec.elevation, ElevationKind::Pkexec);
        assert_eq!(pkexec.program, PathBuf::from("/bin/pkexec"));
        assert_eq!(pkexec.args, ["/bin/pacman", "-R", "vim"]);
    }

    #[test]
    fn falls_back_to_sudo_when_pkexec_returns_127() {
        let runner = FakeRunner::new(vec![
            Ok(ProcessStatus {
                success: false,
                code: Some(127),
            }),
            ok(),
        ]);

        let report = execute_with_lookup(
            &root_plan(true),
            ElevationPolicy::cli(true),
            &runner,
            &lookup,
        )
        .unwrap();

        assert_eq!(report.elevation, ElevationKind::Sudo);
        assert!(report.used_sudo_fallback);

        let calls = runner.calls.borrow();

        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0, PathBuf::from("/bin/sudo"));
        assert_eq!(calls[1].1, ["/bin/pacman", "-R", "vim"]);
    }

    #[test]
    fn does_not_fallback_when_authentication_cancelled() {
        let runner = FakeRunner::new(vec![Ok(ProcessStatus {
            success: false,
            code: Some(126),
        })]);

        let error = execute_with_lookup(
            &root_plan(true),
            ElevationPolicy::cli(true),
            &runner,
            &lookup,
        )
        .unwrap_err();

        assert!(matches!(error, UninstallError::AuthenticationCancelled));
        assert_eq!(runner.calls.borrow().len(), 1);
    }

    #[test]
    fn gui_policy_never_falls_back_to_sudo() {
        let runner = FakeRunner::new(vec![Ok(ProcessStatus {
            success: false,
            code: Some(127),
        })]);

        let error = execute_with_lookup(&root_plan(true), ElevationPolicy::gui(), &runner, &lookup)
            .unwrap_err();

        assert!(matches!(error, UninstallError::PkexecUnavailable));
        assert_eq!(runner.calls.borrow().len(), 1);
    }

    #[test]
    fn executes_direct_flatpak_without_root() {
        let runner = FakeRunner::new(vec![ok()]);
        let report = execute_with_lookup(
            &root_plan(false),
            ElevationPolicy::cli(false),
            &runner,
            &lookup,
        )
        .unwrap();

        assert_eq!(report.elevation, ElevationKind::Direct);
        assert!(report.status.success);
    }
}
