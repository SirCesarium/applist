mod dialogs;

use applist_core::desktop::DesktopEntry;
use applist_shell::actions;

use crate::app::Ui;
use crate::widgets::app_display_name;

pub use dialogs::{ask_confirmation, ask_confirmation_with_extra, show_uninstall_dialog, toast};

pub fn begin_uninstall(ui: &Ui, app: &DesktopEntry) {
    let apps = ui.state.borrow().apps.clone();

    toast(
        ui,
        &format!("Preparing uninstall for {}…", app_display_name(app)),
    );

    actions::spawn_uninstall(ui.tx.clone(), app.clone(), apps);
}

pub fn launch_app(ui: &Ui, app: &DesktopEntry, action: Option<String>) {
    actions::spawn_launch(ui.tx.clone(), app.clone(), action);
}

pub fn toggle_visibility(ui: &Ui, app: &DesktopEntry) {
    let desktops = ui.state.borrow().desktops.clone();

    actions::spawn_toggle_visibility(ui.tx.clone(), app.clone(), desktops);
}
