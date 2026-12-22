use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::{ActionRow, ExpanderRow, NavigationPage, SwitchRow};
use applist_core::desktop::{AppFilter, AppSort, Facet, FacetKind, SortKey};
use gtk::glib::WeakRef;
use gtk::{
    Box, Builder, CheckButton, Image, Label, ListBox, ListBoxRow, MenuButton, Orientation, Popover,
    SelectionMode,
};

use crate::app::{Scope, State, Ui, ensure_preferences, request_view, save_preferences};
use crate::features::applications::{SortMenu, sort_icon_name};
use crate::features::filters::{UI_FACETS, facet_title, option_text};
use crate::features::overview::refresh_overview_diagnostics;

fn set_visible(widget: &impl IsA<gtk::Widget>, visible: bool) {
    if widget.is_visible() != visible {
        widget.set_visible(visible);
    }
}

fn set_switch_active(row: &SwitchRow, active: bool) {
    if row.is_active() != active {
        row.set_active(active);
    }
}

fn overview_uses_applications(state: &State) -> bool {
    state.follows_other_sort(Scope::Overview) && state.follows_other_filter(Scope::Overview)
}

fn apply_sort_key(ui: &Ui, key: SortKey) -> bool {
    let mut state = ui.state.borrow_mut();

    if state.follows_other_sort(Scope::Overview) {
        return false;
    }

    let current = state.own_sort(Scope::Overview);
    let descending = if current.key == key {
        current.descending
    } else {
        key == SortKey::Size
    };
    let next = AppSort::new(key, descending);

    if current == next {
        false
    } else {
        state.set_own_sort(Scope::Overview, next);
        true
    }
}

fn apply_direction(ui: &Ui, descending: bool) -> bool {
    let mut state = ui.state.borrow_mut();

    if state.follows_other_sort(Scope::Overview) {
        return false;
    }

    let current = state.own_sort(Scope::Overview);

    if current.descending == descending {
        false
    } else {
        state.set_own_sort(Scope::Overview, AppSort::new(current.key, descending));
        true
    }
}

struct DirectionRow {
    descending: bool,
    check: WeakRef<Image>,
}

#[derive(Clone, Default)]
struct DirectionMenu {
    rows: Rc<RefCell<Vec<DirectionRow>>>,
}

impl DirectionMenu {
    fn new() -> Self {
        Self::default()
    }

    fn build_popover<F>(&self, menu: &MenuButton, on_select: F)
    where
        F: Fn(bool) + 'static,
    {
        let list = ListBox::new();
        list.set_selection_mode(SelectionMode::None);

        self.rows.borrow_mut().clear();

        for (descending, label) in [(false, "Ascending"), (true, "Descending")] {
            let row = ListBoxRow::new();
            let content = Box::new(Orientation::Horizontal, 8);
            content.set_margin_top(8);
            content.set_margin_bottom(8);
            content.set_margin_start(12);
            content.set_margin_end(12);

            let icon = Image::from_icon_name(sort_icon_name(descending));
            content.append(&icon);

            let title = Label::new(Some(label));
            title.set_xalign(0.0);
            title.set_hexpand(true);
            content.append(&title);

            let check = Image::from_icon_name("object-select-symbolic");
            check.set_visible(false);
            content.append(&check);

            row.set_child(Some(&content));
            list.append(&row);
            self.rows.borrow_mut().push(DirectionRow {
                descending,
                check: check.downgrade(),
            });
        }

        let popover = Popover::new();
        popover.set_child(Some(&list));
        menu.set_popover(Some(&popover));

        let menu_weak = menu.downgrade();
        list.connect_row_activated(move |_, row| {
            on_select(row.index() == 1);

            if let Some(menu) = menu_weak.upgrade() {
                menu.popdown();
            }
        });
    }

    fn sync(&self, descending: bool) {
        for row in self.rows.borrow().iter() {
            if let Some(check) = row.check.upgrade() {
                let selected = row.descending == descending;

                if check.is_visible() != selected {
                    check.set_visible(selected);
                }
            }
        }
    }
}

struct CheckControl {
    value: String,
    text: String,
    check: WeakRef<CheckButton>,
}

struct FacetControl {
    kind: FacetKind,
    expander: ExpanderRow,
    options: Vec<CheckControl>,
}

struct DesiredFacet {
    kind: FacetKind,
    title: &'static str,
    options: Vec<DesiredOption>,
}

struct DesiredOption {
    value: String,
    text: String,
    selected: bool,
}

#[derive(Clone)]
struct FilterSection {
    host: WeakRef<ExpanderRow>,
    signature: Rc<RefCell<Vec<(FacetKind, Vec<String>)>>>,
    controls: Rc<RefCell<Vec<FacetControl>>>,
}

impl FilterSection {
    fn new(host: WeakRef<ExpanderRow>) -> Self {
        Self {
            host,
            signature: Rc::new(RefCell::new(Vec::new())),
            controls: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn is_empty(&self) -> bool {
        self.controls.borrow().is_empty()
    }

    fn set_rows_visible(&self, visible: bool) {
        for facet in self.controls.borrow().iter() {
            set_visible(&facet.expander, visible);
        }
    }

    fn clear(&self) {
        let Some(host) = self.host.upgrade() else {
            return;
        };

        let mut controls = self.controls.borrow_mut();

        for facet in controls.drain(..) {
            host.remove(&facet.expander);
        }
    }

    fn sync(&self, ui: &Ui, loaded: bool, base_facets: &[Facet], filter: &AppFilter) {
        if !loaded {
            self.clear();
            self.signature.borrow_mut().clear();
            return;
        }

        let desired = collect_desired(base_facets, filter);
        let signature: Vec<(FacetKind, Vec<String>)> = desired
            .iter()
            .map(|facet| {
                (
                    facet.kind,
                    facet
                        .options
                        .iter()
                        .map(|option| option.value.clone())
                        .collect(),
                )
            })
            .collect();

        if *self.signature.borrow() != signature {
            self.clear();
            self.build(ui, &desired);
            *self.signature.borrow_mut() = signature;
        }

        self.update(filter);
    }

    fn build(&self, ui: &Ui, desired: &[DesiredFacet]) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        let syncing = ui.preferences().syncing.clone();
        let mut controls = self.controls.borrow_mut();

        for facet in desired {
            let expander = ExpanderRow::builder().title(facet.title).build();
            let mut options = Vec::new();

            for wanted in &facet.options {
                let row = ActionRow::builder().title(&wanted.text).build();
                let check = CheckButton::new();

                check.set_active(wanted.selected);
                check.set_valign(gtk::Align::Center);
                row.add_suffix(&check);
                row.set_activatable_widget(Some(&check));

                let ui_click = ui.clone();
                let syncing = syncing.clone();
                let kind = facet.kind;
                let value = wanted.value.clone();

                check.connect_toggled(move |check| {
                    if syncing.get() {
                        return;
                    }

                    let active = check.is_active();
                    let changed = {
                        let mut state = ui_click.state.borrow_mut();

                        if state.follows_other_filter(Scope::Overview) {
                            false
                        } else {
                            let mut values: Vec<String> = state
                                .own_filter(Scope::Overview)
                                .selections(kind)
                                .iter()
                                .filter(|selected| !selected.eq_ignore_ascii_case(&value))
                                .cloned()
                                .collect();

                            if active {
                                values.push(value.clone());
                            }

                            if values.is_empty() {
                                state.own_filter_mut(Scope::Overview).clear(kind);
                            } else {
                                state.own_filter_mut(Scope::Overview).select(kind, values);
                            }

                            true
                        }
                    };

                    if !changed {
                        return;
                    }

                    save_preferences(&ui_click);
                    request_view(&ui_click);
                    sync_if_built(&ui_click);
                });

                expander.add_row(&row);
                options.push(CheckControl {
                    value: wanted.value.clone(),
                    text: wanted.text.clone(),
                    check: check.downgrade(),
                });
            }

            host.add_row(&expander);
            controls.push(FacetControl {
                kind: facet.kind,
                expander,
                options,
            });
        }
    }

    fn update(&self, filter: &AppFilter) {
        for facet in self.controls.borrow().iter() {
            let mut selected_texts = Vec::new();

            for option in &facet.options {
                let selected = filter.is_selected(facet.kind, &option.value);

                if selected {
                    selected_texts.push(option.text.as_str());
                }

                if let Some(check) = option.check.upgrade()
                    && check.is_active() != selected
                {
                    check.set_active(selected);
                }
            }

            let subtitle = if selected_texts.is_empty() {
                "Any".to_string()
            } else {
                selected_texts.join(", ")
            };

            if facet.expander.subtitle().as_str() != subtitle {
                facet.expander.set_subtitle(&subtitle);
            }
        }
    }
}

fn collect_desired(base_facets: &[Facet], filter: &AppFilter) -> Vec<DesiredFacet> {
    let mut desired = Vec::new();

    for kind in UI_FACETS {
        let Some(base) = base_facets.iter().find(|facet| facet.kind == kind) else {
            continue;
        };

        let base_options: Vec<_> = base
            .options
            .iter()
            .filter(|option| option.count > 0 || filter.is_selected(kind, &option.value))
            .collect();

        if base_options.len() < 2 {
            continue;
        }

        let options = base_options
            .iter()
            .map(|option| DesiredOption {
                value: option.value.clone(),
                text: option_text(kind, &option.value, &option.label),
                selected: filter.is_selected(kind, &option.value),
            })
            .collect();

        desired.push(DesiredFacet {
            kind,
            title: facet_title(kind),
            options,
        });
    }

    desired
}

#[derive(Clone)]
pub struct PreferencesUi {
    page: Rc<RefCell<Option<NavigationPage>>>,
    overview_same: WeakRef<SwitchRow>,
    overview_sort: WeakRef<MenuButton>,
    overview_sort_label: WeakRef<Label>,
    overview_sort_row: WeakRef<ActionRow>,
    overview_direction: WeakRef<MenuButton>,
    overview_direction_icon: WeakRef<Image>,
    overview_direction_label: WeakRef<Label>,
    overview_direction_row: WeakRef<ActionRow>,
    overview_sort_menu: SortMenu,
    overview_direction_menu: DirectionMenu,
    overview_filters_expander: WeakRef<ExpanderRow>,
    overview_filters: FilterSection,
    show_overrides: WeakRef<SwitchRow>,
    show_problems: WeakRef<SwitchRow>,
    syncing: Rc<Cell<bool>>,
}

impl PreferencesUi {
    pub fn placeholder() -> Self {
        Self {
            page: Rc::new(RefCell::new(None)),
            overview_same: WeakRef::new(),
            overview_sort: WeakRef::new(),
            overview_sort_label: WeakRef::new(),
            overview_sort_row: WeakRef::new(),
            overview_direction: WeakRef::new(),
            overview_direction_icon: WeakRef::new(),
            overview_direction_label: WeakRef::new(),
            overview_direction_row: WeakRef::new(),
            overview_sort_menu: SortMenu::new(),
            overview_direction_menu: DirectionMenu::new(),
            overview_filters_expander: WeakRef::new(),
            overview_filters: FilterSection::new(WeakRef::new()),
            show_overrides: WeakRef::new(),
            show_problems: WeakRef::new(),
            syncing: Rc::new(Cell::new(false)),
        }
    }

    pub fn is_built(&self) -> bool {
        self.page.borrow().is_some()
    }

    fn page(&self) -> Option<NavigationPage> {
        self.page.borrow().clone()
    }

    pub fn from_builder(builder: &Builder) -> Self {
        let page: NavigationPage = builder.object("preferences_page").unwrap();
        let overview_filters_expander: ExpanderRow =
            builder.object("overview_filters_expander").unwrap();
        let switch = |name: &str| -> WeakRef<SwitchRow> {
            builder.object::<SwitchRow>(name).unwrap().downgrade()
        };

        Self {
            page: Rc::new(RefCell::new(Some(page))),
            overview_same: switch("overview_same"),
            overview_sort: builder
                .object::<MenuButton>("overview_sort")
                .unwrap()
                .downgrade(),
            overview_sort_label: builder
                .object::<Label>("overview_sort_label")
                .unwrap()
                .downgrade(),
            overview_sort_row: builder
                .object::<ActionRow>("overview_sort_row")
                .unwrap()
                .downgrade(),
            overview_direction: builder
                .object::<MenuButton>("overview_direction")
                .unwrap()
                .downgrade(),
            overview_direction_icon: builder
                .object::<Image>("overview_direction_icon")
                .unwrap()
                .downgrade(),
            overview_direction_label: builder
                .object::<Label>("overview_direction_label")
                .unwrap()
                .downgrade(),
            overview_direction_row: builder
                .object::<ActionRow>("overview_direction_row")
                .unwrap()
                .downgrade(),
            overview_sort_menu: SortMenu::new(),
            overview_direction_menu: DirectionMenu::new(),
            overview_filters_expander: overview_filters_expander.downgrade(),
            overview_filters: FilterSection::new(overview_filters_expander.downgrade()),
            show_overrides: switch("show_overrides"),
            show_problems: switch("show_problems"),
            syncing: Rc::new(Cell::new(false)),
        }
    }
}

pub(crate) fn open_preferences(ui: &Ui) {
    ensure_preferences(ui);

    let Some(page) = ui.preferences().page() else {
        return;
    };

    if let Some(nav) = ui.nav.upgrade()
        && nav.visible_page().as_ref() != Some(&page)
    {
        nav.push(&page);
    }

    sync_preferences(ui);
}

pub(crate) fn connect_preferences(ui: &Ui) {
    let preferences = ui.preferences();

    if let Some(button) = preferences.overview_sort.upgrade() {
        let sort_menu = preferences.overview_sort_menu.clone();
        let ui_changed = ui.clone();

        sort_menu.build_popover(&button, move |key| {
            if apply_sort_key(&ui_changed, key) {
                save_preferences(&ui_changed);
                request_view(&ui_changed);
                sync_preferences(&ui_changed);
            }
        });
    }

    if let Some(button) = preferences.overview_direction.upgrade() {
        let direction_menu = preferences.overview_direction_menu.clone();
        let ui_changed = ui.clone();

        direction_menu.build_popover(&button, move |descending| {
            if apply_direction(&ui_changed, descending) {
                save_preferences(&ui_changed);
                request_view(&ui_changed);
                sync_preferences(&ui_changed);
            }
        });
    }

    if let Some(row) = preferences.overview_same.upgrade() {
        let ui_changed = ui.clone();
        row.connect_active_notify(move |row| {
            if ui_changed.preferences().syncing.get() {
                return;
            }

            let follow = row.is_active();
            let changed = {
                let mut state = ui_changed.state.borrow_mut();

                if overview_uses_applications(&state) == follow {
                    false
                } else {
                    state.set_follow_sort(Scope::Overview, follow);
                    state.set_follow_filter(Scope::Overview, follow);
                    true
                }
            };

            if !changed {
                return;
            }

            save_preferences(&ui_changed);
            request_view(&ui_changed);
            sync_preferences(&ui_changed);
        });
    }

    connect_visibility_switch(
        ui,
        preferences.show_overrides.upgrade(),
        |state| state.show_overrides,
        |state, active| state.show_overrides = active,
    );
    connect_visibility_switch(
        ui,
        preferences.show_problems.upgrade(),
        |state| state.show_problems,
        |state, active| state.show_problems = active,
    );
}

fn connect_visibility_switch(
    ui: &Ui,
    row: Option<SwitchRow>,
    get: fn(&State) -> bool,
    set: fn(&mut State, bool),
) {
    let Some(row) = row else {
        return;
    };

    let ui_changed = ui.clone();
    row.connect_active_notify(move |row| {
        if ui_changed.preferences().syncing.get() {
            return;
        }

        let active = row.is_active();
        let changed = {
            let mut state = ui_changed.state.borrow_mut();

            if get(&state) == active {
                false
            } else {
                set(&mut state, active);
                true
            }
        };

        if !changed {
            return;
        }

        save_preferences(&ui_changed);
        apply_visibility(&ui_changed);
        sync_preferences(&ui_changed);
    });
}

/// Mirrors the current preferences into the page controls.
pub(crate) fn sync_preferences(ui: &Ui) {
    let preferences = ui.preferences();

    if !preferences.is_built() {
        return;
    }

    preferences.syncing.set(true);

    let (loaded, base_facets, overview_filter, custom) = {
        let state = ui.state.borrow();
        let same = overview_uses_applications(&state);
        let custom = !same;
        let sort = state.own_sort(Scope::Overview);

        if let Some(row) = preferences.overview_same.upgrade() {
            set_switch_active(&row, same);
        }

        preferences.overview_direction_menu.sync(sort.descending);

        if let Some(icon) = preferences.overview_direction_icon.upgrade() {
            let icon_name = sort_icon_name(sort.descending);

            if icon.icon_name().as_deref() != Some(icon_name) {
                icon.set_icon_name(Some(icon_name));
            }
        }

        if let Some(label) = preferences.overview_direction_label.upgrade() {
            let text = if sort.descending {
                "Descending"
            } else {
                "Ascending"
            };

            if label.label() != text {
                label.set_label(text);
            }
        }

        if let Some(label) = preferences.overview_sort_label.upgrade() {
            let text = sort.key.label();

            if label.label() != text {
                label.set_label(text);
            }
        }

        preferences.overview_sort_menu.sync(sort.key);

        if let Some(row) = preferences.overview_sort_row.upgrade() {
            set_visible(&row, custom);
        }

        if let Some(row) = preferences.overview_direction_row.upgrade() {
            set_visible(&row, custom);
        }

        for (weak, active) in [
            (&preferences.show_overrides, state.show_overrides),
            (&preferences.show_problems, state.show_problems),
        ] {
            if let Some(row) = weak.upgrade() {
                set_switch_active(&row, active);
            }
        }

        let loaded = state.loaded && state.view.is_some();
        let base_facets = state
            .view
            .as_ref()
            .map(|view| view.base_facets.clone())
            .unwrap_or_default();
        let overview_filter = state.own_filter(Scope::Overview).clone();

        (loaded, base_facets, overview_filter, custom)
    };

    preferences
        .overview_filters
        .sync(ui, loaded, &base_facets, &overview_filter);
    preferences
        .overview_filters
        .set_rows_visible(loaded && custom);

    if let Some(expander) = preferences.overview_filters_expander.upgrade() {
        let visible = loaded && custom && !preferences.overview_filters.is_empty();

        set_visible(&expander, visible);
    }

    preferences.syncing.set(false);
}

pub(crate) fn sync_if_built(ui: &Ui) {
    if ui.preferences().is_built() {
        sync_preferences(ui);
    }
}

/// Applies tab and overview visibility flags.
pub(crate) fn apply_visibility(ui: &Ui) {
    let (show_overrides, show_problems) = {
        let state = ui.state.borrow();

        (state.show_overrides, state.show_problems)
    };

    if let Some(tabs) = ui.tabs.upgrade() {
        tabs.page(&ui.pages.overrides_host)
            .set_visible(show_overrides);
        tabs.page(&ui.pages.doctor_host).set_visible(show_problems);

        let visible = tabs.visible_child_name();

        if (visible.as_deref() == Some("overrides") && !show_overrides)
            || (visible.as_deref() == Some("doctor") && !show_problems)
        {
            tabs.set_visible_child_name("overview");
        }
    }

    refresh_overview_diagnostics(ui);
}
