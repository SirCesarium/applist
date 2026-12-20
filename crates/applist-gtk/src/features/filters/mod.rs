mod options;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::{JustifyMode, WrapBox};
use applist_core::desktop::{Facet, FacetKind};
use gtk::glib;
use gtk::glib::{WeakRef, clone, idle_add_local_once};
use gtk::{Align, Box, Button, Label, Orientation, Revealer, ToggleButton};

use crate::app::{Ui, default_filter, request_view};

pub(crate) use options::UI_FACETS;
use options::{facet_title, option_text};

struct PanelOption {
    kind: FacetKind,
    value: String,
    toggle: WeakRef<ToggleButton>,
    count: WeakRef<Label>,
}

#[derive(Clone)]
struct FilterPanel {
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
    is_default: bool,
    facets: Vec<Facet>,
    base_facets: Vec<Facet>,
}

#[derive(Clone, Default)]
pub struct FiltersUi {
    panels: Rc<RefCell<Vec<FilterPanel>>>,
}

pub(crate) fn refresh_filter_buttons(ui: &Ui) {
    let enabled = ui.state.borrow().filters_enabled;
    let applications = ui.applications();
    let search = ui.search();

    for toggle in [&applications.filter_toggle, &search.filter_toggle] {
        if let Some(toggle) = toggle.upgrade() {
            if toggle.is_active() != enabled {
                toggle.set_active(enabled);
            }

            toggle.set_tooltip_text(Some(if enabled {
                "Disable filters"
            } else {
                "Enable filters"
            }));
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

pub fn attach(ui: &Ui, arrow: &ToggleButton, filter_toggle: &ToggleButton, revealer: &Revealer) {
    let (panel, reset, message, groups) = build_panel();

    revealer.set_child(Some(&panel));
    wire_panel(ui, arrow, filter_toggle, revealer, &reset);

    let panel_ref = FilterPanel {
        reset: reset.downgrade(),
        message: message.downgrade(),
        groups: groups.downgrade(),
        updating: Rc::new(Cell::new(false)),
        options: Rc::new(RefCell::new(Vec::new())),
    };

    sync_panel(ui, &panel_ref);
    ui.filters.panels.borrow_mut().push(panel_ref);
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
    arrow: &ToggleButton,
    filter_toggle: &ToggleButton,
    revealer: &Revealer,
    reset: &Button,
) {
    let ui_reset = ui.clone();
    reset.connect_clicked(move |_| {
        {
            let mut state = ui_reset.state.borrow_mut();
            state.filter = default_filter();
            state.filters_enabled = true;
        }

        request_view(&ui_reset);
    });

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

                if state.filters_enabled == desired {
                    false
                } else {
                    state.filters_enabled = desired;
                    true
                }
            };

            if !changed {
                return;
            }

            request_view(&ui_toggle);
        }
    ));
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

fn collect_options(facets: &[Facet], base_facets: &[Facet]) -> Vec<DesiredGroup> {
    let mut desired = Vec::new();

    for kind in UI_FACETS {
        let Some(base) = base_facets.iter().find(|facet| facet.kind == kind) else {
            continue;
        };

        let base_options: Vec<_> = base
            .options
            .iter()
            .filter(|option| option.count > 0 || option.selected)
            .collect();

        // A facet with a single possible value is not a real choice.
        if base_options.len() < 2 {
            continue;
        }

        let current = facets.iter().find(|facet| facet.kind == kind);
        let mut options = Vec::new();

        for base_option in base_options {
            let (count, selected) = current
                .and_then(|facet| {
                    facet
                        .options
                        .iter()
                        .find(|option| option.value.eq_ignore_ascii_case(&base_option.value))
                })
                .map(|option| (option.count, option.selected))
                .unwrap_or((0, false));

            options.push(DesiredOption {
                kind,
                value: base_option.value.clone(),
                text: option_text(kind, &base_option.value, &base_option.label),
                count,
                selected,
            });
        }

        desired.push(DesiredGroup {
            title: facet_title(kind),
            options,
        });
    }

    desired
}

fn read_panel_state(ui: &Ui) -> PanelState {
    let state = ui.state.borrow();
    let is_default = state.filter == default_filter() && state.filters_enabled;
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
        filters_enabled: state.filters_enabled,
        is_default,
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

    let state = read_panel_state(ui);

    if !state.loaded {
        reset.set_sensitive(false);
        message.set_text("Loading applications…");
        message.set_visible(true);
        groups.set_visible(false);
        return;
    }

    let desired = collect_options(&state.facets, &state.base_facets);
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
                let mut values: Vec<String> = state
                    .filter
                    .selections(kind)
                    .iter()
                    .filter(|selected| !selected.eq_ignore_ascii_case(&value))
                    .cloned()
                    .collect();

                if toggle.is_active() {
                    values.push(value.clone());
                }

                if values.is_empty() {
                    state.filter.clear(kind);
                } else {
                    state.filter.select(kind, values);
                }
            }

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
    is_default: bool,
    empty: bool,
) {
    groups.set_sensitive(filters_enabled);
    groups.set_visible(!empty);
    reset.set_sensitive(!is_default);

    if empty {
        message.set_text("No filters available.");
        message.set_visible(true);
    } else {
        message.set_visible(false);
    }
}
