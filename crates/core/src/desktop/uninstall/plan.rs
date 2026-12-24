use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::str;

use serde::Deserialize;

use super::super::discovery::home_dir;
use super::super::entry::DesktopEntry;
use super::super::kind::exec_program;
use super::super::package::valid_package_name;
use super::super::process::command_output;
use super::super::source::{PackageManager, Source, flatpak_scope};
use super::super::visibility::{is_local_entry, local_apps_dir};
use super::UninstallError;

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

impl UninstallPlan {
    /// Shell-quoted command without privilege escalation, for previews.
    #[must_use]
    pub fn command_line(&self) -> String {
        super::super::process::command_line(Path::new(&self.program), &self.args)
    }
}

struct UninstallSpec {
    program: &'static str,
    args: Vec<String>,
    needs_root: bool,
    removes: &'static str,
}

impl UninstallSpec {
    fn new(
        program: &'static str,
        args: Vec<String>,
        needs_root: bool,
        removes: &'static str,
    ) -> Self {
        Self {
            program,
            args,
            needs_root,
            removes,
        }
    }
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

fn parse_nix_store_root(path: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix("/nix/store").ok()?;
    let first = relative.components().next()?;

    Some(Path::new("/nix/store").join(first.as_os_str()))
}

#[derive(Debug, Deserialize)]
struct NixProfileList {
    version: u32,
    elements: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct NixProfileElement {
    #[serde(rename = "storePaths")]
    store_paths: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct NixCommand {
    program: &'static str,
    package: String,
    args: Vec<String>,
    needs_root: bool,
}

fn valid_profile_path(profile: &Path) -> Option<&str> {
    let profile = profile.to_str()?;

    (profile.starts_with('/') && !profile.chars().any(char::is_control)).then_some(profile)
}

fn nix_profile_remove_args(profile: &str, target: &str) -> Vec<String> {
    vec![
        "--extra-experimental-features".to_string(),
        "nix-command flakes".to_string(),
        "profile".to_string(),
        "remove".to_string(),
        "--profile".to_string(),
        profile.to_string(),
        target.to_string(),
    ]
}

fn parse_nix_env_output(output: &str, profile: &str, store_root: &Path) -> Option<NixCommand> {
    let mut matches = Vec::new();

    for line in output.lines() {
        if line.trim().is_empty() {
            continue;
        }

        let mut tokens = line.split_whitespace();
        let name = tokens.next()?;
        let path = tokens.next()?;

        if tokens.next().is_some() || !valid_package_name(PackageManager::Nix, name) {
            return None;
        }

        if Path::new(path) == store_root {
            matches.push(name.to_string());
        }
    }

    if matches.len() != 1 {
        return None;
    }

    let package = matches.pop()?;

    Some(NixCommand {
        program: "nix-env",
        package: package.clone(),
        args: vec![
            "--profile".to_string(),
            profile.to_string(),
            "--uninstall".to_string(),
            package,
        ],
        needs_root: false,
    })
}

fn parse_nix_profile(output: &[u8], profile: &str, store_root: &Path) -> Option<NixCommand> {
    let list: NixProfileList = serde_json::from_slice(output).ok()?;

    match list.version {
        2 => {
            let elements: Vec<NixProfileElement> = serde_json::from_value(list.elements).ok()?;
            let mut matches = Vec::new();

            for (index, element) in elements.iter().enumerate() {
                if element
                    .store_paths
                    .iter()
                    .any(|path| Path::new(path) == store_root)
                {
                    matches.push(index);
                }
            }

            if matches.len() != 1 {
                return None;
            }

            let package = matches[0].to_string();

            Some(NixCommand {
                program: "nix",
                package: package.clone(),
                args: nix_profile_remove_args(profile, &package),
                needs_root: false,
            })
        }
        3 => {
            let elements: HashMap<String, NixProfileElement> =
                serde_json::from_value(list.elements).ok()?;
            let mut matches = Vec::new();

            for (name, element) in elements {
                if element
                    .store_paths
                    .iter()
                    .any(|path| Path::new(path) == store_root)
                {
                    if !valid_package_name(PackageManager::Nix, &name) {
                        return None;
                    }

                    matches.push(name);
                }
            }

            if matches.len() != 1 {
                return None;
            }

            let package = matches.pop()?;

            Some(NixCommand {
                program: "nix",
                package: package.clone(),
                args: nix_profile_remove_args(profile, &package),
                needs_root: false,
            })
        }
        _ => None,
    }
}

fn nix_profile_uninstall(profile: &Path, store_root: &Path) -> Option<NixCommand> {
    let profile = valid_profile_path(profile)?;
    let output = command_output(
        "nix",
        &[
            "--extra-experimental-features",
            "nix-command flakes",
            "profile",
            "list",
            "--json",
            "--profile",
            profile,
        ],
    )
    .ok()?;

    if !output.status.success() {
        return None;
    }

    parse_nix_profile(&output.stdout, profile, store_root)
}

fn path_within_home(path: &Path, home: &Path) -> bool {
    let Ok(canonical_home) = home.canonicalize() else {
        return false;
    };
    let Ok(canonical_path) = path.canonicalize() else {
        return false;
    };

    canonical_path.starts_with(canonical_home)
}

fn is_system_nix_profile(path: &Path) -> bool {
    path.starts_with("/run/current-system")
        || path.starts_with("/etc/profiles/per-user")
        || path.starts_with("/nix/var/nix/profiles/system")
        || path.starts_with("/nix/var/nix/profiles/default")
}

fn is_home_manager_path(path: &Path) -> bool {
    let in_profiles = path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some("profiles" | ".nix-profile")
        )
    });

    in_profiles
        && path
            .components()
            .any(|component| component.as_os_str() == OsStr::new("home-manager"))
}

fn is_declarative_nix_profile(path: &Path) -> bool {
    if is_system_nix_profile(path) || is_home_manager_path(path) {
        return true;
    }

    for ancestor in path.ancestors() {
        let Ok(target) = fs::read_link(ancestor) else {
            continue;
        };

        if is_system_nix_profile(&target) || is_home_manager_target(&target) {
            return true;
        }

        if !target.is_absolute()
            && let Some(parent) = ancestor.parent()
        {
            let resolved = parent.join(&target);

            if is_system_nix_profile(&resolved) || is_home_manager_target(&resolved) {
                return true;
            }
        }
    }

    false
}

fn is_home_manager_target(target: &Path) -> bool {
    target.file_name() == Some(OsStr::new("home-manager"))
}

fn prefix_through_component(path: &Path, index: usize) -> PathBuf {
    let mut prefix = PathBuf::new();

    for component in path.components().take(index + 1) {
        prefix.push(component.as_os_str());
    }

    prefix
}

fn nix_profile_for_path(path: &Path) -> Option<PathBuf> {
    let components: Vec<Component<'_>> = path.components().collect();

    if let Some(index) = components
        .iter()
        .position(|component| component.as_os_str() == OsStr::new(".nix-profile"))
    {
        return Some(prefix_through_component(path, index));
    }

    if let Some(index) = components
        .iter()
        .position(|component| component.as_os_str() == OsStr::new("profiles"))
    {
        let next = index + 1;

        if components
            .get(next)
            .is_some_and(|component| component.as_os_str() == OsStr::new("per-user"))
        {
            let profile = next + 2;
            if components.get(profile).is_some() {
                return Some(prefix_through_component(path, profile));
            }
        } else if components.get(next).is_some() {
            return Some(prefix_through_component(path, next));
        }
    }

    home_dir().map(|home| home.join(".nix-profile"))
}

fn nix_uninstall(entry: &DesktopEntry) -> Result<NixCommand, UninstallError> {
    if is_declarative_nix_profile(&entry.path) {
        return Err(UninstallError::NixSystemProfile {
            id: entry.id.clone(),
        });
    }

    let canonical = fs::canonicalize(&entry.path).unwrap_or_else(|_| entry.path.clone());
    let store_root = parse_nix_store_root(&canonical).ok_or(UninstallError::NixNotStore)?;
    let profile = nix_profile_for_path(&entry.path).ok_or(UninstallError::NixNotInProfile)?;
    let profile_text = valid_profile_path(&profile).ok_or(UninstallError::NixNotInProfile)?;

    let output = command_output("nix-env", &["--profile", profile_text, "-q", "--out-path"]);

    if let Ok(output) = &output
        && output.status.success()
        && let Ok(stdout) = str::from_utf8(&output.stdout)
        && let Some(command) = parse_nix_env_output(stdout, profile_text, &store_root)
    {
        return Ok(command);
    }

    if let Some(command) = nix_profile_uninstall(&profile, &store_root) {
        return Ok(command);
    }

    match output {
        Err(source) => Err(UninstallError::NixEnv(source)),
        Ok(output) if !output.status.success() => Err(UninstallError::NixQuery),
        _ => Err(UninstallError::NixNotInProfile),
    }
}

fn valid_path_arg(path: &Path) -> bool {
    path.is_absolute()
        && path
            .to_str()
            .is_some_and(|value| !value.chars().any(char::is_control))
}

fn local_uninstall(
    entry: &DesktopEntry,
    apps_dir: &Path,
    home: Option<&Path>,
) -> Result<UninstallPlan, UninstallError> {
    if !is_local_entry(&entry.path, apps_dir) {
        return Err(UninstallError::LocalOutsideAppsDir {
            id: entry.id.clone(),
            path: entry.path.clone(),
        });
    }

    if !valid_path_arg(&entry.path) {
        return Err(UninstallError::InvalidLocalPath {
            id: entry.id.clone(),
            path: entry.path.clone(),
        });
    }

    let mut files = vec![entry.path.clone()];

    if entry.kind == "appimage"
        && let Some(program) = entry.exec.as_deref().and_then(exec_program)
    {
        let path = PathBuf::from(program);

        if valid_path_arg(&path)
            && path != entry.path
            && path.is_file()
            && home.is_some_and(|root| path_within_home(&path, root))
        {
            files.push(path);
        }
    }

    let removes = if files.len() > 1 {
        "the .desktop file and the AppImage binary (other files are kept)".to_string()
    } else {
        "only the .desktop file (the program it launches is kept)".to_string()
    };

    let mut args = vec!["-f".to_string(), "--".to_string()];
    args.extend(files.iter().map(|path| path.to_string_lossy().into_owned()));

    Ok(UninstallPlan {
        id: entry.id.clone(),
        package: entry.name.clone().unwrap_or_else(|| entry.id.clone()),
        program: "rm".to_string(),
        args,
        needs_root: false,
        affected: vec![entry.id.clone()],
        removes,
    })
}

impl PackageManager {
    fn plan_uninstall(
        self,
        entry: &DesktopEntry,
        apps: &[DesktopEntry],
        keep_data: bool,
    ) -> Result<UninstallPlan, UninstallError> {
        if self == PackageManager::Nix {
            let command = nix_uninstall(entry)?;

            return Ok(UninstallPlan {
                id: entry.id.clone(),
                package: command.package,
                program: command.program.to_string(),
                args: command.args,
                needs_root: command.needs_root,
                affected: vec![entry.id.clone()],
                removes: "the package from the current Nix profile".to_string(),
            });
        }

        let package = package_of(entry)?;

        if !valid_package_name(self, &package) {
            return Err(UninstallError::InvalidPackage {
                id: entry.id.clone(),
                source_name: entry.source.as_str().to_string(),
                package,
            });
        }

        let spec = self.uninstall_spec(&package, entry, keep_data);
        let affected = apps
            .iter()
            .filter(|app| {
                app.source == entry.source && app.package_name.as_deref() == Some(package.as_str())
            })
            .map(|app| app.id.clone())
            .collect();

        Ok(UninstallPlan {
            id: entry.id.clone(),
            package,
            program: spec.program.to_string(),
            args: spec.args,
            needs_root: spec.needs_root,
            affected,
            removes: spec.removes.to_string(),
        })
    }

    fn uninstall_spec(self, package: &str, entry: &DesktopEntry, keep_data: bool) -> UninstallSpec {
        let files = "the package and its installed files";

        match self {
            PackageManager::Apt => UninstallSpec::new(
                "apt-get",
                vec!["remove".to_string(), "-y".to_string(), package.to_string()],
                true,
                files,
            ),
            PackageManager::Pacman => UninstallSpec::new(
                "pacman",
                vec![
                    "-R".to_string(),
                    "--noconfirm".to_string(),
                    package.to_string(),
                ],
                true,
                files,
            ),
            PackageManager::Dnf => UninstallSpec::new(
                "dnf",
                vec!["remove".to_string(), "-y".to_string(), package.to_string()],
                true,
                files,
            ),
            PackageManager::Zypper => UninstallSpec::new(
                "zypper",
                vec![
                    "--non-interactive".to_string(),
                    "remove".to_string(),
                    package.to_string(),
                ],
                true,
                files,
            ),
            PackageManager::Apk => UninstallSpec::new(
                "apk",
                vec!["del".to_string(), package.to_string()],
                true,
                files,
            ),
            PackageManager::Xbps => UninstallSpec::new(
                "xbps-remove",
                vec!["-y".to_string(), package.to_string()],
                true,
                files,
            ),
            PackageManager::Portage => UninstallSpec::new(
                "emerge",
                vec!["--unmerge".to_string(), package.to_string()],
                true,
                files,
            ),
            PackageManager::Flatpak => {
                let mut args = vec!["uninstall".to_string(), "-y".to_string()];

                if !keep_data {
                    args.push("--delete-data".to_string());
                }

                args.push(flatpak_scope(&entry.path).to_string());
                args.push(package.to_string());

                UninstallSpec::new(
                    "flatpak",
                    args,
                    false,
                    if keep_data {
                        "the package (user data is kept)"
                    } else {
                        "the package and its user data"
                    },
                )
            }
            PackageManager::Snap => UninstallSpec::new(
                "snap",
                vec!["remove".to_string(), package.to_string()],
                true,
                files,
            ),
            PackageManager::Nix => unreachable!("Nix uninstall is planned before package lookup"),
        }
    }
}

/// Builds the uninstall command for an entry without executing it.
///
/// # Errors
///
/// Returns an error when the source does not support uninstalling, the package
/// manager cannot be resolved, or the entry's local directory is unavailable.
pub fn plan_uninstall(
    entry: &DesktopEntry,
    apps: &[DesktopEntry],
    keep_data: bool,
) -> Result<UninstallPlan, UninstallError> {
    match entry.source {
        Source::Local => {
            let apps_dir = local_apps_dir().map_err(|_| UninstallError::LocalAppsDir)?;
            let home = home_dir();

            local_uninstall(entry, &apps_dir, home.as_deref())
        }
        Source::Package(manager) => manager.plan_uninstall(entry, apps, keep_data),
        Source::System | Source::Unknown => {
            let _ = package_of(entry)?;

            Err(UninstallError::UnsupportedSource(
                entry.source.as_str().to_string(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::slice::from_ref;

    use super::super::super::UninstallError;
    use super::super::super::discovery::home_dir;
    use super::super::super::entry::DesktopEntry;
    use super::super::super::source::{PackageManager, Source};
    use super::{UninstallPlan, plan_uninstall};

    fn entry(id: &str, source: Source, package: Option<&str>, path: &str) -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from(path),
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
            source,
            package_name: package.map(str::to_string),
            kind: "native".to_string(),
            overrides: Vec::new(),
        }
    }

    #[test]
    fn builds_system_package_plan() {
        let app = entry(
            "vim",
            Source::Package(PackageManager::Pacman),
            Some("vim"),
            "/usr/share/applications/vim.desktop",
        );
        let plan = plan_uninstall(&app, from_ref(&app), false).unwrap();

        assert_eq!(plan.program, "pacman");
        assert_eq!(plan.args, ["-R", "--noconfirm", "vim"]);
        assert!(plan.needs_root);
        assert_eq!(plan.affected, ["vim"]);
    }

    #[test]
    fn uses_flatpak_scope_and_deletes_data() {
        let home = home_dir().unwrap();
        let user_path =
            home.join(".local/share/flatpak/exports/share/applications/org.example.App.desktop");
        let user = entry(
            "org.example.App",
            Source::Package(PackageManager::Flatpak),
            Some("org.example.App"),
            &user_path.to_string_lossy(),
        );
        let plan = plan_uninstall(&user, from_ref(&user), false).unwrap();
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
            Source::Package(PackageManager::Flatpak),
            Some("org.example.App"),
            "/var/lib/flatpak/exports/share/applications/org.example.App.desktop",
        );
        let plan = plan_uninstall(&system, from_ref(&system), false).unwrap();

        assert_eq!(plan.args[3], "--system");
    }

    #[test]
    fn keeps_flatpak_data_when_requested() {
        let path = "/var/lib/flatpak/exports/share/applications/org.example.App.desktop";
        let user = entry(
            "org.example.App",
            Source::Package(PackageManager::Flatpak),
            Some("org.example.App"),
            path,
        );
        let plan = plan_uninstall(&user, from_ref(&user), true).unwrap();

        assert!(!plan.args.contains(&"--delete-data".to_string()));
        assert!(plan.removes.contains("kept"));
    }

    #[test]
    fn removes_local_desktop_entries() {
        let root = env::temp_dir().join(format!("applist-uninstall-local-{}", std::process::id()));
        let apps_dir = root.join(".local/share/applications");
        let desktop = apps_dir.join("mine.desktop");
        fs::create_dir_all(&apps_dir).unwrap();
        let app = entry("mine", Source::Local, None, &desktop.to_string_lossy());

        let plan = super::local_uninstall(&app, &apps_dir, Some(&root)).unwrap();

        assert_eq!(plan.program, "rm");
        assert_eq!(plan.args, ["-f", "--", desktop.to_string_lossy().as_ref()]);
        assert!(!plan.needs_root);
        assert_eq!(plan.affected, ["mine"]);
        assert!(plan.removes.contains("only the .desktop file"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_appimage_binary_and_desktop_file() {
        let root = env::temp_dir().join(format!("applist-uninstall-{}", std::process::id()));
        let apps_dir = root.join(".local/share/applications");
        let bin_dir = root.join("Applications");
        fs::create_dir_all(&apps_dir).unwrap();
        fs::create_dir_all(&bin_dir).unwrap();
        let appimage = bin_dir.join("Demo.AppImage");
        fs::write(&appimage, b"").unwrap();
        let desktop = apps_dir.join("demo.desktop");
        let mut app = entry("demo", Source::Local, None, &desktop.to_string_lossy());

        app.kind = "appimage".to_string();
        app.exec = Some(format!("{} %U", appimage.display()));

        let plan = super::local_uninstall(&app, &apps_dir, Some(&root)).unwrap();

        assert_eq!(plan.program, "rm");
        assert!(plan.args.contains(&appimage.to_string_lossy().into_owned()));
        assert!(plan.args.contains(&desktop.to_string_lossy().into_owned()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_local_entry_outside_applications_dir() {
        let root =
            env::temp_dir().join(format!("applist-uninstall-outside-{}", std::process::id()));
        let apps_dir = root.join("applications");
        fs::create_dir_all(&apps_dir).unwrap();
        let outside = root.join("elsewhere/demo.desktop");
        let app = entry("demo", Source::Local, None, &outside.to_string_lossy());

        let error = super::local_uninstall(&app, &apps_dir, Some(&root)).unwrap_err();

        assert!(matches!(error, UninstallError::LocalOutsideAppsDir { .. }));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn keeps_appimage_binary_outside_home() {
        let root = env::temp_dir().join(format!("applist-uninstall-home-{}", std::process::id()));
        let apps_dir = root.join(".local/share/applications");
        let outside = env::temp_dir().join(format!(
            "applist-uninstall-outside-bin-{}",
            std::process::id()
        ));
        fs::create_dir_all(&apps_dir).unwrap();
        fs::write(&outside, b"").unwrap();
        let desktop = apps_dir.join("demo.desktop");
        let mut app = entry("demo", Source::Local, None, &desktop.to_string_lossy());

        app.kind = "appimage".to_string();
        app.exec = Some(outside.to_string_lossy().into_owned());

        let plan = super::local_uninstall(&app, &apps_dir, Some(&root)).unwrap();

        assert_eq!(plan.args, ["-f", "--", desktop.to_string_lossy().as_ref()]);

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&outside);
    }

    #[test]
    fn rejects_nix_entries_from_declarative_profiles() {
        for path in [
            "/run/current-system/sw/share/applications/demo.desktop",
            "/etc/profiles/per-user/user/share/applications/demo.desktop",
            "/nix/var/nix/profiles/system/sw/share/applications/demo.desktop",
            "/nix/var/nix/profiles/default/share/applications/demo.desktop",
            "/nix/var/nix/profiles/per-user/user/home-manager/share/applications/demo.desktop",
            "/home/user/.local/state/nix/profiles/home-manager/share/applications/demo.desktop",
        ] {
            let app = entry("demo", Source::Package(PackageManager::Nix), None, path);
            let error = plan_uninstall(&app, from_ref(&app), false).unwrap_err();

            assert!(
                matches!(error, UninstallError::NixSystemProfile { .. }),
                "for path {path}"
            );
        }
    }

    #[test]
    fn rejects_local_entry_with_control_characters() {
        let root =
            env::temp_dir().join(format!("applist-uninstall-control-{}", std::process::id()));
        let apps_dir = root.join(".local/share/applications");
        let desktop = apps_dir.join("bad\nname.desktop");
        let app = entry("bad", Source::Local, None, &desktop.to_string_lossy());
        let error = super::local_uninstall(&app, &apps_dir, Some(&root)).unwrap_err();

        assert!(matches!(error, UninstallError::InvalidLocalPath { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_home_manager_profile_symlink_target() {
        use std::os::unix::fs::symlink;

        let root = env::temp_dir().join(format!(
            "applist-home-manager-profile-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let profile = root.join(".nix-profile");
        symlink(root.join("profiles/home-manager"), &profile).unwrap();
        let path = profile.join("share/applications/demo.desktop");
        let app = entry(
            "demo",
            Source::Package(PackageManager::Nix),
            None,
            &path.to_string_lossy(),
        );
        let error = plan_uninstall(&app, from_ref(&app), false).unwrap_err();

        assert!(matches!(error, UninstallError::NixSystemProfile { .. }));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_nix_profile_json_v3_fixture() {
        let json = include_bytes!("../../../tests/fixtures/nix_profile_v3.json");
        let profile = "/home/user/.nix-profile";
        let plan = super::parse_nix_profile(
            json,
            profile,
            std::path::Path::new("/nix/store/xrb636k3qhq1zp44466r4ira4hz8wirg-coreutils-full-9.12"),
        );

        assert_eq!(
            plan,
            Some(super::NixCommand {
                program: "nix",
                package: "coreutils-full".to_string(),
                args: vec![
                    "--extra-experimental-features".to_string(),
                    "nix-command flakes".to_string(),
                    "profile".to_string(),
                    "remove".to_string(),
                    "--profile".to_string(),
                    profile.to_string(),
                    "coreutils-full".to_string(),
                ],
                needs_root: false,
            })
        );
        assert_eq!(
            super::parse_nix_profile(json, profile, std::path::Path::new("/nix/store/missing")),
            None
        );
    }

    #[test]
    fn parses_nix_profile_json_v2_fixture() {
        let json = include_bytes!("../../../tests/fixtures/nix_profile_v2.json");
        let profile = "/home/user/.nix-profile";
        let plan = super::parse_nix_profile(
            json,
            profile,
            std::path::Path::new("/nix/store/bbb-other-1.0"),
        );

        assert_eq!(
            plan,
            Some(super::NixCommand {
                program: "nix",
                package: "1".to_string(),
                args: vec![
                    "--extra-experimental-features".to_string(),
                    "nix-command flakes".to_string(),
                    "profile".to_string(),
                    "remove".to_string(),
                    "--profile".to_string(),
                    profile.to_string(),
                    "1".to_string(),
                ],
                needs_root: false,
            })
        );
    }

    #[test]
    fn rejects_malformed_or_ambiguous_nix_profiles() {
        let profile = "/home/user/.nix-profile";
        let store = std::path::Path::new("/nix/store/aaa-hello-2.12");

        for json in [
            br#"{"version": 1, "elements": {}}"#.as_slice(),
            br#"{"elements": []}"#.as_slice(),
            br#"{"version": 4, "elements": {}}"#.as_slice(),
            br#"{"version": 3, "elements": []}"#.as_slice(),
            br#"{"version": 2, "elements": {}}"#.as_slice(),
            br#"{"version": 3, "elements": {"a": {"storePaths": ["/nix/store/aaa-hello-2.12"]}, "b": {"storePaths": ["/nix/store/aaa-hello-2.12"]}}}"#.as_slice(),
            br#"{"version": 2, "elements": [{"storePaths": ["/nix/store/aaa-hello-2.12"]}, {"storePaths": ["/nix/store/aaa-hello-2.12"]}]}"#.as_slice(),
            br#"{"version": 3, "elements": {"bad name": {"storePaths": ["/nix/store/aaa-hello-2.12"]}}}"#.as_slice(),
        ] {
            assert_eq!(super::parse_nix_profile(json, profile, store), None);
        }
    }

    #[test]
    fn parses_nix_env_output() {
        let output = include_str!("../../../tests/fixtures/nix_env.txt");
        let profile = "/home/user/.nix-profile";
        let plan = super::parse_nix_env_output(
            output,
            profile,
            std::path::Path::new("/nix/store/xrb636k3qhq1zp44466r4ira4hz8wirg-coreutils-full-9.12"),
        );

        assert_eq!(
            plan,
            Some(super::NixCommand {
                program: "nix-env",
                package: "coreutils-full-9.12".to_string(),
                args: vec![
                    "--profile".to_string(),
                    profile.to_string(),
                    "--uninstall".to_string(),
                    "coreutils-full-9.12".to_string(),
                ],
                needs_root: false,
            })
        );
        assert_eq!(
            super::parse_nix_env_output(
                "other /nix/store/aaa\nother /nix/store/aaa\n",
                profile,
                std::path::Path::new("/nix/store/aaa")
            ),
            None
        );
        assert_eq!(
            super::parse_nix_env_output(
                "bad name /nix/store/aaa\n",
                profile,
                std::path::Path::new("/nix/store/aaa")
            ),
            None
        );
    }

    #[test]
    fn rejects_invalid_package_names_before_planning() {
        let app = entry(
            "demo",
            Source::Package(PackageManager::Pacman),
            Some("--dbpath=/tmp"),
            "/usr/share/applications/demo.desktop",
        );
        let error = plan_uninstall(&app, from_ref(&app), false).unwrap_err();

        assert!(matches!(error, UninstallError::InvalidPackage { .. }));
    }

    #[test]
    fn lists_all_entries_owned_by_the_same_package() {
        let one = entry(
            "vim",
            Source::Package(PackageManager::Pacman),
            Some("vim"),
            "/usr/share/applications/vim.desktop",
        );
        let two = entry(
            "gvim",
            Source::Package(PackageManager::Pacman),
            Some("vim"),
            "/usr/share/applications/gvim.desktop",
        );
        let plan: UninstallPlan = plan_uninstall(&one, &[one.clone(), two.clone()], false).unwrap();

        assert_eq!(plan.affected, ["vim", "gvim"]);
    }
}
