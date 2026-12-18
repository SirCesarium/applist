use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};

use freedesktop_desktop_entry::Iter;
use xdg::BaseDirectories;

use super::entry::DesktopEntry;
use super::kind::kind_for;
use super::package::resolve_packages;
use super::parser::parse_desktop_entry;
use super::source::source_for_path;

pub(super) fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn non_empty_env(key: &str) -> Option<OsString> {
    env::var_os(key).filter(|v| !v.is_empty())
}

pub(super) fn data_home() -> Option<PathBuf> {
    BaseDirectories::new().get_data_home()
}

pub(super) fn data_dirs() -> Vec<PathBuf> {
    BaseDirectories::new().get_data_dirs()
}

/// Directories to scan for .desktop files, highest priority first.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Some(home) = data_home() {
        dirs.push(home.join("applications"));
        dirs.push(home.join("flatpak/exports/share/applications"));
    }

    if let Some(home) = home_dir() {
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
        dirs.push(home.join(".nix-profile/share/applications"));
    }

    for dir in data_dirs() {
        dirs.push(dir.join("applications"));
    }

    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));
    dirs.push(PathBuf::from("/run/current-system/sw/share/applications"));

    if let Some(user) = non_empty_env("USER") {
        let mut profile = PathBuf::from("/etc/profiles/per-user");
        profile.push(user);
        dirs.push(profile.join("share/applications"));
    }

    let mut seen = HashSet::new();

    dirs.retain(|dir| seen.insert(dir.clone()));

    dirs
}

const XWAYLAND_SHIM_MARKER: &str = "X-XWAYLAND-ICON-SHIM=1";

fn is_xwayland_shim(path: &Path) -> bool {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("xwayland-icon-shim-"))
    {
        return true;
    }

    fs::read_to_string(path).is_ok_and(|content| {
        content
            .lines()
            .any(|line| line.trim() == XWAYLAND_SHIM_MARKER)
    })
}

pub(crate) fn files_with_ids(dir: &Path) -> Vec<(String, PathBuf)> {
    let prefix = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());

    Iter::new(iter::once(dir.to_path_buf()))
        .filter(|path| !is_xwayland_shim(path))
        .filter_map(|path| {
            let rel = path.strip_prefix(&prefix).ok()?;
            let id = rel.to_string_lossy().replace('/', "-");

            Some((id, path))
        })
        .collect()
}

fn enrich_entry(mut entry: DesktopEntry, path: &Path) -> DesktopEntry {
    entry.source = source_for_path(path);
    entry.kind = kind_for(path, entry.exec.as_deref(), &entry.source);

    entry
}

fn finalize_entries(mut entries: Vec<DesktopEntry>) -> Vec<DesktopEntry> {
    let items: Vec<_> = entries
        .iter()
        .map(|entry| (entry.path.clone(), entry.source.clone()))
        .collect();
    let packages = resolve_packages(&items);

    for entry in &mut entries {
        entry.package_name = packages.get(&entry.path).cloned();
    }

    entries
}

/// Scans XDG and well-known application directories, deduplicated by desktop file ID.
pub fn applications() -> Vec<DesktopEntry> {
    let mut seen_ids: HashMap<String, Option<usize>> = HashMap::new();
    let mut apps: Vec<DesktopEntry> = Vec::new();

    for dir in search_dirs() {
        for (id, path) in files_with_ids(&dir) {
            if let Some(existing) = seen_ids.get(&id) {
                // A higher-priority entry masks lower-priority files with the same ID.
                if let Some(index) = existing {
                    apps[*index].overrides.push(path);
                }

                continue;
            }

            let index = parse_desktop_entry(&path)
                .map(|entry| enrich_entry(entry, &path))
                .map(|entry| {
                    apps.push(entry);
                    apps.len() - 1
                });

            seen_ids.insert(id, index);
        }
    }

    finalize_entries(apps)
}

pub fn applications_in_dir(dir: &Path) -> Vec<DesktopEntry> {
    let apps = files_with_ids(dir)
        .into_iter()
        .filter_map(|(_, path)| {
            let entry = parse_desktop_entry(&path)?;

            Some(enrich_entry(entry, &path))
        })
        .collect();

    finalize_entries(apps)
}
