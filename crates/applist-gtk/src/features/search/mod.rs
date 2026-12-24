use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::NavigationPage;
use adw::StatusPage;
use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::gio;
use gtk::glib::{BoxedAnyObject, WeakRef, timeout_add_local_once};
use gtk::{
    Builder, Label, ListView, NoSelection, ScrolledWindow, SearchEntry, Stack, ToggleButton,
};

use crate::app::{Ui, request_search};
use crate::features::applications::{SortControls, sync_sort_controls};
use crate::widgets::{
    boxed_factory, empty_search_page, replace_items, search_row, skeleton_search_row,
    template_object,
};

#[derive(Clone)]
enum SearchItem {
    App {
        apps: Arc<Vec<DesktopEntry>>,
        index: usize,
    },
    Skeleton,
}

#[derive(Clone)]
pub struct SearchUi {
    page: Rc<RefCell<Option<NavigationPage>>>,
    pub entry: WeakRef<SearchEntry>,
    pub results: WeakRef<ListView>,
    pub stack: WeakRef<Stack>,
    pub scroll: WeakRef<ScrolledWindow>,
    pub empty: WeakRef<StatusPage>,
    pub count: WeakRef<Label>,
    pub filter: WeakRef<ToggleButton>,
    pub filter_toggle: WeakRef<ToggleButton>,
    pub(crate) sort: SortControls,
    pub store: gio::ListStore,
}

impl SearchUi {
    pub fn placeholder() -> Self {
        let store = gio::ListStore::new::<BoxedAnyObject>();

        Self {
            page: Rc::new(RefCell::new(None)),
            entry: WeakRef::new(),
            results: WeakRef::new(),
            stack: WeakRef::new(),
            scroll: WeakRef::new(),
            empty: WeakRef::new(),
            count: WeakRef::new(),
            filter: WeakRef::new(),
            filter_toggle: WeakRef::new(),
            sort: SortControls::new(),
            store,
        }
    }

    pub fn is_built(&self) -> bool {
        self.page.borrow().is_some()
    }

    pub fn page(&self) -> Option<NavigationPage> {
        self.page.borrow().clone()
    }

    pub fn from_builder(builder: &Builder) -> Self {
        let page: NavigationPage = template_object(builder, "search_page");
        let entry: SearchEntry = template_object(builder, "search_entry");
        let results: ListView = template_object(builder, "search_results");
        let stack: Stack = template_object(builder, "search_stack");
        let scroll: ScrolledWindow = template_object(builder, "search_scroll");
        let count: Label = template_object(builder, "search_count");
        let filter: ToggleButton = template_object(builder, "search_filter");
        let filter_toggle: ToggleButton = template_object(builder, "search_filter_toggle");
        let sort = SortControls::from_builder(
            builder,
            "search_sort",
            "search_sort_label",
            "search_sort_direction",
        );
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let selection = NoSelection::new(Some(store.clone()));
        let empty = empty_search_page();

        results.set_model(Some(&selection));
        stack.add_named(&empty, Some("empty"));

        Self {
            page: Rc::new(RefCell::new(Some(page))),
            entry: entry.downgrade(),
            results: results.downgrade(),
            stack: stack.downgrade(),
            scroll: scroll.downgrade(),
            empty: empty.downgrade(),
            count: count.downgrade(),
            filter: filter.downgrade(),
            filter_toggle: filter_toggle.downgrade(),
            sort,
            store,
        }
    }
}

fn install_factory(ui: &Ui) {
    let Some(list) = ui.search().results.upgrade() else {
        return;
    };
    let ui_bind = ui.clone();
    let factory = boxed_factory::<SearchItem, _>(move |item| match item {
        SearchItem::App { apps, index } => search_row(&ui_bind, &apps[*index]),
        SearchItem::Skeleton => skeleton_search_row(),
    });

    list.set_factory(Some(&factory));
}

pub fn connect_search(ui: &Ui) {
    install_factory(ui);
    ui.search().sort.connect(ui);
    sync_sort_controls(ui);

    let Some(search_entry) = ui.search().entry.upgrade() else {
        return;
    };

    let ui_changed = ui.clone();
    search_entry.connect_search_changed(move |_| {
        let generation = {
            let mut state = ui_changed.state.borrow_mut();
            state.search_generation = state.search_generation.wrapping_add(1);
            state.search_generation
        };

        let ui_later = ui_changed.clone();
        timeout_add_local_once(Duration::from_millis(120), move || {
            let current = ui_later.state.borrow().search_generation;

            if current == generation {
                request_search(&ui_later);
            }
        });
    });
}

pub fn show_loading(ui: &Ui) {
    let search = ui.search();

    if !search.is_built() {
        return;
    }

    replace_items(
        &search.store,
        (0..6).map(|_| SearchItem::Skeleton).collect(),
    );
    sync_empty_state(&search, false);
}

fn sync_empty_state(search: &SearchUi, empty: bool) {
    let Some(stack) = search.stack.upgrade() else {
        return;
    };

    if empty {
        if let Some(page) = search.empty.upgrade() {
            stack.set_visible_child(&page);
        }
    } else if let Some(scroll) = search.scroll.upgrade() {
        stack.set_visible_child(&scroll);
    }
}

pub fn refresh_search(ui: &Ui) {
    let search = ui.search();

    if !search.is_built() {
        return;
    }

    search.sort.sync(ui);

    let (apps, indices, total) = {
        let state = ui.state.borrow();

        if !state.loaded {
            if let Some(count) = search.count.upgrade() {
                count.set_label("Loading applications…");
            }
            return;
        }

        let Some(view) = state.view.as_ref() else {
            return;
        };

        (
            view.apps.clone(),
            view.search_indices.clone(),
            view.search_total,
        )
    };

    if let Some(count) = search.count.upgrade() {
        count.set_label(&format!("{total} application(s) found"));
    }

    let items = indices
        .iter()
        .copied()
        .map(|index| SearchItem::App {
            apps: apps.clone(),
            index,
        })
        .collect();

    replace_items(&search.store, items);
    sync_empty_state(&search, indices.is_empty());
}

pub fn refresh_search_if_visible(ui: &Ui) {
    let search = ui.search();

    if search.is_built() && search.page().is_some_and(|page| page.is_mapped()) {
        refresh_search(ui);
    }
}
