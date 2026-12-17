use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use super::entry::DesktopEntry;
use super::locale::current_locale_candidates;

fn parse_bool(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("true")
}

fn unescape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();

    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }

        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }

    out
}

pub fn parse_desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);

    let (full_locale, lang_locale) = current_locale_candidates();

    let mut in_main_group = false;
    let mut entry_type: Option<String> = None;
    let mut no_display = false;
    let mut hidden = false;
    let mut icon: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut try_exec: Option<String> = None;

    let mut exact_name: Option<String> = None;
    let mut lang_name: Option<String> = None;
    let mut fallback_name: Option<String> = None;

    for line in reader.lines() {
        let Ok(line) = line else {
            continue;
        };

        let line = line.trim();

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            if in_main_group {
                break;
            }
            in_main_group = line == "[Desktop Entry]";
            continue;
        }

        if !in_main_group {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        let key = key.trim();
        let value = value.trim();

        if key == "Type" {
            entry_type = Some(value.to_string());
        } else if key == "NoDisplay" {
            no_display = parse_bool(value);
        } else if key == "Hidden" {
            hidden = parse_bool(value);
        } else if key == "Icon" {
            icon = Some(value.to_string());
        } else if key == "Exec" {
            exec = Some(value.to_string());
        } else if key == "TryExec" {
            try_exec = Some(unescape_value(value));
        } else if key == "Name" {
            fallback_name = Some(unescape_value(value));
        } else if let Some(rest) = key.strip_prefix("Name[").and_then(|s| s.strip_suffix(']')) {
            if full_locale.as_deref() == Some(rest) {
                exact_name = Some(unescape_value(value));
            } else if lang_locale.as_deref() == Some(rest) {
                lang_name = Some(unescape_value(value));
            }
        }
    }

    if entry_type.as_deref() != Some("Application") {
        return None;
    }

    let name = exact_name.or(lang_name).or(fallback_name);

    Some(DesktopEntry {
        path: path.to_path_buf(),
        name,
        is_hidden: no_display || hidden,
        icon,
        exec,
        try_exec,
        source: String::new(),
        package_name: None,
        kind: String::new(),
        overrides: Vec::new(),
    })
}
