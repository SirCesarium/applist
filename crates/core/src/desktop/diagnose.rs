use std::collections::HashMap;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::thread;

use serde::Serialize;

use super::discovery::{cached_content, search_dirs};
use super::edit::{APPLIST_KEY, entry_key};
use super::entry::DesktopEntry;
use super::icon::resolve_raster_icon;
use super::launch::{LaunchError, plan_launch, plan_launch_from_content};
use super::menu::{MenuHide, menu_hide_reason};
use super::overrides::{
    AppOverride, OverrideError, OverrideKind, list_overrides, list_overrides_in, remove_override,
};
use super::visibility::local_apps_dir;

/// Importance of a diagnostic finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Info,
    Warning,
    Error,
}

impl IssueSeverity {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            IssueSeverity::Info => "info",
            IssueSeverity::Warning => "warning",
            IssueSeverity::Error => "error",
        }
    }
}

/// Safe automatic repair that can be applied to a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FixKind {
    RemoveOrphanOverride,
}

impl FixKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            FixKind::RemoveOrphanOverride => "remove orphan override",
        }
    }
}

/// A single diagnostic finding for a desktop entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub severity: IssueSeverity,
    pub code: &'static str,
    pub message: String,
    pub fix: Option<FixKind>,
}

/// A generated override whose original desktop entry no longer exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrphanOverride {
    pub id: String,
    pub path: PathBuf,
    pub fix: FixKind,
}

/// Outcome of applying one automatic fix.
#[derive(Debug)]
pub struct FixOutcome {
    pub path: PathBuf,
    pub result: Result<(), OverrideError>,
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
    pub orphan_overrides: Vec<OrphanOverride>,
}

impl DoctorReport {
    /// Number of error-severity issues across all diagnosed applications.
    #[must_use]
    pub fn error_count(&self) -> usize {
        self.count_severity(IssueSeverity::Error)
    }

    /// Number of warning-severity issues across all diagnosed applications.
    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.count_severity(IssueSeverity::Warning)
    }

    /// Total actionable problems: non-informational issues plus orphan overrides.
    #[must_use]
    pub fn problem_count(&self) -> usize {
        self.diagnoses
            .iter()
            .flat_map(|diagnosis| diagnosis.issues.iter())
            .filter(|issue| issue.severity != IssueSeverity::Info)
            .count()
            + self.orphan_overrides.len()
    }

    fn count_severity(&self, severity: IssueSeverity) -> usize {
        self.diagnoses
            .iter()
            .flat_map(|diagnosis| diagnosis.issues.iter())
            .filter(|issue| issue.severity == severity)
            .count()
    }
}

fn issue(severity: IssueSeverity, code: &'static str, message: impl Into<String>) -> Issue {
    Issue {
        severity,
        code,
        message: message.into(),
        fix: None,
    }
}

fn launch_issue(error: &LaunchError) -> Issue {
    let code = match error {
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

/// Health classification derived from diagnostic findings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Health {
    #[default]
    Ok,
    Warning,
    Error,
}

impl Health {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

pub(crate) fn health_from_issues(issues: &[Issue]) -> Health {
    let mut health = Health::Ok;

    for issue in issues {
        match issue.severity {
            IssueSeverity::Error => return Health::Error,
            IssueSeverity::Warning => health = Health::Warning,
            IssueSeverity::Info => {}
        }
    }

    health
}

/// Inspects a single entry against the current desktop rules and launch/icon checks.
#[must_use]
pub fn diagnose_app(entry: &DesktopEntry, desktops: &[String]) -> AppDiagnosis {
    AppDiagnosis {
        app: entry.clone(),
        issues: diagnose_issues(entry, desktops),
    }
}

pub(crate) fn diagnose_issues(entry: &DesktopEntry, desktops: &[String]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let menu_hide = menu_hide_reason(entry, desktops);
    let content = cached_content(&entry.path);
    let content = content.as_deref();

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

    let launch_result = match content {
        Some(content) => plan_launch_from_content(entry, content),
        None => plan_launch(entry),
    };

    if let Err(error) = launch_result {
        issues.push(launch_issue(&error));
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

    let applist_mode = content.and_then(|content| entry_key(content, APPLIST_KEY));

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

    issues
}

/// Builds the full doctor report for the given applications and desktops.
#[must_use]
pub fn doctor_report(apps: &[DesktopEntry], desktops: &[String]) -> DoctorReport {
    let overrides = list_overrides();

    doctor_report_with_health(apps, desktops, &overrides).0
}

/// Builds the full doctor report and per-application health in one pass.
#[must_use]
pub fn doctor_report_with_health(
    apps: &[DesktopEntry],
    desktops: &[String],
    overrides: &[AppOverride],
) -> (DoctorReport, Vec<Health>) {
    let diagnosed = diagnose_all(apps, desktops);
    let mut app_diagnoses = Vec::new();
    let mut health = Vec::with_capacity(apps.len());

    for (entry, (issues, entry_health)) in apps.iter().zip(diagnosed) {
        health.push(entry_health);

        if !issues.is_empty() {
            app_diagnoses.push(AppDiagnosis {
                app: entry.clone(),
                issues,
            });
        }
    }

    let report = DoctorReport {
        desktops: desktops.to_vec(),
        diagnoses: app_diagnoses,
        orphan_overrides: orphan_overrides_from(overrides),
    };

    (report, health)
}

fn diagnose_all(apps: &[DesktopEntry], desktops: &[String]) -> Vec<(Vec<Issue>, Health)> {
    let workers = thread::available_parallelism()
        .map_or(1, NonZero::get)
        .clamp(1, 8)
        .min(apps.len());

    if workers <= 1 || apps.len() < 8 {
        return apps
            .iter()
            .map(|entry| {
                let issues = diagnose_issues(entry, desktops);
                let health = health_from_issues(&issues);

                (issues, health)
            })
            .collect();
    }

    let chunk_size = apps.len().div_ceil(workers);
    let results: Vec<(Vec<Issue>, Health)> = thread::scope(|scope| {
        let handles: Vec<_> = apps
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|entry| {
                            let issues = diagnose_issues(entry, desktops);
                            let health = health_from_issues(&issues);

                            (issues, health)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect()
    });

    if results.len() == apps.len() {
        return results;
    }

    apps.iter()
        .map(|entry| {
            let issues = diagnose_issues(entry, desktops);
            let health = health_from_issues(&issues);

            (issues, health)
        })
        .collect()
}

fn orphan_overrides_from(overrides: &[AppOverride]) -> Vec<OrphanOverride> {
    overrides
        .iter()
        .filter(|over| over.kind == OverrideKind::Generated && over.shadows.is_none())
        .map(|over| OrphanOverride {
            id: over.id.clone(),
            path: over.path.clone(),
            fix: FixKind::RemoveOrphanOverride,
        })
        .collect()
}

#[cfg(test)]
fn find_orphan_overrides_in(apps_dir: &Path, dirs: &[PathBuf]) -> Vec<OrphanOverride> {
    orphan_overrides_from(&list_overrides_in(apps_dir, dirs))
}

fn apply_fixes_in(report: &DoctorReport, apps_dir: &Path, dirs: &[PathBuf]) -> Vec<FixOutcome> {
    let overrides = list_overrides_in(apps_dir, dirs);
    let by_path: HashMap<&Path, &AppOverride> = overrides
        .iter()
        .filter(|over| over.kind == OverrideKind::Generated)
        .map(|over| (over.path.as_path(), over))
        .collect();
    let mut outcomes = Vec::new();

    for orphan in &report.orphan_overrides {
        let Some(over) = by_path.get(orphan.path.as_path()) else {
            continue;
        };

        let result = remove_override(over).map(|_| ());

        outcomes.push(FixOutcome {
            path: orphan.path.clone(),
            result,
        });
    }

    outcomes
}

/// Applies every safe automatic fix listed in a report.
#[must_use]
pub fn apply_fixes(report: &DoctorReport) -> Vec<FixOutcome> {
    let Ok(apps_dir) = local_apps_dir() else {
        return Vec::new();
    };

    apply_fixes_in(report, &apps_dir, &search_dirs())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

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
        let icon_line = icon.map_or_default(|path| format!("Icon={}\n", path.display()));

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

    #[test]
    fn removes_only_orphan_overrides() {
        use super::{FixKind, apply_fixes_in, find_orphan_overrides_in};
        use crate::desktop::DoctorReport;

        let dir = temp_dir();
        let apps_dir = dir.join("local");
        let system_dir = dir.join("system");
        fs::create_dir_all(&apps_dir).unwrap();
        fs::create_dir_all(&system_dir).unwrap();

        fs::write(
            system_dir.join("kept.desktop"),
            "[Desktop Entry]\nType=Application\nName=Kept\nExec=true\n",
        )
        .unwrap();
        let kept_override = apps_dir.join("kept.desktop");
        fs::write(
            &kept_override,
            "[Desktop Entry]\nType=Application\nName=Kept\nExec=true\nNoDisplay=true\nX-APPLIST=hidden\nX-APPLIST-OVERRIDE=1\n",
        )
        .unwrap();
        let orphan_path = apps_dir.join("orphan.desktop");
        fs::write(
            &orphan_path,
            "[Desktop Entry]\nType=Application\nName=Orphan\nExec=true\nNoDisplay=true\nX-APPLIST=hidden\nX-APPLIST-OVERRIDE=1\n",
        )
        .unwrap();

        let orphans = find_orphan_overrides_in(&apps_dir, &[system_dir]);

        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].id, "orphan");
        assert_eq!(orphans[0].path, orphan_path);
        assert_eq!(orphans[0].fix, FixKind::RemoveOrphanOverride);

        let report = DoctorReport {
            desktops: Vec::new(),
            diagnoses: Vec::new(),
            orphan_overrides: orphans,
        };
        let outcomes = apply_fixes_in(&report, &apps_dir, &[dir.join("system")]);

        assert_eq!(outcomes.len(), 1);
        assert!(outcomes[0].result.is_ok());
        assert!(!orphan_path.exists());
        assert!(kept_override.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
