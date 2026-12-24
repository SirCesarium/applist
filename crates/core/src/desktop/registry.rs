use std::sync::mpsc::{self, Receiver};
use std::thread;

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use thiserror::Error;

use super::DesktopEntry;
use super::discovery::applications;
use super::filter::{AppFilter, FilterResult, filter_apps};
use super::watch::AppWatcher;

/// Result of looking up an application by its desktop entry ID.
#[derive(Debug, Error)]
pub enum LookupError {
    #[error("empty query")]
    EmptyQuery,
    #[error("no application with ID '{query}'")]
    NotFound {
        query: String,
        suggestions: Vec<DesktopEntry>,
    },
}

/// Keeps filesystem watches alive and streams refreshed registries to a GUI.
pub struct RegistryWatcher {
    _watcher: AppWatcher,
}

/// Cached view over discovered applications, reusable by CLI and GUI frontends.
#[derive(Debug, Default, Clone)]
pub struct AppRegistry {
    apps: Vec<DesktopEntry>,
}

impl AppRegistry {
    /// Loads all discovered applications and resolves their packages.
    #[must_use]
    pub fn load() -> Self {
        Self {
            apps: applications(),
        }
    }

    /// Builds a registry from an already-resolved application list.
    #[must_use]
    pub fn from_apps(apps: Vec<DesktopEntry>) -> Self {
        Self { apps }
    }

    /// Re-scans the filesystem and replaces the cached list.
    pub fn refresh(&mut self) {
        self.apps = applications();
    }

    /// Borrows the cached applications.
    #[must_use]
    pub fn apps(&self) -> &[DesktopEntry] {
        &self.apps
    }

    /// Finds an application by exact desktop entry ID (case-insensitive).
    ///
    /// # Errors
    ///
    /// Returns [`LookupError::EmptyQuery`] for a blank query and
    /// [`LookupError::NotFound`] when no entry matches.
    pub fn find(&self, query: &str) -> Result<&DesktopEntry, LookupError> {
        lookup(&self.apps, query)
    }

    /// Fuzzy-searches applications by name, ID and package.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<&DesktopEntry> {
        search(&self.apps, query, limit)
    }

    /// Returns suggestions for a query that did not match an exact ID.
    #[must_use]
    pub fn suggestions(&self, query: &str, limit: usize) -> Vec<&DesktopEntry> {
        suggestions(&self.apps, query, limit)
    }

    /// Filters cached applications and returns facet counts for the selection.
    #[must_use]
    pub fn filter(&self, filter: &AppFilter, desktops: &[String]) -> FilterResult<'_> {
        filter_apps(&self.apps, desktops, filter)
    }

    /// Watches XDG application directories and sends a refreshed registry after changes.
    ///
    /// The initial registry is `self`; subsequent snapshots arrive on the returned
    /// receiver. Dropping the watcher stops the background refresh thread.
    ///
    /// # Errors
    ///
    /// Returns the notify error when the filesystem watcher cannot be created.
    pub fn watch(&self) -> Result<(RegistryWatcher, Receiver<AppRegistry>), notify::Error> {
        let (watcher, changes) = AppWatcher::watch()?;

        Ok(spawn_refresh(watcher, changes, applications))
    }
}

fn spawn_refresh<F>(
    watcher: AppWatcher,
    changes: Receiver<()>,
    load: F,
) -> (RegistryWatcher, Receiver<AppRegistry>)
where
    F: Fn() -> Vec<DesktopEntry> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        while changes.recv().is_ok() {
            let registry = AppRegistry::from_apps(load());

            if tx.send(registry).is_err() {
                break;
            }
        }
    });

    (RegistryWatcher { _watcher: watcher }, rx)
}

fn score(matcher: &SkimMatcherV2, entry: &DesktopEntry, query: &str) -> Option<i64> {
    let candidates = [
        entry.name.as_deref(),
        Some(entry.id.as_str()),
        entry.package_name.as_deref(),
    ];

    candidates
        .into_iter()
        .flatten()
        .filter_map(|candidate| matcher.fuzzy_match(candidate, query))
        .max()
}

/// Ranked fuzzy search over applications.
#[must_use]
pub fn search<'a>(apps: &'a [DesktopEntry], query: &str, limit: usize) -> Vec<&'a DesktopEntry> {
    let matcher = SkimMatcherV2::default().smart_case();
    let mut ranked: Vec<(i64, &DesktopEntry)> = apps
        .iter()
        .filter_map(|entry| score(&matcher, entry, query).map(|score| (score, entry)))
        .collect();

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    ranked.truncate(limit);

    ranked.into_iter().map(|(_, entry)| entry).collect()
}

/// Top fuzzy suggestions for a query.
#[must_use]
pub fn suggestions<'a>(
    apps: &'a [DesktopEntry],
    query: &str,
    limit: usize,
) -> Vec<&'a DesktopEntry> {
    search(apps, query, limit)
}

/// Resolves an exact desktop entry ID, returning suggestions on failure.
///
/// # Errors
///
/// Returns [`LookupError::EmptyQuery`] for a blank query and
/// [`LookupError::NotFound`] with fuzzy suggestions when no entry matches.
pub fn lookup<'a>(apps: &'a [DesktopEntry], query: &str) -> Result<&'a DesktopEntry, LookupError> {
    let needle = query.trim();

    if needle.is_empty() {
        return Err(LookupError::EmptyQuery);
    }

    if let Some(app) = apps.iter().find(|app| app.id.eq_ignore_ascii_case(needle)) {
        return Ok(app);
    }

    let suggestions = suggestions(apps, needle, 5).into_iter().cloned().collect();

    Err(LookupError::NotFound {
        query: needle.to_string(),
        suggestions,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::PathBuf;

    use super::{AppRegistry, LookupError};
    use crate::desktop::DesktopEntry;

    fn entry(id: &str, name: &str, package: Option<&str>) -> DesktopEntry {
        DesktopEntry {
            path: PathBuf::from(format!("/tmp/{id}.desktop")),
            id: id.to_string(),
            name: Some(name.to_string()),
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
            source: crate::desktop::source::Source::Local,
            package_name: package.map(str::to_string),
            kind: "local".to_string(),
            overrides: Vec::new(),
        }
    }

    #[test]
    fn finds_by_exact_id_case_insensitively() {
        let registry = AppRegistry::from_apps(vec![
            entry("org.example.App", "Example", None),
            entry("other", "Other", None),
        ]);

        assert_eq!(
            registry.find("ORG.EXAMPLE.APP").unwrap().id,
            "org.example.App"
        );
    }

    #[test]
    fn returns_ranked_suggestions_when_not_found() {
        let registry = AppRegistry::from_apps(vec![
            entry("nvim", "Neovim", None),
            entry("org.neovim.nvim", "Neovim", None),
            entry("firefox", "Firefox", None),
        ]);

        let error = registry.find("neovim").unwrap_err();

        match error {
            LookupError::NotFound { query, suggestions } => {
                assert_eq!(query, "neovim");
                assert_eq!(suggestions.len(), 2);
                assert!(
                    suggestions
                        .iter()
                        .all(|app| app.name.as_deref() == Some("Neovim"))
                );
            }
            LookupError::EmptyQuery => panic!("expected NotFound"),
        }
    }

    #[test]
    fn search_matches_names_ids_and_packages() {
        let registry = AppRegistry::from_apps(vec![
            entry("vim", "Vim", Some("vim")),
            entry("firefox", "Firefox", Some("firefox")),
        ]);

        let results = registry.search("vim", 10);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "vim");
    }

    #[test]
    fn rejects_empty_lookup() {
        let registry = AppRegistry::default();

        assert!(matches!(registry.find("  "), Err(LookupError::EmptyQuery)));
    }

    #[test]
    fn watcher_streams_refreshed_registry_after_fs_change() {
        use std::fs;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        use super::spawn_refresh;
        use crate::desktop::watch::watch_dirs;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applist-reg-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();

        let (watcher, changes) = watch_dirs(vec![dir.clone()]).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let (guard, rx) = spawn_refresh(watcher, changes, move || {
            counter.fetch_add(1, Ordering::SeqCst);

            vec![entry("refreshed", "Refreshed", None)]
        });

        fs::write(
            dir.join("trigger.desktop"),
            "[Desktop Entry]\nType=Application\nName=Trigger\nExec=true\n",
        )
        .unwrap();

        let refreshed = rx.recv_timeout(Duration::from_secs(3)).unwrap();

        assert_eq!(refreshed.apps()[0].id, "refreshed");
        assert!(calls.load(Ordering::SeqCst) >= 1);

        drop(guard);
        let _ = fs::remove_dir_all(&dir);
    }
}
