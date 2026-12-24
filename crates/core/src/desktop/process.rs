use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, OnceLock, PoisonError};

pub(crate) fn command_output(program: &str, args: &[&str]) -> io::Result<Output> {
    Command::new(program).args(args).env("LC_ALL", "C").output()
}

pub(crate) fn command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = command_output(program, args).ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout).ok()
}

/// Runs a batched query and decodes stdout even when the command exits non-zero.
///
/// Package managers may report per-target failures on stderr while still printing
/// valid results for the remaining targets. Callers must validate stdout strictly so
/// partial failures stay isolated and malformed output is rejected.
pub(crate) fn command_stdout_partial(program: &str, args: &[&str]) -> Option<String> {
    let output = command_output(program, args).ok()?;

    String::from_utf8(output.stdout).ok()
}

pub(crate) fn shell_word(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_-./:=+@%".contains(ch))
    {
        return value.to_string();
    }

    format!("'{}'", value.replace('\'', "'\\''"))
}

pub(crate) fn command_line(program: &Path, args: &[String]) -> String {
    let mut parts = vec![shell_word(&program.to_string_lossy())];
    parts.extend(args.iter().map(|arg| shell_word(arg)));

    parts.join(" ")
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };

    if !metadata.is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;

    env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| is_executable_file(candidate))
}

#[derive(Debug, Default)]
struct ProgramCache {
    path_env: Option<OsString>,
    entries: HashMap<String, Option<PathBuf>>,
}

fn program_cache() -> &'static Mutex<ProgramCache> {
    static CACHE: OnceLock<Mutex<ProgramCache>> = OnceLock::new();

    CACHE.get_or_init(|| Mutex::new(ProgramCache::default()))
}

fn find_program_uncached(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let path = Path::new(program);
        return is_executable_file(path).then(|| path.to_path_buf());
    }

    find_in_path(program)
}

pub(crate) fn find_program(program: &str) -> Option<PathBuf> {
    if program.trim().is_empty() {
        return None;
    }

    let path_env = env::var_os("PATH");
    let mut cache = program_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);

    if cache.path_env != path_env {
        cache.entries.clear();
        cache.path_env = path_env;
    }

    if let Some(cached) = cache.entries.get(program) {
        return cached.clone();
    }

    let found = find_program_uncached(program);

    cache.entries.insert(program.to_string(), found.clone());

    found
}

pub(crate) fn executable_exists(program: &str) -> bool {
    find_program(program).is_some()
}
