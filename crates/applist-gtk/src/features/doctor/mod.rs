use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread::spawn;

use adw::ActionRow;
use adw::ViewStackPage;
use adw::prelude::*;
use applist_core::desktop::{DoctorReport, FixOutcome, IssueSeverity, apply_fixes};
use gtk::gio;
use gtk::glib::{BoxedAnyObject, WeakRef};
use gtk::{Builder, Button, Label, ListView, NoSelection, PolicyType, ScrolledWindow};

use crate::app::{Msg, Ui};
use crate::features::actions::{ask_confirmation_with_extra, toast};
use crate::widgets::{
    boxed_factory, clean_banner, issue_row, orphan_row, replace_items, skeleton_problem_row,
};

#[derive(Clone)]
enum DoctorItem {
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

#[derive(Clone)]
pub struct DoctorUi {
    pub stat_apps: WeakRef<Label>,
    pub stat_errors: WeakRef<Label>,
    pub stat_warnings: WeakRef<Label>,
    pub content: WeakRef<ListView>,
    pub store: gio::ListStore,
    pub fix: WeakRef<Button>,
    pub tab_page: Rc<RefCell<Option<WeakRef<ViewStackPage>>>>,
}

impl DoctorUi {
    pub fn placeholder() -> Self {
        Self {
            stat_apps: WeakRef::new(),
            stat_errors: WeakRef::new(),
            stat_warnings: WeakRef::new(),
            content: WeakRef::new(),
            store: gio::ListStore::new::<BoxedAnyObject>(),
            fix: WeakRef::new(),
            tab_page: Rc::new(RefCell::new(None)),
        }
    }

    pub fn is_built(&self) -> bool {
        self.content.upgrade().is_some()
    }

    pub fn set_tab_page(&self, page: ViewStackPage) {
        *self.tab_page.borrow_mut() = Some(page.downgrade());
    }

    pub fn from_builder(builder: &Builder) -> Self {
        let stat_apps: Label = builder.object("doctor_stat_apps").unwrap();
        let stat_errors: Label = builder.object("doctor_stat_errors").unwrap();
        let stat_warnings: Label = builder.object("doctor_stat_warnings").unwrap();
        let content: ListView = builder.object("doctor_content").unwrap();
        let fix: Button = builder.object("doctor_fix").unwrap();
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let selection = NoSelection::new(Some(store.clone()));

        content.set_model(Some(&selection));

        Self {
            stat_apps: stat_apps.downgrade(),
            stat_errors: stat_errors.downgrade(),
            stat_warnings: stat_warnings.downgrade(),
            content: content.downgrade(),
            store,
            fix: fix.downgrade(),
            tab_page: Rc::new(RefCell::new(None)),
        }
    }
}

fn install_factory(ui: &Ui) {
    let Some(list) = ui.doctor().content.upgrade() else {
        return;
    };
    let ui_bind = ui.clone();
    let factory = boxed_factory::<DoctorItem, _>(move |data| {
        let child = match data {
            DoctorItem::Issue {
                report,
                diagnosis,
                issue,
            } => {
                let diagnosis = &report.diagnoses[*diagnosis];
                issue_row(&ui_bind, &diagnosis.app, &diagnosis.issues[*issue])
            }
            DoctorItem::Orphan { report, index } => orphan_row(&report.orphan_overrides[*index]),
            DoctorItem::Clean => clean_banner(),
            DoctorItem::Skeleton => skeleton_problem_row(),
        };

        child.set_margin_bottom(10);
        child
    });

    list.set_factory(Some(&factory));
}

pub fn connect_doctor(ui: &Ui) {
    install_factory(ui);

    let Some(fix_button) = ui.doctor().fix.upgrade() else {
        return;
    };
    let ui_click = ui.clone();
    fix_button.connect_clicked(move |_| start_autofix(&ui_click));
}

fn start_autofix(ui: &Ui) {
    let report = ui.state.borrow().report.clone();

    let Some(report) = report else {
        return;
    };

    if report.orphan_overrides.is_empty() {
        toast(ui, "No autofixes are needed.");
        return;
    }

    let body = format!(
        "Remove {} orphan override(s) whose original desktop entry no longer exists.",
        report.orphan_overrides.len()
    );
    let list = orphan_list(&report);
    let scroller = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .max_content_height(260)
        .propagate_natural_height(true)
        .child(&list)
        .build();
    let ui_confirm = ui.clone();
    ask_confirmation_with_extra(
        ui,
        "Remove orphan overrides?",
        &body,
        "Remove",
        true,
        Some(scroller.upcast()),
        move || {
            let tx = ui_confirm.tx.clone();

            spawn(move || {
                let outcomes = apply_fixes(&report);
                let failed = outcomes
                    .iter()
                    .filter(|outcome| outcome.result.is_err())
                    .count();
                let message = summarize_fixes(&outcomes, failed);

                let _ = tx.send_blocking(Msg::DoctorFixed { message });
            });
        },
    );
}

fn orphan_list(report: &Arc<DoctorReport>) -> ListView {
    let store = gio::ListStore::new::<BoxedAnyObject>();
    let objects: Vec<BoxedAnyObject> = (0..report.orphan_overrides.len())
        .map(|index| BoxedAnyObject::new((report.clone(), index)))
        .collect();

    store.splice(0, 0, &objects);

    let selection = NoSelection::new(Some(store));
    let factory = boxed_factory::<(Arc<DoctorReport>, usize), _>(|(report, index)| {
        let orphan = &report.orphan_overrides[*index];
        let row = ActionRow::builder()
            .use_markup(false)
            .title(orphan.id.as_str())
            .subtitle(orphan.path.display().to_string())
            .build();

        row.upcast()
    });

    ListView::builder()
        .model(&selection)
        .factory(&factory)
        .css_classes(["boxed-list"])
        .build()
}

fn summarize_fixes(outcomes: &[FixOutcome], failed: usize) -> String {
    if failed == 0 {
        format!("Applied {} autofix(es).", outcomes.len())
    } else {
        format!(
            "Applied {} autofix(es); {failed} failed.",
            outcomes.len() - failed
        )
    }
}

pub fn show_loading(ui: &Ui) {
    let doctor = ui.doctor();

    if !doctor.is_built() {
        return;
    }

    replace_items(
        &doctor.store,
        (0..4).map(|_| DoctorItem::Skeleton).collect(),
    );
}

pub fn refresh_doctor(ui: &Ui) {
    let doctor = ui.doctor();
    let (report, app_count, diagnostics_ready) = {
        let state = ui.state.borrow();

        if !state.loaded {
            return;
        }

        (
            state.report.clone(),
            state.apps.len(),
            state.diagnostics_ready,
        )
    };

    if !diagnostics_ready {
        update_tab_badge(ui, 0);

        if doctor.is_built() {
            show_loading(ui);
        }

        return;
    }

    let Some(report) = report else {
        return;
    };

    update_tab_badge(ui, report.problem_count());

    if !doctor.is_built() {
        return;
    }

    let errors = report.error_count();
    let orphans = report.orphan_overrides.len();
    let warnings = report.warning_count() + orphans;

    if let Some(label) = doctor.stat_apps.upgrade() {
        label.set_label(&app_count.to_string());
    }

    if let Some(label) = doctor.stat_errors.upgrade() {
        label.set_label(&errors.to_string());
    }

    if let Some(label) = doctor.stat_warnings.upgrade() {
        label.set_label(&warnings.to_string());
    }

    replace_items(&doctor.store, collect_items(&report));

    if let Some(button) = doctor.fix.upgrade() {
        button.set_sensitive(orphans > 0);
    }
}

fn collect_items(report: &Arc<DoctorReport>) -> Vec<DoctorItem> {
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

fn update_tab_badge(ui: &Ui, problem_count: usize) {
    let Some(page) = ui
        .doctor()
        .tab_page
        .borrow()
        .as_ref()
        .and_then(WeakRef::upgrade)
    else {
        return;
    };

    if problem_count > 0 {
        let count_label = if problem_count >= 10 {
            "+9".to_string()
        } else {
            problem_count.to_string()
        };

        page.set_icon_name(Some("dialog-error-symbolic"));
        page.set_title(Some(&format!("Problems ({count_label})")));
    } else {
        page.set_icon_name(Some("emblem-important-symbolic"));
        page.set_title(Some("Problems"));
    }
}

pub fn show_doctor(ui: &Ui) {
    crate::app::ensure_doctor(ui);
    refresh_doctor(ui);

    if let Some(nav) = ui.nav.upgrade() {
        nav.pop_to_tag("main");
    }

    if let Some(tabs) = ui.tabs.upgrade() {
        tabs.set_visible_child_name("doctor");
    }
}
