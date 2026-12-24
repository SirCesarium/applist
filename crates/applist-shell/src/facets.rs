use applist_core::desktop::{AppFilter, FacetKind};

pub const UI_FACETS: [FacetKind; 3] = [FacetKind::Status, FacetKind::Type, FacetKind::Health];

/// Facets the panel must render: the always-visible ones plus any facet with an
/// active selection, so filters set from shortcuts can always be cleared.
#[must_use]
pub fn active_facet_kinds(filter: &AppFilter) -> Vec<FacetKind> {
    let mut kinds = UI_FACETS.to_vec();

    for kind in FacetKind::ALL {
        if !kinds.contains(&kind) && !filter.selections(kind).is_empty() {
            kinds.push(kind);
        }
    }

    kinds
}

#[must_use]
pub fn facet_title(kind: FacetKind) -> &'static str {
    match kind {
        FacetKind::Status => "Menu visibility",
        FacetKind::Type => "Type",
        FacetKind::Health => "Health",
        other => other.label(),
    }
}

#[must_use]
pub fn option_text(kind: FacetKind, value: &str, fallback: &str) -> String {
    let value_lower = value.trim().to_ascii_lowercase();

    let text = match (kind, value_lower.as_str()) {
        (FacetKind::Status, "visible") | (FacetKind::NoDisplay, "false") => "Shown in menu",
        (FacetKind::Status, "hidden") | (FacetKind::NoDisplay, "true") => "Hidden from menu",
        (FacetKind::Hidden, "false") => "Not marked Hidden",
        (FacetKind::Hidden, "true") => "Marked Hidden",
        (FacetKind::OnlyShowIn, "none") => "No restriction",
        (FacetKind::OnlyShowIn, "present") => "Restricted to desktops",
        (FacetKind::NotShowIn, "none") => "Not excluded",
        (FacetKind::NotShowIn, "present") => "Excluded from desktops",
        (FacetKind::TryExec, "unset") => "Not set",
        (FacetKind::TryExec, "present") => "Available",
        (FacetKind::TryExec, "missing") => "Missing",
        (FacetKind::Overrides, "none") => "No overrides",
        (FacetKind::Overrides, "present") => "Has overrides",
        (FacetKind::Health, "ok") => "Healthy",
        (FacetKind::Health, "warning") => "Warning",
        (FacetKind::Health, "error") => "Error",
        (FacetKind::Kind, "native") => "Native app",
        (FacetKind::Kind, "flatpak") => "Flatpak app",
        (FacetKind::Kind, "appimage") => "AppImage app",
        (FacetKind::Kind, "snap") => "Snap app",
        (FacetKind::Kind, "wine") => "Wine app",
        _ => fallback,
    };

    text.to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use super::*;

    #[test]
    fn active_facets_include_selected_extra_facets() {
        let filter = AppFilter::new().with_facet(FacetKind::Kind, ["flatpak"]);

        let kinds = active_facet_kinds(&filter);

        assert!(kinds.starts_with(&UI_FACETS));
        assert!(kinds.contains(&FacetKind::Kind));
    }

    #[test]
    fn option_text_falls_back_for_unknown_values() {
        assert_eq!(option_text(FacetKind::Type, "custom", "Custom"), "Custom");
    }
}
