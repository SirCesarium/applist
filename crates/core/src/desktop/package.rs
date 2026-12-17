use std::path::Path;
use std::process::Command;

fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout).ok()
}

fn path_str(path: &Path) -> Option<&str> {
    path.to_str()
}

fn pacman_package(path: &Path) -> Option<String> {
    let path = path_str(path)?;
    let output = command_output("pacman", &["-Qo", path])?;
    let (_, package) = output.split_once("is owned by ")?;

    package.split_whitespace().next().map(str::to_string)
}

fn dpkg_package(path: &Path) -> Option<String> {
    let path = path_str(path)?;
    let output = command_output("dpkg-query", &["-S", path])?;
    let (packages, _) = output.split_once(": ")?;

    packages.split(',').next().map(|name| name.trim().to_string())
}

fn rpm_package(path: &Path) -> Option<String> {
    let path = path_str(path)?;
    let output = command_output("rpm", &["-qf", "--qf", "%{NAME}", path])?;
    let name = output.trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn flatpak_package(path: &Path) -> Option<String> {
    path.file_stem().map(|stem| stem.to_string_lossy().to_string())
}

fn snap_package(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let (snap, _) = stem.split_once('_')?;

    Some(snap.to_string())
}

/// Resolves the owning package name for a .desktop file, when identifiable.
pub fn package_for_path(path: &Path, source: &str) -> Option<String> {
    match source {
        "flatpak" => flatpak_package(path),
        "snap" => snap_package(path),
        "apt" => dpkg_package(path),
        "pacman" => pacman_package(path),
        "dnf" => rpm_package(path),
        _ => None,
    }
}
