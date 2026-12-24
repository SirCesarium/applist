use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::entry::DesktopEntry;
use super::kind::exec_program;
use super::process::command_stdout;
use super::source::{PackageManager, Source, flatpak_scope};

/// Extra package information resolved from the owning package manager.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AppMetadata {
    pub version: Option<String>,
    pub size_bytes: Option<u64>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub install_date: Option<String>,
}

impl AppMetadata {
    /// Human-readable installed size suitable for display.
    pub fn size_label(&self) -> Option<String> {
        self.size_bytes.map(format_size)
    }

    /// True when no field could be resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.version.is_none()
            && self.size_bytes.is_none()
            && self.license.is_none()
            && self.homepage.is_none()
            && self.install_date.is_none()
    }
}

/// Formats a byte count using binary units.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "display scaling only needs one decimal place"
)]
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "parsed sizes are non-negative rounded values that saturate at u64::MAX"
)]
pub(super) fn parse_size(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    let split = trimmed
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.' && ch != ',')
        .unwrap_or(trimmed.len());

    if split == 0 {
        return None;
    }

    let value: f64 = trimmed[..split].replace(',', ".").parse().ok()?;
    let unit = trimmed[split..].trim().to_ascii_lowercase();

    let multiplier = match unit.as_str() {
        "b" | "bytes" => 1.0,
        "kib" | "k" => 1024.0,
        "mib" | "m" => 1024.0 * 1024.0,
        "gib" | "g" => 1024.0 * 1024.0 * 1024.0,
        "tib" | "t" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "kb" => 1000.0,
        "mb" => 1000.0 * 1000.0,
        "gb" => 1000.0 * 1000.0 * 1000.0,
        _ => return None,
    };

    Some((value * multiplier).round() as u64)
}

fn clean(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty() && trimmed != "None").then(|| trimmed.to_string())
}

fn field_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key).then(|| value.trim())
    })
}

fn parse_pacman_info(text: &str) -> AppMetadata {
    AppMetadata {
        version: field_after(text, "Version").and_then(clean),
        size_bytes: field_after(text, "Installed Size").and_then(parse_size),
        license: field_after(text, "Licenses").and_then(clean),
        homepage: field_after(text, "URL").and_then(clean),
        install_date: field_after(text, "Install Date").and_then(clean),
    }
}

fn pacman_metadata(package: &str) -> AppMetadata {
    command_stdout("pacman", &["-Qi", package]).map_or_default(|output| parse_pacman_info(&output))
}

fn apt_metadata(package: &str) -> AppMetadata {
    let format = "${Version}\t${Installed-Size}\t${Homepage}\t${Maintainer}";
    let args = ["-W", "-f", format, package];
    let Some(output) = command_stdout("dpkg-query", &args) else {
        return AppMetadata::default();
    };
    let mut parts = output.trim_end().split('\t');
    let version = parts.next().and_then(clean);
    let size_bytes = parts
        .next()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|kib| kib.saturating_mul(1024));
    let homepage = parts.next().and_then(clean);

    AppMetadata {
        version,
        size_bytes,
        homepage,
        ..AppMetadata::default()
    }
}

fn parse_rpm_info(text: &str) -> AppMetadata {
    AppMetadata {
        version: field_after(text, "Version").and_then(clean),
        size_bytes: field_after(text, "Size")
            .and_then(|value| value.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok()),
        license: field_after(text, "License").and_then(clean),
        homepage: field_after(text, "URL").and_then(clean),
        install_date: field_after(text, "Install Date").and_then(clean),
    }
}

fn rpm_metadata(package: &str) -> AppMetadata {
    command_stdout("rpm", &["-qi", package]).map_or_default(|output| parse_rpm_info(&output))
}

fn parse_flatpak_info(text: &str) -> AppMetadata {
    AppMetadata {
        version: field_after(text, "Version").and_then(clean),
        size_bytes: field_after(text, "Installed size").and_then(parse_size),
        license: field_after(text, "License").and_then(clean),
        homepage: field_after(text, "Url")
            .or_else(|| field_after(text, "URL"))
            .and_then(clean),
        ..AppMetadata::default()
    }
}

fn flatpak_metadata(package: &str, path: &Path) -> AppMetadata {
    let scope = flatpak_scope(path);
    command_stdout("flatpak", &["info", scope, package])
        .map_or_default(|output| parse_flatpak_info(&output))
}

fn snap_metadata(package: &str) -> AppMetadata {
    let Some(output) = command_stdout("snap", &["list", package]) else {
        return AppMetadata::default();
    };
    let version = output
        .lines()
        .skip(1)
        .find_map(|line| line.split_whitespace().nth(1))
        .and_then(clean);

    AppMetadata {
        version,
        ..AppMetadata::default()
    }
}

fn apk_field<'a>(text: &'a str, field: &str) -> Option<&'a str> {
    let suffix = format!(" {field}");
    let mut lines = text.lines();

    while let Some(line) = lines.next() {
        let Some(header) = line.trim_end().strip_suffix(':') else {
            continue;
        };

        if header.ends_with(&suffix) {
            return lines.find(|line| !line.trim().is_empty()).map(str::trim);
        }
    }

    None
}

fn parse_apk_info(text: &str, package: &str) -> AppMetadata {
    let prefix = format!("{package}-");
    let version = text.lines().find_map(|line| {
        let header = line.trim_end().strip_suffix(':')?;
        let (token, _) = header.split_once(' ')?;

        token.strip_prefix(&prefix).map(str::to_string)
    });

    AppMetadata {
        version,
        size_bytes: apk_field(text, "installed size")
            .or_else(|| apk_field(text, "size"))
            .and_then(parse_size),
        license: apk_field(text, "license").and_then(clean),
        homepage: apk_field(text, "webpage")
            .or_else(|| apk_field(text, "url"))
            .and_then(clean),
        install_date: None,
    }
}

fn apk_metadata(package: &str) -> AppMetadata {
    command_stdout("apk", &["info", "-a", package])
        .map_or_default(|output| parse_apk_info(&output, package))
}

fn xbps_metadata(package: &str) -> AppMetadata {
    let query = |property: &str| {
        command_stdout("xbps-query", &["-p", property, package]).and_then(|value| clean(&value))
    };
    let prefix = format!("{package}-");
    let version =
        query("pkgver").map(|value| value.strip_prefix(&prefix).unwrap_or(&value).to_string());

    AppMetadata {
        version,
        size_bytes: query("installed_size").and_then(|value| parse_size(&value)),
        license: query("license"),
        homepage: query("homepage"),
        install_date: query("install-date"),
    }
}

fn portage_package_dir(package: &str) -> Option<(PathBuf, String)> {
    let (category, name) = package.split_once('/')?;
    let root = Path::new("/var/db/pkg").join(category);
    let prefix = format!("{name}-");
    let entries = fs::read_dir(&root).ok()?;
    let dir = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.starts_with(&prefix))
        })?;
    let version = dir
        .file_name()
        .and_then(|value| value.to_str())
        .and_then(|value| value.strip_prefix(&prefix))?
        .to_string();

    Some((dir, version))
}

pub(super) fn portage_size(package: &str) -> Option<u64> {
    let (dir, _) = portage_package_dir(package)?;

    fs::read_to_string(dir.join("SIZE"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn portage_metadata(package: &str) -> AppMetadata {
    let Some((dir, version)) = portage_package_dir(package) else {
        return AppMetadata::default();
    };
    let read = |file: &str| {
        fs::read_to_string(dir.join(file))
            .ok()
            .and_then(|v| clean(&v))
    };

    AppMetadata {
        version: Some(version),
        size_bytes: read("SIZE").and_then(|value| value.parse().ok()),
        license: read("LICENSE"),
        homepage: read("HOMEPAGE"),
        install_date: None,
    }
}

fn nix_metadata(path: &Path) -> AppMetadata {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let Ok(relative) = canonical.strip_prefix("/nix/store") else {
        return AppMetadata::default();
    };
    let Some(component) = relative.components().next() else {
        return AppMetadata::default();
    };
    let store_path = format!("/nix/store/{}", component.as_os_str().to_string_lossy());
    let size_bytes = command_stdout("du", &["-sb", &store_path])
        .and_then(|output| output.split_whitespace().next()?.parse::<u64>().ok());

    AppMetadata {
        size_bytes,
        ..AppMetadata::default()
    }
}

pub(super) fn local_size(app: &DesktopEntry) -> Option<u64> {
    if app.kind != "appimage" {
        return None;
    }

    app.exec
        .as_deref()
        .and_then(exec_program)
        .and_then(|program| fs::metadata(program).ok())
        .filter(fs::Metadata::is_file)
        .map(|metadata| metadata.len())
}

fn local_metadata(app: &DesktopEntry) -> AppMetadata {
    AppMetadata {
        size_bytes: local_size(app),
        ..AppMetadata::default()
    }
}

impl PackageManager {
    pub(super) fn describe(self, package: &str, path: &Path) -> AppMetadata {
        match self {
            PackageManager::Pacman => pacman_metadata(package),
            PackageManager::Apt => apt_metadata(package),
            PackageManager::Dnf | PackageManager::Zypper => rpm_metadata(package),
            PackageManager::Flatpak => flatpak_metadata(package, path),
            PackageManager::Snap => snap_metadata(package),
            PackageManager::Apk => apk_metadata(package),
            PackageManager::Xbps => xbps_metadata(package),
            PackageManager::Portage => portage_metadata(package),
            PackageManager::Nix => nix_metadata(path),
        }
    }
}

/// Resolves package metadata for a single application.
pub fn describe_app(app: &DesktopEntry) -> AppMetadata {
    let package = app
        .package_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());

    match (app.source, package) {
        (Source::Package(PackageManager::Nix), _) => nix_metadata(&app.path),
        (Source::Package(manager), Some(package)) => manager.describe(package, &app.path),
        _ => local_metadata(app),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use super::{
        format_size, parse_apk_info, parse_flatpak_info, parse_pacman_info, parse_rpm_info,
        parse_size,
    };

    #[test]
    fn formats_and_parses_sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KiB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(parse_size("12.5 MiB"), Some(13_107_200));
        assert_eq!(parse_size("1,5 GiB"), Some(1_610_612_736));
        assert_eq!(parse_size("512 B"), Some(512));
        assert_eq!(parse_size("2257KB"), Some(2_257_000));
        assert_eq!(parse_size("nope"), None);
    }

    #[test]
    fn parses_apk_output() {
        let output = "mousepad-0.6.3-r1 description:\nSimple Text Editor for Xfce4\n\nmousepad-0.6.3-r1 webpage:\nhttps://gitlab.xfce.org/apps/mousepad\n\nmousepad-0.6.3-r1 installed size:\n540 KiB\n\nmousepad-0.6.3-r1 license:\nGPL-2.0-or-later\n";
        let meta = parse_apk_info(output, "mousepad");

        assert_eq!(meta.version.as_deref(), Some("0.6.3-r1"));
        assert_eq!(meta.size_bytes, Some(552_960));
        assert_eq!(meta.license.as_deref(), Some("GPL-2.0-or-later"));
        assert_eq!(
            meta.homepage.as_deref(),
            Some("https://gitlab.xfce.org/apps/mousepad")
        );
    }

    #[test]
    fn parses_pacman_output() {
        let output = "Name            : metrolist\nVersion         : 1.2.3-1\nURL             : https://example.org\nLicenses        : GPL-3.0-or-later\nInstalled Size  : 12.50 MiB\nInstall Date    : Sat 19 Dec 2026\n";
        let meta = parse_pacman_info(output);

        assert_eq!(meta.version.as_deref(), Some("1.2.3-1"));
        assert_eq!(meta.license.as_deref(), Some("GPL-3.0-or-later"));
        assert_eq!(meta.homepage.as_deref(), Some("https://example.org"));
        assert_eq!(meta.size_bytes, Some(13_107_200));
    }

    #[test]
    fn parses_rpm_and_flatpak_output() {
        let rpm = parse_rpm_info(
            "Version : 2.0\nSize : 4096\nLicense : MIT\nURL : https://example.org\n",
        );
        assert_eq!(rpm.version.as_deref(), Some("2.0"));
        assert_eq!(rpm.size_bytes, Some(4096));
        assert_eq!(rpm.license.as_deref(), Some("MIT"));

        let flatpak = parse_flatpak_info("Version: 1.0\nLicense: MIT\nInstalled size: 3.0 MB\n");
        assert_eq!(flatpak.version.as_deref(), Some("1.0"));
        assert_eq!(flatpak.size_bytes, Some(3_000_000));
    }
}
