use std::thread::spawn;

use crate::app::{Msg, Ui};
use crate::features::actions::ask_confirmation;
use crate::widgets::common::{app_image, label};
use crate::widgets::format::app_display_name;
use adw::prelude::*;
use applist_core::desktop::{AppOverride, OverrideRemoval, remove_override};
use gtk::{Align, Box, Button, Image, Orientation, Widget};

pub fn override_row(ui: &Ui, entry: &AppOverride) -> Widget {
    let container = Box::new(Orientation::Horizontal, 12);
    container.add_css_class("card");
    container.add_css_class("row-card");

    let app = {
        let state = ui.state.borrow();
        state
            .app_index
            .get(&entry.id)
            .and_then(|&index| state.apps.get(index))
            .cloned()
    };

    if let Some(app) = &app {
        container.append(&app_image(ui, app, 40));
    } else {
        let icon = Image::from_icon_name("application-x-executable-symbolic");
        icon.set_pixel_size(40);
        container.append(&icon);
    }

    let text = Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(Align::Center);

    let name = app
        .as_ref()
        .map(app_display_name)
        .unwrap_or_else(|| entry.id.clone());
    text.append(&label(&name, &["title-4"]));
    text.append(&label(
        &entry.path.display().to_string(),
        &["caption", "dim-label"],
    ));
    container.append(&text);

    let remove = Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("Remove override")
        .css_classes(["flat"])
        .valign(Align::Center)
        .build();
    let ui_remove = ui.clone();
    let entry = entry.clone();
    remove.connect_clicked(move |_| {
        let body = format!(
            "Remove the {} override for {} ({})?",
            entry.kind.as_str(),
            entry.id,
            entry.path.display()
        );
        let entry_for_remove = entry.clone();
        let ui_confirm = ui_remove.clone();
        ask_confirmation(
            &ui_remove,
            "Remove override?",
            &body,
            "Remove",
            true,
            move || {
                let tx = ui_confirm.tx.clone();
                let entry = entry_for_remove.clone();

                spawn(move || {
                    let message = match remove_override(&entry) {
                        Ok(removal) => format_removal(&entry.id, &removal),
                        Err(error) => format!("Could not remove {}: {error}", entry.id),
                    };

                    let _ = tx.send_blocking(Msg::ActionDone {
                        message,
                        reload: true,
                    });
                });
            },
        );
    });
    container.append(&remove);

    container.upcast()
}

fn format_removal(id: &str, removal: &OverrideRemoval) -> String {
    match removal {
        OverrideRemoval::DeletedOverride(path) => {
            format!("Removed override {id} ({})", path.display())
        }
        OverrideRemoval::RestoredInPlace { path, previous } => {
            format!(
                "Restored {id} ({path} edited in place; previous NoDisplay: {previous})",
                path = path.display()
            )
        }
    }
}
