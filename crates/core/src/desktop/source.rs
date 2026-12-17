use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use super::discovery::data_home;

fn has_component(path: &Path, name: &str) -> bool {
    path.components()
        .any(|component| component.as_os_str() == OsStr::new(name))
}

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

/// Returns the origin label for a .desktop file path.
pub fn source_for_path(path: &Path) -> String {
    if has_component(path, "flatpak") {
        return "flatpak".to_string();
    }

    if has_component(path, "snapd") || path.starts_with("/snap") {
        return "snap".to_string();
    }

    if has_component(path, "nix")
        || has_component(path, ".nix-profile")
        || has_component(path, "nix-profile")
        || path.starts_with("/run/current-system")
        || path.starts_with("/etc/profiles/per-user")
    {
        return "nix".to_string();
    }

    if let Some(data_home) = data_home() {
        if path.starts_with(data_home.join("applications")) {
            return "local".to_string();
        }
    }

    if path.starts_with("/usr/share/applications")
        || path.starts_with("/usr/local/share/applications")
    {
        return system_package_manager().to_string();
    }

    "unknown".to_string()
}
