use applist_core::desktop::{
    AppMetadata, DesktopEntry, MenuHide, kind_description, menu_hide_reason,
};

use crate::format::format_install_date;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailValue {
    Text(String),
    Website(String),
    InstallDate { raw: String, formatted: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailField {
    pub title: &'static str,
    pub value: DetailValue,
}

/// Builds the presentation fields shown in the details page.
pub fn collect_detail_fields(
    app: &DesktopEntry,
    desktops: &[String],
    metadata: &AppMetadata,
) -> Vec<DetailField> {
    let mut fields = Vec::new();

    if let Some(comment) = app
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        fields.push(text_field("Description", comment));
    }

    if let Some(version) = metadata.version.as_deref() {
        fields.push(text_field("Version", version));
    }

    if let Some(size) = metadata.size_label() {
        fields.push(text_field("Size on disk", size));
    }

    if let Some(license) = metadata.license.as_deref() {
        fields.push(text_field("License", license));
    }

    if let Some(homepage) = metadata.homepage.as_deref() {
        fields.push(DetailField {
            title: "Website",
            value: DetailValue::Website(homepage.to_string()),
        });
    }

    if !app.categories.is_empty() {
        fields.push(text_field("Categories", app.categories.join(", ")));
    }

    if let Some(installed) = metadata.install_date.as_deref() {
        fields.push(DetailField {
            title: "Installed on",
            value: DetailValue::InstallDate {
                raw: installed.to_string(),
                formatted: format_install_date(installed),
            },
        });
    }

    fields.push(text_field(
        "Installed via",
        app.source.install_summary(app.package_name.as_deref()),
    ));
    fields.push(text_field("App type", kind_description(&app.kind)));

    if !app.overrides.is_empty() {
        fields.push(text_field(
            "Custom changes",
            "Local changes override the original desktop file.",
        ));
    }

    let reason = menu_hide_reason(app, desktops);

    fields.push(text_field(
        "Shown in app menu",
        menu_visibility_text(reason.is_some(), reason),
    ));

    fields
}

/// Describes whether and why an entry is excluded from the app menu.
#[must_use]
pub fn menu_visibility_text(hidden: bool, reason: Option<MenuHide>) -> String {
    if !hidden {
        return "Shown".to_string();
    }

    match reason {
        Some(MenuHide::Hidden) => "Hidden from the app menu".to_string(),
        Some(MenuHide::NoDisplay) => "Configured not to appear in menus".to_string(),
        Some(MenuHide::NotShowIn) => "Excluded from this desktop environment".to_string(),
        Some(MenuHide::OnlyShowIn) => "Only shown in another desktop environment".to_string(),
        Some(MenuHide::MissingTryExec) => "Program not installed or not runnable".to_string(),
        None => "Shown".to_string(),
    }
}

fn text_field(title: &'static str, value: impl Into<String>) -> DetailField {
    DetailField {
        title,
        value: DetailValue::Text(value.into()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::PathBuf;

    use applist_core::desktop::Source;

    use super::*;

    fn entry() -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from("/tmp/org.example.Editor.desktop"),
            id: "org.example.Editor".to_string(),
            name: Some("Editor".to_string()),
            generic_name: None,
            comment: None,
            categories: Vec::new(),
            keywords: Vec::new(),
            is_hidden: false,
            no_display: false,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            icon: None,
            exec: None,
            try_exec: None,
            source: Source::Local,
            package_name: None,
            kind: "native".to_string(),
            overrides: Vec::new(),
        }
    }

    fn field<'a>(fields: &'a [DetailField], title: &str) -> Option<&'a DetailField> {
        fields.iter().find(|field| field.title == title)
    }

    #[test]
    fn detail_fields_include_metadata_and_install_date() {
        let mut app = entry();
        app.comment = Some("  Text editor  ".to_string());
        app.categories = vec!["Development".to_string(), "Utility".to_string()];
        let metadata = AppMetadata {
            version: Some("1.2.3".to_string()),
            size_bytes: Some(1024),
            license: Some("MIT".to_string()),
            homepage: Some("https://example.test".to_string()),
            install_date: Some("Sun Dec 20 19:48:09 2026".to_string()),
        };

        let fields = collect_detail_fields(&app, &[], &metadata);

        assert_eq!(
            field(&fields, "Description").map(|field| &field.value),
            Some(&DetailValue::Text("Text editor".to_string()))
        );
        assert_eq!(
            field(&fields, "Size on disk").map(|field| &field.value),
            Some(&DetailValue::Text("1.0 KiB".to_string()))
        );
        assert_eq!(
            field(&fields, "Website").map(|field| &field.value),
            Some(&DetailValue::Website("https://example.test".to_string()))
        );
        assert_eq!(
            field(&fields, "Categories").map(|field| &field.value),
            Some(&DetailValue::Text("Development, Utility".to_string()))
        );
        assert_eq!(
            field(&fields, "Installed on").map(|field| &field.value),
            Some(&DetailValue::InstallDate {
                raw: "Sun Dec 20 19:48:09 2026".to_string(),
                formatted: "Dec 20, 2026 · 19:48".to_string(),
            })
        );
        assert_eq!(
            field(&fields, "App type").map(|field| &field.value),
            Some(&DetailValue::Text("System application".to_string()))
        );
    }

    #[test]
    fn detail_fields_report_menu_visibility() {
        let mut app = entry();
        app.no_display = true;

        let fields = collect_detail_fields(&app, &[], &AppMetadata::default());

        assert_eq!(
            field(&fields, "Shown in app menu").map(|field| &field.value),
            Some(&DetailValue::Text(
                "Configured not to appear in menus".to_string()
            ))
        );
    }

    #[test]
    fn visibility_text_covers_menu_reasons() {
        assert_eq!(menu_visibility_text(false, None), "Shown");
        assert_eq!(
            menu_visibility_text(true, Some(MenuHide::Hidden)),
            "Hidden from the app menu"
        );
        assert_eq!(
            menu_visibility_text(true, Some(MenuHide::NotShowIn)),
            "Excluded from this desktop environment"
        );
        assert_eq!(
            menu_visibility_text(true, Some(MenuHide::OnlyShowIn)),
            "Only shown in another desktop environment"
        );
        assert_eq!(
            menu_visibility_text(true, Some(MenuHide::MissingTryExec)),
            "Program not installed or not runnable"
        );
    }
}
