use std::sync::Arc;
use std::time::Duration;

use adw::NavigationPage;
use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::gio;
use gtk::glib::{BoxedAnyObject, WeakRef, timeout_add_local_once};
use gtk::{Builder, Label, ListView, NoSelection, SearchEntry, ToggleButton};

use crate::app::{Ui, request_search};
use crate::widgets::{boxed_factory, message_row, replace_items, search_row, skeleton_search_row};

#[derive(Clone)]
enum SearchItem {
    App {
        apps: Arc<Vec<DesktopEntry>>,
        index: usize,
    },
    Skeleton,
    Empty,
}

#[derive(Clone)]
pub struct SearchUi {
    pub page: WeakRef<NavigationPage>,
    pub entry: WeakRef<SearchEntry>,
    pub results: WeakRef<ListView>,
    pub count: WeakRef<Label>,
    pub filter: WeakRef<ToggleButton>,
    pub filter_toggle: WeakRef<ToggleButton>,
    pub store: gio::ListStore,
}

impl SearchUi {
    pub fn placeholder() -> Self {
        let store = gio::ListStore::new::<BoxedAnyObject>();

        Self {
            page: WeakRef::new(),
            entry: WeakRef::new(),
            results: WeakRef::new(),
            count: WeakRef::new(),
            filter: WeakRef::new(),
            filter_toggle: WeakRef::new(),
            store,
        }
    }

    pub fn is_built(&self) -> bool {
        self.page.upgrade().is_some()
    }

    pub fn from_builder(builder: &Builder) -> Self {
        let page: NavigationPage = builder.object("search_page").unwrap();
        let entry: SearchEntry = builder.object("search_entry").unwrap();
        let results: ListView = builder.object("search_results").unwrap();
        let count: Label = builder.object("search_count").unwrap();
        let filter: ToggleButton = builder.object("search_filter").unwrap();
        let filter_toggle: ToggleButton = builder.object("search_filter_toggle").unwrap();
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let selection = NoSelection::new(Some(store.clone()));

        results.set_model(Some(&selection));

        Self {
            page: page.downgrade(),
            entry: entry.downgrade(),
            results: results.downgrade(),
            count: count.downgrade(),
            filter: filter.downgrade(),
            filter_toggle: filter_toggle.downgrade(),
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
        SearchItem::Empty => message_row("No results found."),
    });

    list.set_factory(Some(&factory));
}

pub fn connect_search(ui: &Ui) {
    install_factory(ui);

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
}

pub fn refresh_search(ui: &Ui) {
    let search = ui.search();

    if !search.is_built() {
        return;
    }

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

    let items = if indices.is_empty() {
        vec![SearchItem::Empty]
    } else {
        indices
            .iter()
            .copied()
            .map(|index| SearchItem::App {
                apps: apps.clone(),
                index,
            })
            .collect()
    };

    replace_items(&search.store, items);
}

pub fn refresh_search_if_visible(ui: &Ui) {
    let search = ui.search();

    if search.is_built() && search.page.upgrade().is_some_and(|page| page.is_mapped()) {
        refresh_search(ui);
    }
}
