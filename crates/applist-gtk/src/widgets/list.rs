use gtk::gio;
use gtk::glib::BoxedAnyObject;
use gtk::prelude::*;
use gtk::{ListItem, SignalListItemFactory};

/// Replaces every item in a boxed `ListStore` with a single splice.
pub(crate) fn replace_items<T: 'static>(store: &gio::ListStore, items: Vec<T>) {
    let objects: Vec<BoxedAnyObject> = items.into_iter().map(BoxedAnyObject::new).collect();

    store.splice(0, store.n_items(), &objects);
}

/// Builds a list factory that renders each boxed item with `build`.
pub(crate) fn boxed_factory<T, F>(build: F) -> SignalListItemFactory
where
    T: 'static,
    F: Fn(&T) -> gtk::Widget + 'static,
{
    let factory = SignalListItemFactory::new();

    factory.connect_bind(move |_, object| {
        let Some(list_item) = object.downcast_ref::<ListItem>() else {
            return;
        };
        let Some(item) = list_item.item().and_downcast::<BoxedAnyObject>() else {
            return;
        };
        let data = item.borrow::<T>();
        let child = build(&data);

        drop(data);
        list_item.set_child(Some(&child));
    });

    factory.connect_unbind(|_, object| {
        if let Some(list_item) = object.downcast_ref::<ListItem>() {
            list_item.set_child(None::<&gtk::Widget>);
        }
    });

    factory
}
