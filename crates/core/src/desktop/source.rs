use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use super::discovery::{data_dirs, data_home, home_dir};

fn os_release_ids() -> Vec<String> {
    let Ok(content) = fs::read_to_string("/etc/os-release") else {
        return Vec::new();
    };

    let mut ids = Vec::new();

    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        if key != "ID" && key != "ID_LIKE" {
            continue;
        }

        let value = value.trim_matches('"').to_lowercase();

        ids.extend(value.split_whitespace().map(str::to_string));
    }

    ids
}

fn system_package_manager() -> &'static str {
    static SOURCE: OnceLock<&'static str> = OnceLock::new();

    SOURCE.get_or_init(|| {
        let ids = os_release_ids();
        let has = |name: &str| ids.iter().any(|id| id == name);

        if ["debian", "ubuntu", "linuxmint", "raspbian", "pop"]
            .iter()
            .any(|id| has(id))
        {
            "apt"
        } else if [
            "arch",
            "manjaro",
            "endeavouros",
            "garuda",
            "cachyos",
            "artix",
        ]
        .iter()
        .any(|id| has(id))
        {
            "pacman"
        } else if [
            "fedora",
            "rhel",
            "centos",
            "rocky",
            "almalinux",
            "nobara",
            "bazzite",
        ]
        .iter()
        .any(|id| has(id))
        {
            "dnf"
        } else if ["opensuse", "suse", "sles"].iter().any(|id| has(id)) {
            "zypper"
        } else if ["alpine", "postmarketos"].iter().any(|id| has(id)) {
            "apk"
        } else if has("void") {
            "xbps"
        } else if ["gentoo", "funtoo"].iter().any(|id| has(id)) {
            "portage"
        } else {
            "system"
        }
    })
}

fn is_flatpak_path(path: &Path, home: Option<&Path>, data_home: Option<&Path>) -> bool {
    path.starts_with("/var/lib/flatpak")
        || data_home.is_some_and(|root| path.starts_with(root.join("flatpak")))
        || home.is_some_and(|root| path.starts_with(root.join(".local/share/flatpak")))
}

fn is_snap_path(path: &Path) -> bool {
    path.starts_with("/var/lib/snapd") || path.starts_with("/snap")
}

fn is_nix_path(path: &Path, home: Option<&Path>) -> bool {
    path.starts_with("/nix")
        || path.starts_with("/run/current-system")
        || path.starts_with("/etc/profiles/per-user")
        || home.is_some_and(|root| path.starts_with(root.join(".nix-profile")))
}

/// Returns the origin label for a .desktop file path.
pub fn source_for_path(path: &Path) -> String {
    let home = home_dir();
    let data_home = data_home();

    if is_flatpak_path(path, home.as_deref(), data_home.as_deref()) {
        return "flatpak".to_string();
    }

    if is_snap_path(path) {
        return "snap".to_string();
    }

    if is_nix_path(path, home.as_deref()) {
        return "nix".to_string();
    }

    if data_home
        .as_deref()
        .is_some_and(|root| path.starts_with(root.join("applications")))
    {
        return "local".to_string();
    }

    if data_dirs()
        .iter()
        .any(|root| path.starts_with(root.join("applications")))
    {
        return system_package_manager().to_string();
    }

    "unknown".to_string()
}
