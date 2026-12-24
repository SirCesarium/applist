use std::sync::Arc;

use applist_core::desktop::{DoctorReport, IssueSeverity};

#[derive(Clone)]
pub enum DoctorItem {
    Issue {
        report: Arc<DoctorReport>,
        diagnosis: usize,
        issue: usize,
    },
    Orphan {
        report: Arc<DoctorReport>,
        index: usize,
    },
    Clean,
    Skeleton,
}

/// Builds the list items shown in the Problems page.
#[must_use]
pub fn collect_items(report: &Arc<DoctorReport>) -> Vec<DoctorItem> {
    let mut items = Vec::new();

    for (diagnosis_index, diagnosis) in report.diagnoses.iter().enumerate() {
        for (issue_index, issue) in diagnosis.issues.iter().enumerate() {
            if issue.severity == IssueSeverity::Info {
                continue;
            }

            items.push(DoctorItem::Issue {
                report: report.clone(),
                diagnosis: diagnosis_index,
                issue: issue_index,
            });
        }
    }

    for index in 0..report.orphan_overrides.len() {
        items.push(DoctorItem::Orphan {
            report: report.clone(),
            index,
        });
    }

    if items.is_empty() {
        items.push(DoctorItem::Clean);
    }

    items
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::PathBuf;

    use applist_core::desktop::{
        AppDiagnosis, DesktopEntry, FixKind, Issue, OrphanOverride, Source,
    };

    use super::*;

    fn entry() -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from("/tmp/org.example.App.desktop"),
            id: "org.example.App".to_string(),
            name: Some("App".to_string()),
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
            source: Source::Local,
            package_name: None,
            kind: "native".to_string(),
            overrides: Vec::new(),
        }
    }

    fn issue(severity: IssueSeverity) -> Issue {
        Issue {
            severity,
            code: "test",
            message: "Test issue".to_string(),
            fix: None,
        }
    }

    #[test]
    fn collect_items_skips_info_issues_and_keeps_orphans() {
        let report = Arc::new(DoctorReport {
            desktops: Vec::new(),
            diagnoses: vec![AppDiagnosis {
                app: entry(),
                issues: vec![
                    issue(IssueSeverity::Warning),
                    issue(IssueSeverity::Info),
                    issue(IssueSeverity::Error),
                ],
            }],
            orphan_overrides: vec![OrphanOverride {
                id: "org.example.Orphan".to_string(),
                path: PathBuf::from("/tmp/org.example.Orphan.desktop"),
                fix: FixKind::RemoveOrphanOverride,
            }],
        });

        let items = collect_items(&report);

        assert_eq!(items.len(), 3);

        match &items[0] {
            DoctorItem::Issue {
                diagnosis, issue, ..
            } => {
                assert_eq!((*diagnosis, *issue), (0, 0));
            }
            _ => panic!("expected first item to be an issue"),
        }

        match &items[1] {
            DoctorItem::Issue {
                diagnosis, issue, ..
            } => {
                assert_eq!((*diagnosis, *issue), (0, 2));
            }
            _ => panic!("expected second item to be an issue"),
        }

        assert!(matches!(items[2], DoctorItem::Orphan { index: 0, .. }));
    }

    #[test]
    fn collect_items_returns_clean_when_no_problems() {
        let report = Arc::new(DoctorReport {
            desktops: Vec::new(),
            diagnoses: Vec::new(),
            orphan_overrides: Vec::new(),
        });

        let items = collect_items(&report);

        assert!(matches!(items.as_slice(), [DoctorItem::Clean]));
    }
}
