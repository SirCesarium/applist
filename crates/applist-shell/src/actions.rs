use std::sync::Arc;
use std::thread::spawn;

use applist_core::desktop::{
    AppOverride, DesktopEntry, DoctorReport, ElevationPolicy, FixOutcome, LaunchRequest,
    OverrideRemoval, UninstallPlan, Visibility, VisibilityAction, apply_fixes, execute_launch,
    execute_uninstall, menu_hide_reason, plan_launch_with, plan_uninstall, remove_override,
    remove_overrides_for, resolve_command, resolve_launch, set_visibility,
};
use async_channel::Sender;

use crate::format::app_display_name;
use crate::state::Msg;

/// Plans an uninstall in the background and reports the resulting dialog inputs.
pub fn spawn_uninstall(tx: Sender<Msg>, app: DesktopEntry, apps: Arc<Vec<DesktopEntry>>) {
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
                app: Box::new(app),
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

/// Launches an application or one of its desktop actions in the background.
pub fn spawn_launch(tx: Sender<Msg>, app: DesktopEntry, action: Option<String>) {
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

/// Toggles an application's menu visibility in the background.
pub fn spawn_toggle_visibility(tx: Sender<Msg>, app: DesktopEntry, desktops: Vec<String>) {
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

/// Executes an uninstall plan and removes its desktop entry overrides.
pub fn spawn_execute_uninstall(tx: Sender<Msg>, plan: UninstallPlan) {
    let package = plan.package.clone();
    let affected = plan.affected.clone();

    spawn(move || {
        let message = match execute_uninstall(&plan, ElevationPolicy::gui()) {
            Ok(_) => {
                let failures: Vec<String> = remove_overrides_for(&affected)
                    .into_iter()
                    .filter_map(|(id, result)| result.err().map(|error| format!("{id}: {error}")))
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
}

/// Applies safe doctor fixes and reports the outcome summary.
pub fn spawn_doctor_fix(tx: Sender<Msg>, report: Arc<DoctorReport>) {
    spawn(move || {
        let outcomes = apply_fixes(&report);
        let failed = outcomes
            .iter()
            .filter(|outcome| outcome.result.is_err())
            .count();
        let message = summarize_fixes(&outcomes, failed);

        let _ = tx.send_blocking(Msg::DoctorFixed { message });
    });
}

fn summarize_fixes(outcomes: &[FixOutcome], failed: usize) -> String {
    if failed == 0 {
        format!("Applied {} autofix(es).", outcomes.len())
    } else {
        format!(
            "Applied {} autofix(es); {failed} failed.",
            outcomes.len() - failed
        )
    }
}

/// Removes an applist-managed override and reports the restored state.
pub fn spawn_remove_override(tx: Sender<Msg>, entry: AppOverride) {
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
