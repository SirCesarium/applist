use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::super::entry::DesktopEntry;
use super::super::kind::exec_program;
use super::super::process::command_output;
use super::super::source::{PackageManager, Source, flatpak_scope};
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
    #[serde(default)]
    elements: HashMap<String, NixProfileElement>,
}

#[derive(Debug, Deserialize)]
struct NixProfileElement {
    #[serde(default, rename = "storePaths")]
    store_paths: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct NixCommand {
    program: &'static str,
    package: String,
    args: Vec<String>,
    needs_root: bool,
}

fn parse_nix_env_output(output: &str, store_root: &Path) -> Option<NixCommand> {
    for line in output.lines() {
        let mut tokens = line.split_whitespace();
        let Some(name) = tokens.next() else {
            continue;
        };

        if tokens.any(|token| Path::new(token) == store_root) {
            return Some(NixCommand {
                program: "nix-env",
                package: name.to_string(),
                args: vec!["--uninstall".to_string(), name.to_string()],
                needs_root: false,
            });
        }
    }

    None
}

fn parse_nix_profile(output: &[u8], store_root: &Path) -> Option<NixCommand> {
    let list: NixProfileList = serde_json::from_slice(output).ok()?;

    for (name, element) in list.elements {
        let belongs = element
            .store_paths
            .iter()
            .any(|path| Path::new(path) == store_root);

        if belongs {
            return Some(NixCommand {
                program: "nix",
                package: name.clone(),
                args: vec![
                    "--extra-experimental-features".to_string(),
                    "nix-command flakes".to_string(),
                    "profile".to_string(),
                    "remove".to_string(),
                    name,
                ],
                needs_root: false,
            });
        }
    }

    None
}

fn nix_profile_uninstall(store_root: &Path) -> Option<NixCommand> {
    let output = command_output(
        "nix",
        &[
            "--extra-experimental-features",
            "nix-command flakes",
            "profile",
            "list",
            "--json",
        ],
    )
    .ok()?;

    if !output.status.success() {
        return None;
    }

    parse_nix_profile(&output.stdout, store_root)
}

fn nix_uninstall(entry: &DesktopEntry) -> Result<NixCommand, UninstallError> {
    let canonical = std::fs::canonicalize(&entry.path).unwrap_or_else(|_| entry.path.clone());
    let store_root = parse_nix_store_root(&canonical).ok_or(UninstallError::NixNotStore)?;

    let output = command_output("nix-env", &["-q", "--out-path"]);

    if let Ok(output) = &output {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);

            if let Some(command) = parse_nix_env_output(&stdout, &store_root) {
                return Ok(command);
            }
        }
    }

    if let Some(command) = nix_profile_uninstall(&store_root) {
        return Ok(command);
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
pub fn plan_uninstall(
    entry: &DesktopEntry,
    apps: &[DesktopEntry],
    keep_data: bool,
) -> Result<UninstallPlan, UninstallError> {
    match entry.source {
        Source::Local => Ok(local_uninstall(entry)),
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
    use std::path::PathBuf;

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
        let plan = plan_uninstall(&app, &[app.clone()], false).unwrap();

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
            Source::Package(PackageManager::Flatpak),
            Some("org.example.App"),
            "/var/lib/flatpak/exports/share/applications/org.example.App.desktop",
        );
        let plan = plan_uninstall(&system, &[system.clone()], false).unwrap();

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
        let plan = plan_uninstall(&user, &[user.clone()], true).unwrap();

        assert!(!plan.args.contains(&"--delete-data".to_string()));
        assert!(plan.removes.contains("kept"));
    }

    #[test]
    fn removes_local_desktop_entries() {
        let app = entry(
            "mine",
            Source::Local,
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
        let mut app = entry("demo", Source::Local, None, &desktop.to_string_lossy());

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
            Some(super::NixCommand {
                program: "nix",
                package: "other".to_string(),
                args: vec![
                    "--extra-experimental-features".to_string(),
                    "nix-command flakes".to_string(),
                    "profile".to_string(),
                    "remove".to_string(),
                    "other".to_string(),
                ],
                needs_root: false,
            })
        );
    }

    #[test]
    fn parses_nix_env_output() {
        let output = "hello /nix/store/aaa-hello-2.12\nother /nix/store/bbb-other-1.0\n";
        let plan =
            super::parse_nix_env_output(output, std::path::Path::new("/nix/store/bbb-other-1.0"));

        assert_eq!(
            plan,
            Some(super::NixCommand {
                program: "nix-env",
                package: "other".to_string(),
                args: vec!["--uninstall".to_string(), "other".to_string()],
                needs_root: false,
            })
        );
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
