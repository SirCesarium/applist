use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn command_output(program: &str, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new(program).args(args).env("LC_ALL", "C").output()
}

pub(crate) fn command_stdout_any(program: &str, args: &[&str]) -> Option<String> {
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

pub(crate) fn find_program(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let path = Path::new(program);
        return is_executable_file(path).then(|| path.to_path_buf());
    }

    find_in_path(program)
}

pub(crate) fn executable_exists(program: &str) -> bool {
    find_program(program).is_some()
}
