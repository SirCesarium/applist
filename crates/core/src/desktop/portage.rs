/// Validates a Portage package atom `category/name`.
pub(super) fn valid_atom(atom: &str) -> bool {
    let Some((category, name)) = atom.split_once('/') else {
        return false;
    };

    valid_category(category) && valid_pn(name)
}

/// Validates a category component such as `sys-apps`.
pub(super) fn valid_category(category: &str) -> bool {
    valid_component(category)
}

/// Validates a package name without its version.
pub(super) fn valid_pn(name: &str) -> bool {
    valid_component(name) && split_pf(name).is_none()
}

fn valid_component(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '+' | '.'))
}

/// Splits a Portage `PF` value into `(PN, PV)` using the Gentoo version grammar.
pub(super) fn split_pf(pf: &str) -> Option<(&str, &str)> {
    for (index, _) in pf.match_indices('-') {
        let (name, suffix) = pf.split_at(index);
        let Some(version) = suffix.strip_prefix('-') else {
            continue;
        };

        if !name.is_empty() && valid_version(version) {
            return Some((name, version));
        }
    }

    None
}

/// Converts `category/PF` (from `equery`) into `category/PN`.
pub(super) fn atom_for_pf(atom: &str) -> Option<String> {
    let (category, pf) = atom.split_once('/')?;

    if !valid_category(category) || pf.contains('/') {
        return None;
    }

    let (name, _) = split_pf(pf)?;
    let normalized = format!("{category}/{name}");

    valid_atom(&normalized).then_some(normalized)
}

/// Validates a Gentoo version with optional letter, suffixes, and revision.
pub(super) fn valid_version(version: &str) -> bool {
    let (base, revision) = match version.rsplit_once("-r") {
        Some((base, revision)) if !base.is_empty() => (base, Some(revision)),
        Some(_) => return false,
        None => (version, None),
    };

    if let Some(revision) = revision
        && (revision.is_empty() || !revision.chars().all(|ch| ch.is_ascii_digit()))
    {
        return false;
    }

    valid_base(base)
}

fn valid_base(version: &str) -> bool {
    let mut segments = version.split('_');
    let Some(core) = segments.next() else {
        return false;
    };

    let core = match core.chars().last() {
        Some(letter) if letter.is_ascii_lowercase() => &core[..core.len() - letter.len_utf8()],
        _ => core,
    };

    if core.is_empty()
        || core
            .split('.')
            .any(|part| part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit()))
    {
        return false;
    }

    segments.all(|suffix| {
        ["alpha", "beta", "pre", "rc", "p"].iter().any(|name| {
            suffix
                .strip_prefix(name)
                .is_some_and(|digits| digits.chars().all(|ch| ch.is_ascii_digit()))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{atom_for_pf, split_pf, valid_atom, valid_version};

    #[test]
    fn parses_versions_and_pf() {
        for version in [
            "1",
            "9.4",
            "3.0.83-r1",
            "1.2a",
            "1.0_rc1",
            "2.1_p20240101-r3",
        ] {
            assert!(valid_version(version), "expected valid version {version}");
        }

        for version in ["", "r1", "1-r", "1-rx", "1.2.3-rc1", "1.a", "v1"] {
            assert!(
                !valid_version(version),
                "expected invalid version {version}"
            );
        }

        assert_eq!(split_pf("coreutils-9.4-r1"), Some(("coreutils", "9.4-r1")));
        assert_eq!(split_pf("gtk+-3.24.38-r1"), Some(("gtk+", "3.24.38-r1")));
        assert_eq!(split_pf("foo-2-utils-1.0"), Some(("foo-2-utils", "1.0")));
        assert_eq!(split_pf("portage"), None);
    }

    #[test]
    fn validates_atoms_and_normalizes_pf() {
        assert!(valid_atom("sys-apps/portage"));
        assert!(valid_atom("sys-apps/portage-utils"));
        assert!(!valid_atom("sys-apps/portage-3.0.83-r1"));
        assert!(!valid_atom("sys-apps"));
        assert!(!valid_atom("sys-apps/-bad"));

        assert_eq!(
            atom_for_pf("sys-apps/portage-3.0.83-r1").as_deref(),
            Some("sys-apps/portage")
        );
        assert_eq!(
            atom_for_pf("app-portage/portage-utils-0.96").as_deref(),
            Some("app-portage/portage-utils")
        );
        assert_eq!(atom_for_pf("sys-apps/portage"), None);
        assert_eq!(atom_for_pf("sys-apps/portage-tools-1.0/x"), None);
    }
}
