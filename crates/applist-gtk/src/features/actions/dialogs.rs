use std::cell::RefCell;
use std::thread::spawn;

use adw::prelude::*;
use adw::{ActionRow, AlertDialog, ExpanderRow, ResponseAppearance, Toast};
use applist_core::desktop::{
    DesktopEntry, ElevationPolicy, UninstallPlan, execute_uninstall, remove_overrides_for,
};

use crate::app::{Msg, Ui};
use crate::widgets::app_display_name;

pub fn show_uninstall_dialog(ui: &Ui, app: DesktopEntry, plan: UninstallPlan, command: String) {
    let name = app_display_name(&app);
    let dialog = AlertDialog::builder()
        .heading(format!("Uninstall {name}?"))
        .body(format!("This removes {} from your system.", name))
        .build();

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(6)
        .build();

    let source_row = ActionRow::builder()
        .use_markup(false)
        .title("Installed via")
        .subtitle(app.source.install_summary(app.package_name.as_deref()))
        .build();
    list.append(&source_row);

    let removes_row = ActionRow::builder()
        .use_markup(false)
        .title("What gets removed")
        .subtitle(&plan.removes)
        .build();
    list.append(&removes_row);

    if plan.affected.len() > 1 {
        let affected_row = ActionRow::builder()
            .use_markup(false)
            .title("Desktop entries affected")
            .subtitle(plan.affected.join(", "))
            .build();
        list.append(&affected_row);
    }

    let command_row = ActionRow::builder()
        .use_markup(false)
        .title("Command")
        .subtitle(&command)
        .subtitle_selectable(true)
        .build();
    let command_expander = ExpanderRow::builder()
        .title("Show command")
        .subtitle("If you want to run it yourself")
        .build();
    command_expander.add_row(&command_row);
    list.append(&command_expander);

    dialog.set_extra_child(Some(&list));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("uninstall", "Uninstall");
    dialog.set_response_appearance("uninstall", ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let ui_response = ui.clone();
    let plan_for_run = plan.clone();

    dialog.connect_response(None, move |_, response| {
        if response != "uninstall" {
            return;
        }

        let tx = ui_response.tx.clone();
        let plan = plan_for_run.clone();
        let package = plan.package.clone();
        let affected = plan.affected.clone();

        spawn(move || {
            let message = match execute_uninstall(&plan, ElevationPolicy::gui()) {
                Ok(_) => {
                    let failures: Vec<String> = remove_overrides_for(&affected)
                        .into_iter()
                        .filter_map(|(id, result)| {
                            result.err().map(|error| format!("{id}: {error}"))
                        })
                        .collect();

                    if failures.is_empty() {
                        format!("Uninstalled {package}.")
                    } else {
                        format!(
                            "Uninstalled {package}, but could not remove overrides: {}",
                            failures.join("; ")
                        )
                    }
                }
                Err(error) => format!("Uninstall failed: {error}"),
            };

            let _ = tx.send_blocking(Msg::ActionDone {
                message,
                reload: true,
            });
        });
    });

    if let Some(window) = ui.window.upgrade() {
        dialog.present(Some(&window));
    }
}

pub fn ask_confirmation(
    ui: &Ui,
    heading: &str,
    body: &str,
    accept_label: &str,
    destructive: bool,
    on_accept: impl FnOnce() + 'static,
) {
    ask_confirmation_with_extra(
        ui,
        heading,
        body,
        accept_label,
        destructive,
        None,
        on_accept,
    );
}

pub fn ask_confirmation_with_extra(
    ui: &Ui,
    heading: &str,
    body: &str,
    accept_label: &str,
    destructive: bool,
    extra: Option<gtk::Widget>,
    on_accept: impl FnOnce() + 'static,
) {
    let dialog = AlertDialog::builder().heading(heading).body(body).build();

    if let Some(extra) = extra {
        dialog.set_extra_child(Some(&extra));
    }

    dialog.add_response("cancel", "Cancel");
    dialog.add_response("accept", accept_label);

    if destructive {
        dialog.set_response_appearance("accept", ResponseAppearance::Destructive);
    } else {
        dialog.set_response_appearance("accept", ResponseAppearance::Suggested);
    }

    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let on_accept = RefCell::new(Some(on_accept));
    dialog.connect_response(None, move |_, response| {
        if response == "accept" {
            if let Some(on_accept) = on_accept.borrow_mut().take() {
                on_accept();
            }
        }
    });

    if let Some(window) = ui.window.upgrade() {
        dialog.present(Some(&window));
    }
}

pub fn toast(ui: &Ui, message: &str) {
    if let Some(overlay) = ui.toast.upgrade() {
        overlay.add_toast(Toast::new(message));
    }
}
