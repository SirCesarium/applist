use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::process::command_stdout_any as command_stdout;
use super::source::{PackageManager, Source};

const CHUNK_SIZE: usize = 200;

fn path_str(path: &Path) -> Option<&str> {
    path.to_str()
}

fn pacman_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for chunk in paths.chunks(CHUNK_SIZE) {
        let args: Vec<&str> = chunk.iter().filter_map(|p| path_str(p)).collect();
        if args.is_empty() {
            continue;
        }

        let mut command_args = vec!["-Qo"];
        command_args.extend(args);

        let Some(output) = command_stdout("pacman", &command_args) else {
            continue;
        };

        for line in output.lines() {
            let Some((file, rest)) = line.split_once(" is owned by ") else {
                continue;
            };

            let Some(package) = rest.split_whitespace().next() else {
                continue;
            };

            map.insert(PathBuf::from(file), package.to_string());
        }
    }

    map
}

fn dpkg_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for chunk in paths.chunks(CHUNK_SIZE) {
        let args: Vec<&str> = chunk.iter().filter_map(|p| path_str(p)).collect();
        if args.is_empty() {
            continue;
        }

        let mut command_args = vec!["-S"];
        command_args.extend(args);

        let Some(output) = command_stdout("dpkg-query", &command_args) else {
            continue;
        };

        for line in output.lines() {
            let Some((packages, file)) = line.split_once(": ") else {
                continue;
            };

            let Some(package) = packages.split(',').next() else {
                continue;
            };

            map.insert(PathBuf::from(file), package.trim().to_string());
        }
    }

    map
}

fn rpm_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for chunk in paths.chunks(CHUNK_SIZE) {
        let args: Vec<&str> = chunk.iter().filter_map(|p| path_str(p)).collect();
        if args.is_empty() {
            continue;
        }

        let mut command_args = vec!["-qf", "--qf", "%{NAME}\n"];
        command_args.extend(&args);

        let Some(output) = command_stdout("rpm", &command_args) else {
            continue;
        };

        let lines: Vec<&str> = output.lines().collect();

        if lines.len() == args.len() {
            for (file, line) in args.iter().zip(lines) {
                let name = line.trim();
                if name.is_empty() || name.starts_with("file ") || name.starts_with("error:") {
                    continue;
                }

                map.insert(PathBuf::from(file), name.to_string());
            }
            continue;
        }

        for file in &args {
            let Some(output) = command_stdout("rpm", &["-qf", "--qf", "%{NAME}\n", file]) else {
                continue;
            };

            let name = output.trim();
            if name.is_empty() || name.starts_with("file ") || name.starts_with("error:") {
                continue;
            }

            map.insert(PathBuf::from(file), name.to_string());
        }
    }

    map
}

fn flatpak_package(path: &Path) -> Option<String> {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
}

fn snap_package(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let (snap, _) = stem.split_once('_')?;

    Some(snap.to_string())
}

fn strip_apk_version(package: &str) -> &str {
    let Some((rest, revision)) = package.rsplit_once('-') else {
        return package;
    };
    let digits = revision.strip_prefix('r').unwrap_or("");
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return package;
    }

    let Some((name, version)) = rest.rsplit_once('-') else {
        return package;
    };
    if version.starts_with(|ch: char| ch.is_ascii_digit()) {
        name
    } else {
        package
    }
}

fn apk_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for path in paths {
        let Some(arg) = path_str(path) else {
            continue;
        };
        let Some(output) = command_stdout("apk", &["info", "--who-owns", arg]) else {
            continue;
        };

        for line in output.lines() {
            let Some((file, package)) = line.split_once(" is owned by ") else {
                continue;
            };

            map.insert(
                PathBuf::from(file.trim()),
                strip_apk_version(package.trim()).to_string(),
            );
        }
    }

    map
}

fn strip_xbps_version(package: &str) -> &str {
    let without_revision = match package.rsplit_once('_') {
        Some((name, revision)) if revision.chars().all(|ch| ch.is_ascii_digit()) => name,
        _ => package,
    };

    match without_revision.rsplit_once('-') {
        Some((name, version)) if version.starts_with(|ch: char| ch.is_ascii_digit()) => name,
        _ => without_revision,
    }
}

fn parse_xbps_owner_line(line: &str) -> Option<(&str, &str)> {
    let (package, file) = line.split_once(": ")?;
    let file = file.trim();
    let path = match file.find(" (") {
        Some(index) => file[..index].trim_end(),
        None => file,
    };

    (!package.trim().is_empty() && !path.is_empty()).then_some((package.trim(), path))
}

fn xbps_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for path in paths {
        let Some(arg) = path_str(path) else {
            continue;
        };
        let Some(output) = command_stdout("xbps-query", &["-o", arg]) else {
            continue;
        };

        let mut matched = false;

        for line in output.lines() {
            let Some((package, file)) = parse_xbps_owner_line(line) else {
                continue;
            };

            matched = true;
            map.insert(PathBuf::from(file), strip_xbps_version(package).to_string());
        }

        if !matched
            && let Some(package) = output
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .and_then(|line| line.split_whitespace().next())
        {
            map.insert(path.clone(), strip_xbps_version(package).to_string());
        }
    }

    map
}

fn strip_portage_version(atom: &str) -> String {
    let Some((category, package)) = atom.split_once('/') else {
        return atom.to_string();
    };

    let name = match package.rsplit_once('-') {
        Some((name, version)) if version.starts_with(|ch: char| ch.is_ascii_digit()) => name,
        _ => package,
    };

    format!("{category}/{name}")
}

fn parse_portage_output(output: &str) -> Option<String> {
    for line in output.lines() {
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("Searching") {
            continue;
        }

        let candidate = trimmed
            .split_whitespace()
            .find(|token| {
                let token = token.trim_matches(|ch: char| matches!(ch, ':' | ',' | '(' | ')'));
                token.matches('/').count() == 1 && !token.starts_with('/')
            })
            .or_else(|| trimmed.split_whitespace().next())?;

        let atom = candidate.trim_matches(|ch: char| matches!(ch, ':' | ',' | '(' | ')'));

        if atom.contains('/') {
            return Some(strip_portage_version(atom));
        }
    }

    None
}

fn portage_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for path in paths {
        let Some(arg) = path_str(path) else {
            continue;
        };

        let package = command_stdout("qfile", &[arg])
            .and_then(|output| parse_portage_output(&output))
            .or_else(|| {
                command_stdout("equery", &["belongs", arg])
                    .and_then(|output| parse_portage_output(&output))
            });

        if let Some(package) = package {
            map.insert(path.clone(), package);
        }
    }

    map
}

impl PackageManager {
    fn resolve_packages(self, paths: &[PathBuf]) -> HashMap<PathBuf, String> {
        match self {
            PackageManager::Apt => dpkg_packages(paths),
            PackageManager::Pacman => pacman_packages(paths),
            PackageManager::Dnf | PackageManager::Zypper => rpm_packages(paths),
            PackageManager::Apk => apk_packages(paths),
            PackageManager::Xbps => xbps_packages(paths),
            PackageManager::Portage => portage_packages(paths),
            PackageManager::Flatpak => paths
                .iter()
                .filter_map(|path| flatpak_package(path).map(|package| (path.clone(), package)))
                .collect(),
            PackageManager::Snap => paths
                .iter()
                .filter_map(|path| snap_package(path).map(|package| (path.clone(), package)))
                .collect(),
            PackageManager::Nix => HashMap::new(),
        }
    }
}

/// Resolves owning package names for entries in bulk, batching package queries per manager.
#[must_use]
pub fn resolve_packages(items: &[(PathBuf, Source)]) -> HashMap<PathBuf, String> {
    let mut by_manager: HashMap<PackageManager, Vec<PathBuf>> = HashMap::new();

    for (path, source) in items {
        if let Some(manager) = source.package_manager() {
            by_manager.entry(manager).or_default().push(path.clone());
        }
    }

    let mut resolved = HashMap::new();

    for (manager, paths) in by_manager {
        resolved.extend(manager.resolve_packages(&paths));
    }

    resolved
}

/// Resolves the owning package name for a single .desktop file.
#[must_use]
pub fn package_for_path(path: &Path, source: Source) -> Option<String> {
    resolve_packages(&[(path.to_path_buf(), source)]).remove(path)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use super::{
        parse_portage_output, parse_xbps_owner_line, strip_apk_version, strip_portage_version,
        strip_xbps_version,
    };

    #[test]
    fn strips_package_versions() {
        assert_eq!(strip_apk_version("busybox-1.36.1-r29"), "busybox");
        assert_eq!(strip_apk_version("gtk+3.0-3.24.38-r1"), "gtk+3.0");
        assert_eq!(strip_xbps_version("xbps-0.59.2_1"), "xbps");
        assert_eq!(
            strip_portage_version("sys-apps/coreutils-9.4"),
            "sys-apps/coreutils"
        );
    }

    #[test]
    fn parses_xbps_owner_output() {
        let line =
            "mousepad-0.7.0_1: /usr/share/applications/org.xfce.mousepad.desktop (regular file)";

        assert_eq!(
            parse_xbps_owner_line(line),
            Some((
                "mousepad-0.7.0_1",
                "/usr/share/applications/org.xfce.mousepad.desktop"
            ))
        );
    }

    #[test]
    fn parses_portage_owner_output() {
        let equery = " * Searching for /usr/bin/ls ...
sys-apps/coreutils-9.4 (/usr/bin/ls)
";

        assert_eq!(
            parse_portage_output(equery).as_deref(),
            Some("sys-apps/coreutils")
        );
        assert_eq!(
            parse_portage_output(
                "sys-apps/coreutils: /usr/bin/ls
"
            )
            .as_deref(),
            Some("sys-apps/coreutils")
        );
    }
}
