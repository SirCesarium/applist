use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use super::entry::DesktopEntry;
use super::metadata::{local_size, parse_size, portage_size};
use super::process::command_stdout_any;
use super::source::{PackageManager, Source};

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
            let Some(name) = package_name(app) else {
                continue;
            };

            if let Some(&size) = packages.get(name) {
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

fn unique_packages<'a>(apps: &[&'a DesktopEntry]) -> Vec<(&'a str, &'a Path)> {
    let mut seen = HashSet::new();
    let mut packages = Vec::new();

    for app in apps {
        let Some(name) = package_name(app) else {
            continue;
        };

        if seen.insert(name) {
            packages.push((name, app.path.as_path()));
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
    let mut missing: Vec<&str> = Vec::new();

    {
        let mut cache = size_cache().lock().unwrap_or_else(PoisonError::into_inner);

        cache.retain(|_, cached| {
            now.duration_since(cached.checked)
                .is_ok_and(|age| age < SIZE_CACHE_TTL)
        });

        for (name, _) in &packages {
            match cache.get(&(manager, (*name).to_string())) {
                Some(cached) => {
                    result.insert((*name).to_string(), cached.size);
                }
                None => missing.push(name),
            }
        }
    }

    if missing.is_empty() {
        return result;
    }

    let missing_names: HashSet<&str> = missing.into_iter().collect();
    let missing_apps: Vec<&DesktopEntry> = apps
        .iter()
        .copied()
        .filter(|app| package_name(app).is_some_and(|name| missing_names.contains(name)))
        .collect();
    let queried = query(manager, &missing_apps);
    let mut cache = size_cache().lock().unwrap_or_else(PoisonError::into_inner);

    for (name, size) in queried {
        cache.insert(
            (manager, name.clone()),
            CachedPackageSize { size, checked: now },
        );
        result.insert(name, size);
    }

    result
}

fn package_sizes(manager: PackageManager, apps: &[&DesktopEntry]) -> HashMap<String, u64> {
    let packages = unique_packages(apps);
    let names: Vec<&str> = packages.iter().map(|(name, _)| *name).collect();

    match manager {
        PackageManager::Pacman => chunked_sizes("pacman", &names, pacman_args, parse_pacman_sizes),
        PackageManager::Apt => chunked_sizes("dpkg-query", &names, apt_args, parse_apt_sizes),
        PackageManager::Dnf | PackageManager::Zypper => {
            chunked_sizes("rpm", &names, rpm_args, parse_rpm_sizes)
        }
        PackageManager::Flatpak => {
            command_stdout_any("flatpak", &["list", "--app", "--columns=application,size"])
                .map_or_default(|output| parse_flatpak_sizes(&output))
        }
        PackageManager::Portage => packages
            .iter()
            .filter_map(|(name, _)| portage_size(name).map(|size| (name.to_string(), size)))
            .collect(),
        PackageManager::Apk | PackageManager::Xbps => packages
            .iter()
            .filter_map(|(name, path)| {
                manager
                    .describe(name, path)
                    .size_bytes
                    .map(|size| (name.to_string(), size))
            })
            .collect(),
        PackageManager::Snap | PackageManager::Nix => HashMap::new(),
    }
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

        let Some(output) = command_stdout_any(program, &args) else {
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

fn parse_pacman_sizes(output: &str) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();
    let mut name: Option<&str> = None;

    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };

        match key.trim() {
            "Name" => name = Some(value.trim()),
            "Installed Size" => {
                if let (Some(name), Some(size)) = (name, parse_size(value.trim())) {
                    sizes.insert(name.to_string(), size);
                }
            }
            _ => {}
        }
    }

    sizes
}

fn parse_apt_sizes(output: &str) -> HashMap<String, u64> {
    output
        .lines()
        .filter_map(|line| {
            let (name, kib) = line.split_once('\t')?;
            let size = kib.trim().parse::<u64>().ok()?.saturating_mul(1024);

            Some((name.trim().to_string(), size))
        })
        .collect()
}

fn parse_rpm_sizes(output: &str) -> HashMap<String, u64> {
    output
        .lines()
        .filter_map(|line| {
            let (name, size) = line.split_once('\t')?;
            let size = size.trim().parse::<u64>().ok()?;

            Some((name.trim().to_string(), size))
        })
        .collect()
}

fn parse_flatpak_sizes(output: &str) -> HashMap<String, u64> {
    output
        .lines()
        .filter_map(|line| {
            let (name, size) = line.split_once('\t')?;
            let size = parse_size(size.trim())?;

            Some((name.trim().to_string(), size))
        })
        .collect()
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
    use crate::desktop::source::{PackageManager, Source};

    #[test]
    fn parses_pacman_sizes() {
        let output = "Name            : metrolist\nInstalled Size  : 12.50 MiB\n\nName            : vim\nInstalled Size  : 4.00 MiB\n";
        let sizes = parse_pacman_sizes(output);

        assert_eq!(sizes.get("metrolist"), Some(&13_107_200));
        assert_eq!(sizes.get("vim"), Some(&4_194_304));
    }

    #[test]
    fn parses_apt_rpm_and_flatpak_sizes() {
        let apt = parse_apt_sizes("vim\t1024\nbroken\t-\n");
        assert_eq!(apt.get("vim"), Some(&1_048_576));

        let rpm = parse_rpm_sizes("bash\t2048\n");
        assert_eq!(rpm.get("bash"), Some(&2048));

        let flatpak = parse_flatpak_sizes("org.example.App\t17.8 MB\n");
        assert_eq!(flatpak.get("org.example.App"), Some(&17_800_000));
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
}
