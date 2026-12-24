use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::iter;
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use super::entry::DesktopEntry;
use super::metadata::{local_size, parse_size, parse_u64, portage_size};
use super::package::valid_package_name;
use super::process::{command_stdout, command_stdout_partial};
use super::source::{PackageManager, Source, flatpak_scope};

/// Installed sizes in bytes keyed by application ID.
pub type AppSizes = HashMap<String, u64>;

const CHUNK_SIZE: usize = 200;
const SIZE_CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy)]
struct CachedPackageSize {
    size: u64,
    checked: SystemTime,
}

fn size_cache() -> &'static Mutex<HashMap<(PackageManager, String), CachedPackageSize>> {
    static CACHE: OnceLock<Mutex<HashMap<(PackageManager, String), CachedPackageSize>>> =
        OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolves installed sizes for the given applications.
///
/// Managers without a bulk or local size source (snap, nix, local entries
/// that are not `AppImages`) are omitted and keep their missing-size ordering.
#[must_use]
pub fn app_sizes(apps: &[DesktopEntry]) -> AppSizes {
    app_sizes_at(apps, SystemTime::now())
}

fn app_sizes_at(apps: &[DesktopEntry], now: SystemTime) -> AppSizes {
    let mut sizes = AppSizes::new();
    let mut by_manager: HashMap<PackageManager, Vec<&DesktopEntry>> = HashMap::new();

    for app in apps {
        match app.source {
            Source::Package(manager) => by_manager.entry(manager).or_default().push(app),
            Source::Local => {
                if let Some(size) = local_size(app) {
                    sizes.insert(app.id.clone(), size);
                }
            }
            Source::System | Source::Unknown => {}
        }
    }

    for (manager, manager_apps) in by_manager {
        let packages = package_sizes_cached(manager, &manager_apps, now);

        for app in manager_apps {
            let Some(key) = size_key(app) else {
                continue;
            };

            if let Some(&size) = packages.get(&key) {
                sizes.insert(app.id.clone(), size);
            }
        }
    }

    sizes
}

fn package_name(app: &DesktopEntry) -> Option<&str> {
    app.package_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn size_key(app: &DesktopEntry) -> Option<String> {
    let name = package_name(app)?;

    match app.source {
        Source::Package(PackageManager::Flatpak) => {
            Some(format!("{}\t{name}", flatpak_scope(&app.path)))
        }
        _ => Some(name.to_string()),
    }
}

fn unique_packages<'a>(apps: &[&'a DesktopEntry]) -> Vec<(String, &'a str, &'a Path)> {
    let mut seen = HashSet::new();
    let mut packages = Vec::new();

    for app in apps {
        let Some(name) = package_name(app) else {
            continue;
        };
        let Some(key) = size_key(app) else {
            continue;
        };

        if seen.insert(key.clone()) {
            packages.push((key, name, app.path.as_path()));
        }
    }

    packages
}

fn package_sizes_cached(
    manager: PackageManager,
    apps: &[&DesktopEntry],
    now: SystemTime,
) -> HashMap<String, u64> {
    package_sizes_cached_with(manager, apps, now, package_sizes)
}

fn package_sizes_cached_with<F>(
    manager: PackageManager,
    apps: &[&DesktopEntry],
    now: SystemTime,
    mut query: F,
) -> HashMap<String, u64>
where
    F: FnMut(PackageManager, &[&DesktopEntry]) -> HashMap<String, u64>,
{
    let packages = unique_packages(apps);

    if packages.is_empty() {
        return HashMap::new();
    }

    let mut result = HashMap::new();
    let mut missing: Vec<String> = Vec::new();

    {
        let mut cache = size_cache().lock().unwrap_or_else(PoisonError::into_inner);

        cache.retain(|_, cached| {
            now.duration_since(cached.checked)
                .is_ok_and(|age| age < SIZE_CACHE_TTL)
        });

        for (key, _, _) in &packages {
            match cache.get(&(manager, key.clone())) {
                Some(cached) => {
                    result.insert(key.clone(), cached.size);
                }
                None => missing.push(key.clone()),
            }
        }
    }

    if missing.is_empty() {
        return result;
    }

    let missing_keys: HashSet<String> = missing.into_iter().collect();
    let missing_apps: Vec<&DesktopEntry> = apps
        .iter()
        .copied()
        .filter(|app| size_key(app).is_some_and(|key| missing_keys.contains(&key)))
        .collect();
    let queried = query(manager, &missing_apps);
    let mut cache = size_cache().lock().unwrap_or_else(PoisonError::into_inner);

    for (key, size) in queried {
        cache.insert(
            (manager, key.clone()),
            CachedPackageSize { size, checked: now },
        );
        result.insert(key, size);
    }

    result
}

fn package_sizes(manager: PackageManager, apps: &[&DesktopEntry]) -> HashMap<String, u64> {
    let packages: Vec<_> = unique_packages(apps)
        .into_iter()
        .filter(|(_, name, _)| valid_package_name(manager, name))
        .collect();
    let names: Vec<&str> = packages.iter().map(|(_, name, _)| *name).collect();

    match manager {
        PackageManager::Pacman => chunked_sizes("pacman", &names, pacman_args, parse_pacman_sizes),
        PackageManager::Apt => chunked_sizes("dpkg-query", &names, apt_args, parse_apt_sizes),
        PackageManager::Dnf | PackageManager::Zypper => {
            chunked_sizes("rpm", &names, rpm_args, parse_rpm_sizes)
        }
        PackageManager::Flatpak => flatpak_sizes(&packages),
        PackageManager::Portage => packages
            .iter()
            .filter_map(|(key, name, _)| portage_size(name).map(|size| (key.clone(), size)))
            .collect(),
        PackageManager::Apk | PackageManager::Xbps => packages
            .iter()
            .filter_map(|(key, name, path)| {
                manager
                    .describe(name, path)
                    .size_bytes
                    .map(|size| (key.clone(), size))
            })
            .collect(),
        PackageManager::Snap | PackageManager::Nix => HashMap::new(),
    }
}

fn flatpak_sizes(targets: &[(String, &str, &Path)]) -> HashMap<String, u64> {
    let mut requested: HashMap<&'static str, Vec<&str>> = HashMap::new();

    for (_, name, path) in targets {
        requested.entry(flatpak_scope(path)).or_default().push(name);
    }

    let mut sizes = HashMap::new();

    for (scope, names) in requested {
        let Some(output) = command_stdout(
            "flatpak",
            &["list", "--app", "--columns=application,size", scope],
        ) else {
            continue;
        };
        let parsed = parse_flatpak_sizes(&output);

        for name in names {
            if let Some(&size) = parsed.get(name) {
                sizes.insert(format!("{scope}\t{name}"), size);
            }
        }
    }

    sizes
}

fn chunked_sizes(
    program: &str,
    packages: &[&str],
    args_for: fn(&[&str]) -> Vec<String>,
    parse: fn(&str) -> HashMap<String, u64>,
) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();

    for chunk in packages.chunks(CHUNK_SIZE) {
        let args = args_for(chunk);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();

        let Some(output) = command_stdout_partial(program, &args) else {
            continue;
        };

        sizes.extend(parse(&output));
    }

    sizes
}

fn pacman_args(packages: &[&str]) -> Vec<String> {
    let mut args = vec!["-Qi".to_string()];
    args.extend(packages.iter().map(|name| (*name).to_string()));
    args
}

fn apt_args(packages: &[&str]) -> Vec<String> {
    let mut args = vec![
        "-W".to_string(),
        "-f".to_string(),
        "${Package}\t${Installed-Size}\n".to_string(),
    ];
    args.extend(packages.iter().map(|name| (*name).to_string()));
    args
}

fn rpm_args(packages: &[&str]) -> Vec<String> {
    let mut args = vec![
        "-q".to_string(),
        "--qf".to_string(),
        "%{NAME}\t%{SIZE}\n".to_string(),
    ];
    args.extend(packages.iter().map(|name| (*name).to_string()));
    args
}

fn insert_size(map: &mut HashMap<String, Option<u64>>, name: String, size: u64) {
    match map.entry(name) {
        Entry::Vacant(slot) => {
            slot.insert(Some(size));
        }
        Entry::Occupied(mut slot) => match slot.get() {
            Some(existing) if *existing == size => {}
            _ => {
                slot.insert(None);
            }
        },
    }
}

fn finish_sizes(map: HashMap<String, Option<u64>>) -> HashMap<String, u64> {
    map.into_iter()
        .filter_map(|(name, size)| size.map(|size| (name, size)))
        .collect()
}

fn parse_pacman_sizes(output: &str) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();
    let mut name: Option<String> = None;
    let mut installed: Option<u64> = None;
    let mut malformed = false;

    for line in output.lines().chain(iter::once("")) {
        if line.trim().is_empty() {
            if !malformed && let (Some(name), Some(size)) = (name.take(), installed.take()) {
                insert_size(&mut sizes, name, size);
            }

            name = None;
            installed = None;
            malformed = false;
            continue;
        }

        let Some((key, value)) = line.split_once(':') else {
            continue;
        };

        match key.trim() {
            "Name" => {
                let value = value.trim();

                if name.is_some() || !valid_package_name(PackageManager::Pacman, value) {
                    malformed = true;
                } else {
                    name = Some(value.to_string());
                }
            }
            "Installed Size" => {
                if installed.is_some() {
                    malformed = true;
                } else {
                    match parse_size(value.trim()) {
                        Some(size) => installed = Some(size),
                        None => malformed = true,
                    }
                }
            }
            _ => {}
        }
    }

    finish_sizes(sizes)
}

fn parse_apt_sizes(output: &str) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();

    for line in output.lines() {
        let Some((name, kib)) = line.split_once('\t') else {
            continue;
        };

        if kib.contains('\t') || !valid_package_name(PackageManager::Apt, name) {
            continue;
        }

        let Some(size) = parse_u64(kib).and_then(|value| value.checked_mul(1024)) else {
            continue;
        };

        insert_size(&mut sizes, name.to_string(), size);
    }

    finish_sizes(sizes)
}

fn parse_rpm_sizes(output: &str) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();

    for line in output.lines() {
        let Some((name, size)) = line.split_once('\t') else {
            continue;
        };

        if size.contains('\t') || !valid_package_name(PackageManager::Dnf, name) {
            continue;
        }

        let Some(size) = parse_u64(size) else {
            continue;
        };

        insert_size(&mut sizes, name.to_string(), size);
    }

    finish_sizes(sizes)
}

fn parse_flatpak_sizes(output: &str) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();

    for line in output.lines() {
        let Some((name, size)) = line.split_once('\t') else {
            continue;
        };

        if size.contains('\t') || !valid_package_name(PackageManager::Flatpak, name) {
            continue;
        }

        let Some(size) = parse_size(size) else {
            continue;
        };

        insert_size(&mut sizes, name.to_string(), size);
    }

    finish_sizes(sizes)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use super::{
        SIZE_CACHE_TTL, package_sizes_cached_with, parse_apt_sizes, parse_flatpak_sizes,
        parse_pacman_sizes, parse_rpm_sizes,
    };
    use crate::desktop::DesktopEntry;
    use crate::desktop::discovery::home_dir;
    use crate::desktop::source::{PackageManager, Source};

    #[test]
    fn parses_pacman_sizes() {
        let output = include_str!("../../tests/fixtures/pacman_sizes.txt");
        let sizes = parse_pacman_sizes(output);

        assert_eq!(sizes.get("pacman"), Some(&5_284_823));
        assert_eq!(sizes.get("coreutils"), Some(&18_517_852));
        assert_eq!(
            parse_pacman_sizes("Name : broken\nInstalled Size : nope\n").len(),
            0
        );
    }

    #[test]
    fn parses_apt_rpm_and_flatpak_sizes() {
        let apt = parse_apt_sizes(include_str!("../../tests/fixtures/apt_sizes.txt"));
        assert_eq!(apt.get("coreutils"), Some(&18_899_968));
        assert_eq!(parse_apt_sizes("vim\t1024\nbroken\t-\n").len(), 1);

        let rpm = parse_rpm_sizes(include_str!("../../tests/fixtures/rpm_sizes.txt"));
        assert_eq!(rpm.get("coreutils"), Some(&6_168_509));
        assert_eq!(rpm.get("bash"), Some(&8_865_529));

        let flatpak = parse_flatpak_sizes(include_str!("../../tests/fixtures/flatpak_list.txt"));
        assert_eq!(flatpak.get("org.vinegarhq.Sober"), Some(&17_800_000));
        assert_eq!(
            parse_flatpak_sizes("org.example.App\tnot-a-size\n").len(),
            0
        );
    }

    #[test]
    fn reuses_package_sizes_within_ttl_and_refreshes_after() {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let package = format!("demo-size-{}-{nanos}", std::process::id());
        let app = DesktopEntry {
            path: PathBuf::from("/tmp/demo.desktop"),
            id: "demo".to_string(),
            name: Some("Demo".to_string()),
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
            source: Source::Package(PackageManager::Pacman),
            package_name: Some(package.clone()),
            kind: "native".to_string(),
            overrides: Vec::new(),
        };
        let apps = vec![&app];
        let start = SystemTime::now();
        let calls = std::cell::Cell::new(0);
        let mut query = |_: PackageManager, _: &[&DesktopEntry]| {
            let next = calls.get() + 1;
            calls.set(next);
            let mut sizes = HashMap::new();

            sizes.insert(package.clone(), next * 100);
            sizes
        };

        let first = package_sizes_cached_with(PackageManager::Pacman, &apps, start, &mut query);
        let cached = package_sizes_cached_with(
            PackageManager::Pacman,
            &apps,
            start + Duration::from_secs(60),
            &mut query,
        );

        assert_eq!(first.get(&package), Some(&100));
        assert_eq!(cached, first);
        assert_eq!(calls.get(), 1);

        let refreshed = package_sizes_cached_with(
            PackageManager::Pacman,
            &apps,
            start + SIZE_CACHE_TTL + Duration::from_secs(1),
            &mut query,
        );

        assert_eq!(refreshed.get(&package), Some(&200));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn caches_flatpak_sizes_per_scope() {
        let app = |path: &str| DesktopEntry {
            path: PathBuf::from(path),
            id: "sober".to_string(),
            name: Some("Sober".to_string()),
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
            source: Source::Package(PackageManager::Flatpak),
            package_name: Some("org.vinegarhq.Sober".to_string()),
            kind: "flatpak".to_string(),
            overrides: Vec::new(),
        };
        let system = app("/var/lib/flatpak/exports/share/applications/org.vinegarhq.Sober.desktop");
        let user_path = home_dir()
            .unwrap()
            .join(".local/share/flatpak/exports/share/applications/org.vinegarhq.Sober.desktop");
        let user = app(&user_path.to_string_lossy());
        let apps = vec![&system, &user];
        let mut query = |_: PackageManager, apps: &[&DesktopEntry]| {
            apps.iter()
                .map(|app| {
                    let key = format!(
                        "{}\t{}",
                        crate::desktop::source::flatpak_scope(&app.path),
                        app.package_name.as_deref().unwrap_or_default()
                    );
                    let size = if crate::desktop::source::flatpak_scope(&app.path) == "--system" {
                        100
                    } else {
                        200
                    };
                    (key, size)
                })
                .collect()
        };
        let sizes = package_sizes_cached_with(
            PackageManager::Flatpak,
            &apps,
            SystemTime::now() + Duration::from_secs(1000),
            &mut query,
        );

        assert_eq!(sizes.get("--system\torg.vinegarhq.Sober"), Some(&100));
        assert_eq!(sizes.get("--user\torg.vinegarhq.Sober"), Some(&200));
    }
}
