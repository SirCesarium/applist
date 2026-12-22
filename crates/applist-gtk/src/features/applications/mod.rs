use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::StatusPage;
use adw::prelude::*;
use applist_core::desktop::{AppSort, DesktopEntry, SortKey};
use gtk::gio;
use gtk::glib;
use gtk::glib::{BoxedAnyObject, WeakRef, clone};
use gtk::{
    Builder, GridView, Image, Label, ListBox, ListBoxRow, MenuButton, NoSelection, Orientation,
    Popover, ScrolledWindow, SelectionMode, Stack, ToggleButton,
};

use crate::app::{Scope, Ui, request_view, save_preferences};
use crate::features::filters::refresh_filter_buttons;
use crate::widgets::{app_card, boxed_factory, replace_items, skeleton_app_card};

/// Sort keys exposed in the GTK sort menu.
pub(crate) const SORT_KEYS: [SortKey; 3] = [SortKey::Name, SortKey::Health, SortKey::Size];

/// Returns the themed sort icon whose arrow matches the direction.
///
/// Reversal-Papirus ships `view-sort-ascending-symbolic` and
/// `view-sort-descending-symbolic` swapped relative to the standard naming, so
/// map the names to the arrow direction the active theme actually draws.
pub(crate) fn sort_icon_name(descending: bool) -> &'static str {
    let swapped = gtk::Settings::default()
        .and_then(|settings| settings.gtk_icon_theme_name())
        .is_some_and(|name| name.as_str() == "Reversal-Papirus");

    if descending != swapped {
        "view-sort-descending-symbolic"
    } else {
        "view-sort-ascending-symbolic"
    }
}

#[derive(Clone)]
enum ApplicationItem {
    App {
        apps: Arc<Vec<DesktopEntry>>,
        index: usize,
    },
    Skeleton,
}

struct SortRow {
    key: SortKey,
    check: WeakRef<Image>,
}

/// Popover menu shared by the Applications sort button and the Overview
/// preferences sort button.
#[derive(Clone, Default)]
pub(crate) struct SortMenu {
    rows: Rc<RefCell<Vec<SortRow>>>,
}

impl SortMenu {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn build_popover<F>(&self, menu: &MenuButton, on_select: F)
    where
        F: Fn(SortKey) + 'static,
    {
        let list = ListBox::new();
        list.set_selection_mode(SelectionMode::None);

        self.rows.borrow_mut().clear();

        for key in SORT_KEYS {
            let row = ListBoxRow::new();
            let content = gtk::Box::new(Orientation::Horizontal, 8);
            content.set_margin_top(8);
            content.set_margin_bottom(8);
            content.set_margin_start(12);
            content.set_margin_end(12);

            let label = Label::new(Some(key.label()));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            content.append(&label);

            let check = Image::from_icon_name("object-select-symbolic");
            check.set_visible(false);
            content.append(&check);

            row.set_child(Some(&content));
            list.append(&row);
            self.rows.borrow_mut().push(SortRow {
                key,
                check: check.downgrade(),
            });
        }

        let popover = Popover::new();
        popover.set_child(Some(&list));
        menu.set_popover(Some(&popover));

        let menu_weak = menu.downgrade();
        list.connect_row_activated(move |_, row| {
            let Some(key) = SORT_KEYS.get(row.index() as usize).copied() else {
                return;
            };

            on_select(key);

            if let Some(menu) = menu_weak.upgrade() {
                menu.popdown();
            }
        });
    }

    pub(crate) fn sync(&self, key: SortKey) {
        for row in self.rows.borrow().iter() {
            if let Some(check) = row.check.upgrade() {
                let selected = key == row.key;

                if check.is_visible() != selected {
                    check.set_visible(selected);
                }
            }
        }
    }
}

/// Sort button, label and direction toggle shared by Applications and Search.
#[derive(Clone, Default)]
pub(crate) struct SortControls {
    sort: WeakRef<MenuButton>,
    label: WeakRef<Label>,
    direction: WeakRef<ToggleButton>,
    menu: SortMenu,
}

impl SortControls {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn from_builder(
        builder: &Builder,
        sort: &str,
        label: &str,
        direction: &str,
    ) -> Self {
        Self {
            sort: builder.object::<MenuButton>(sort).unwrap().downgrade(),
            label: builder.object::<Label>(label).unwrap().downgrade(),
            direction: builder
                .object::<ToggleButton>(direction)
                .unwrap()
                .downgrade(),
            menu: SortMenu::new(),
        }
    }

    pub(crate) fn connect(&self, ui: &Ui) {
        if let Some(sort) = self.sort.upgrade() {
            let ui_activated = ui.clone();
            let menu = self.menu.clone();

            menu.build_popover(&sort, move |key| {
                if apply_sort_key(&ui_activated, key) {
                    save_preferences(&ui_activated);
                    sync_sort_controls(&ui_activated);
                    crate::features::preferences::sync_if_built(&ui_activated);
                    request_view(&ui_activated);
                }
            });
        }

        if let Some(direction) = self.direction.upgrade() {
            let ui_changed = ui.clone();
            direction.connect_toggled(clone!(
                #[weak]
                direction,
                move |_| {
                    let descending = direction.is_active();

                    if apply_sort_direction(&ui_changed, descending) {
                        save_preferences(&ui_changed);
                        crate::features::preferences::sync_if_built(&ui_changed);
                        request_view(&ui_changed);
                    }

                    sync_sort_controls(&ui_changed);
                }
            ));
        }
    }

    pub(crate) fn sync(&self, ui: &Ui) {
        let (sort, following) = {
            let state = ui.state.borrow();

            (
                state.effective_sort(Scope::Applications),
                state.follows_other_sort(Scope::Applications),
            )
        };
        let descending = sort.descending;

        if let Some(label) = self.label.upgrade() {
            let text = if following {
                "Sort: Overview".to_string()
            } else {
                format!("Sort: {}", sort.key.label())
            };

            if label.label() != text {
                label.set_label(&text);
            }
        }

        if let Some(menu) = self.sort.upgrade() {
            menu.set_sensitive(!following);
        }

        self.menu.sync(sort.key);

        if let Some(direction) = self.direction.upgrade() {
            direction.set_sensitive(!following);
            direction.set_icon_name(sort_icon_name(descending));
            direction.set_tooltip_text(Some(if descending {
                "Sorted descending"
            } else {
                "Sorted ascending"
            }));

            if direction.is_active() != descending {
                direction.set_active(descending);
            }
        }
    }
}

#[derive(Clone)]
pub struct ApplicationsUi {
    pub grid: WeakRef<GridView>,
    pub stack: WeakRef<Stack>,
    pub scroll: WeakRef<ScrolledWindow>,
    pub empty: WeakRef<StatusPage>,
    pub subtitle: WeakRef<Label>,
    pub filter: WeakRef<ToggleButton>,
    pub filter_toggle: WeakRef<ToggleButton>,
    pub sort: SortControls,
    pub store: gio::ListStore,
}

impl ApplicationsUi {
    pub fn placeholder() -> Self {
        let store = gio::ListStore::new::<BoxedAnyObject>();

        Self {
            grid: WeakRef::new(),
            stack: WeakRef::new(),
            scroll: WeakRef::new(),
            empty: WeakRef::new(),
            subtitle: WeakRef::new(),
            filter: WeakRef::new(),
            filter_toggle: WeakRef::new(),
            sort: SortControls::new(),
            store,
        }
    }

    pub fn is_built(&self) -> bool {
        self.grid.upgrade().is_some()
    }

    pub fn from_builder(builder: &Builder, empty: StatusPage) -> Self {
        let grid: GridView = builder.object("applications_grid").unwrap();
        let stack: Stack = builder.object("applications_stack").unwrap();
        let scroll: ScrolledWindow = builder.object("applications_scroll").unwrap();
        let subtitle: Label = builder.object("applications_subtitle").unwrap();
        let filter: ToggleButton = builder.object("applications_filter").unwrap();
        let filter_toggle: ToggleButton = builder.object("applications_filter_toggle").unwrap();
        let sort = SortControls::from_builder(
            &builder,
            "applications_sort",
            "applications_sort_label",
            "applications_sort_direction",
        );
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let selection = NoSelection::new(Some(store.clone()));

        grid.set_model(Some(&selection));
        stack.add_named(&empty, Some("empty"));

        Self {
            grid: grid.downgrade(),
            stack: stack.downgrade(),
            scroll: scroll.downgrade(),
            empty: empty.downgrade(),
            subtitle: subtitle.downgrade(),
            filter: filter.downgrade(),
            filter_toggle: filter_toggle.downgrade(),
            sort,
            store,
        }
    }
}

pub fn connect_applications(ui: &Ui) {
    let Some(grid) = ui.applications().grid.upgrade() else {
        return;
    };
    let ui_bind = ui.clone();
    let factory = boxed_factory::<ApplicationItem, _>(move |item| match item {
        ApplicationItem::App { apps, index } => app_card(&ui_bind, &apps[*index]),
        ApplicationItem::Skeleton => skeleton_app_card(),
    });

    grid.set_factory(Some(&factory));

    ui.applications().sort.connect(ui);
    sync_sort_controls(ui);
}

fn apply_sort_key(ui: &Ui, key: SortKey) -> bool {
    let mut state = ui.state.borrow_mut();

    if state.follows_other_sort(Scope::Applications) {
        return false;
    }

    let current = state.own_sort(Scope::Applications);
    let descending = if current.key == key {
        current.descending
    } else {
        key == SortKey::Size
    };
    let next = AppSort::new(key, descending);

    if current == next {
        false
    } else {
        state.set_own_sort(Scope::Applications, next);
        true
    }
}

fn apply_sort_direction(ui: &Ui, descending: bool) -> bool {
    let mut state = ui.state.borrow_mut();

    if state.follows_other_sort(Scope::Applications) {
        return false;
    }

    let current = state.own_sort(Scope::Applications);

    if current.descending == descending {
        false
    } else {
        state.set_own_sort(Scope::Applications, AppSort::new(current.key, descending));
        true
    }
}

/// Mirrors the shared Applications sort state into every sort control.
pub(crate) fn sync_sort_controls(ui: &Ui) {
    ui.applications().sort.sync(ui);
    ui.search().sort.sync(ui);
}

pub fn show_loading(ui: &Ui) {
    let applications = ui.applications();

    if !applications.is_built() {
        return;
    }

    replace_items(
        &applications.store,
        (0..9).map(|_| ApplicationItem::Skeleton).collect(),
    );
    sync_empty_state(&applications, false);
}

fn sync_empty_state(applications: &ApplicationsUi, empty: bool) {
    let Some(stack) = applications.stack.upgrade() else {
        return;
    };

    if empty {
        if let Some(page) = applications.empty.upgrade() {
            stack.set_visible_child(&page);
        }
    } else if let Some(scroll) = applications.scroll.upgrade() {
        stack.set_visible_child(&scroll);
    }
}

pub fn refresh_applications(ui: &Ui) {
    let applications = ui.applications();

    if !applications.is_built() {
        return;
    }

    let (apps, indices, total) = {
        let state = ui.state.borrow();

        if !state.loaded {
            drop(state);
            if let Some(subtitle) = applications.subtitle.upgrade() {
                subtitle.set_label("Loading applications…");
            }
            return;
        }

        let Some(view) = state.view.as_ref() else {
            return;
        };

        (view.apps.clone(), view.app_indices.clone(), view.total)
    };

    if let Some(subtitle) = applications.subtitle.upgrade() {
        subtitle.set_label(&format!(
            "{total} application(s) match the current filters."
        ));
    }

    let items = indices
        .iter()
        .copied()
        .map(|index| ApplicationItem::App {
            apps: apps.clone(),
            index,
        })
        .collect();

    replace_items(&applications.store, items);
    sync_empty_state(&applications, indices.is_empty());
    refresh_filter_buttons(ui);
    sync_sort_controls(ui);
}
