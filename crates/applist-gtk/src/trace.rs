use std::env;
use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ENABLED: OnceLock<bool> = OnceLock::new();

fn enabled() -> bool {
    *ENABLED.get_or_init(|| env::var_os("APPLIST_TRACE").is_some())
}

/// Records the process start reference used by startup timing marks.
pub(crate) fn start() {
    START.get_or_init(Instant::now);

    if enabled() {
        mark("main");
    }
}

/// Prints a startup timing mark to stderr when `APPLIST_TRACE` is set.
pub(crate) fn mark(label: &str) {
    if !enabled() {
        return;
    }

    let elapsed = START.get_or_init(Instant::now).elapsed();

    eprintln!(
        "[applist {:>8.2}ms] {label}",
        elapsed.as_secs_f64() * 1000.0
    );
}
