use std::path::{Path, PathBuf};
use std::process::Command;

use super::discovery::{data_home, home_dir};
use super::entry::DesktopEntry;

/// A resolved package-manager command for uninstalling an application.
#[derive(Debug, Clone)]
pub struct UninstallPlan {
    pub id: String,
    pub package: String,
    pub program: String,
    pub args: Vec<String>,
    pub needs_root: bool,
    pub affected: Vec<String>,
}

fn package_of(entry: &DesktopEntry) -> Result<String, String> {
    entry.package_name.clone().ok_or_else(|| {
        format!(
            "could not determine the owning package for {} ({})",
            entry.id, entry.source
        )
    })
}

fn flatpak_scope(path: &Path) -> &'static str {
    let user_data = data_home().is_some_and(|root| path.starts_with(root.join("flatpak")));
    let user_home = home_dir().is_some_and(|root| path.starts_with(root.join(".local/share/flatpak")));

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

fn nix_uninstall(entry: &DesktopEntry) -> Result<(String, Vec<String>, bool), String> {
    let canonical = std::fs::canonicalize(&entry.path).unwrap_or_else(|_| entry.path.clone());
    let store_root = parse_nix_store_root(&canonical).ok_or_else(|| {
        "nix entry is not backed by a /nix/store path; remove it via NixOS or home-manager"
            .to_string()
    })?;

    let output = Command::new("nix-env")
        .args(["-q", "--out-path"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| format!("failed to run nix-env: {error}"))?;

    if !output.status.success() {
        return Err(
            "nix-env query failed; this profile may be managed by NixOS, home-manager or nix profile"
                .to_string(),
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout);

    for line in stdout.lines() {
        let mut tokens = line.split_whitespace();
        let Some(name) = tokens.next() else {
            continue;
        };
        let belongs = tokens.any(|token| Path::new(token) == store_root);

        if belongs {
            return Ok((name.to_string(), vec!["--uninstall".to_string(), name.to_string()], false));
        }
    }

    Err(
        "package is not in the current nix-env profile; remove it from NixOS, home-manager or nix profile manually"
            .to_string(),
    )
}

/// Builds the uninstall command for an entry without executing it.
pub fn plan_uninstall(entry: &DesktopEntry, apps: &[DesktopEntry]) -> Result<UninstallPlan, String> {
    if entry.source == "nix" {
        let (package, args, needs_root) = nix_uninstall(entry)?;

        return Ok(UninstallPlan {
            id: entry.id.clone(),
            package,
            program: "nix-env".to_string(),
            args,
            needs_root,
            affected: vec![entry.id.clone()],
        });
    }

    if entry.source == "local" {
        return Err("local .desktop entries have no package manager to uninstall from".to_string());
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
            vec![
                "-R".to_string(),
                "--noconfirm".to_string(),
                package.clone(),
            ],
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
        "apk" => (
            "apk",
            vec!["del".to_string(), package.clone()],
            true,
        ),
        "xbps" => (
            "xbps-remove",
            vec!["-y".to_string(), package.clone()],
            true,
        ),
        "portage" => (
            "emerge",
            vec!["--unmerge".to_string(), package.clone()],
            true,
        ),
        "flatpak" => (
            "flatpak",
            vec![
                "uninstall".to_string(),
                "-y".to_string(),
                flatpak_scope(&entry.path).to_string(),
                package.clone(),
            ],
            false,
        ),
        "snap" => (
            "snap",
            vec!["remove".to_string(), package.clone()],
            true,
        ),
        other => {
            return Err(format!(
                "uninstalling from source '{other}' is not supported automatically"
            ));
        }
    };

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
        program: program.to_string(),
        args,
        needs_root,
        affected,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{plan_uninstall, UninstallPlan};
    use crate::desktop::DesktopEntry;

    fn entry(id: &str, source: &str, package: Option<&str>, path: &str) -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from(path),
            id: id.to_string(),
            name: Some(id.to_string()),
            is_hidden: false,
            no_display: false,
            icon: None,
            exec: None,
            try_exec: None,
            source: source.to_string(),
            package_name: package.map(str::to_string),
            kind: "native".to_string(),
            overrides: Vec::new(),
        }
    }

    #[test]
    fn builds_system_package_plan() {
        let app = entry("vim", "pacman", Some("vim"), "/usr/share/applications/vim.desktop");
        let plan = plan_uninstall(&app, &[app.clone()]).unwrap();

        assert_eq!(plan.program, "pacman");
        assert_eq!(plan.args, ["-R", "--noconfirm", "vim"]);
        assert!(plan.needs_root);
        assert_eq!(plan.affected, ["vim"]);
    }

    #[test]
    fn uses_flatpak_scope_from_desktop_path() {
        let home = super::home_dir().unwrap();
        let user_path = home.join(".local/share/flatpak/exports/share/applications/org.example.App.desktop");
        let user = entry(
            "org.example.App",
            "flatpak",
            Some("org.example.App"),
            &user_path.to_string_lossy(),
        );
        let plan = plan_uninstall(&user, &[user.clone()]).unwrap();
        let expected: Vec<String> = vec![
            "uninstall".to_string(),
            "-y".to_string(),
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
        let plan = plan_uninstall(&system, &[system.clone()]).unwrap();

        assert_eq!(plan.args[2], "--system");
    }

    #[test]
    fn rejects_local_entries_without_package() {
        let app = entry("mine", "local", None, "/home/user/.local/share/applications/mine.desktop");
        let error = plan_uninstall(&app, &[app.clone()]).unwrap_err();

        assert!(error.contains("local"));
    }

    #[test]
    fn lists_all_entries_owned_by_the_same_package() {
        let one = entry("vim", "pacman", Some("vim"), "/usr/share/applications/vim.desktop");
        let two = entry("gvim", "pacman", Some("vim"), "/usr/share/applications/gvim.desktop");
        let plan: UninstallPlan = plan_uninstall(&one, &[one.clone(), two.clone()]).unwrap();

        assert_eq!(plan.affected, ["vim", "gvim"]);
    }
}
