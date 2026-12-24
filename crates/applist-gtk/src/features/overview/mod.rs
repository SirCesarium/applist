use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use applist_core::desktop::{DesktopEntry, DoctorReport, IssueSeverity, format_size};
use gtk::glib::WeakRef;
use gtk::{Box, Builder, Button, Grid, Image, Label};

use crate::app::Ui;
use crate::widgets::{
    OverviewCard, clear_box, clear_grid, issue_row, orphan_row, overview_card,
    skeleton_problem_row, template_object,
};

#[derive(Clone)]
pub struct OverviewUi {
    pub grid: WeakRef<Grid>,
    pub cards: Rc<RefCell<HashMap<String, OverviewCard>>>,
    pub stat_installed: WeakRef<Label>,
    pub stat_installed_label: WeakRef<Label>,
    pub stat_installed_button: WeakRef<Button>,
    pub stat_hidden: WeakRef<Label>,
    pub stat_hidden_label: WeakRef<Label>,
    pub stat_hidden_button: WeakRef<Button>,
    pub stat_size: WeakRef<Label>,
    pub stat_size_label: WeakRef<Label>,
    pub stat_issues: WeakRef<Label>,
    pub stat_issues_label: WeakRef<Label>,
    pub problems_box: WeakRef<Box>,
    pub stat_issues_icon: WeakRef<Image>,
    pub stat_issues_card: WeakRef<Button>,
    pub problems_section: WeakRef<Box>,
}

impl OverviewUi {
    pub fn from_builder(builder: &Builder) -> Self {
        let grid: Grid = template_object(builder, "overview_apps");
        let stat_installed: Label = template_object(builder, "stat_installed");
        let stat_installed_label: Label = template_object(builder, "stat_installed_label");
        let stat_installed_button: Button = template_object(builder, "stat_installed_button");
        let stat_hidden: Label = template_object(builder, "stat_hidden");
        let stat_hidden_label: Label = template_object(builder, "stat_hidden_label");
        let stat_hidden_button: Button = template_object(builder, "stat_hidden_button");
        let stat_size: Label = template_object(builder, "stat_size");
        let stat_size_label: Label = template_object(builder, "stat_size_label");
        let stat_issues: Label = template_object(builder, "stat_issues");
        let stat_issues_label: Label = template_object(builder, "stat_issues_label");
        let problems_box: Box = template_object(builder, "problems_box");
        let stat_issues_icon: Image = template_object(builder, "stat_issues_icon");
        let stat_issues_card: Button = template_object(builder, "stat_issues_card");
        let problems_section: Box = template_object(builder, "problems_section");

        Self {
            grid: grid.downgrade(),
            cards: Rc::new(RefCell::new(HashMap::new())),
            stat_installed: stat_installed.downgrade(),
            stat_installed_label: stat_installed_label.downgrade(),
            stat_installed_button: stat_installed_button.downgrade(),
            stat_hidden: stat_hidden.downgrade(),
            stat_hidden_label: stat_hidden_label.downgrade(),
            stat_hidden_button: stat_hidden_button.downgrade(),
            stat_size: stat_size.downgrade(),
            stat_size_label: stat_size_label.downgrade(),
            stat_issues: stat_issues.downgrade(),
            stat_issues_label: stat_issues_label.downgrade(),
            problems_box: problems_box.downgrade(),
            stat_issues_icon: stat_issues_icon.downgrade(),
            stat_issues_card: stat_issues_card.downgrade(),
            problems_section: problems_section.downgrade(),
        }
    }
}

pub fn refresh_overview(ui: &Ui) {
    let (apps_len, hidden, problems, apps, visible_indices, report, diagnostics_ready, total_size) = {
        let state = ui.state.borrow();

        if !state.loaded {
            return;
        }

        let Some(view) = state.view.as_ref() else {
            return;
        };

        let total_size = state
            .sizes_loaded
            .then(|| state.sizes.values().copied().sum::<u64>());

        (
            state.apps.len(),
            view.overview_hidden,
            view.problem_count,
            view.apps.clone(),
            view.overview_indices.clone(),
            state.report.clone(),
            state.diagnostics_ready,
            total_size,
        )
    };

    update_stats(
        ui,
        apps_len,
        hidden,
        problems,
        diagnostics_ready,
        total_size,
    );
    refresh_cards(ui, &apps, &visible_indices);
    refresh_problems(ui, report.as_deref(), diagnostics_ready);
}

/// Updates only the diagnostics-driven overview sections.
pub fn refresh_overview_diagnostics(ui: &Ui) {
    let (apps_len, hidden, problems, report, diagnostics_ready, total_size) = {
        let state = ui.state.borrow();

        if !state.loaded {
            return;
        }

        let Some(view) = state.view.as_ref() else {
            return;
        };

        let total_size = state
            .sizes_loaded
            .then(|| state.sizes.values().copied().sum::<u64>());

        (
            state.apps.len(),
            view.overview_hidden,
            view.problem_count,
            state.report.clone(),
            state.diagnostics_ready,
            total_size,
        )
    };

    update_stats(
        ui,
        apps_len,
        hidden,
        problems,
        diagnostics_ready,
        total_size,
    );
    refresh_problems(ui, report.as_deref(), diagnostics_ready);
}

fn update_stats(
    ui: &Ui,
    apps_len: usize,
    hidden: usize,
    problems: usize,
    diagnostics_ready: bool,
    total_size: Option<u64>,
) {
    let show_problems = ui.state.borrow().show_problems;

    if let Some(label) = ui.overview.stat_installed.upgrade() {
        label.set_label(&apps_len.to_string());
    }

    if let Some(label) = ui.overview.stat_installed_label.upgrade() {
        label.set_visible(true);
    }

    if let Some(label) = ui.overview.stat_hidden.upgrade() {
        label.set_label(&hidden.to_string());
    }

    if let Some(label) = ui.overview.stat_hidden_label.upgrade() {
        label.set_visible(true);
    }

    if let Some(label) = ui.overview.stat_size.upgrade() {
        let text =
            total_size.map_or_else(|| "—".to_string(), |size| format!("~{}", format_size(size)));
        label.set_label(&text);
    }

    if let Some(label) = ui.overview.stat_size_label.upgrade() {
        label.set_visible(total_size.is_some());
    }

    if !diagnostics_ready {
        if let Some(label) = ui.overview.stat_issues.upgrade() {
            label.set_visible(false);
        }

        if let Some(label) = ui.overview.stat_issues_label.upgrade() {
            label.set_visible(false);
        }

        if let Some(card) = ui.overview.stat_issues_card.upgrade() {
            card.set_visible(false);
        }

        if let Some(section) = ui.overview.problems_section.upgrade() {
            section.set_visible(show_problems);
        }

        return;
    }

    if let Some(label) = ui.overview.stat_issues.upgrade() {
        label.set_label(&problems.to_string());
        label.set_visible(problems > 0);
    }

    if let Some(label) = ui.overview.stat_issues_label.upgrade() {
        let text = match problems {
            0 => "No desktop issues",
            1 => "Issue",
            _ => "Issues",
        };
        label.set_label(text);
        label.set_visible(true);
    }

    if let Some(card) = ui.overview.stat_issues_card.upgrade() {
        card.set_visible(show_problems && problems > 0);
    }

    if let Some(section) = ui.overview.problems_section.upgrade() {
        section.set_visible(show_problems && problems > 0);
    }

    if let Some(icon) = ui.overview.stat_issues_icon.upgrade() {
        icon.remove_css_class("success");
        icon.remove_css_class("error");

        if problems == 0 {
            icon.add_css_class("success");
            icon.set_icon_name(Some("emblem-ok-symbolic"));
        } else {
            icon.add_css_class("error");
            icon.set_icon_name(Some("emblem-important-symbolic"));
        }
    }
}

fn refresh_cards(ui: &Ui, apps: &[DesktopEntry], visible_indices: &[usize]) {
    let Some(grid) = ui.overview.grid.upgrade() else {
        return;
    };
    clear_grid(&grid);

    for (index, &app_index) in visible_indices.iter().take(12).enumerate() {
        let app = &apps[app_index];
        let card = {
            let mut cards = ui.overview.cards.borrow_mut();
            cards.get(&app.id).cloned().unwrap_or_else(|| {
                let card = overview_card(ui, app);
                cards.insert(app.id.clone(), card.clone());
                card
            })
        };

        card.fade
            .set_visible(visible_indices.len() > 12 && index >= 9);
        let column = i32::try_from(index % 3).unwrap_or(i32::MAX);
        let row = i32::try_from(index / 3).unwrap_or(i32::MAX);
        grid.attach(&card.root, column, row, 1, 1);
    }

    let shown: Vec<String> = visible_indices
        .iter()
        .take(12)
        .map(|&index| apps[index].id.clone())
        .collect();
    ui.overview
        .cards
        .borrow_mut()
        .retain(|id, _| shown.contains(id));
}

fn refresh_problems(ui: &Ui, report: Option<&DoctorReport>, diagnostics_ready: bool) {
    if !ui.state.borrow().show_problems {
        return;
    }

    let Some(box_) = ui.overview.problems_box.upgrade() else {
        return;
    };
    clear_box(&box_);

    if !diagnostics_ready {
        for _ in 0..3 {
            box_.append(&skeleton_problem_row());
        }

        return;
    }

    let mut shown = 0;

    if let Some(report) = report {
        for diagnosis in &report.diagnoses {
            for issue in &diagnosis.issues {
                if issue.severity == IssueSeverity::Info {
                    continue;
                }

                if shown >= 5 {
                    break;
                }

                box_.append(&issue_row(ui, &diagnosis.app, issue));
                shown += 1;
            }
        }

        for orphan in report.orphan_overrides.iter().take(5 - shown.min(5)) {
            box_.append(&orphan_row(orphan));
            shown += 1;
        }
    }

    if shown == 0 {
        let label = Label::new(Some("No desktop file problems found."));
        label.set_xalign(0.0);
        label.add_css_class("dim-label");
        box_.append(&label);
    }
}
