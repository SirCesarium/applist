use std::time::Duration;

use applist_shell::preferences::{preferences_from_state, write_preferences};
use gtk::glib::timeout_add_local_once;

use super::Ui;

const SAVE_DELAY: Duration = Duration::from_millis(300);

/// Saves the current preferences after a short debounce.
pub(crate) fn save_soon(ui: &Ui) {
    let (generation, preferences) = {
        let mut state = ui.state.borrow_mut();

        state.preferences_generation = state.preferences_generation.wrapping_add(1);
        (state.preferences_generation, preferences_from_state(&state))
    };
    let ui_later = ui.clone();

    timeout_add_local_once(SAVE_DELAY, move || {
        let current = ui_later.state.borrow().preferences_generation;

        if current == generation {
            write_preferences(&preferences);
        }
    });
}
