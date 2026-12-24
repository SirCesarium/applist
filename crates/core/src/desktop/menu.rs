use std::env;

use super::entry::DesktopEntry;
use super::process::executable_exists;

/// Reason an entry is excluded from the application menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuHide {
    Hidden,
    NoDisplay,
    NotShowIn,
    OnlyShowIn,
    MissingTryExec,
}

impl MenuHide {
    /// Short human-readable description of the exclusion reason.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Hidden => "Hidden=true",
            Self::NoDisplay => "NoDisplay=true",
            Self::NotShowIn => "NotShowIn matches the current desktop",
            Self::OnlyShowIn => "OnlyShowIn excludes the current desktop",
            Self::MissingTryExec => "TryExec executable not found",
        }
    }
}

/// Returns the desktop names listed in `XDG_CURRENT_DESKTOP` (colon-separated).
pub fn current_desktops() -> Vec<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

fn matches_desktop(names: &[String], desktops: &[String]) -> bool {
    names.iter().any(|name| {
        desktops
            .iter()
            .any(|desktop| desktop.eq_ignore_ascii_case(name.trim()))
    })
}

/// Checks the menu visibility rules for a desktop entry in the given desktops.
#[must_use]
pub fn menu_hide_reason(entry: &DesktopEntry, desktops: &[String]) -> Option<MenuHide> {
    if entry.is_hidden {
        return Some(MenuHide::Hidden);
    }

    if entry.no_display {
        return Some(MenuHide::NoDisplay);
    }

    if matches_desktop(&entry.not_show_in, desktops) {
        return Some(MenuHide::NotShowIn);
    }

    if !entry.only_show_in.is_empty() && !matches_desktop(&entry.only_show_in, desktops) {
        return Some(MenuHide::OnlyShowIn);
    }

    if let Some(try_exec) = entry
        .try_exec
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        && !executable_exists(try_exec)
    {
        return Some(MenuHide::MissingTryExec);
    }

    None
}

/// True when the entry would be shown in an application menu on the given desktops.
#[must_use]
pub fn shown_in_desktop(entry: &DesktopEntry, desktops: &[String]) -> bool {
    menu_hide_reason(entry, desktops).is_none()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::PathBuf;

    use super::{MenuHide, current_desktops, menu_hide_reason, shown_in_desktop};
    use crate::desktop::DesktopEntry;

    fn entry() -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from("/tmp/test.desktop"),
            id: "test".to_string(),
            name: Some("Test".to_string()),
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
            source: crate::desktop::source::Source::System,
            package_name: None,
            kind: "native".to_string(),
            overrides: Vec::new(),
        }
    }

    fn desktops(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn respects_only_show_in_and_not_show_in() {
        let gnome = desktops(&["GNOME"]);

        let mut only = entry();
        only.only_show_in = desktops(&["KDE"]);
        assert_eq!(menu_hide_reason(&only, &gnome), Some(MenuHide::OnlyShowIn));
        assert!(shown_in_desktop(&only, &desktops(&["ubuntu", "KDE"])));

        let mut not = entry();
        not.not_show_in = desktops(&["GNOME", "Unity"]);
        assert_eq!(menu_hide_reason(&not, &gnome), Some(MenuHide::NotShowIn));
        assert!(shown_in_desktop(&not, &desktops(&["KDE"])));
    }

    #[test]
    fn hides_entries_with_missing_try_exec() {
        let mut app = entry();
        app.try_exec = Some("applist-definitely-missing-binary".to_string());

        assert_eq!(
            menu_hide_reason(&app, &current_desktops()),
            Some(MenuHide::MissingTryExec)
        );
    }

    #[test]
    fn shows_regular_entry() {
        assert!(shown_in_desktop(&entry(), &desktops(&["GNOME"])));
    }
}
