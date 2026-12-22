use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use freedesktop_desktop_entry::Iter;
use serde::{Deserialize, Serialize};
use xdg::BaseDirectories;

use super::entry::DesktopEntry;
use super::kind::kind_for;
use super::package::resolve_packages;
use super::parser::parse_desktop_entry_content;
use super::source::Source;

const DISCOVERY_CACHE_VERSION: u32 = 1;
const PACKAGE_RETRY_TTL: Duration = Duration::from_secs(300);

pub(super) fn home_dir() -> Option<PathBuf> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();

    HOME.get_or_init(|| {
        env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    })
    .clone()
}

fn non_empty_env(key: &str) -> Option<OsString> {
    env::var_os(key).filter(|v| !v.is_empty())
}

pub(super) fn data_home() -> Option<PathBuf> {
    static DATA_HOME: OnceLock<Option<PathBuf>> = OnceLock::new();

    DATA_HOME
        .get_or_init(|| BaseDirectories::new().get_data_home())
        .clone()
}

pub(super) fn data_dirs() -> Vec<PathBuf> {
    static DATA_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

    DATA_DIRS
        .get_or_init(|| BaseDirectories::new().get_data_dirs())
        .clone()
}

/// Directories to scan for .desktop files, highest priority first.
pub fn search_dirs() -> Vec<PathBuf> {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

    DIRS.get_or_init(|| {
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
    })
    .clone()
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

#[derive(Debug, Clone, Serialize, Deserialize)]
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

type ContentStamp = (Option<SystemTime>, u64);
type ContentCache = HashMap<PathBuf, (ContentStamp, Arc<str>)>;

fn content_cache() -> &'static Mutex<ContentCache> {
    static CACHE: OnceLock<Mutex<ContentCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cached_content_with_stamp(
    path: &Path,
    modified: Option<SystemTime>,
    len: u64,
) -> Option<Arc<str>> {
    {
        let cache = content_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if let Some((stamp, content)) = cache.get(path)
            && stamp.0 == modified
            && stamp.1 == len
        {
            return Some(content.clone());
        }
    }

    let content: Arc<str> = Arc::from(fs::read_to_string(path).ok()?);
    let mut cache = content_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    cache.insert(path.to_path_buf(), ((modified, len), content.clone()));

    Some(content)
}

pub(super) fn cached_content(path: &Path) -> Option<Arc<str>> {
    let (modified, len) = file_stamp(path)?;

    cached_content_with_stamp(path, modified, len)
}

fn file_stamp(path: &Path) -> Option<(Option<SystemTime>, u64)> {
    let metadata = fs::metadata(path).ok()?;

    Some((metadata.modified().ok(), metadata.len()))
}

fn cache_dirty() -> &'static AtomicBool {
    static DIRTY: AtomicBool = AtomicBool::new(false);

    &DIRTY
}

fn mark_cache_dirty() {
    cache_dirty().store(true, Ordering::Release);
}

#[derive(Debug, Serialize, Deserialize)]
struct DiskParse {
    modified: Option<(u64, u32)>,
    len: u64,
    file: CachedFile,
}

#[derive(Debug, Serialize, Deserialize)]
struct DiskPackage {
    source: Source,
    modified: (u64, u32),
    package: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct DiskCache {
    version: u32,
    files: Vec<(PathBuf, DiskParse)>,
    packages: Vec<(PathBuf, DiskPackage)>,
}

fn time_to_parts(time: SystemTime) -> Option<(u64, u32)> {
    let elapsed = time.duration_since(UNIX_EPOCH).ok()?;

    Some((elapsed.as_secs(), elapsed.subsec_nanos()))
}

fn parts_to_time(secs: u64, nanos: u32) -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

fn disk_cache_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".cache")))?;

    Some(base.join("applist").join("discovery-v1.json"))
}

fn decode_disk_cache(bytes: &[u8]) -> Option<DiskCache> {
    let disk = serde_json::from_slice::<DiskCache>(bytes).ok()?;

    (disk.version == DISCOVERY_CACHE_VERSION).then_some(disk)
}

fn ensure_disk_cache_loaded() {
    static LOADED: Once = Once::new();

    LOADED.call_once(|| {
        let Some(path) = disk_cache_path() else {
            return;
        };
        let Ok(bytes) = fs::read(path) else {
            return;
        };
        let Some(disk) = decode_disk_cache(&bytes) else {
            return;
        };

        {
            let mut cache = parse_cache()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            for (path, parse) in disk.files {
                let Some((secs, nanos)) = parse.modified else {
                    continue;
                };
                let Some(modified) = parts_to_time(secs, nanos) else {
                    continue;
                };

                if let CachedFile::Entry(entry) = &parse.file
                    && entry.source != Source::from_path(&path)
                {
                    continue;
                }

                cache.entry(path).or_insert(CachedParse {
                    modified: Some(modified),
                    len: parse.len,
                    file: parse.file,
                });
            }
        }

        {
            let mut cache = package_cache()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            for (path, package) in disk.packages {
                let Some(modified) = parts_to_time(package.modified.0, package.modified.1) else {
                    continue;
                };

                cache.entry(path).or_insert(CachedPackage {
                    source: package.source,
                    modified,
                    package: package.package,
                });
            }
        }
    });
}

fn persist_disk_cache() {
    if !cache_dirty().swap(false, Ordering::AcqRel) {
        return;
    }

    let Some(path) = disk_cache_path() else {
        return;
    };

    let files: Vec<(PathBuf, DiskParse)> = {
        let cache = parse_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        cache
            .iter()
            .filter_map(|(path, parse)| {
                let modified = parse.modified.and_then(time_to_parts)?;

                Some((
                    path.clone(),
                    DiskParse {
                        modified: Some(modified),
                        len: parse.len,
                        file: parse.file.clone(),
                    },
                ))
            })
            .collect()
    };
    let packages: Vec<(PathBuf, DiskPackage)> = {
        let cache = package_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        cache
            .iter()
            .filter_map(|(path, package)| {
                let modified = time_to_parts(package.modified)?;

                Some((
                    path.clone(),
                    DiskPackage {
                        source: package.source,
                        modified,
                        package: package.package.clone(),
                    },
                ))
            })
            .collect()
    };
    let disk = DiskCache {
        version: DISCOVERY_CACHE_VERSION,
        files,
        packages,
    };
    let Ok(bytes) = serde_json::to_vec(&disk) else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };

    let _ = fs::create_dir_all(parent);

    let temporary = path.with_file_name(format!(
        "{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("cache"),
        std::process::id()
    ));

    if fs::write(&temporary, &bytes).is_err() {
        let _ = fs::remove_file(&temporary);
        return;
    }

    if fs::rename(&temporary, &path).is_err() {
        let _ = fs::remove_file(&temporary);
    }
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

    let Some(content) = cached_content_with_stamp(path, modified, len) else {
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
    mark_cache_dirty();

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct FailedPackage {
    source: Source,
    modified: SystemTime,
    checked: SystemTime,
}

fn package_cache() -> &'static Mutex<HashMap<PathBuf, CachedPackage>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedPackage>>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn failed_package_cache() -> &'static Mutex<HashMap<PathBuf, FailedPackage>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, FailedPackage>>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn resolve_packages_cached_with<F>(
    items: &[(PathBuf, Source)],
    resolve: F,
) -> HashMap<PathBuf, String>
where
    F: FnMut(&[(PathBuf, Source)]) -> HashMap<PathBuf, String>,
{
    resolve_packages_cached_at(items, resolve, SystemTime::now())
}

fn resolve_packages_cached_at<F>(
    items: &[(PathBuf, Source)],
    mut resolve: F,
    now: SystemTime,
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
        let mut failed = failed_package_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cached_len = cache.len();

        cache.retain(|path, _| path.exists());
        failed.retain(|path, _| path.exists());

        if cache.len() != cached_len {
            mark_cache_dirty();
        }

        for (path, source) in items {
            let Some(modified) = modified_time(path) else {
                cache.remove(path);
                failed.remove(path);
                continue;
            };

            match cache.get(path) {
                Some(cached) if cached.source == *source && cached.modified == modified => {
                    resolved.insert(path.clone(), cached.package.clone());
                }
                _ => {
                    let recently_failed = failed.get(path).is_some_and(|entry| {
                        entry.source == *source
                            && entry.modified == modified
                            && now
                                .duration_since(entry.checked)
                                .is_ok_and(|age| age < PACKAGE_RETRY_TTL)
                    });

                    if !recently_failed {
                        missing.push((path.clone(), *source, modified));
                    }
                }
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
    let mut failed = failed_package_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    for (path, source, before) in &missing {
        // Only successful lookups are cached: a package manager that was
        // temporarily missing must be retried after the negative TTL.
        let Some(package) = queried.get(path) else {
            cache.remove(path);
            failed.insert(
                path.clone(),
                FailedPackage {
                    source: *source,
                    modified: *before,
                    checked: now,
                },
            );
            continue;
        };

        resolved.insert(path.clone(), package.clone());

        // Skip files modified while the query ran: the result may describe the
        // old contents, so caching it under the new mtime would go stale.
        let Some(after) = modified_time(path) else {
            cache.remove(path);
            failed.remove(path);
            continue;
        };

        if &after != before {
            cache.remove(path);
            failed.remove(path);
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
        failed.remove(path);
        mark_cache_dirty();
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

fn scan_dirs(dirs: &[PathBuf]) -> Vec<DesktopEntry> {
    let mut seen_ids: HashMap<String, Option<usize>> = HashMap::new();
    let mut apps: Vec<DesktopEntry> = Vec::new();

    for dir in dirs {
        for (id, path) in files_with_ids(dir) {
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

    apps
}

fn scan_applications() -> Vec<DesktopEntry> {
    scan_dirs(&search_dirs())
}

/// Scans XDG and well-known application directories without querying packages.
///
/// Package names stay empty; use [`package_names_for`] to resolve them later.
pub fn applications_without_packages() -> Vec<DesktopEntry> {
    ensure_disk_cache_loaded();

    let apps = scan_applications();

    persist_disk_cache();

    apps
}

/// Scans XDG and well-known application directories, deduplicated by desktop file ID.
pub fn applications() -> Vec<DesktopEntry> {
    ensure_disk_cache_loaded();

    let apps = scan_applications();
    let apps = finalize_entries(apps);

    persist_disk_cache();

    apps
}

/// Resolves owning package names for entries, reusing the persistent cache.
pub fn package_names_for(entries: &[DesktopEntry]) -> HashMap<PathBuf, String> {
    ensure_disk_cache_loaded();

    let items: Vec<_> = entries
        .iter()
        .map(|entry| (entry.path.clone(), entry.source))
        .collect();
    let packages = resolve_packages_cached(&items);

    persist_disk_cache();

    packages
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

/// Scans the given directories in priority order, recording shadowed files on the winner.
///
/// Package names are resolved for the winning entries using the normal package lookup.
pub fn applications_in_dirs(dirs: &[PathBuf]) -> Vec<DesktopEntry> {
    let apps = scan_dirs(dirs);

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
        use std::time::Duration;

        use super::{PACKAGE_RETRY_TTL, resolve_packages_cached_at};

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
        let start = SystemTime::now();

        let first = resolve_packages_cached_at(&items, &mut resolve, start);
        let cached =
            resolve_packages_cached_at(&items, &mut resolve, start + Duration::from_secs(60));

        assert!(first.is_empty());
        assert!(cached.is_empty());
        assert_eq!(calls.get(), 1);

        let second = resolve_packages_cached_at(
            &items,
            &mut resolve,
            start + PACKAGE_RETRY_TTL + Duration::from_secs(1),
        );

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

    #[test]
    fn pins_disk_cache_version() {
        assert_eq!(super::DISCOVERY_CACHE_VERSION, 1);
    }

    #[test]
    fn rejects_corrupt_and_outdated_disk_cache() {
        use super::{DISCOVERY_CACHE_VERSION, DiskCache, decode_disk_cache};

        assert!(decode_disk_cache(b"not json").is_none());

        let outdated = DiskCache {
            version: DISCOVERY_CACHE_VERSION + 1,
            files: Vec::new(),
            packages: Vec::new(),
        };
        let bytes = serde_json::to_vec(&outdated).unwrap();

        assert!(decode_disk_cache(&bytes).is_none());

        let current = DiskCache {
            version: DISCOVERY_CACHE_VERSION,
            files: Vec::new(),
            packages: Vec::new(),
        };
        let bytes = serde_json::to_vec(&current).unwrap();

        assert!(decode_disk_cache(&bytes).is_some());
    }
}
