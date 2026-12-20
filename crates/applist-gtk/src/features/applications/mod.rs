use std::sync::Arc;

use adw::prelude::*;
use applist_core::desktop::DesktopEntry;
use gtk::gio;
use gtk::glib::{BoxedAnyObject, WeakRef};
use gtk::{Builder, GridView, Label, NoSelection, ToggleButton};

use crate::app::Ui;
use crate::features::filters::refresh_filter_buttons;
use crate::widgets::{
    app_card, boxed_factory, empty_applications_card, replace_items, skeleton_app_card,
};

#[derive(Clone)]
enum ApplicationItem {
    App {
        apps: Arc<Vec<DesktopEntry>>,
        index: usize,
    },
    Skeleton,
    Empty,
}

#[derive(Clone)]
pub struct ApplicationsUi {
    pub grid: WeakRef<GridView>,
    pub subtitle: WeakRef<Label>,
    pub filter: WeakRef<ToggleButton>,
    pub filter_toggle: WeakRef<ToggleButton>,
    pub store: gio::ListStore,
}

impl ApplicationsUi {
    pub fn placeholder() -> Self {
        let store = gio::ListStore::new::<BoxedAnyObject>();

        Self {
            grid: WeakRef::new(),
            subtitle: WeakRef::new(),
            filter: WeakRef::new(),
            filter_toggle: WeakRef::new(),
            store,
        }
    }

    pub fn is_built(&self) -> bool {
        self.grid.upgrade().is_some()
    }

    pub fn from_builder(builder: &Builder) -> Self {
        let grid: GridView = builder.object("applications_grid").unwrap();
        let subtitle: Label = builder.object("applications_subtitle").unwrap();
        let filter: ToggleButton = builder.object("applications_filter").unwrap();
        let filter_toggle: ToggleButton = builder.object("applications_filter_toggle").unwrap();
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let selection = NoSelection::new(Some(store.clone()));

        grid.set_model(Some(&selection));

        Self {
            grid: grid.downgrade(),
            subtitle: subtitle.downgrade(),
            filter: filter.downgrade(),
            filter_toggle: filter_toggle.downgrade(),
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
        ApplicationItem::Empty => empty_applications_card(&ui_bind),
    });

    grid.set_factory(Some(&factory));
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

    let items = if indices.is_empty() {
        vec![ApplicationItem::Empty]
    } else {
        indices
            .iter()
            .copied()
            .map(|index| ApplicationItem::App {
                apps: apps.clone(),
                index,
            })
            .collect()
    };

    replace_items(&applications.store, items);
    refresh_filter_buttons(ui);
}
