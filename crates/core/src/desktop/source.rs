use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::OnceLock;

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::discovery::{data_dirs, data_home, home_dir};

macro_rules! define_package_managers {
    ($( $variant:ident => $id:literal, $label:literal, $needs_root:literal ),+ $(,)?) => {
        /// A package manager or application distribution backend.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum PackageManager {
            $( $variant, )+
        }

        impl PackageManager {
            /// Every supported package manager in display order.
            pub const ALL: &'static [Self] = &[ $( Self::$variant, )+ ];

            /// Stable lowercase identifier used in filters and serialized output.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $( Self::$variant => $id, )+
                }
            }

            /// Human-readable label for UI and reports.
            pub const fn label(self) -> &'static str {
                match self {
                    $( Self::$variant => $label, )+
                }
            }

            /// Whether uninstalling through this manager normally needs root.
            pub const fn needs_root(self) -> bool {
                match self {
                    $( Self::$variant => $needs_root, )+
                }
            }

            /// Parses a stable identifier, ignoring case and surrounding whitespace.
            pub fn parse(value: &str) -> Option<Self> {
                match value.trim().to_ascii_lowercase().as_str() {
                    $( $id => Some(Self::$variant), )+
                    _ => None,
                }
            }
        }
    };
}

define_package_managers!(
    Apt => "apt", "APT", true,
    Pacman => "pacman", "Pacman", true,
    Dnf => "dnf", "DNF", true,
    Zypper => "zypper", "Zypper", true,
    Apk => "apk", "APK", true,
    Xbps => "xbps", "XBPS", true,
    Portage => "portage", "Portage", true,
    Flatpak => "flatpak", "Flatpak", false,
    Snap => "snap", "Snap", true,
    Nix => "nix", "Nix", false,
);

impl fmt::Display for PackageManager {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for PackageManager {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value).ok_or_else(|| format!("unknown package manager '{value}'"))
    }
}

impl Serialize for PackageManager {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

/// Origin of a desktop entry: a package manager or a non-packaged location.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    Package(PackageManager),
    Local,
    System,
    Unknown,
}

impl Source {
    /// Returns the owning package manager when the source is packaged.
    #[must_use]
    pub const fn package_manager(self) -> Option<PackageManager> {
        match self {
            Self::Package(manager) => Some(manager),
            Self::Local | Self::System | Self::Unknown => None,
        }
    }

    /// Stable lowercase identifier used in filters and serialized output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Package(manager) => manager.as_str(),
            Self::Local => "local",
            Self::System => "system",
            Self::Unknown => "unknown",
        }
    }

    /// Human-readable label for badges and reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Package(manager) => manager.label(),
            Self::Local => "Local",
            Self::System => "System",
            Self::Unknown => "Unknown",
        }
    }

    /// Short description of how the application was installed.
    #[must_use]
    pub fn install_label(self) -> String {
        match self {
            Self::Package(PackageManager::Flatpak) => "Flatpak app".to_string(),
            Self::Package(PackageManager::Snap) => "Snap package".to_string(),
            Self::Package(PackageManager::Nix) => "Nix package".to_string(),
            Self::Local => "Local desktop entry".to_string(),
            Self::System => "System application".to_string(),
            Self::Unknown => "Unknown source".to_string(),
            Self::Package(manager) => format!("{} package", manager.label()),
        }
    }

    /// Human-readable install summary including the package name when known.
    pub fn install_summary(self, package: Option<&str>) -> String {
        let base = self.install_label();

        match package.map(str::trim).filter(|name| !name.is_empty()) {
            Some(package) => format!("{base}: {package}"),
            None => base,
        }
    }

    /// Detects the source of a `.desktop` file from its path.
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        source_for_path(path)
    }
}

impl fmt::Display for Source {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Source {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if let Some(manager) = PackageManager::parse(value) {
            return Ok(Self::Package(manager));
        }

        match value.trim().to_ascii_lowercase().as_str() {
            "local" => Ok(Self::Local),
            "system" => Ok(Self::System),
            "unknown" | "" => Ok(Self::Unknown),
            other => Err(format!("unknown source '{other}'")),
        }
    }
}

impl Serialize for Source {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;

        value.parse().map_err(Error::custom)
    }
}

fn unquote_os_release(value: &str) -> Option<String> {
    let value = value.trim();

    if value.is_empty() {
        return None;
    }

    if let Some(quoted) = value.strip_prefix('"') {
        let quoted = quoted.strip_suffix('"')?;
        let mut unescaped = String::new();
        let mut chars = quoted.chars();

        while let Some(ch) = chars.next() {
            if ch == '\\' {
                unescaped.push(chars.next()?);
            } else {
                unescaped.push(ch);
            }
        }

        return Some(unescaped);
    }

    if let Some(quoted) = value.strip_prefix('\'') {
        return quoted.strip_suffix('\'').map(str::to_string);
    }

    (!value.contains(['"', '\''])).then(|| value.to_string())
}

fn parse_os_release_ids(content: &str) -> Vec<String> {
    let mut ids = Vec::new();

    for line in content.lines() {
        let line = line.trim();

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        if key.trim() != "ID" && key.trim() != "ID_LIKE" {
            continue;
        }

        let Some(value) = unquote_os_release(value) else {
            continue;
        };

        ids.extend(value.to_lowercase().split_whitespace().map(str::to_string));
    }

    ids
}

fn package_manager_for_ids(ids: &[String]) -> Option<PackageManager> {
    let has = |name: &str| ids.iter().any(|id| id == name);

    if ["debian", "ubuntu", "linuxmint", "raspbian", "pop"]
        .iter()
        .any(|id| has(id))
    {
        Some(PackageManager::Apt)
    } else if [
        "arch",
        "manjaro",
        "endeavouros",
        "garuda",
        "cachyos",
        "artix",
    ]
    .iter()
    .any(|id| has(id))
    {
        Some(PackageManager::Pacman)
    } else if [
        "fedora",
        "rhel",
        "centos",
        "rocky",
        "almalinux",
        "nobara",
        "bazzite",
    ]
    .iter()
    .any(|id| has(id))
    {
        Some(PackageManager::Dnf)
    } else if ["opensuse", "suse", "sles"].iter().any(|id| has(id)) {
        Some(PackageManager::Zypper)
    } else if ["alpine", "postmarketos"].iter().any(|id| has(id)) {
        Some(PackageManager::Apk)
    } else if has("void") {
        Some(PackageManager::Xbps)
    } else if ["gentoo", "funtoo"].iter().any(|id| has(id)) {
        Some(PackageManager::Portage)
    } else {
        None
    }
}

fn os_release_ids() -> Vec<String> {
    let Ok(content) = fs::read_to_string("/etc/os-release") else {
        return Vec::new();
    };

    parse_os_release_ids(&content)
}

fn system_package_manager() -> Option<PackageManager> {
    static SOURCE: OnceLock<Option<PackageManager>> = OnceLock::new();

    *SOURCE.get_or_init(|| package_manager_for_ids(&os_release_ids()))
}

fn is_flatpak_path(path: &Path, home: Option<&Path>, data_home: Option<&Path>) -> bool {
    path.starts_with("/var/lib/flatpak")
        || data_home.is_some_and(|root| path.starts_with(root.join("flatpak")))
        || home.is_some_and(|root| path.starts_with(root.join(".local/share/flatpak")))
}

fn is_snap_path(path: &Path) -> bool {
    path.starts_with("/var/lib/snapd") || path.starts_with("/snap")
}

fn is_nix_path(path: &Path, home: Option<&Path>) -> bool {
    path.starts_with("/nix")
        || path.starts_with("/run/current-system")
        || path.starts_with("/etc/profiles/per-user")
        || home.is_some_and(|root| path.starts_with(root.join(".nix-profile")))
}

/// Returns the source label for a .desktop file path.
#[must_use]
pub fn source_for_path(path: &Path) -> Source {
    let home = home_dir();
    let data_home = data_home();
    let data_dirs = data_dirs();

    source_for_path_in(
        path,
        home.as_deref(),
        data_home.as_deref(),
        &data_dirs,
        system_package_manager(),
    )
}

fn source_for_path_in(
    path: &Path,
    home: Option<&Path>,
    data_home: Option<&Path>,
    data_dirs: &[PathBuf],
    system_manager: Option<PackageManager>,
) -> Source {
    if is_flatpak_path(path, home, data_home) {
        return Source::Package(PackageManager::Flatpak);
    }

    if is_snap_path(path) {
        return Source::Package(PackageManager::Snap);
    }

    if is_nix_path(path, home) {
        return Source::Package(PackageManager::Nix);
    }

    if data_home.is_some_and(|root| path.starts_with(root.join("applications"))) {
        return Source::Local;
    }

    if data_dirs
        .iter()
        .any(|root| path.starts_with(root.join("applications")))
    {
        return system_manager.map_or(Source::System, Source::Package);
    }

    Source::Unknown
}

fn flatpak_scope_for_path(
    path: &Path,
    home: Option<&Path>,
    data_home: Option<&Path>,
) -> &'static str {
    let user_data = data_home.is_some_and(|root| path.starts_with(root.join("flatpak")));
    let user_home = home.is_some_and(|root| path.starts_with(root.join(".local/share/flatpak")));

    if user_data || user_home {
        "--user"
    } else {
        "--system"
    }
}

/// Returns the Flatpak installation scope flag for a desktop entry path.
pub(crate) fn flatpak_scope(path: &Path) -> &'static str {
    flatpak_scope_for_path(path, home_dir().as_deref(), data_home().as_deref())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::{Path, PathBuf};

    use super::{
        PackageManager, Source, flatpak_scope_for_path, package_manager_for_ids,
        parse_os_release_ids, source_for_path_in,
    };

    #[test]
    fn parses_and_serializes_sources() {
        assert_eq!(
            "apt".parse::<Source>().unwrap(),
            Source::Package(PackageManager::Apt)
        );
        assert_eq!(Source::Package(PackageManager::Flatpak).as_str(), "flatpak");
        assert_eq!(Source::Local.label(), "Local");
        assert_eq!(Source::Unknown.as_str(), "unknown");
        assert_eq!("".parse::<Source>().unwrap(), Source::Unknown);
    }

    #[test]
    fn parses_os_release_quotes_and_managers() {
        let gentoo = "NAME='Gentoo'\nID='gentoo'\nPRETTY_NAME='Gentoo Linux'\n";
        let ids = parse_os_release_ids(gentoo);

        assert_eq!(ids, ["gentoo"]);
        assert_eq!(package_manager_for_ids(&ids), Some(PackageManager::Portage));

        let opensuse = "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n";
        let ids = parse_os_release_ids(opensuse);

        assert_eq!(ids, ["opensuse-tumbleweed", "opensuse", "suse"]);
        assert_eq!(package_manager_for_ids(&ids), Some(PackageManager::Zypper));

        let noisy = "# comment\nID=\"alpine\"\nID_LIKE='gentoo funtoo'\nINVALID\n";
        let ids = parse_os_release_ids(noisy);

        assert_eq!(ids, ["alpine", "gentoo", "funtoo"]);
    }

    #[test]
    fn resolves_flatpak_scope_from_path() {
        let home = Path::new("/home/user");
        let data_home = Path::new("/home/user/.local/share");

        assert_eq!(
            flatpak_scope_for_path(
                Path::new("/home/user/.local/share/flatpak/exports/share/applications/app.desktop"),
                Some(home),
                Some(data_home),
            ),
            "--user"
        );
        assert_eq!(
            flatpak_scope_for_path(
                Path::new("/var/lib/flatpak/exports/share/applications/app.desktop"),
                Some(home),
                Some(data_home),
            ),
            "--system"
        );
        assert_eq!(
            flatpak_scope_for_path(
                Path::new("/home/user/.local/share/flatpakx/app.desktop"),
                Some(home),
                Some(data_home),
            ),
            "--system"
        );
    }

    #[test]
    fn maps_hybrid_distributions_through_id_and_id_like() {
        let cases = [
            ("ubuntu", Some(PackageManager::Apt)),
            ("linuxmint", Some(PackageManager::Apt)),
            ("cachyos", Some(PackageManager::Pacman)),
            ("bazzite", Some(PackageManager::Dnf)),
            ("nobara", Some(PackageManager::Dnf)),
            ("alpine", Some(PackageManager::Apk)),
            ("postmarketos", Some(PackageManager::Apk)),
            ("void", Some(PackageManager::Xbps)),
            ("funtoo", Some(PackageManager::Portage)),
            ("nixos", None),
        ];

        for (id, expected) in cases {
            let text = format!("ID={id}\n");
            let ids = parse_os_release_ids(&text);

            assert_eq!(package_manager_for_ids(&ids), expected, "for ID={id}");
        }

        let hybrid = "ID=bazzite\nID_LIKE=\"fedora rhel\"\n";
        let ids = parse_os_release_ids(hybrid);

        assert_eq!(ids, ["bazzite", "fedora", "rhel"]);
        assert_eq!(package_manager_for_ids(&ids), Some(PackageManager::Dnf));
    }

    #[test]
    fn detects_sources_from_paths_with_precedence() {
        let home = Path::new("/home/user");
        let data_home = Path::new("/home/user/.local/share");
        let data_dirs = [
            PathBuf::from("/var/lib/flatpak/exports/share"),
            PathBuf::from("/usr/share"),
        ];
        let apt = Some(PackageManager::Apt);
        let cases = [
            (
                "/var/lib/flatpak/exports/share/applications/org.example.App.desktop",
                Source::Package(PackageManager::Flatpak),
            ),
            (
                "/home/user/.local/share/flatpak/exports/share/applications/org.example.App.desktop",
                Source::Package(PackageManager::Flatpak),
            ),
            (
                "/home/user/.local/share/flatpak/app/org.example.App/current/active/export/share/applications/org.example.App.desktop",
                Source::Package(PackageManager::Flatpak),
            ),
            (
                "/var/lib/snapd/desktop/applications/firefox_firefox.desktop",
                Source::Package(PackageManager::Snap),
            ),
            (
                "/run/current-system/sw/share/applications/firefox.desktop",
                Source::Package(PackageManager::Nix),
            ),
            (
                "/etc/profiles/per-user/user/share/applications/firefox.desktop",
                Source::Package(PackageManager::Nix),
            ),
            (
                "/nix/store/abc-firefox/share/applications/firefox.desktop",
                Source::Package(PackageManager::Nix),
            ),
            (
                "/home/user/.nix-profile/share/applications/firefox.desktop",
                Source::Package(PackageManager::Nix),
            ),
            (
                "/home/user/.local/share/applications/local.desktop",
                Source::Local,
            ),
            (
                "/usr/share/applications/vim.desktop",
                Source::Package(PackageManager::Apt),
            ),
            ("/opt/tool/tool.desktop", Source::Unknown),
        ];

        for (path, expected) in cases {
            assert_eq!(
                source_for_path_in(
                    Path::new(path),
                    Some(home),
                    Some(data_home),
                    &data_dirs,
                    apt
                ),
                expected,
                "for path {path}"
            );
        }
    }

    #[test]
    fn falls_back_to_system_when_no_manager_is_detected() {
        let data_dirs = [PathBuf::from("/usr/share")];

        let source = source_for_path_in(
            Path::new("/usr/share/applications/vim.desktop"),
            None,
            Some(Path::new("/home/user/.local/share")),
            &data_dirs,
            None,
        );

        assert_eq!(source, Source::System);
    }

    #[test]
    fn formats_install_summaries() {
        assert_eq!(
            Source::Package(PackageManager::Apt).install_summary(Some("vim")),
            "APT package: vim"
        );
        assert_eq!(
            Source::Package(PackageManager::Flatpak).install_summary(None),
            "Flatpak app"
        );
    }
}
