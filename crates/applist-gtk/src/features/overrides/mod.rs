use std::sync::Arc;

use adw::prelude::*;
use applist_core::desktop::AppOverride;
use gtk::gio;
use gtk::glib::{BoxedAnyObject, WeakRef};
use gtk::{Builder, ListView, NoSelection};

use crate::app::Ui;
use crate::widgets::{
    boxed_factory, message_row, override_row, replace_items, skeleton_list_row, template_object,
};

#[derive(Clone)]
enum OverrideItem {
    Override {
        overrides: Arc<Vec<AppOverride>>,
        index: usize,
    },
    Skeleton,
    Empty,
}

#[derive(Clone)]
pub struct OverridesUi {
    pub list: WeakRef<ListView>,
    pub store: gio::ListStore,
}

impl OverridesUi {
    pub fn placeholder() -> Self {
        Self {
            list: WeakRef::new(),
            store: gio::ListStore::new::<BoxedAnyObject>(),
        }
    }

    pub fn is_built(&self) -> bool {
        self.list.upgrade().is_some()
    }

    pub fn from_builder(builder: &Builder) -> Self {
        let list: ListView = template_object(builder, "overrides_list");
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let selection = NoSelection::new(Some(store.clone()));

        list.set_model(Some(&selection));

        Self {
            list: list.downgrade(),
            store,
        }
    }
}

pub fn connect_overrides(ui: &Ui) {
    let Some(list) = ui.overrides().list.upgrade() else {
        return;
    };
    let ui_bind = ui.clone();
    let factory = boxed_factory::<OverrideItem, _>(move |item| match item {
        OverrideItem::Override { overrides, index } => override_row(&ui_bind, &overrides[*index]),
        OverrideItem::Skeleton => skeleton_list_row(),
        OverrideItem::Empty => message_row("No desktop file overrides."),
    });

    list.set_factory(Some(&factory));
}

pub fn show_loading(ui: &Ui) {
    let overrides = ui.overrides();

    if !overrides.is_built() {
        return;
    }

    replace_items(
        &overrides.store,
        (0..4).map(|_| OverrideItem::Skeleton).collect(),
    );
}

pub fn refresh_overrides(ui: &Ui) {
    let overrides_ui = ui.overrides();

    if !overrides_ui.is_built() {
        return;
    }

    let overrides = {
        let state = ui.state.borrow();

        if !state.loaded {
            return;
        }

        state.overrides.clone()
    };

    let items = if overrides.is_empty() {
        vec![OverrideItem::Empty]
    } else {
        (0..overrides.len())
            .map(|index| OverrideItem::Override {
                overrides: overrides.clone(),
                index,
            })
            .collect()
    };

    replace_items(&overrides_ui.store, items);
}
