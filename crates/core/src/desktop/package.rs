use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::hash::Hash;
use std::iter;
use std::path::{Path, PathBuf};

use super::discovery::cached_content;
use super::parser::desktop_entry_key;
use super::portage;
use super::process::{command_output, command_stdout, command_stdout_partial};
use super::source::{PackageManager, Source};

const CHUNK_SIZE: usize = 200;

fn command_path(path: &Path) -> Option<&str> {
    let path = path.to_str()?;

    (path.starts_with('/') && !path.chars().any(char::is_control)).then_some(path)
}

fn insert_consistent<K: Eq + Hash, V: PartialEq>(
    map: &mut HashMap<K, Option<V>>,
    key: K,
    value: V,
) {
    match map.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(Some(value));
        }
        Entry::Occupied(mut slot) => {
            let matches = slot
                .get()
                .as_ref()
                .is_some_and(|existing| existing == &value);

            if !matches {
                slot.insert(None);
            }
        }
    }
}

fn finish_consistent<K: Eq + Hash, V>(map: HashMap<K, Option<V>>) -> HashMap<K, V> {
    map.into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect()
}

fn single_line(output: &str) -> Option<&str> {
    let line = output.strip_suffix('\n').unwrap_or(output);
    let line = line.strip_suffix('\r').unwrap_or(line);

    (!line.contains(['\n', '\r'])).then_some(line)
}

fn single_nonempty_line(output: &str) -> Option<&str> {
    let line = single_line(output)?.trim();

    (!line.is_empty()).then_some(line)
}

fn starts_alphanumeric(name: &str) -> bool {
    name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
}

fn valid_pacman_name(name: &str) -> bool {
    starts_alphanumeric(name)
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '@' | '.' | '_' | '+' | '-'))
}

fn valid_rpm_name(name: &str) -> bool {
    starts_alphanumeric(name)
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-' | '^' | '~'))
}

fn valid_simple_name(name: &str) -> bool {
    starts_alphanumeric(name)
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-'))
}

fn valid_flatpak_id(id: &str) -> bool {
    starts_alphanumeric(id)
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn valid_snap_name(name: &str) -> bool {
    starts_alphanumeric(name)
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-'))
}

fn valid_nix_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-' | '?' | '='))
}

/// Checks that a package name is syntactically safe for the manager's command.
pub(super) fn valid_package_name(manager: PackageManager, name: &str) -> bool {
    match manager {
        PackageManager::Apt => valid_dpkg_package(name),
        PackageManager::Pacman => valid_pacman_name(name),
        PackageManager::Dnf | PackageManager::Zypper => valid_rpm_name(name),
        PackageManager::Apk | PackageManager::Xbps => valid_simple_name(name),
        PackageManager::Portage => portage::valid_atom(name),
        PackageManager::Flatpak => valid_flatpak_id(name),
        PackageManager::Snap => valid_snap_name(name),
        PackageManager::Nix => valid_nix_name(name),
    }
}

fn parse_pacman_owner_line(line: &str) -> Option<(&str, &str)> {
    let (file, rest) = line.split_once(" is owned by ")?;
    let file = file.trim();

    if file.is_empty() || !file.starts_with('/') || file.chars().any(char::is_control) {
        return None;
    }

    let mut tokens = rest.split_whitespace();
    let package = tokens.next()?;
    let version = tokens.next()?;

    if tokens.next().is_some() || !valid_pacman_name(package) || version.is_empty() {
        return None;
    }

    Some((file, package))
}

fn pacman_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for chunk in paths.chunks(CHUNK_SIZE) {
        let args: Vec<&str> = chunk.iter().filter_map(|p| command_path(p)).collect();
        if args.is_empty() {
            continue;
        }

        let mut command_args = vec!["-Qo"];
        command_args.extend(&args);

        let Some(output) = command_stdout_partial("pacman", &command_args) else {
            continue;
        };

        for line in output.lines() {
            let Some((file, package)) = parse_pacman_owner_line(line) else {
                continue;
            };

            if args.contains(&file) {
                insert_consistent(&mut map, PathBuf::from(file), package.to_string());
            }
        }
    }

    finish_consistent(map)
}

fn valid_dpkg_package(token: &str) -> bool {
    if token.is_empty() || token.starts_with('-') {
        return false;
    }

    let (name, arch) = match token.split_once(':') {
        Some((name, arch)) => (name, Some(arch)),
        None => (token, None),
    };

    if !name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-'))
    {
        return false;
    }

    match arch {
        Some(arch) => {
            !arch.is_empty()
                && arch
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        }
        None => true,
    }
}

fn parse_dpkg_owner_line(line: &str) -> Option<(&str, &str)> {
    let (packages, file) = line.split_once(": ")?;
    let file = file.trim();

    if file.is_empty() || !file.starts_with('/') || file.chars().any(char::is_control) {
        return None;
    }

    let mut tokens = packages.split(',').map(str::trim);
    let package = tokens.next()?;

    if tokens.next().is_some() || !valid_dpkg_package(package) {
        return None;
    }

    Some((package, file))
}

fn dpkg_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for chunk in paths.chunks(CHUNK_SIZE) {
        let args: Vec<&str> = chunk.iter().filter_map(|p| command_path(p)).collect();
        if args.is_empty() {
            continue;
        }

        let mut command_args = vec!["-S"];
        command_args.extend(&args);

        let Some(output) = command_stdout_partial("dpkg-query", &command_args) else {
            continue;
        };

        for line in output.lines() {
            let Some((package, file)) = parse_dpkg_owner_line(line) else {
                continue;
            };

            if args.contains(&file) {
                insert_consistent(&mut map, PathBuf::from(file), package.to_string());
            }
        }
    }

    finish_consistent(map)
}

fn parse_rpm_name_output(output: &str) -> Option<String> {
    let name = single_nonempty_line(output)?;

    valid_rpm_name(name).then(|| name.to_string())
}

fn rpm_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for chunk in paths.chunks(CHUNK_SIZE) {
        let args: Vec<&str> = chunk.iter().filter_map(|p| command_path(p)).collect();
        if args.is_empty() {
            continue;
        }

        let mut command_args = vec!["-qf", "--qf", "%{NAME}\n"];
        command_args.extend(&args);

        if let Some(output) = command_stdout_partial("rpm", &command_args) {
            let lines: Vec<&str> = output.lines().collect();

            if lines.len() == args.len() {
                for (file, line) in args.iter().zip(lines) {
                    let name = line.trim();
                    if !valid_rpm_name(name) {
                        continue;
                    }

                    insert_consistent(&mut map, PathBuf::from(file), name.to_string());
                }
                continue;
            }
        }

        for file in &args {
            let Some(output) = command_stdout("rpm", &["-qf", "--qf", "%{NAME}\n", file]) else {
                continue;
            };

            if let Some(name) = parse_rpm_name_output(&output) {
                insert_consistent(&mut map, PathBuf::from(file), name);
            }
        }
    }

    finish_consistent(map)
}

pub(super) fn valid_apk_version(version: &str) -> bool {
    version.starts_with(|ch: char| ch.is_ascii_digit())
        && version
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-' | '~'))
}

fn parse_apk_installed_db(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut package: Option<String> = None;
    let mut version: Option<String> = None;
    let mut valid = true;

    for line in text.lines().chain(iter::once("")) {
        if line.trim().is_empty() {
            let record_package = package.take();
            let record_version = version.take();

            if valid && let (Some(package), Some(version)) = (record_package, record_version) {
                let key = format!("{package}-{version}");

                map.entry(key)
                    .and_modify(|existing: &mut String| {
                        if existing != &package {
                            existing.clear();
                        }
                    })
                    .or_insert(package);
            }

            valid = true;
            continue;
        }

        if let Some(value) = line.strip_prefix("P:") {
            let value = value.trim();
            if package.is_some() || !valid_simple_name(value) {
                valid = false;
            } else {
                package = Some(value.to_string());
            }
        } else if let Some(value) = line.strip_prefix("V:") {
            let value = value.trim();
            if version.is_some() || !valid_apk_version(value) {
                valid = false;
            } else {
                version = Some(value.to_string());
            }
        }
    }

    map.retain(|_, package| !package.is_empty());
    map
}

fn parse_apk_owner_output(
    output: &str,
    path: &str,
    db: &HashMap<String, String>,
) -> Option<String> {
    let line = single_nonempty_line(output)?;
    let rest = line.strip_prefix(path)?;
    let package = rest.strip_prefix(" is owned by ")?.trim();

    if package.is_empty()
        || package
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }

    db.get(package).cloned()
}

fn apk_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();
    let Ok(db_text) = fs::read_to_string("/lib/apk/db/installed") else {
        return HashMap::new();
    };
    let db = parse_apk_installed_db(&db_text);

    if db.is_empty() {
        return HashMap::new();
    }

    for path in paths {
        let Some(arg) = command_path(path) else {
            continue;
        };
        let Some(output) = command_stdout("apk", &["info", "--who-owns", arg]) else {
            continue;
        };

        if let Some(package) = parse_apk_owner_output(&output, arg, &db) {
            insert_consistent(&mut map, path.clone(), package);
        }
    }

    finish_consistent(map)
}

pub(super) fn valid_xbps_pkgver(pkgver: &str) -> bool {
    if pkgver.is_empty() || pkgver.starts_with('-') {
        return false;
    }

    let Some((base, revision)) = pkgver.rsplit_once('_') else {
        return false;
    };

    if revision.is_empty() || !revision.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }

    let Some((name, version)) = base.rsplit_once('-') else {
        return false;
    };

    if name.is_empty()
        || !name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        || !name.ends_with(|ch: char| ch.is_ascii_alphanumeric())
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-'))
    {
        return false;
    }

    version.starts_with(|ch: char| ch.is_ascii_digit())
        && version
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '~' | '-'))
}

fn parse_xbps_owner_line(line: &str) -> Option<(&str, &str)> {
    let (package, rest) = line.split_once(": ")?;
    let package = package.trim();

    if !valid_xbps_pkgver(package) {
        return None;
    }

    let rest = rest.trim();
    let (path, kind) = rest.rsplit_once(" (")?;
    let kind = kind.strip_suffix(')')?;

    if kind.is_empty()
        || !kind
            .chars()
            .all(|ch| ch.is_ascii_alphabetic() || matches!(ch, ' ' | '-'))
    {
        return None;
    }

    let path = path
        .split_once(" -> ")
        .map_or(path, |(source, _)| source)
        .trim();

    if !path.starts_with('/') || path.chars().any(char::is_control) {
        return None;
    }

    Some((package, path))
}

fn xbps_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for path in paths {
        let Some(arg) = command_path(path) else {
            continue;
        };
        let Some(output) = command_stdout("xbps-query", &["-o", arg]) else {
            continue;
        };
        let Some(line) = single_nonempty_line(&output) else {
            continue;
        };
        let Some((pkgver, file)) = parse_xbps_owner_line(line) else {
            continue;
        };

        if file != arg {
            continue;
        }

        let Some(name_output) = command_stdout("xbps-query", &["-p", "pkgname", pkgver]) else {
            continue;
        };
        let Some(name) = single_line(&name_output).map(str::trim) else {
            continue;
        };

        if !valid_simple_name(name) {
            continue;
        }

        let consistent = pkgver
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|version| !version.is_empty());

        if consistent {
            insert_consistent(&mut map, path.clone(), name.to_string());
        }
    }

    finish_consistent(map)
}

fn parse_qfile_pn_output(output: &str) -> Option<String> {
    let atom = single_nonempty_line(output)?;

    portage::valid_atom(atom).then(|| atom.to_string())
}

fn parse_equery_output(output: &str, expected_path: &str) -> Option<String> {
    let mut atom: Option<String> = None;

    for line in output.lines() {
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }

        let rest = trimmed.strip_suffix(')')?;
        let (candidate, file) = rest.rsplit_once(" (")?;

        if file.trim() != expected_path || candidate.contains(' ') {
            return None;
        }

        let normalized = portage::atom_for_pf(candidate.trim())?;

        if atom.replace(normalized).is_some() {
            return None;
        }
    }

    atom
}

fn portage_packages(paths: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();

    for path in paths {
        let Some(arg) = command_path(path) else {
            continue;
        };

        let package = match command_output("qfile", &["-C", "-q", "-F", "%{CATEGORY}/%{PN}", arg]) {
            Ok(output) if output.status.success() => {
                let Some(stdout) = String::from_utf8(output.stdout).ok() else {
                    continue;
                };

                parse_qfile_pn_output(&stdout)
            }
            Ok(_) => None,
            Err(_) => command_stdout("equery", &["belongs", arg])
                .and_then(|output| parse_equery_output(&output, arg)),
        };

        if let Some(package) = package {
            insert_consistent(&mut map, path.clone(), package);
        }
    }

    finish_consistent(map)
}

fn packages_from_desktop_key(
    paths: &[PathBuf],
    key: &str,
    valid: fn(&str) -> bool,
) -> HashMap<PathBuf, String> {
    paths
        .iter()
        .filter_map(|path| {
            let content = cached_content(path)?;
            let value = desktop_entry_key(content.as_ref(), key)?;

            valid(&value).then(|| (path.clone(), value))
        })
        .collect()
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
            PackageManager::Flatpak => {
                packages_from_desktop_key(paths, "X-Flatpak", valid_flatpak_id)
            }
            PackageManager::Snap => {
                packages_from_desktop_key(paths, "X-SnapInstanceName", valid_snap_name)
            }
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

    use std::collections::HashMap;
    use std::path::Path;

    use super::{
        parse_apk_installed_db, parse_apk_owner_output, parse_dpkg_owner_line, parse_equery_output,
        parse_pacman_owner_line, parse_qfile_pn_output, parse_rpm_name_output,
        parse_xbps_owner_line, valid_flatpak_id, valid_nix_name, valid_snap_name,
    };

    #[test]
    fn parses_pacman_owner_lines_strictly() {
        let fixture = include_str!("../../tests/fixtures/pacman_owners.txt");
        let line = fixture.lines().next().unwrap();

        assert_eq!(
            parse_pacman_owner_line(line),
            Some(("/usr/bin/pacman", "pacman"))
        );
        assert_eq!(
            parse_pacman_owner_line("error: No package owns /usr/bin/nope"),
            None
        );
        assert_eq!(
            parse_pacman_owner_line("/usr/bin/nope is owned by -broken 1"),
            None
        );
    }

    #[test]
    fn parses_dpkg_owner_lines_and_rejects_diversions() {
        let fixture = include_str!("../../tests/fixtures/dpkg_search.txt");
        let mut owners = HashMap::new();

        for line in fixture.lines() {
            if let Some((package, file)) = parse_dpkg_owner_line(line) {
                owners.insert(file, package);
            }
        }

        assert_eq!(owners.get("/usr/bin/ls"), Some(&"coreutils"));
        assert_eq!(owners.get("/usr/bin/zcat"), Some(&"gzip"));
        assert!(!owners.contains_key("/usr/bin/man"));
        assert_eq!(
            parse_dpkg_owner_line("local diversion from: /usr/bin/man"),
            None
        );
        assert_eq!(
            parse_dpkg_owner_line("libfoo:amd64, libfoo: /usr/lib/foo"),
            None
        );
    }

    #[test]
    fn parses_rpm_owner_output_strictly() {
        let fixture = include_str!("../../tests/fixtures/rpm_owners.txt");

        assert_eq!(parse_rpm_name_output(fixture).as_deref(), Some("coreutils"));
        assert_eq!(
            parse_rpm_name_output("file /tmp/x is not owned by any package\n"),
            None
        );
        assert_eq!(parse_rpm_name_output("coreutils\nbash\n"), None);
        assert_eq!(parse_rpm_name_output("coreutils\nnot owned\n"), None);
    }

    #[test]
    fn parses_apk_db_and_owner_output() {
        let db = parse_apk_installed_db(include_str!("../../tests/fixtures/apk_installed_db.txt"));
        let output = include_str!("../../tests/fixtures/apk_who_owns.txt");

        assert_eq!(
            parse_apk_owner_output(output, "/bin/busybox", &db).as_deref(),
            Some("busybox")
        );
        assert_eq!(parse_apk_owner_output(output, "/bin/other", &db), None);
        assert_eq!(
            parse_apk_owner_output(
                "/bin/busybox is owned by busybox-9.9.9-r9\n",
                "/bin/busybox",
                &db
            ),
            None
        );
    }

    #[test]
    fn parses_xbps_owner_lines_strictly() {
        let fixture = include_str!("../../tests/fixtures/xbps_owners.txt");

        assert_eq!(
            parse_xbps_owner_line(fixture.lines().next().unwrap()),
            Some(("xbps-0.59.1_5", "/usr/bin/xbps-query"))
        );
        assert_eq!(
            parse_xbps_owner_line(
                "zlib-1.2.11_4: /usr/lib/libz.so.1 -> /usr/lib/libz.so.1.2.11 (link)"
            ),
            Some(("zlib-1.2.11_4", "/usr/lib/libz.so.1"))
        );
        assert_eq!(parse_xbps_owner_line("xbps: /usr/bin/xbps-query"), None);
        assert_eq!(
            parse_xbps_owner_line("mousepad-0.7.0_1: /usr/bin/mousepad (regular file)"),
            Some(("mousepad-0.7.0_1", "/usr/bin/mousepad"))
        );
        assert_eq!(parse_xbps_owner_line(""), None);
    }

    #[test]
    fn parses_portage_outputs_strictly() {
        let qfile = include_str!("../../tests/fixtures/portage_qfile.txt");
        let equery = include_str!("../../tests/fixtures/portage_equery.txt");

        assert_eq!(
            parse_qfile_pn_output(qfile).as_deref(),
            Some("sys-apps/portage")
        );
        assert_eq!(parse_qfile_pn_output("sys-apps/portage-3.0.83-r1\n"), None);
        assert_eq!(
            parse_qfile_pn_output("sys-apps/portage\napp-portage/x\n"),
            None
        );

        assert_eq!(
            parse_equery_output(equery, "/usr/bin/ls").as_deref(),
            Some("sys-apps/coreutils")
        );
        assert_eq!(parse_equery_output(equery, "/usr/bin/other"), None);
        assert_eq!(
            parse_equery_output(
                "sys-apps/coreutils-9.4-r1 (/usr/bin/ls)\nsys-apps/other-1.0 (/usr/bin/ls)\n",
                "/usr/bin/ls"
            ),
            None
        );
    }

    #[test]
    fn validates_desktop_extension_values() {
        assert!(valid_flatpak_id("org.vinegarhq.Sober"));
        assert!(!valid_flatpak_id("-org.bad"));
        assert!(!valid_flatpak_id("org.bad id"));

        assert!(valid_snap_name("steam_beta"));
        assert!(!valid_snap_name("--snap"));
        assert!(!valid_snap_name("bad name"));

        assert!(valid_nix_name("coreutils-full-9.12"));
        assert!(valid_nix_name("python3.12-numpy"));
        assert!(!valid_nix_name("-bad"));
        assert!(!valid_nix_name(".hidden"));
        assert!(!valid_nix_name("bad/name"));
        assert!(!valid_nix_name("bad name"));
    }

    #[test]
    fn resolves_flatpak_and_snap_ids_from_desktop_fixtures() {
        let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let flatpak = fixture_dir.join("desktop_flatpak.desktop");
        let snap = fixture_dir.join("desktop_snap.desktop");

        assert_eq!(
            super::packages_from_desktop_key(
                std::slice::from_ref(&flatpak),
                "X-Flatpak",
                valid_flatpak_id
            )
            .get(&flatpak)
            .map(String::as_str),
            Some("org.vinegarhq.Sober")
        );
        assert_eq!(
            super::packages_from_desktop_key(
                std::slice::from_ref(&snap),
                "X-SnapInstanceName",
                valid_snap_name
            )
            .get(&snap)
            .map(String::as_str),
            Some("steam_beta")
        );
    }
}
