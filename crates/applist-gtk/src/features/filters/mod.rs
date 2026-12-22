mod options;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::{JustifyMode, WrapBox};
use applist_core::desktop::{AppFilter, Facet, FacetKind};
use gtk::glib;
use gtk::glib::{WeakRef, clone, idle_add_local_once};
use gtk::{Align, Box, Button, Label, Orientation, Revealer, ToggleButton};

use crate::app::{Scope, Ui, default_filter, request_view, save_preferences};

pub(crate) use options::{UI_FACETS, active_facet_kinds, facet_title, option_text};

struct PanelOption {
    kind: FacetKind,
    value: String,
    toggle: WeakRef<ToggleButton>,
    count: WeakRef<Label>,
}

#[derive(Clone)]
struct FilterPanel {
    scope: Scope,
    reset: WeakRef<Button>,
    message: WeakRef<Label>,
    groups: WeakRef<Box>,
    updating: Rc<Cell<bool>>,
    options: Rc<RefCell<Vec<PanelOption>>>,
}

struct DesiredGroup {
    title: &'static str,
    options: Vec<DesiredOption>,
}

struct DesiredOption {
    kind: FacetKind,
    value: String,
    text: String,
    count: usize,
    selected: bool,
}

struct PanelState {
    loaded: bool,
    filters_enabled: bool,
    following: bool,
    is_default: bool,
    filter: AppFilter,
    facets: Vec<Facet>,
    base_facets: Vec<Facet>,
}

#[derive(Clone, Default)]
pub struct FiltersUi {
    panels: Rc<RefCell<Vec<FilterPanel>>>,
}

pub(crate) fn refresh_filter_buttons(ui: &Ui) {
    let (enabled, following) = {
        let state = ui.state.borrow();

        (
            state.effective_filters_enabled(Scope::Applications),
            state.follows_other_filter(Scope::Applications),
        )
    };
    let applications = ui.applications();
    let search = ui.search();

    for toggle in [&applications.filter_toggle, &search.filter_toggle] {
        if let Some(toggle) = toggle.upgrade() {
            if toggle.is_active() != enabled {
                toggle.set_active(enabled);
            }

            toggle.set_sensitive(!following);
            toggle.set_tooltip_text(Some(if following {
                "Filters follow the Overview preferences"
            } else if enabled {
                "Disable filters"
            } else {
                "Enable filters"
            }));
        }
    }

    for arrow in [&applications.filter, &search.filter] {
        if let Some(arrow) = arrow.upgrade() {
            arrow.set_sensitive(!following);

            if following {
                arrow.set_active(false);
            }
        }
    }

    refresh_panels(ui);
}

pub fn close_filter_panels(ui: &Ui) {
    let applications = ui.applications();
    let search = ui.search();

    for arrow in [&applications.filter, &search.filter] {
        if let Some(arrow) = arrow.upgrade() {
            arrow.set_active(false);
        }
    }
}

pub fn attach(
    ui: &Ui,
    scope: Scope,
    arrow: &ToggleButton,
    filter_toggle: &ToggleButton,
    revealer: &Revealer,
) {
    let (panel, reset, message, groups) = build_panel();

    revealer.set_child(Some(&panel));
    wire_panel(ui, scope, arrow, filter_toggle, revealer, &reset);

    let panel_ref = register_panel(ui, scope, &reset, &message, &groups);

    sync_panel(ui, &panel_ref);
}

fn register_panel(
    ui: &Ui,
    scope: Scope,
    reset: &Button,
    message: &Label,
    groups: &Box,
) -> FilterPanel {
    let panel_ref = FilterPanel {
        scope,
        reset: reset.downgrade(),
        message: message.downgrade(),
        groups: groups.downgrade(),
        updating: Rc::new(Cell::new(false)),
        options: Rc::new(RefCell::new(Vec::new())),
    };

    ui.filters.panels.borrow_mut().push(panel_ref.clone());
    panel_ref
}

fn build_panel() -> (Box, Button, Label, Box) {
    let panel = Box::new(Orientation::Vertical, 10);
    panel.add_css_class("card");
    panel.add_css_class("filter-panel");

    let header = Box::new(Orientation::Horizontal, 8);

    let title = Label::new(Some("Filter"));
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.add_css_class("title-2");
    header.append(&title);

    let reset = Button::with_label("Reset");
    reset.add_css_class("flat");
    reset.add_css_class("caption");
    reset.set_valign(Align::Center);
    header.append(&reset);

    panel.append(&header);

    let message = Label::new(Some("Loading applications…"));
    message.set_xalign(0.0);
    message.add_css_class("caption");
    message.add_css_class("dim-label");
    panel.append(&message);

    let groups = Box::new(Orientation::Vertical, 12);
    groups.add_css_class("filter-groups");
    panel.append(&groups);

    (panel, reset, message, groups)
}

fn wire_panel(
    ui: &Ui,
    scope: Scope,
    arrow: &ToggleButton,
    filter_toggle: &ToggleButton,
    revealer: &Revealer,
    reset: &Button,
) {
    wire_reset(ui, scope, reset);

    let revealer_arrow = revealer.clone();
    arrow.connect_toggled(move |arrow| {
        revealer_arrow.set_reveal_child(arrow.is_active());
    });

    let ui_toggle = ui.clone();
    filter_toggle.connect_toggled(clone!(
        #[weak]
        filter_toggle,
        move |_| {
            let desired = filter_toggle.is_active();
            let changed = {
                let mut state = ui_toggle.state.borrow_mut();

                if state.follows_other_filter(scope) {
                    false
                } else if state.own_filters_enabled(scope) == desired {
                    false
                } else {
                    state.set_own_filters_enabled(scope, desired);
                    true
                }
            };

            if !changed {
                return;
            }

            save_preferences(&ui_toggle);
            crate::features::preferences::sync_if_built(&ui_toggle);
            request_view(&ui_toggle);
        }
    ));
}

fn wire_reset(ui: &Ui, scope: Scope, reset: &Button) {
    let ui_reset = ui.clone();
    reset.connect_clicked(move |_| {
        let changed = {
            let mut state = ui_reset.state.borrow_mut();

            if state.follows_other_filter(scope) {
                false
            } else {
                let sort = state.own_sort(scope);
                let mut filter = default_filter();
                filter.set_sort(Some(sort));
                *state.own_filter_mut(scope) = filter;
                state.set_own_filters_enabled(scope, true);
                true
            }
        };

        if !changed {
            return;
        }

        save_preferences(&ui_reset);
        crate::features::preferences::sync_if_built(&ui_reset);
        request_view(&ui_reset);
    });
}

/// Sync inline filter panels with the shared view state.
///
/// Deferred to idle so triggering a refresh from inside an option toggle never
/// destroys the widget whose signal is still being handled.
pub fn refresh_panels(ui: &Ui) {
    let ui_pending = ui.clone();
    idle_add_local_once(move || {
        let panels: Vec<FilterPanel> = ui_pending.filters.panels.borrow().iter().cloned().collect();

        for panel in panels {
            sync_panel(&ui_pending, &panel);
        }
    });
}

fn current_count(facets: &[Facet], kind: FacetKind, value: &str) -> usize {
    facets
        .iter()
        .find(|facet| facet.kind == kind)
        .and_then(|facet| {
            facet
                .options
                .iter()
                .find(|option| option.value.eq_ignore_ascii_case(value))
        })
        .map_or(0, |option| option.count)
}

fn collect_options(
    facets: &[Facet],
    base_facets: &[Facet],
    filter: &AppFilter,
) -> Vec<DesiredGroup> {
    let mut desired = Vec::new();

    for kind in active_facet_kinds(filter) {
        let Some(base) = base_facets.iter().find(|facet| facet.kind == kind) else {
            continue;
        };

        let mut options: Vec<DesiredOption> = base
            .options
            .iter()
            .filter(|option| option.count > 0 || filter.is_selected(kind, &option.value))
            .map(|option| DesiredOption {
                kind,
                value: option.value.clone(),
                text: option_text(kind, &option.value, &option.label),
                count: current_count(facets, kind, &option.value),
                selected: filter.is_selected(kind, &option.value),
            })
            .collect();

        // Selections whose value left the dataset must stay visible so they can
        // be cleared instead of filtering silently.
        for value in filter.selections(kind) {
            if options
                .iter()
                .any(|option| option.value.eq_ignore_ascii_case(value))
            {
                continue;
            }

            options.push(DesiredOption {
                kind,
                value: value.clone(),
                text: option_text(kind, value, value),
                count: current_count(facets, kind, value),
                selected: true,
            });
        }

        // A facet with a single possible value is not a real choice, unless it
        // carries a selection that needs a way out.
        if options.len() < 2 && filter.selections(kind).is_empty() {
            continue;
        }

        desired.push(DesiredGroup {
            title: facet_title(kind),
            options,
        });
    }

    desired
}

fn read_panel_state(ui: &Ui, scope: Scope) -> PanelState {
    let state = ui.state.borrow();
    let filter = state.effective_filter(scope);
    let filters_enabled = state.effective_filters_enabled(scope);
    let following = state.follows_other_filter(scope);
    let is_default = filter.same_selection(&default_filter()) && filters_enabled;
    let diagnostics_ready = state.diagnostics_ready;
    let facets = state
        .view
        .as_ref()
        .map(|view| view.facets.clone())
        .unwrap_or_default();
    let base_facets = state
        .view
        .as_ref()
        .map(|view| view.base_facets.clone())
        .unwrap_or_default();

    PanelState {
        loaded: state.loaded && state.view.is_some() && diagnostics_ready,
        filters_enabled,
        following,
        is_default,
        filter,
        facets,
        base_facets,
    }
}

fn sync_panel(ui: &Ui, panel: &FilterPanel) {
    let (Some(reset), Some(message), Some(groups)) = (
        panel.reset.upgrade(),
        panel.message.upgrade(),
        panel.groups.upgrade(),
    ) else {
        return;
    };

    let state = read_panel_state(ui, panel.scope);

    if !state.loaded {
        reset.set_sensitive(false);
        message.set_text("Loading applications…");
        message.set_visible(true);
        groups.set_visible(false);
        return;
    }

    let desired = collect_options(&state.facets, &state.base_facets, &state.filter);
    let desired_options: Vec<&DesiredOption> = desired
        .iter()
        .flat_map(|group| group.options.iter())
        .collect();
    let same_options = panel_options_match(panel, &desired_options);

    panel.updating.set(true);

    if !same_options {
        rebuild_groups(ui, panel, &groups, &desired);
    }

    update_option_widgets(panel, &desired_options);

    panel.updating.set(false);

    update_panel_state(
        &groups,
        &reset,
        &message,
        state.filters_enabled,
        state.following,
        state.is_default,
        desired.is_empty(),
    );
}

fn panel_options_match(panel: &FilterPanel, desired: &[&DesiredOption]) -> bool {
    let existing = panel.options.borrow();

    existing.len() == desired.len()
        && existing.iter().zip(desired).all(|(existing, wanted)| {
            existing.kind == wanted.kind && existing.value.eq_ignore_ascii_case(&wanted.value)
        })
}

fn rebuild_groups(ui: &Ui, panel: &FilterPanel, groups: &Box, desired: &[DesiredGroup]) {
    while let Some(child) = groups.first_child() {
        groups.remove(&child);
    }

    let mut options = panel.options.borrow_mut();
    options.clear();

    for group in desired {
        let section = Box::new(Orientation::Vertical, 6);

        let heading = Label::new(Some(group.title));
        heading.set_xalign(0.0);
        heading.add_css_class("caption");
        heading.add_css_class("dim-label");
        section.append(&heading);

        let flow = WrapBox::new();
        flow.add_css_class("filter-pills");
        flow.set_align(0.0);
        flow.set_justify(JustifyMode::None);
        flow.set_child_spacing(8);
        flow.set_line_spacing(8);
        flow.set_line_homogeneous(false);
        flow.set_valign(Align::Start);

        for wanted in &group.options {
            let (toggle, count_label) = build_option_toggle(ui, panel, wanted);

            flow.append(&toggle);
            options.push(PanelOption {
                kind: wanted.kind,
                value: wanted.value.clone(),
                toggle: toggle.downgrade(),
                count: count_label.downgrade(),
            });
        }

        section.append(&flow);
        groups.append(&section);
    }
}

fn build_option_toggle(
    ui: &Ui,
    panel: &FilterPanel,
    wanted: &DesiredOption,
) -> (ToggleButton, Label) {
    let toggle = ToggleButton::new();
    toggle.add_css_class("pill");
    toggle.set_halign(Align::Start);
    toggle.set_valign(Align::Center);
    toggle.set_active(wanted.selected);

    let row = Box::new(Orientation::Horizontal, 6);

    let name = Label::new(Some(&wanted.text));
    row.append(&name);

    let count_label = Label::new(Some(&wanted.count.to_string()));
    count_label.add_css_class("filter-option-count");
    count_label.set_valign(Align::Center);
    row.append(&count_label);

    toggle.set_child(Some(&row));

    let ui_click = ui.clone();
    let updating = panel.updating.clone();
    let scope = panel.scope;
    let kind = wanted.kind;
    let value = wanted.value.clone();

    toggle.connect_toggled(clone!(
        #[weak]
        toggle,
        move |_| {
            if updating.get() {
                return;
            }

            {
                let mut state = ui_click.state.borrow_mut();

                if state.follows_other_filter(scope) {
                    return;
                }

                let mut values: Vec<String> = state
                    .own_filter(scope)
                    .selections(kind)
                    .iter()
                    .filter(|selected| !selected.eq_ignore_ascii_case(&value))
                    .cloned()
                    .collect();

                if toggle.is_active() {
                    values.push(value.clone());
                }

                if values.is_empty() {
                    state.own_filter_mut(scope).clear(kind);
                } else {
                    state.own_filter_mut(scope).select(kind, values);
                }
            }

            save_preferences(&ui_click);
            crate::features::preferences::sync_if_built(&ui_click);
            request_view(&ui_click);
        }
    ));

    (toggle, count_label)
}

fn update_option_widgets(panel: &FilterPanel, desired: &[&DesiredOption]) {
    let options = panel.options.borrow();

    for (option, wanted) in options.iter().zip(desired) {
        if let Some(toggle) = option.toggle.upgrade()
            && toggle.is_active() != wanted.selected
        {
            toggle.set_active(wanted.selected);
        }

        if let Some(count) = option.count.upgrade() {
            let text = wanted.count.to_string();

            if count.label() != text {
                count.set_label(&text);
            }
        }
    }
}

fn update_panel_state(
    groups: &Box,
    reset: &Button,
    message: &Label,
    filters_enabled: bool,
    following: bool,
    is_default: bool,
    empty: bool,
) {
    groups.set_sensitive(filters_enabled && !following);
    groups.set_visible(!empty);
    reset.set_sensitive(!is_default && !following);

    if empty {
        message.set_text("No filters available.");
        message.set_visible(true);
    } else {
        message.set_visible(false);
    }
}
