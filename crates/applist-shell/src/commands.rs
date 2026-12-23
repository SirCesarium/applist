use applist_core::desktop::{AppFilter, AppSort, SortKey};

use crate::state::{Scope, State};

/// Updates a scope's own sort key, returning whether the state changed.
pub fn set_sort_key(state: &mut State, scope: Scope, key: SortKey) -> bool {
    if state.follows_other_sort(scope) {
        return false;
    }

    let current = state.own_sort(scope);
    let descending = if current.key == key {
        current.descending
    } else {
        key == SortKey::Size
    };
    let next = AppSort::new(key, descending);

    if current == next {
        return false;
    }

    state.set_own_sort(scope, next);
    true
}

/// Updates a scope's own sort direction, returning whether the state changed.
pub fn set_sort_direction(state: &mut State, scope: Scope, descending: bool) -> bool {
    if state.follows_other_sort(scope) {
        return false;
    }

    let current = state.own_sort(scope);

    if current.descending == descending {
        return false;
    }

    state.set_own_sort(scope, AppSort::new(current.key, descending));
    true
}

/// Whether Overview currently mirrors Applications' sort and filters.
pub fn overview_follows_applications(state: &State) -> bool {
    state.follows_other_sort(Scope::Overview) && state.follows_other_filter(Scope::Overview)
}

/// Switches Applications to a quick filter while preserving its own sort.
pub fn apply_quick_filter(state: &mut State, filter: AppFilter) {
    let sort = state.own_sort(Scope::Applications);

    state.set_follow_filter(Scope::Applications, false);
    *state.own_filter_mut(Scope::Applications) = filter;
    state
        .own_filter_mut(Scope::Applications)
        .set_sort(Some(sort));
    state.set_own_filters_enabled(Scope::Applications, true);
}
