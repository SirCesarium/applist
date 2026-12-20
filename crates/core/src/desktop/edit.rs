use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

pub(crate) const APPLIST_KEY: &str = "X-APPLIST";
pub(crate) const PREV_NODISPLAY_KEY: &str = "X-APPLIST-PREV-NODISPLAY";
pub(crate) const OVERRIDE_KEY: &str = "X-APPLIST-OVERRIDE";
const NODISPLAY_KEY: &str = "NoDisplay";

/// Errors produced while editing desktop entry files.
#[derive(Debug, Error)]
pub enum VisibilityError {
    #[error("cannot determine XDG data home")]
    DataHome,
    #[error("missing [Desktop Entry] section")]
    MissingSection,
    #[error("failed to read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to write {}: {source}", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to remove {}: {source}", path.display())]
    Remove {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to create {}: {source}", path.display())]
    Create {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

pub(crate) fn read_file(path: &Path) -> Result<String, VisibilityError> {
    fs::read_to_string(path).map_err(|source| VisibilityError::Read {
        path: path.to_path_buf(),
        source,
    })
}

/// Writes a file through a synced temporary file and an atomic rename.
///
/// A power loss either leaves the previous file intact or the complete new one,
/// never a half-written `.desktop` entry.
pub(crate) fn write_file(path: &Path, content: &str) -> Result<(), VisibilityError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let temp = parent.join(format!(
        ".{}.{}.{nanos}.tmp",
        name.as_deref().unwrap_or("applist"),
        std::process::id()
    ));

    let result = (|| -> io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;

        if let Ok(metadata) = fs::metadata(path) {
            let _ = fs::set_permissions(&temp, metadata.permissions());
        }

        fs::rename(&temp, path)?;

        // Best effort: make the directory entry durable as well.
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }

        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }

    result.map_err(|source| VisibilityError::Write {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn is_override_file(content: &str) -> bool {
    entry_key(content, OVERRIDE_KEY).as_deref() == Some("1")
}

/// Reads a key from the `[Desktop Entry]` section.
pub(crate) fn entry_key(content: &str, key: &str) -> Option<String> {
    let mut in_desktop_entry = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            continue;
        }

        if !in_desktop_entry {
            continue;
        }

        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == key {
                return Some(value.trim().to_string());
            }
        }
    }

    None
}

fn rewrite_with_newline(content: &str, lines: Vec<String>) -> String {
    let mut result = lines.join("\n");

    if content.ends_with('\n') {
        result.push('\n');
    }

    result
}

/// Sets or updates a key in the `[Desktop Entry]` section.
pub(crate) fn set_entry_key(
    content: &str,
    key: &str,
    value: &str,
) -> Result<String, VisibilityError> {
    let mut output = Vec::new();
    let mut in_desktop_entry = false;
    let mut found_section = false;
    let mut found_key = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            found_section |= in_desktop_entry;
            output.push(line.to_string());
            continue;
        }

        if in_desktop_entry {
            if let Some((name, _)) = trimmed.split_once('=') {
                if name.trim() == key {
                    if !found_key {
                        output.push(format!("{key}={value}"));
                        found_key = true;
                    }

                    continue;
                }
            }
        }

        output.push(line.to_string());
    }

    if !found_section {
        return Err(VisibilityError::MissingSection);
    }

    if !found_key {
        if let Some(position) = output
            .iter()
            .position(|line| line.trim() == "[Desktop Entry]")
        {
            output.insert(position + 1, format!("{key}={value}"));
        }
    }

    Ok(rewrite_with_newline(content, output))
}

/// Removes every occurrence of a key from the `[Desktop Entry]` section.
pub(crate) fn remove_entry_key(content: &str, key: &str) -> Result<String, VisibilityError> {
    let mut output = Vec::new();
    let mut in_desktop_entry = false;
    let mut found_section = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            found_section |= in_desktop_entry;
            output.push(line.to_string());
            continue;
        }

        if in_desktop_entry {
            if let Some((name, _)) = trimmed.split_once('=') {
                if name.trim() == key {
                    continue;
                }
            }
        }

        output.push(line.to_string());
    }

    if !found_section {
        return Err(VisibilityError::MissingSection);
    }

    Ok(rewrite_with_newline(content, output))
}

pub(crate) fn set_no_display(content: &str, hidden: bool) -> Result<String, VisibilityError> {
    let value = if hidden { "true" } else { "false" };

    set_entry_key(content, NODISPLAY_KEY, value)
}

pub(crate) fn restore_no_display(content: &str, previous: &str) -> Result<String, VisibilityError> {
    match previous {
        "true" => set_entry_key(content, NODISPLAY_KEY, "true"),
        "false" => set_entry_key(content, NODISPLAY_KEY, "false"),
        _ => remove_entry_key(content, NODISPLAY_KEY),
    }
}

pub(crate) fn original_no_display_value(content: &str) -> &'static str {
    match entry_key(content, NODISPLAY_KEY).as_deref() {
        Some("true") => "true",
        Some("false") => "false",
        _ => "unset",
    }
}

pub(crate) fn effective_no_display(content: &str) -> bool {
    entry_key(content, NODISPLAY_KEY).as_deref() == Some("true")
}

pub(crate) fn write_if_changed(path: &Path, content: &str) -> Result<bool, VisibilityError> {
    let current = read_file(path)?;

    if current == content {
        return Ok(false);
    }

    write_file(path, content)?;

    Ok(true)
}
