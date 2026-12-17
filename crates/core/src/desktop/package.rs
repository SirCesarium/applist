use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const CHUNK_SIZE: usize = 200;

fn command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;

    String::from_utf8(output.stdout).ok()
}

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
            let Some(output) =
                command_stdout("rpm", &["-qf", "--qf", "%{NAME}\n", file])
            else {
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
    path.file_stem().map(|stem| stem.to_string_lossy().to_string())
}

fn snap_package(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let (snap, _) = stem.split_once('_')?;

    Some(snap.to_string())
}

/// Resolves owning package names for entries in bulk, batching package queries per source.
pub fn resolve_packages(items: &[(PathBuf, String)]) -> HashMap<PathBuf, String> {
    let mut by_source: HashMap<&str, Vec<PathBuf>> = HashMap::new();

    for (path, source) in items {
        by_source
            .entry(source.as_str())
            .or_default()
            .push(path.clone());
    }

    let mut resolved = HashMap::new();

    for (source, paths) in by_source {
        match source {
            "apt" => resolved.extend(dpkg_packages(&paths)),
            "pacman" => resolved.extend(pacman_packages(&paths)),
            "dnf" => resolved.extend(rpm_packages(&paths)),
            "flatpak" => {
                for path in paths {
                    if let Some(package) = flatpak_package(&path) {
                        resolved.insert(path, package);
                    }
                }
            }
            "snap" => {
                for path in paths {
                    if let Some(package) = snap_package(&path) {
                        resolved.insert(path, package);
                    }
                }
            }
            _ => {}
        }
    }

    resolved
}

/// Resolves the owning package name for a single .desktop file.
pub fn package_for_path(path: &Path, source: &str) -> Option<String> {
    resolve_packages(&[(path.to_path_buf(), source.to_string())]).remove(path)
}
