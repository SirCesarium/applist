use applist_core::desktop::{AppFilter, AppSort, FacetKind, SortKey};

use crate::state::{Scope, State, default_filter};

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
#[must_use]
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

/// Enables or disables a scope's own filters, returning whether state changed.
pub fn set_filters_enabled(state: &mut State, scope: Scope, enabled: bool) -> bool {
    if state.follows_other_filter(scope) || state.own_filters_enabled(scope) == enabled {
        return false;
    }

    state.set_own_filters_enabled(scope, enabled);
    true
}

/// Adds or removes one facet value in a scope's own filter.
pub fn set_facet_value(
    state: &mut State,
    scope: Scope,
    kind: FacetKind,
    value: &str,
    selected: bool,
) -> bool {
    if state.follows_other_filter(scope) {
        return false;
    }

    let mut values: Vec<String> = state
        .own_filter(scope)
        .selections(kind)
        .iter()
        .filter(|existing| !existing.eq_ignore_ascii_case(value))
        .cloned()
        .collect();

    if selected {
        values.push(value.to_string());
    }

    let filter = state.own_filter_mut(scope);

    if values.is_empty() {
        filter.clear(kind);
    } else {
        filter.select(kind, values);
    }

    true
}

/// Resets a scope to the default filter while preserving its sort and
/// detaching it from any shared filter.
pub fn reset_scope_filter(state: &mut State, scope: Scope) {
    let sort = state.own_sort(scope);

    state.set_follow_filter(scope, false);

    let mut filter = default_filter();
    filter.set_sort(Some(sort));
    *state.own_filter_mut(scope) = filter;
    state.set_own_filters_enabled(scope, true);
}

/// Links or unlinks a scope's sort and filters together.
pub fn set_scope_follow(state: &mut State, scope: Scope, follow: bool) -> bool {
    let following = state.follows_other_sort(scope) && state.follows_other_filter(scope);

    if following == follow {
        return false;
    }

    state.set_follow_sort(scope, follow);
    state.set_follow_filter(scope, follow);
    true
}

pub fn set_show_overrides(state: &mut State, show: bool) -> bool {
    if state.show_overrides == show {
        return false;
    }

    state.show_overrides = show;
    true
}

pub fn set_show_problems(state: &mut State, show: bool) -> bool {
    if state.show_problems == show {
        return false;
    }

    state.show_problems = show;
    true
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use super::*;

    #[test]
    fn facet_updates_are_case_insensitive_and_clear_empty_facets() {
        let mut state = State::test_default();

        assert!(set_facet_value(
            &mut state,
            Scope::Applications,
            FacetKind::Health,
            "error",
            true
        ));
        assert_eq!(
            state
                .own_filter(Scope::Applications)
                .selections(FacetKind::Health),
            ["error"]
        );

        assert!(set_facet_value(
            &mut state,
            Scope::Applications,
            FacetKind::Health,
            "ERROR",
            false
        ));
        assert_eq!(
            state
                .own_filter(Scope::Applications)
                .selections(FacetKind::Health)
                .len(),
            0
        );
    }

    #[test]
    fn facet_updates_are_ignored_while_following() {
        let mut state = State::test_default();
        state.set_follow_filter(Scope::Applications, true);

        assert!(!set_facet_value(
            &mut state,
            Scope::Applications,
            FacetKind::Health,
            "error",
            true
        ));
        assert!(!set_filters_enabled(&mut state, Scope::Applications, false));
    }

    #[test]
    fn reset_restores_default_filters_and_preserves_sort() {
        let mut state = State::test_default();
        let sort = AppSort::new(SortKey::Size, true);
        state.set_own_sort(Scope::Applications, sort);
        set_facet_value(
            &mut state,
            Scope::Applications,
            FacetKind::Health,
            "error",
            true,
        );
        state.set_follow_filter(Scope::Applications, true);
        state.set_own_filters_enabled(Scope::Applications, false);

        reset_scope_filter(&mut state, Scope::Applications);

        assert_eq!(state.own_sort(Scope::Applications), sort);
        assert_eq!(
            state
                .own_filter(Scope::Applications)
                .selections(FacetKind::Status),
            ["visible"]
        );
        assert_eq!(
            state
                .own_filter(Scope::Applications)
                .selections(FacetKind::Health)
                .len(),
            0
        );
        assert!(!state.follows_other_filter(Scope::Applications));
        assert!(state.own_filters_enabled(Scope::Applications));
    }

    #[test]
    fn scope_follow_links_and_unlinks_sort_and_filters() {
        let mut state = State::test_default();

        assert!(overview_follows_applications(&state));
        assert!(!set_scope_follow(&mut state, Scope::Overview, true));

        assert!(set_scope_follow(&mut state, Scope::Overview, false));
        assert!(!overview_follows_applications(&state));
        assert!(!state.follows_other_sort(Scope::Overview));
        assert!(!state.follows_other_filter(Scope::Overview));

        assert!(set_scope_follow(&mut state, Scope::Overview, true));
        assert!(overview_follows_applications(&state));
    }

    #[test]
    fn visibility_setters_only_report_real_changes() {
        let mut state = State::test_default();

        assert!(set_show_overrides(&mut state, true));
        assert!(state.show_overrides);
        assert!(!set_show_overrides(&mut state, true));

        assert!(set_show_problems(&mut state, true));
        assert!(state.show_problems);
        assert!(!set_show_problems(&mut state, true));
    }
}
