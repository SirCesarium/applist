use std::collections::HashMap;
use std::fs;
use std::mem;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::entry::DesktopEntry;
use super::kind::exec_program;
use super::package::{valid_apk_version, valid_package_name, valid_xbps_pkgver};
use super::portage;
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

fn single_line(output: &str) -> Option<&str> {
    let line = output.strip_suffix('\n').unwrap_or(output);
    let line = line.strip_suffix('\r').unwrap_or(line);

    (!line.contains(['\n', '\r'])).then_some(line)
}

pub(super) fn parse_u64(text: &str) -> Option<u64> {
    let trimmed = text.trim();

    if trimmed.is_empty() || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }

    trimmed.parse().ok()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "parsed sizes are non-negative rounded values that saturate at u64::MAX"
)]
pub(super) fn parse_size(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    let bytes = trimmed.as_bytes();
    let mut index = 0;

    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }

    if index == 0 {
        return None;
    }

    if index < bytes.len() && matches!(bytes[index], b'.' | b',') {
        index += 1;
        let fraction_start = index;

        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }

        if index == fraction_start {
            return None;
        }
    }

    let (number, unit_part) = trimmed.split_at(index);
    let unit = unit_part.trim();

    if unit.is_empty() || !unit.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }

    let value: f64 = number.replace(',', ".").parse().ok()?;
    let multiplier = match unit.to_ascii_lowercase().as_str() {
        "b" | "byte" | "bytes" => 1.0,
        "k" | "kib" => 1024.0,
        "m" | "mib" => 1024.0 * 1024.0,
        "g" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "kb" => 1000.0,
        "mb" => 1000.0 * 1000.0,
        "gb" => 1000.0 * 1000.0 * 1000.0,
        "tb" => 1000.0 * 1000.0 * 1000.0 * 1000.0,
        _ => return None,
    };
    let result = value * multiplier;

    if !result.is_finite() || result < 0.0 {
        return None;
    }

    Some(result.round() as u64)
}

fn clean(value: &str) -> Option<String> {
    let trimmed = value.trim();

    (!trimmed.is_empty() && trimmed != "None" && trimmed != "(none)").then(|| trimmed.to_string())
}

fn field_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut found: Option<&str> = None;

    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };

        if name.trim() != key {
            continue;
        }

        let value = value.trim();

        match found {
            None => found = Some(value),
            Some(previous) if previous == value => {}
            Some(_) => return None,
        }
    }

    found
}

fn parse_pacman_info(text: &str, package: &str) -> AppMetadata {
    if field_after(text, "Name").and_then(clean).as_deref() != Some(package) {
        return AppMetadata::default();
    }

    AppMetadata {
        version: field_after(text, "Version").and_then(clean),
        size_bytes: field_after(text, "Installed Size").and_then(parse_size),
        license: field_after(text, "Licenses").and_then(clean),
        homepage: field_after(text, "URL").and_then(clean),
        install_date: field_after(text, "Install Date").and_then(clean),
    }
}

fn pacman_metadata(package: &str) -> AppMetadata {
    command_stdout("pacman", &["-Qi", package])
        .map_or_default(|output| parse_pacman_info(&output, package))
}

fn parse_apt_query(output: &str) -> AppMetadata {
    let Some(line) = single_line(output) else {
        return AppMetadata::default();
    };
    let mut parts = line.split('\t');
    let Some(version) = parts.next() else {
        return AppMetadata::default();
    };
    let Some(size_kib) = parts.next() else {
        return AppMetadata::default();
    };
    let Some(homepage) = parts.next() else {
        return AppMetadata::default();
    };

    if parts.next().is_some() {
        return AppMetadata::default();
    }

    let version = clean(version);
    let size_bytes = parse_u64(size_kib).and_then(|kib| kib.checked_mul(1024));
    let homepage = clean(homepage);

    if version.is_none() && size_bytes.is_none() && homepage.is_none() {
        return AppMetadata::default();
    }

    AppMetadata {
        version,
        size_bytes,
        homepage,
        ..AppMetadata::default()
    }
}

fn apt_metadata(package: &str) -> AppMetadata {
    let format = "${Version}\t${Installed-Size}\t${Homepage}\n";
    let args = ["-W", "-f", format, package];

    command_stdout("dpkg-query", &args).map_or_default(|output| parse_apt_query(&output))
}

fn parse_rpm_query(output: &str) -> AppMetadata {
    let Some(line) = single_line(output) else {
        return AppMetadata::default();
    };
    let fields: Vec<&str> = line.split('\t').collect();

    if fields.len() != 5 {
        return AppMetadata::default();
    }

    AppMetadata {
        version: clean(fields[0]),
        size_bytes: parse_u64(fields[1]),
        license: clean(fields[2]),
        homepage: clean(fields[3]),
        install_date: clean(fields[4]),
    }
}

fn rpm_metadata(package: &str) -> AppMetadata {
    let format = "%{VERSION}\t%{SIZE}\t%{LICENSE}\t%{URL}\t%{INSTALLTIME:date}\n";
    let args = ["-q", "--qf", format, package];

    command_stdout("rpm", &args).map_or_default(|output| parse_rpm_query(&output))
}

fn flatpak_homepage(text: &str) -> Option<String> {
    let url = field_after(text, "Url");
    let upper_url = field_after(text, "URL");

    match (url, upper_url) {
        (Some(url), Some(upper_url)) if url != upper_url => None,
        (Some(url), _) | (_, Some(url)) => clean(url),
        (None, None) => None,
    }
}

fn parse_flatpak_info(text: &str, package: &str) -> AppMetadata {
    if field_after(text, "ID").and_then(clean).as_deref() != Some(package) {
        return AppMetadata::default();
    }

    AppMetadata {
        version: field_after(text, "Version").and_then(clean),
        size_bytes: field_after(text, "Installed Size").and_then(parse_size),
        license: field_after(text, "License").and_then(clean),
        homepage: flatpak_homepage(text),
        ..AppMetadata::default()
    }
}

fn parse_flatpak_show_size(output: &str) -> Option<u64> {
    parse_u64(output)
}

fn flatpak_metadata(package: &str, path: &Path) -> AppMetadata {
    let scope = flatpak_scope(path);
    let Some(output) = command_stdout("flatpak", &["info", scope, package]) else {
        return AppMetadata::default();
    };

    if field_after(&output, "ID").and_then(clean).as_deref() != Some(package) {
        return AppMetadata::default();
    }

    let mut metadata = parse_flatpak_info(&output, package);

    if let Some(size) = command_stdout("flatpak", &["info", "--show-size", scope, package])
        .and_then(|output| parse_flatpak_show_size(&output))
    {
        metadata.size_bytes = Some(size);
    }

    metadata
}

fn parse_snap_version(output: &str, package: &str) -> Option<String> {
    let mut lines = output.lines().filter(|line| !line.trim().is_empty());
    let header = lines.next()?;
    let columns: Vec<&str> = header.split_whitespace().collect();

    if columns.first().copied() != Some("Name")
        || columns
            .iter()
            .filter(|column| **column == "Version")
            .count()
            != 1
    {
        return None;
    }

    let version_index = columns.iter().position(|column| *column == "Version")?;
    let mut version: Option<String> = None;

    for line in lines {
        let fields: Vec<&str> = line.split_whitespace().collect();

        if fields.first().copied() != Some(package) {
            continue;
        }

        if fields.len() != columns.len() {
            return None;
        }

        let candidate = fields.get(version_index).copied()?;
        if candidate == "-" || candidate == "–" || candidate.chars().any(char::is_control) {
            return None;
        }

        let candidate = clean(candidate)?;
        if version.replace(candidate).is_some() {
            return None;
        }
    }

    version
}

fn snap_metadata(package: &str) -> AppMetadata {
    let Some(output) = command_stdout("snap", &["list", package]) else {
        return AppMetadata::default();
    };

    AppMetadata {
        version: parse_snap_version(&output, package),
        ..AppMetadata::default()
    }
}

fn valid_apk_field(field: &str) -> bool {
    !field.is_empty()
        && field
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || matches!(ch, ' ' | '-' | '_'))
}

fn is_apk_header(line: &str, prefix: &str) -> bool {
    let Some(stem) = line.strip_suffix(':') else {
        return false;
    };
    let Some((pkgver, field)) = stem.split_once(' ') else {
        return false;
    };

    pkgver.starts_with(prefix) && valid_apk_field(field.trim())
}

fn parse_apk_info(text: &str, package: &str) -> AppMetadata {
    if !valid_package_name(PackageManager::Apk, package) {
        return AppMetadata::default();
    }

    let prefix = format!("{package}-");
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut block: Vec<&str> = Vec::new();

    for line in text.lines() {
        if line.trim().is_empty() {
            if !block.is_empty() {
                blocks.push(mem::take(&mut block));
            }
        } else {
            block.push(line);
        }
    }

    if !block.is_empty() {
        blocks.push(block);
    }

    let mut version: Option<String> = None;
    let mut fields: HashMap<&str, String> = HashMap::new();

    for block in blocks {
        let Some(header) = block[0].trim_end().strip_suffix(':') else {
            return AppMetadata::default();
        };
        let Some((pkgver, field)) = header.split_once(' ') else {
            return AppMetadata::default();
        };
        let Some(current_version) = pkgver.strip_prefix(&prefix) else {
            return AppMetadata::default();
        };

        if !valid_apk_version(current_version) {
            return AppMetadata::default();
        }

        match &version {
            None => version = Some(current_version.to_string()),
            Some(existing) if existing == current_version => {}
            Some(_) => return AppMetadata::default(),
        }

        if block[1..].iter().any(|line| is_apk_header(line, &prefix)) {
            return AppMetadata::default();
        }

        let value = block[1..].join("\n");
        let field = field.trim();

        if !valid_apk_field(field) || fields.insert(field, value.trim().to_string()).is_some() {
            return AppMetadata::default();
        }
    }

    let Some(version) = version else {
        return AppMetadata::default();
    };
    let field = |name: &str| fields.get(name).map(String::as_str);

    AppMetadata {
        version: Some(version),
        size_bytes: field("installed size")
            .or_else(|| field("size"))
            .and_then(parse_size),
        license: field("license").and_then(clean),
        homepage: field("webpage").or_else(|| field("url")).and_then(clean),
        install_date: None,
    }
}

fn apk_metadata(package: &str) -> AppMetadata {
    command_stdout("apk", &["info", "-a", package])
        .map_or_default(|output| parse_apk_info(&output, package))
}

fn parse_xbps_property(output: &str) -> Option<String> {
    let line = single_line(output)?.trim();

    (!line.is_empty()).then(|| line.to_string())
}

fn xbps_version(pkgver: &str, package: &str) -> Option<String> {
    if !valid_xbps_pkgver(pkgver) {
        return None;
    }

    let version = pkgver.strip_prefix(package)?.strip_prefix('-')?;

    (!version.is_empty()).then(|| version.to_string())
}

fn xbps_metadata(package: &str) -> AppMetadata {
    let query = |property: &str| {
        command_stdout("xbps-query", &["-p", property, package])
            .and_then(|value| parse_xbps_property(&value))
    };
    let version = query("pkgver").and_then(|value| xbps_version(&value, package));

    AppMetadata {
        version,
        size_bytes: query("installed_size").and_then(|value| parse_size(&value)),
        license: query("license").and_then(|value| clean(&value)),
        homepage: query("homepage").and_then(|value| clean(&value)),
        install_date: query("install-date").and_then(|value| clean(&value)),
    }
}

fn vdb_value(text: &str) -> Option<&str> {
    let value = text.trim();

    (!value.is_empty() && !value.contains(['\n', '\r']) && !value.chars().any(char::is_control))
        .then_some(value)
}

fn portage_package_dir_in(root: &Path, package: &str) -> Option<(PathBuf, String)> {
    if !portage::valid_atom(package) {
        return None;
    }
    let (category, name) = package.split_once('/')?;
    let entries = fs::read_dir(root.join(category)).ok()?;
    let mut matches = Vec::new();

    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let Some(dir_name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let Some((pn, version)) = portage::split_pf(dir_name) else {
            continue;
        };

        if pn != name {
            continue;
        }

        let Ok(category_text) = fs::read_to_string(path.join("CATEGORY")) else {
            continue;
        };
        if vdb_value(&category_text) != Some(category) {
            continue;
        }

        let Ok(pf_text) = fs::read_to_string(path.join("PF")) else {
            continue;
        };
        if vdb_value(&pf_text) != Some(dir_name) {
            continue;
        }

        let version = version.to_string();

        matches.push((path, version));
    }

    if matches.len() != 1 {
        return None;
    }

    matches.pop()
}

fn portage_package_dir(package: &str) -> Option<(PathBuf, String)> {
    portage_package_dir_in(Path::new("/var/db/pkg"), package)
}

pub(super) fn portage_size(package: &str) -> Option<u64> {
    let (dir, _) = portage_package_dir(package)?;

    fs::read_to_string(dir.join("SIZE"))
        .ok()
        .and_then(|text| parse_u64(&text))
}

fn portage_metadata(package: &str) -> AppMetadata {
    let Some((dir, version)) = portage_package_dir(package) else {
        return AppMetadata::default();
    };
    let read = |file: &str| {
        fs::read_to_string(dir.join(file))
            .ok()
            .and_then(|value| vdb_value(&value).and_then(clean))
    };

    AppMetadata {
        version: Some(version),
        size_bytes: read("SIZE").and_then(|value| parse_u64(&value)),
        license: read("LICENSE"),
        homepage: read("HOMEPAGE"),
        install_date: None,
    }
}

fn nix_metadata(path: &Path) -> AppMetadata {
    let Ok(canonical) = fs::canonicalize(path) else {
        return AppMetadata::default();
    };
    let Ok(relative) = canonical.strip_prefix("/nix/store") else {
        return AppMetadata::default();
    };
    let Some(component) = relative.components().next() else {
        return AppMetadata::default();
    };
    let store_path = format!("/nix/store/{}", component.as_os_str().to_string_lossy());
    let size_bytes = command_stdout("du", &["-sb", &store_path]).and_then(|output| {
        let mut tokens = output.split_whitespace();
        let bytes = parse_u64(tokens.next()?)?;
        let reported = tokens.next()?;

        (tokens.next().is_none() && Path::new(reported) == Path::new(&store_path)).then_some(bytes)
    });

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

    match app.source {
        Source::Package(PackageManager::Nix) => nix_metadata(&app.path),
        Source::Package(manager) => package
            .filter(|package| valid_package_name(manager, package))
            .map_or_else(AppMetadata::default, |package| {
                manager.describe(package, &app.path)
            }),
        _ => local_metadata(app),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::Path;

    use super::{
        format_size, parse_apk_info, parse_apt_query, parse_flatpak_info, parse_flatpak_show_size,
        parse_pacman_info, parse_rpm_query, parse_size, parse_snap_version, parse_xbps_property,
        portage_package_dir_in, xbps_version,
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
        assert_eq!(parse_size("17.8\u{a0}MB"), Some(17_800_000));
        assert_eq!(parse_size("0 bytes"), Some(0));
        assert_eq!(parse_size("nope"), None);
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("12"), None);
        assert_eq!(parse_size(".5 MiB"), None);
        assert_eq!(parse_size("1.2.3 MiB"), None);
        assert_eq!(parse_size("12 MiB extra"), None);
        assert_eq!(parse_size("1e3 B"), None);
        assert_eq!(parse_size("-5 MiB"), None);
    }

    #[test]
    fn parses_apk_output() {
        let output = include_str!("../../tests/fixtures/apk_info.txt");
        let meta = parse_apk_info(output, "busybox");

        assert_eq!(meta.version.as_deref(), Some("1.37.0-r20"));
        assert_eq!(meta.size_bytes, Some(817_152));
        assert_eq!(meta.license.as_deref(), Some("GPL-2.0-only"));
        assert_eq!(meta.homepage.as_deref(), Some("https://busybox.net/"));
        assert!(parse_apk_info(output, "other").is_empty());
        assert!(
            parse_apk_info(
                "busybox-binsh-1.37.0-r20 description:\nIncorrect prefix\n",
                "busybox"
            )
            .is_empty()
        );
        assert!(
            parse_apk_info(
                "busybox-1.37.0-r20 description:\nOne\nbusybox-1.37.0-r20 description:\nTwo\n",
                "busybox"
            )
            .is_empty()
        );
        assert!(
            parse_apk_info(
                "busybox-1.37.0-r20 description:\nOne\n\nbusybox-1.37.1-r20 description:\nTwo\n",
                "busybox"
            )
            .is_empty()
        );
        assert!(parse_apk_info("busybox-1.37.0-r20 Bad!:\nOne\n", "busybox").is_empty());
        assert!(parse_apk_info("not-a-header\n", "busybox").is_empty());
    }

    #[test]
    fn parses_pacman_output() {
        let output = include_str!("../../tests/fixtures/pacman_info.txt");
        let meta = parse_pacman_info(output, "pacman");

        assert_eq!(meta.version.as_deref(), Some("7.1.0.r9.g54d9411-4"));
        assert_eq!(meta.license.as_deref(), Some("GPL-2.0-or-later"));
        assert_eq!(
            meta.homepage.as_deref(),
            Some("https://www.archlinux.org/pacman/")
        );
        assert_eq!(meta.size_bytes, Some(5_284_823));
        assert!(meta.install_date.is_some());
        assert!(parse_pacman_info(output, "other").is_empty());
        assert!(
            parse_pacman_info("Name : pacman\nName : other\nVersion : 1\n", "pacman").is_empty()
        );

        let conflict = parse_pacman_info(
            "Name : pacman\nVersion : 1\nVersion : 2\nInstalled Size : 1 MiB\n",
            "pacman",
        );

        assert_eq!(conflict.version, None);
        assert_eq!(conflict.size_bytes, Some(1_048_576));
    }

    #[test]
    fn parses_apt_output() {
        let output = include_str!("../../tests/fixtures/apt_query.txt");
        let meta = parse_apt_query(output);

        assert_eq!(meta.version.as_deref(), Some("9.7-3"));
        assert_eq!(meta.size_bytes, Some(18_899_968));
        assert_eq!(
            meta.homepage.as_deref(),
            Some("https://gnu.org/software/coreutils")
        );
        assert!(parse_apt_query("9.7-3\t18457\thttps://example.org\textra").is_empty());
        assert!(parse_apt_query("9.7-3\nline two\thttps://example.org").is_empty());

        let overflow = parse_apt_query("9.7-3\t99999999999999999999\thttps://example.org");

        assert_eq!(overflow.version.as_deref(), Some("9.7-3"));
        assert_eq!(overflow.size_bytes, None);
        assert_eq!(overflow.homepage.as_deref(), Some("https://example.org"));
    }

    #[test]
    fn parses_rpm_output() {
        let output = include_str!("../../tests/fixtures/rpm_query.txt");
        let meta = parse_rpm_query(output);

        assert_eq!(meta.version.as_deref(), Some("9.11"));
        assert_eq!(meta.size_bytes, Some(6_168_509));
        assert_eq!(
            meta.license.as_deref(),
            Some(
                "GPL-3.0-or-later AND GFDL-1.3-no-invariants-or-later AND LGPL-2.1-or-later AND LGPL-3.0-or-later"
            )
        );
        assert_eq!(
            meta.homepage.as_deref(),
            Some("https://www.gnu.org/software/coreutils/")
        );
        assert_eq!(
            meta.install_date.as_deref(),
            Some("Wed Dec 16 06:47:47 2026")
        );
        assert!(parse_rpm_query("9.11\tmissing").is_empty());
        assert!(parse_rpm_query("9.11\ta\tb\tc\td\te").is_empty());
        assert!(parse_rpm_query("9.11\nother\t1\t2\t3\t4").is_empty());

        let bad_size = parse_rpm_query("9.11\tnot-a-size\tMIT\thttps://example.org\tdate");

        assert_eq!(bad_size.version.as_deref(), Some("9.11"));
        assert_eq!(bad_size.size_bytes, None);
        assert_eq!(bad_size.license.as_deref(), Some("MIT"));
    }

    #[test]
    fn parses_flatpak_output() {
        let info = include_str!("../../tests/fixtures/flatpak_info.txt");
        let meta = parse_flatpak_info(info, "org.vinegarhq.Sober");

        assert_eq!(meta.version.as_deref(), Some("1.8.0"));
        assert_eq!(meta.size_bytes, Some(17_800_000));
        assert_eq!(
            meta.license.as_deref(),
            Some("LicenseRef-proprietary=https://sober.vinegarhq.org/notice.txt")
        );
        assert!(parse_flatpak_info(info, "org.example.Other").is_empty());
        assert!(
            parse_flatpak_info(
                "ID: org.vinegarhq.Sober\nID: org.example.Other\nVersion: 1\n",
                "org.vinegarhq.Sober"
            )
            .is_empty()
        );

        let conflict = parse_flatpak_info(
            "ID: org.vinegarhq.Sober\nVersion: 1\nVersion: 2\nUrl: https://one\nURL: https://two\n",
            "org.vinegarhq.Sober",
        );

        assert_eq!(conflict.version, None);
        assert_eq!(conflict.homepage, None);

        let same_url = parse_flatpak_info(
            "ID: org.vinegarhq.Sober\nUrl: https://example.org\nURL: https://example.org\n",
            "org.vinegarhq.Sober",
        );

        assert_eq!(same_url.homepage.as_deref(), Some("https://example.org"));

        let size = include_str!("../../tests/fixtures/flatpak_show_size.txt");
        assert_eq!(parse_flatpak_show_size(size), Some(17_787_392));
        assert_eq!(parse_flatpak_show_size("17787932\nextra"), None);
        assert_eq!(parse_flatpak_show_size("not-a-number"), None);
    }

    #[test]
    fn parses_snap_output() {
        let output = include_str!("../../tests/fixtures/snap_list.txt");

        assert_eq!(
            parse_snap_version(output, "firefox").as_deref(),
            Some("156.0.1-1")
        );
        assert_eq!(parse_snap_version(output, "other"), None);
        assert_eq!(
            parse_snap_version("Name Version Rev\nfirefox - 1\n", "firefox"),
            None
        );
        assert_eq!(
            parse_snap_version("Name Version Rev\nfirefox 1 1\nfirefox 2 2\n", "firefox"),
            None
        );
        assert_eq!(parse_snap_version("Name Rev\nfirefox 1\n", "firefox"), None);
        assert_eq!(
            parse_snap_version("Name Version Version Rev\nfirefox 1 2 3\n", "firefox"),
            None
        );
        assert_eq!(
            parse_snap_version("Version Name\n1 firefox\n", "firefox"),
            None
        );
        assert_eq!(
            parse_snap_version("Name Version Rev\nfirefox\n", "firefox"),
            None
        );
        assert_eq!(
            parse_snap_version("Name Version Rev\nfirefox 1 1 extra\n", "firefox"),
            None
        );
        assert_eq!(
            parse_snap_version("Name Version Rev\nfirefox 1 1\nother 2 2\n", "firefox").as_deref(),
            Some("1")
        );
    }

    #[test]
    fn parses_xbps_output() {
        let pkgver = include_str!("../../tests/fixtures/xbps_pkgver.txt");

        assert_eq!(
            parse_xbps_property(pkgver).as_deref(),
            Some("xbps-0.59.1_5")
        );
        assert_eq!(
            xbps_version("xbps-0.59.1_5", "xbps").as_deref(),
            Some("0.59.1_5")
        );
        assert_eq!(xbps_version("other-0.59.1_5", "xbps"), None);
        assert_eq!(xbps_version("xbps-0.59.1", "xbps"), None);
        assert_eq!(xbps_version("xbps-_5", "xbps"), None);
        assert_eq!(xbps_version("xbps--1_5", "xbps"), None);
        assert_eq!(parse_xbps_property("\n"), None);
        assert_eq!(parse_xbps_property("one\ntwo\n"), None);
        assert_eq!(parse_xbps_property("  \n"), None);
    }

    #[test]
    fn looks_up_exact_portage_vdb_entry() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vdb");
        let (dir, version) = portage_package_dir_in(&root, "sys-apps/portage").unwrap();

        assert_eq!(
            dir.file_name().and_then(|name| name.to_str()),
            Some("portage-3.0.83-r1")
        );
        assert_eq!(version, "3.0.83-r1");
        assert!(portage_package_dir_in(&root, "sys-apps/port").is_none());

        let mismatch = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vdb_mismatch");
        assert!(portage_package_dir_in(&mismatch, "sys-apps/foo").is_none());

        let ambiguous = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vdb_ambiguous");
        assert!(portage_package_dir_in(&ambiguous, "sys-apps/foo").is_none());
    }
}
