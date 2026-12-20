mod dialogs;

use std::thread::spawn;

use applist_core::desktop::{
    DesktopEntry, ElevationPolicy, LaunchRequest, Visibility, VisibilityAction, execute_launch,
    menu_hide_reason, plan_launch_with, plan_uninstall, resolve_command, resolve_launch,
    set_visibility,
};

use crate::app::{Msg, Ui};
use crate::widgets::app_display_name;

pub use dialogs::{ask_confirmation, ask_confirmation_with_extra, show_uninstall_dialog, toast};

pub fn begin_uninstall(ui: &Ui, app: &DesktopEntry) {
    let ui = ui.clone();
    let app = app.clone();
    let apps = ui.state.borrow().apps.clone();
    let tx = ui.tx.clone();

    toast(
        &ui,
        &format!("Preparing uninstall for {}…", app_display_name(&app)),
    );

    spawn(move || {
        let result = plan_uninstall(&app, &apps, false)
            .map_err(|error| error.to_string())
            .and_then(|plan| {
                resolve_command(&plan, ElevationPolicy::gui())
                    .map(|command| (plan, command.command_line()))
                    .map_err(|error| error.to_string())
            });

        let message = match result {
            Ok((plan, command)) => Msg::UninstallReady {
                app: app.clone(),
                plan,
                command,
            },
            Err(error) => Msg::ActionDone {
                message: format!("Could not plan uninstall: {error}"),
                reload: false,
            },
        };

        let _ = tx.send_blocking(message);
    });
}

pub fn launch_app(ui: &Ui, app: &DesktopEntry, action: Option<String>) {
    let tx = ui.tx.clone();
    let app = app.clone();
    let name = app_display_name(&app);

    spawn(move || {
        let request = LaunchRequest {
            action,
            uris: Vec::new(),
        };
        let result = plan_launch_with(&app, &request)
            .and_then(|plan| resolve_launch(&plan))
            .and_then(|command| execute_launch(&command));

        let message = match result {
            Ok(()) => format!("Launched {name}."),
            Err(error) => format!("Could not launch {name}: {error}"),
        };

        let _ = tx.send_blocking(Msg::ActionDone {
            message,
            reload: false,
        });
    });
}

pub fn toggle_visibility(ui: &Ui, app: &DesktopEntry) {
    let tx = ui.tx.clone();
    let app = app.clone();
    let desktops = ui.state.borrow().desktops.clone();

    spawn(move || {
        let hidden = menu_hide_reason(&app, &desktops).is_some();
        let desired = if hidden {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        let verb = if hidden { "Shown" } else { "Hidden" };
        let name = app_display_name(&app);

        match set_visibility(&app, desired) {
            Ok(outcome) => {
                let action = match outcome.action {
                    VisibilityAction::NoChange => "already set".to_string(),
                    VisibilityAction::EditedInPlace => "edited in place".to_string(),
                    VisibilityAction::OverrideCreated => "override created".to_string(),
                    VisibilityAction::OverrideEdited => "override edited".to_string(),
                    VisibilityAction::OverrideRemoved => "override removed".to_string(),
                };
                let message = format!("{verb} {name} ({action}).");

                let _ = tx.send_blocking(Msg::VisibilityChanged {
                    app_id: app.id.clone(),
                    hidden: outcome.visibility == Visibility::Hidden,
                    message,
                });
            }
            Err(error) => {
                let _ = tx.send_blocking(Msg::ActionDone {
                    message: format!("Could not change visibility: {error}"),
                    reload: false,
                });
            }
        }
    });
}
