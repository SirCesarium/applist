use applist_core::desktop::DesktopEntry;

pub fn app_display_name(app: &DesktopEntry) -> String {
    app.name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Unnamed")
        .to_string()
}

pub fn app_card_subtitle(app: &DesktopEntry) -> String {
    app.comment
        .as_deref()
        .map(str::trim)
        .filter(|comment| !comment.is_empty())
        .unwrap_or(&app.id)
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use applist_core::desktop::Source;

    use super::*;

    fn entry(id: &str) -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from(format!("/tmp/{id}.desktop")),
            id: id.to_string(),
            name: None,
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
            kind: String::new(),
            overrides: Vec::new(),
        }
    }

    #[test]
    fn display_name_falls_back_when_blank() {
        let mut app = entry("org.example.App");
        app.name = Some("   ".to_string());

        assert_eq!(app_display_name(&app), "Unnamed");
    }

    #[test]
    fn subtitle_falls_back_to_id() {
        let app = entry("org.example.App");

        assert_eq!(app_card_subtitle(&app), "org.example.App");
    }
}
