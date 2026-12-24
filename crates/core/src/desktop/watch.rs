use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use super::discovery::search_dirs;

const DEBOUNCE: Duration = Duration::from_millis(200);

/// Keeps filesystem watches alive for as long as the value is held.
pub struct AppWatcher {
    _watcher: RecommendedWatcher,
}

impl AppWatcher {
    /// Watches all known application directories and notifies on changes.
    ///
    /// # Errors
    ///
    /// Returns a notify error when the filesystem watcher cannot be created.
    pub fn watch() -> Result<(Self, Receiver<()>), notify::Error> {
        watch_dirs(search_dirs())
    }
}

fn is_shim_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("xwayland-icon-shim-"))
}

/// Watches the given directories, debouncing bursts into a single notification.
///
/// # Errors
///
/// Returns a notify error when the filesystem watcher cannot be created.
pub fn watch_dirs<I>(dirs: I) -> Result<(AppWatcher, Receiver<()>), notify::Error>
where
    I: IntoIterator<Item = PathBuf>,
{
    let (raw_tx, raw_rx) = mpsc::channel();

    let mut watcher = notify::recommended_watcher(move |result: Result<Event, notify::Error>| {
        let Ok(event) = result else {
            return;
        };

        if event.kind.is_access() {
            return;
        }

        if !event.paths.is_empty() && event.paths.iter().all(|path| is_shim_path(path)) {
            return;
        }

        let _ = raw_tx.send(());
    })?;

    for dir in dirs {
        if dir.is_dir() {
            let _ = watcher.watch(&dir, RecursiveMode::Recursive);
        }
    }

    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        while raw_rx.recv().is_ok() {
            while raw_rx.recv_timeout(DEBOUNCE).is_ok() {}

            if tx.send(()).is_err() {
                break;
            }
        }
    });

    Ok((AppWatcher { _watcher: watcher }, rx))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::watch_dirs;

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("applist-watch-{}-{nanos}", std::process::id()));

        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn notifies_after_changes_with_debounce() {
        let dir = temp_dir();
        let (watcher, rx) = watch_dirs(vec![dir.clone()]).unwrap();

        fs::write(
            dir.join("test.desktop"),
            "[Desktop Entry]\nType=Application\nName=Test\nExec=true\n",
        )
        .unwrap();

        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());

        let _ = fs::remove_dir_all(&dir);
        drop(watcher);
    }

    #[test]
    fn ignores_xwayland_shim_files() {
        let dir = temp_dir();
        let (watcher, rx) = watch_dirs(vec![dir.clone()]).unwrap();

        fs::write(dir.join("xwayland-icon-shim-test.desktop"), "x").unwrap();

        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(500)),
            Err(RecvTimeoutError::Timeout)
        ));

        let _ = fs::remove_dir_all(&dir);
        drop(watcher);
    }
}
