use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use freedesktop_desktop_entry::Iter;
use xdg::BaseDirectories;

use super::entry::DesktopEntry;
use super::kind::kind_for;
use super::package::resolve_packages;
use super::parser::parse_desktop_entry_content;
use super::source::Source;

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

fn is_xwayland_shim_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("xwayland-icon-shim-"))
}

fn is_xwayland_shim_content(content: &str) -> bool {
    content
        .lines()
        .any(|line| line.trim() == XWAYLAND_SHIM_MARKER)
}

pub(crate) fn files_with_ids(dir: &Path) -> Vec<(String, PathBuf)> {
    let prefix = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());

    Iter::new(iter::once(dir.to_path_buf()))
        .filter(|path| !is_xwayland_shim_name(path))
        .filter_map(|path| {
            let rel = path.strip_prefix(&prefix).ok()?;
            let id = rel.to_string_lossy().replace('/', "-");

            Some((id, path))
        })
        .collect()
}

#[derive(Debug, Clone)]
enum CachedFile {
    Shim,
    Invalid,
    Entry(DesktopEntry),
}

#[derive(Debug, Clone)]
struct CachedParse {
    modified: Option<SystemTime>,
    len: u64,
    file: CachedFile,
}

fn parse_cache() -> &'static Mutex<HashMap<PathBuf, CachedParse>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedParse>>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn file_stamp(path: &Path) -> Option<(Option<SystemTime>, u64)> {
    let metadata = fs::metadata(path).ok()?;

    Some((metadata.modified().ok(), metadata.len()))
}

/// Reads and parses a desktop file once per modification time and size.
fn cached_entry(path: &Path) -> CachedFile {
    let Some((modified, len)) = file_stamp(path) else {
        return CachedFile::Invalid;
    };

    {
        let cache = parse_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if let Some(cached) = cache.get(path)
            && cached.modified == modified
            && cached.len == len
        {
            return cached.file.clone();
        }
    }

    let Ok(content) = fs::read_to_string(path) else {
        return CachedFile::Invalid;
    };

    let file = if is_xwayland_shim_content(&content) {
        CachedFile::Shim
    } else {
        match parse_desktop_entry_content(path, &content) {
            Some(entry) => CachedFile::Entry(enrich_entry(entry, path)),
            None => CachedFile::Invalid,
        }
    };

    {
        let mut cache = parse_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        cache.insert(
            path.to_path_buf(),
            CachedParse {
                modified,
                len,
                file: file.clone(),
            },
        );
    }

    file
}

fn enrich_entry(mut entry: DesktopEntry, path: &Path) -> DesktopEntry {
    entry.source = Source::from_path(path);
    entry.kind = kind_for(path, entry.exec.as_deref(), entry.source);

    entry
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedPackage {
    source: Source,
    modified: SystemTime,
    package: String,
}

fn package_cache() -> &'static Mutex<HashMap<PathBuf, CachedPackage>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedPackage>>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn resolve_packages_cached_with<F>(
    items: &[(PathBuf, Source)],
    mut resolve: F,
) -> HashMap<PathBuf, String>
where
    F: FnMut(&[(PathBuf, Source)]) -> HashMap<PathBuf, String>,
{
    let mut missing = Vec::new();
    let mut resolved = HashMap::new();

    {
        let mut cache = package_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        cache.retain(|path, _| path.exists());

        for (path, source) in items {
            let Some(modified) = modified_time(path) else {
                cache.remove(path);
                continue;
            };

            match cache.get(path) {
                Some(cached) if cached.source == *source && cached.modified == modified => {
                    resolved.insert(path.clone(), cached.package.clone());
                }
                _ => missing.push((path.clone(), *source, modified)),
            }
        }
    }

    if missing.is_empty() {
        return resolved;
    }

    let queried = resolve(
        &missing
            .iter()
            .map(|(path, source, _)| (path.clone(), *source))
            .collect::<Vec<_>>(),
    );
    let mut cache = package_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    for (path, source, before) in &missing {
        // Only successful lookups are cached: a package manager that was
        // temporarily missing must be retried on the next discovery pass.
        let Some(package) = queried.get(path) else {
            cache.remove(path);
            continue;
        };

        resolved.insert(path.clone(), package.clone());

        // Skip files modified while the query ran: the result may describe the
        // old contents, so caching it under the new mtime would go stale.
        let Some(after) = modified_time(path) else {
            cache.remove(path);
            continue;
        };

        if &after != before {
            cache.remove(path);
            continue;
        }

        cache.insert(
            path.clone(),
            CachedPackage {
                source: *source,
                modified: after,
                package: package.clone(),
            },
        );
    }

    resolved
}

fn resolve_packages_cached(items: &[(PathBuf, Source)]) -> HashMap<PathBuf, String> {
    resolve_packages_cached_with(items, resolve_packages)
}

fn finalize_entries(mut entries: Vec<DesktopEntry>) -> Vec<DesktopEntry> {
    let items: Vec<_> = entries
        .iter()
        .map(|entry| (entry.path.clone(), entry.source))
        .collect();
    let packages = resolve_packages_cached(&items);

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
            let file = cached_entry(&path);

            if matches!(file, CachedFile::Shim) {
                continue;
            }

            if let Some(existing) = seen_ids.get(&id) {
                // A higher-priority entry masks lower-priority files with the same ID.
                if let Some(index) = existing {
                    apps[*index].overrides.push(path);
                }

                continue;
            }

            let index = match file {
                CachedFile::Entry(entry) => {
                    apps.push(entry);
                    Some(apps.len() - 1)
                }
                _ => None,
            };

            seen_ids.insert(id, index);
        }
    }

    finalize_entries(apps)
}

pub fn applications_in_dir(dir: &Path) -> Vec<DesktopEntry> {
    let apps = files_with_ids(dir)
        .into_iter()
        .filter_map(|(_, path)| match cached_entry(&path) {
            CachedFile::Entry(entry) => Some(entry),
            _ => None,
        })
        .collect();

    finalize_entries(apps)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::resolve_packages_cached_with;
    use crate::desktop::source::{PackageManager, Source};

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("applist-discovery-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn caches_package_queries_until_source_changes() {
        let dir = temp_dir();
        let path = dir.join("demo.desktop");
        fs::write(&path, "[Desktop Entry]\nType=Application\nExec=true\n").unwrap();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = calls.clone();
        let mut resolve = move |items: &[(PathBuf, Source)]| {
            counter.set(counter.get() + 1);
            let mut map = HashMap::new();

            for (path, _) in items {
                map.insert(path.clone(), "demo-pkg".to_string());
            }

            map
        };

        let items = vec![(path.clone(), Source::Package(PackageManager::Pacman))];
        let first = resolve_packages_cached_with(&items, &mut resolve);
        let second = resolve_packages_cached_with(&items, &mut resolve);

        assert_eq!(calls.get(), 1);
        assert_eq!(first.get(Path::new(&path)), Some(&"demo-pkg".to_string()));
        assert_eq!(second, first);

        let other_source = vec![(path.clone(), Source::Package(PackageManager::Flatpak))];
        resolve_packages_cached_with(&other_source, &mut resolve);

        assert_eq!(calls.get(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retries_entries_that_initially_had_no_package() {
        let dir = temp_dir();
        let path = dir.join("demo.desktop");
        fs::write(&path, "[Desktop Entry]\nType=Application\nExec=true\n").unwrap();
        let items = vec![(path.clone(), Source::Package(PackageManager::Apt))];
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = calls.clone();
        let mut resolve = move |items: &[(PathBuf, Source)]| {
            counter.set(counter.get() + 1);

            if counter.get() == 1 {
                HashMap::new()
            } else {
                items
                    .iter()
                    .map(|(path, _)| (path.clone(), "demo-pkg".to_string()))
                    .collect()
            }
        };

        let first = resolve_packages_cached_with(&items, &mut resolve);
        let second = resolve_packages_cached_with(&items, &mut resolve);

        assert!(first.is_empty());
        assert_eq!(second.get(Path::new(&path)), Some(&"demo-pkg".to_string()));
        assert_eq!(calls.get(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn evicts_entries_for_deleted_files() {
        let dir = temp_dir();
        let path = dir.join("demo.desktop");
        fs::write(&path, "[Desktop Entry]\nType=Application\nExec=true\n").unwrap();
        let items = vec![(path.clone(), Source::Package(PackageManager::Apt))];
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = calls.clone();
        let mut resolve = move |items: &[(PathBuf, Source)]| {
            counter.set(counter.get() + 1);

            items
                .iter()
                .map(|(path, _)| (path.clone(), "demo-pkg".to_string()))
                .collect::<HashMap<_, _>>()
        };

        resolve_packages_cached_with(&items, &mut resolve);
        fs::remove_file(&path).unwrap();

        let after = resolve_packages_cached_with(&items, &mut resolve);

        assert!(after.is_empty());
        assert_eq!(calls.get(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
