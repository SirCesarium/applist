use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use super::entry::DesktopEntry;
use super::icon::resolve_raster_icon;
use super::launch::{LaunchError, plan_launch};
use super::menu::{MenuHide, menu_hide_reason};
use super::overrides::{OverrideKind, list_overrides};
use super::visibility::{APPLIST_KEY, entry_key};

/// Importance of a diagnostic finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Info,
    Warning,
    Error,
}

impl IssueSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            IssueSeverity::Info => "info",
            IssueSeverity::Warning => "warning",
            IssueSeverity::Error => "error",
        }
    }
}

/// A single diagnostic finding for a desktop entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub severity: IssueSeverity,
    pub code: &'static str,
    pub message: String,
}

/// Diagnostic result for one application.
#[derive(Debug, Clone, Serialize)]
pub struct AppDiagnosis {
    pub app: DesktopEntry,
    pub issues: Vec<Issue>,
}

/// Diagnostic results for all inspected applications.
#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub desktops: Vec<String>,
    pub diagnoses: Vec<AppDiagnosis>,
    pub orphan_overrides: Vec<PathBuf>,
}

fn issue(severity: IssueSeverity, code: &'static str, message: impl Into<String>) -> Issue {
    Issue {
        severity,
        code,
        message: message.into(),
    }
}

fn launch_issue(error: LaunchError) -> Issue {
    let code = match &error {
        LaunchError::Parse { .. } => "parse-error",
        LaunchError::MissingExec(_) => "missing-exec",
        LaunchError::InvalidExec { .. } => "invalid-exec",
        LaunchError::EmptyExec(_) => "empty-exec",
        LaunchError::MissingTryExec(_) => "missing-try-exec",
        LaunchError::MissingProgram(_) => "missing-program",
        LaunchError::UnknownAction { .. } => "unknown-action",
        LaunchError::NoTerminal(_) => "no-terminal",
        LaunchError::Spawn { .. } => "spawn-error",
    };

    issue(IssueSeverity::Error, code, error.to_string())
}

/// Inspects a single entry against the current desktop rules and launch/icon checks.
pub fn diagnose_app(entry: &DesktopEntry, desktops: &[String]) -> AppDiagnosis {
    let mut issues = Vec::new();
    let menu_hide = menu_hide_reason(entry, desktops);

    if let Some(reason) = menu_hide {
        let hidden_issue = match reason {
            MenuHide::Hidden => Some(issue(IssueSeverity::Info, "menu-hidden", "Hidden=true")),
            MenuHide::NoDisplay => Some(issue(IssueSeverity::Info, "no-display", "NoDisplay=true")),
            MenuHide::NotShowIn => Some(issue(
                IssueSeverity::Info,
                "not-show-in",
                format!(
                    "NotShowIn={} hides it on {}",
                    entry.not_show_in.join(";"),
                    desktops.join(",")
                ),
            )),
            MenuHide::OnlyShowIn => Some(issue(
                IssueSeverity::Info,
                "only-show-in",
                format!(
                    "OnlyShowIn={} excludes {}",
                    entry.only_show_in.join(";"),
                    desktops.join(",")
                ),
            )),
            // Reported with full context by the launch plan below.
            MenuHide::MissingTryExec => None,
        };

        if let Some(hidden_issue) = hidden_issue {
            issues.push(hidden_issue);
        }
    }

    if let Err(error) = plan_launch(entry) {
        issues.push(launch_issue(error));
    }

    if menu_hide.is_none() {
        match entry.icon.as_deref().map(str::trim) {
            None | Some("") => issues.push(issue(
                IssueSeverity::Warning,
                "missing-icon-key",
                "no Icon entry",
            )),
            Some(icon) if resolve_raster_icon(icon).is_none() => issues.push(issue(
                IssueSeverity::Warning,
                "missing-icon",
                format!("icon not found: {icon}"),
            )),
            Some(_) => {}
        }
    }

    let applist_mode = fs::read_to_string(&entry.path)
        .ok()
        .and_then(|content| entry_key(&content, APPLIST_KEY));

    if let Some(mode) = &applist_mode {
        issues.push(issue(
            IssueSeverity::Info,
            "applist-managed",
            format!("X-APPLIST={mode}"),
        ));
    }

    if !entry.overrides.is_empty() && applist_mode.is_none() {
        let paths: Vec<String> = entry
            .overrides
            .iter()
            .map(|path| path.display().to_string())
            .collect();

        issues.push(issue(
            IssueSeverity::Info,
            "masked-entry",
            format!("higher-priority entry shadows: {}", paths.join(", ")),
        ));
    }

    AppDiagnosis {
        app: entry.clone(),
        issues,
    }
}

/// Builds the full doctor report for the given applications and desktops.
pub fn doctor_report(apps: &[DesktopEntry], desktops: &[String]) -> DoctorReport {
    let diagnoses: Vec<AppDiagnosis> = apps
        .iter()
        .map(|entry| diagnose_app(entry, desktops))
        .filter(|diagnosis| !diagnosis.issues.is_empty())
        .collect();
    let orphan_overrides = list_overrides()
        .into_iter()
        .filter(|over| over.kind == OverrideKind::Generated && over.shadows.is_none())
        .map(|over| over.path)
        .collect();

    DoctorReport {
        desktops: desktops.to_vec(),
        diagnoses,
        orphan_overrides,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{IssueSeverity, diagnose_app};
    use crate::desktop::{DesktopEntry, parse_desktop_entry};

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("applist-diagnose-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(dir: &Path, name: &str, extra: &str, icon: Option<&Path>) -> DesktopEntry {
        let path = dir.join(format!("{name}.desktop"));
        let icon_line = icon
            .map(|path| format!("Icon={}\n", path.display()))
            .unwrap_or_default();

        fs::write(
            &path,
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=true\n{icon_line}{extra}"
            ),
        )
        .unwrap();

        parse_desktop_entry(&path).unwrap()
    }

    fn icon_file(dir: &Path) -> PathBuf {
        let path = dir.join("icon.png");
        fs::write(&path, b"not-a-real-png").unwrap();

        path
    }

    fn codes(issues: &[super::Issue]) -> Vec<&'static str> {
        issues.iter().map(|issue| issue.code).collect()
    }

    #[test]
    fn regular_entry_has_no_issues() {
        let dir = temp_dir();
        let icon = icon_file(&dir);
        let app = entry(&dir, "Regular", "", Some(&icon));

        let diagnosis = diagnose_app(&app, &["GNOME".to_string()]);

        assert!(diagnosis.issues.is_empty(), "{:?}", diagnosis.issues);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_desktop_menu_rules() {
        let dir = temp_dir();
        let icon = icon_file(&dir);
        let not_show = entry(&dir, "NotShow", "NotShowIn=GNOME;Unity;\n", Some(&icon));
        let only_show = entry(&dir, "OnlyShow", "OnlyShowIn=KDE;\n", Some(&icon));

        let not_show_issues = diagnose_app(&not_show, &["GNOME".to_string()]).issues;
        let only_show_issues = diagnose_app(&only_show, &["GNOME".to_string()]).issues;

        assert_eq!(codes(&not_show_issues), ["not-show-in"]);
        assert_eq!(not_show_issues[0].severity, IssueSeverity::Info);
        assert_eq!(codes(&only_show_issues), ["only-show-in"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_broken_try_exec_and_program() {
        let dir = temp_dir();
        let icon = icon_file(&dir);
        let bad_try = entry(
            &dir,
            "BadTry",
            "TryExec=applist-definitely-missing\n",
            Some(&icon),
        );
        let bad_exec_path = dir.join("bad-exec.desktop");
        fs::write(
            &bad_exec_path,
            "[Desktop Entry]\nType=Application\nName=BadExec\nExec=applist-definitely-missing\n",
        )
        .unwrap();
        let bad_exec = parse_desktop_entry(&bad_exec_path).unwrap();

        let try_issues = diagnose_app(&bad_try, &[]).issues;
        let exec_issues = diagnose_app(&bad_exec, &[]).issues;

        assert_eq!(codes(&try_issues), ["missing-try-exec"]);
        assert_eq!(try_issues[0].severity, IssueSeverity::Error);
        assert!(
            exec_issues
                .iter()
                .any(|issue| issue.code == "missing-program")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_missing_icon_only_when_visible() {
        let dir = temp_dir();
        let missing = dir.join("missing.png");
        let visible = entry(&dir, "Visible", "", Some(&missing));
        let hidden = entry(&dir, "Hidden", "NoDisplay=true\n", Some(&missing));

        let visible_issues = diagnose_app(&visible, &[]).issues;
        let hidden_issues = diagnose_app(&hidden, &[]).issues;

        assert_eq!(codes(&visible_issues), ["missing-icon"]);
        assert_eq!(visible_issues[0].severity, IssueSeverity::Warning);
        assert_eq!(codes(&hidden_issues), ["no-display"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_applist_override_marker() {
        let dir = temp_dir();
        let icon = icon_file(&dir);
        let app = entry(
            &dir,
            "HiddenOverride",
            "NoDisplay=true\nX-APPLIST=hidden\n",
            Some(&icon),
        );

        let diagnosis = diagnose_app(&app, &[]);

        assert_eq!(codes(&diagnosis.issues), ["no-display", "applist-managed"]);
        assert!(diagnosis.issues[1].message.contains("X-APPLIST=hidden"));

        let _ = fs::remove_dir_all(&dir);
    }
}
