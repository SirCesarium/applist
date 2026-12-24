use applist_core::desktop::DesktopEntry;

#[must_use]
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

/// Renders package-manager install timestamps as `Dec 20, 2026 · 19:48`.
#[must_use]
pub fn format_install_date(raw: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    let tokens: Vec<&str> = raw.split_whitespace().collect();
    let Some(month) = tokens.iter().find_map(|token| {
        MONTHS
            .iter()
            .find(|name| name.eq_ignore_ascii_case(token))
            .copied()
    }) else {
        return raw.to_string();
    };

    let Some(time_index) = tokens.iter().position(|token| token.contains(':')) else {
        return raw.to_string();
    };
    let time_parts: Vec<&str> = tokens[time_index].split(':').collect();
    let Some(hour) = time_parts.first().and_then(|v| v.parse::<u32>().ok()) else {
        return raw.to_string();
    };
    let Some(minute) = time_parts.get(1).and_then(|v| v.parse::<u32>().ok()) else {
        return raw.to_string();
    };
    let meridiem = tokens
        .get(time_index + 1)
        .filter(|token| token.eq_ignore_ascii_case("AM") || token.eq_ignore_ascii_case("PM"))
        .copied();
    let hour = match meridiem {
        Some(mark) if mark.eq_ignore_ascii_case("PM") && hour < 12 => hour + 12,
        Some(mark) if mark.eq_ignore_ascii_case("AM") && hour == 12 => 0,
        _ => hour,
    };

    let year = tokens.iter().find_map(|token| {
        (token.len() == 4)
            .then(|| token.parse::<u32>().ok())
            .flatten()
    });
    let day = tokens.iter().find_map(|token| {
        if token.len() > 2 {
            return None;
        }

        let value = token.parse::<u32>().ok()?;
        (1..=31).contains(&value).then_some(value)
    });
    let (Some(year), Some(day)) = (year, day) else {
        return raw.to_string();
    };

    format!("{month} {day}, {year} · {hour:02}:{minute:02}")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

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

    #[test]
    fn formats_pacman_install_dates() {
        assert_eq!(
            format_install_date("Sun Dec 20 19:48:09 2026"),
            "Dec 20, 2026 · 19:48"
        );
    }

    #[test]
    fn formats_rpm_install_dates() {
        assert_eq!(
            format_install_date("Sat 20 Dec 2026 07:12:34 PM CET"),
            "Dec 20, 2026 · 19:12"
        );
    }

    #[test]
    fn keeps_unknown_dates_unchanged() {
        assert_eq!(
            format_install_date("2026-12-20T19:48:09Z"),
            "2026-12-20T19:48:09Z"
        );
    }
}
