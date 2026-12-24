use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::process::find_program;
use super::UninstallError;
use super::elevate::{ElevationKind, ElevationPolicy, elevated_args, resolve_command_with};
use super::plan::UninstallPlan;

/// Process exit information returned by a [`CommandRunner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessStatus {
    pub success: bool,
    pub code: Option<i32>,
}

impl fmt::Display for ProcessStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(formatter, "exit code {code}"),
            None => write!(formatter, "terminated by signal"),
        }
    }
}

/// Result of executing an uninstall command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionReport {
    pub status: ProcessStatus,
    pub elevation: ElevationKind,
    pub used_sudo_fallback: bool,
}

/// Abstraction over process spawning so frontends and tests can supply their own runner.
pub trait CommandRunner {
    /// Runs the command and waits for its exit status.
    ///
    /// # Errors
    ///
    /// Returns the underlying I/O error when the process cannot be started.
    fn run(&self, program: &Path, args: &[String]) -> io::Result<ProcessStatus>;
}

/// Runner that executes commands on the current system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &Path, args: &[String]) -> io::Result<ProcessStatus> {
        let status = Command::new(program).args(args).status()?;

        Ok(ProcessStatus {
            success: status.success(),
            code: status.code(),
        })
    }
}

fn run_sudo<R, F>(
    plan: &UninstallPlan,
    runner: &R,
    lookup: &F,
) -> Result<ExecutionReport, UninstallError>
where
    R: CommandRunner + ?Sized,
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let sudo = lookup("sudo").ok_or(UninstallError::ElevationUnavailable)?;
    let target = lookup(&plan.program)
        .ok_or_else(|| UninstallError::ProgramNotFound(plan.program.clone()))?;
    let args = elevated_args(&target, &plan.args);
    let status = runner
        .run(&sudo, &args)
        .map_err(|source| UninstallError::Spawn {
            program: sudo.clone(),
            source,
        })?;

    if status.success {
        Ok(ExecutionReport {
            status,
            elevation: ElevationKind::Sudo,
            used_sudo_fallback: false,
        })
    } else {
        Err(UninstallError::CommandFailed(status))
    }
}

/// Executes an uninstall command with an explicit lookup and runner.
///
/// # Errors
///
/// Returns an error when the command cannot be resolved, spawned or authenticated,
/// or when the package manager exits unsuccessfully.
pub fn execute_with_lookup<R, F>(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
    runner: &R,
    lookup: &F,
) -> Result<ExecutionReport, UninstallError>
where
    R: CommandRunner + ?Sized,
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let command = resolve_command_with(plan, policy, lookup)?;

    match command.elevation {
        ElevationKind::Direct | ElevationKind::Sudo => {
            let status = runner
                .run(&command.program, &command.args)
                .map_err(|source| UninstallError::Spawn {
                    program: command.program.clone(),
                    source,
                })?;

            if status.success {
                Ok(ExecutionReport {
                    status,
                    elevation: command.elevation,
                    used_sudo_fallback: false,
                })
            } else {
                Err(UninstallError::CommandFailed(status))
            }
        }
        ElevationKind::Pkexec => {
            let result = runner.run(&command.program, &command.args);

            let needs_fallback = match &result {
                Ok(status) => status.code == Some(127),
                Err(_) => true,
            };

            if needs_fallback {
                if !policy.allow_sudo {
                    return match result {
                        Err(source) => Err(UninstallError::Spawn {
                            program: command.program,
                            source,
                        }),
                        Ok(_) => Err(UninstallError::PkexecUnavailable),
                    };
                }

                let mut report = run_sudo(plan, runner, lookup)?;
                report.used_sudo_fallback = true;

                return Ok(report);
            }

            match result {
                Ok(status) if status.success => Ok(ExecutionReport {
                    status,
                    elevation: ElevationKind::Pkexec,
                    used_sudo_fallback: false,
                }),
                Ok(status) if status.code == Some(126) => {
                    Err(UninstallError::AuthenticationCancelled)
                }
                Ok(status) => Err(UninstallError::CommandFailed(status)),
                Err(source) => Err(UninstallError::Spawn {
                    program: command.program,
                    source,
                }),
            }
        }
    }
}

/// Executes an uninstall command with the given runner.
///
/// # Errors
///
/// Returns an error when the command cannot be resolved, spawned or authenticated,
/// or when the package manager exits unsuccessfully.
pub fn execute_uninstall_with<R>(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
    runner: &R,
) -> Result<ExecutionReport, UninstallError>
where
    R: CommandRunner + ?Sized,
{
    execute_with_lookup(plan, policy, runner, &find_program)
}

/// Executes an uninstall command using the system process runner.
///
/// # Errors
///
/// Returns an error when the command cannot be resolved, spawned or authenticated,
/// or when the package manager exits unsuccessfully.
pub fn execute_uninstall(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
) -> Result<ExecutionReport, UninstallError> {
    execute_uninstall_with(plan, policy, &SystemRunner)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::{
        CommandRunner, ElevationKind, ElevationPolicy, ProcessStatus, UninstallError,
        execute_with_lookup,
    };
    use crate::desktop::uninstall::UninstallPlan;

    struct FakeRunner {
        responses: RefCell<VecDeque<io::Result<ProcessStatus>>>,
        calls: RefCell<Vec<(PathBuf, Vec<String>)>>,
    }

    impl FakeRunner {
        fn new(responses: Vec<io::Result<ProcessStatus>>) -> Self {
            Self {
                responses: RefCell::new(responses.into()),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, program: &Path, args: &[String]) -> io::Result<ProcessStatus> {
            self.calls
                .borrow_mut()
                .push((program.to_path_buf(), args.to_vec()));

            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(io::Error::other("no fake response")))
        }
    }

    fn lookup(program: &str) -> Option<PathBuf> {
        match program {
            "pacman" => Some(PathBuf::from("/bin/pacman")),
            "pkexec" => Some(PathBuf::from("/bin/pkexec")),
            "sudo" => Some(PathBuf::from("/bin/sudo")),
            _ => None,
        }
    }

    fn root_plan(needs_root: bool) -> UninstallPlan {
        UninstallPlan {
            id: "vim".to_string(),
            package: "vim".to_string(),
            program: "pacman".to_string(),
            args: vec!["-R".to_string(), "vim".to_string()],
            needs_root,
            affected: vec!["vim".to_string()],
            removes: "the package and its installed files".to_string(),
        }
    }

    fn ok() -> ProcessStatus {
        ProcessStatus {
            success: true,
            code: Some(0),
        }
    }

    #[test]
    fn falls_back_to_sudo_when_pkexec_returns_127() {
        let runner = FakeRunner::new(vec![
            Ok(ProcessStatus {
                success: false,
                code: Some(127),
            }),
            Ok(ok()),
        ]);

        let report = execute_with_lookup(
            &root_plan(true),
            ElevationPolicy::cli(true),
            &runner,
            &lookup,
        )
        .unwrap();

        assert_eq!(report.elevation, ElevationKind::Sudo);
        assert!(report.used_sudo_fallback);

        let calls = runner.calls.borrow();

        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0, PathBuf::from("/bin/sudo"));
        assert_eq!(calls[1].1, ["/bin/pacman", "-R", "vim"]);
    }

    #[test]
    fn does_not_fallback_when_authentication_cancelled() {
        let runner = FakeRunner::new(vec![Ok(ProcessStatus {
            success: false,
            code: Some(126),
        })]);

        let error = execute_with_lookup(
            &root_plan(true),
            ElevationPolicy::cli(true),
            &runner,
            &lookup,
        )
        .unwrap_err();

        assert!(matches!(error, UninstallError::AuthenticationCancelled));
        assert_eq!(runner.calls.borrow().len(), 1);
    }

    #[test]
    fn gui_policy_never_falls_back_to_sudo() {
        let runner = FakeRunner::new(vec![Ok(ProcessStatus {
            success: false,
            code: Some(127),
        })]);

        let error = execute_with_lookup(&root_plan(true), ElevationPolicy::gui(), &runner, &lookup)
            .unwrap_err();

        assert!(matches!(error, UninstallError::PkexecUnavailable));
        assert_eq!(runner.calls.borrow().len(), 1);
    }

    #[test]
    fn executes_direct_flatpak_without_root() {
        let runner = FakeRunner::new(vec![Ok(ok())]);
        let report = execute_with_lookup(
            &root_plan(false),
            ElevationPolicy::cli(false),
            &runner,
            &lookup,
        )
        .unwrap();

        assert_eq!(report.elevation, ElevationKind::Direct);
        assert!(report.status.success);
    }
}
