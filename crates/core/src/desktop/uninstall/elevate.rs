use std::path::{Path, PathBuf};

use super::super::process::{command_line, find_program};
use super::UninstallError;
use super::plan::UninstallPlan;

/// How a package-manager command is elevated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevationKind {
    Direct,
    Pkexec,
    Sudo,
}

/// Policy controlling privilege escalation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElevationPolicy {
    pub graphical: bool,
    pub allow_sudo: bool,
}

impl ElevationPolicy {
    /// CLI policy: use pkexec when graphical, falling back to sudo is allowed.
    #[must_use]
    pub fn cli(graphical: bool) -> Self {
        Self {
            graphical,
            allow_sudo: true,
        }
    }

    /// GUI policy: pkexec only, never fall back to terminal sudo.
    #[must_use]
    pub fn gui() -> Self {
        Self {
            graphical: true,
            allow_sudo: false,
        }
    }
}

/// A fully resolved command ready to execute.
#[derive(Debug, Clone)]
pub struct ElevatedCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub elevation: ElevationKind,
}

impl ElevatedCommand {
    /// Shell-quoted representation for display and dry-run output.
    #[must_use]
    pub fn command_line(&self) -> String {
        command_line(&self.program, &self.args)
    }
}

pub(super) fn elevated_args(program: &Path, args: &[String]) -> Vec<String> {
    let mut elevated = vec![program.to_string_lossy().into_owned()];
    elevated.extend(args.iter().cloned());

    elevated
}

/// Resolves a plan using a custom program lookup.
///
/// # Errors
///
/// Returns [`UninstallError::ProgramNotFound`] when the target program is
/// missing, and [`UninstallError::ElevationUnavailable`] when elevation is
/// required but no permitted tool is available.
pub fn resolve_command_with<F>(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
    lookup: &F,
) -> Result<ElevatedCommand, UninstallError>
where
    F: Fn(&str) -> Option<PathBuf> + ?Sized,
{
    let target = lookup(&plan.program)
        .ok_or_else(|| UninstallError::ProgramNotFound(plan.program.clone()))?;

    if !plan.needs_root {
        return Ok(ElevatedCommand {
            program: target,
            args: plan.args.clone(),
            elevation: ElevationKind::Direct,
        });
    }

    if policy.graphical
        && let Some(pkexec) = lookup("pkexec")
    {
        return Ok(ElevatedCommand {
            program: pkexec,
            args: elevated_args(&target, &plan.args),
            elevation: ElevationKind::Pkexec,
        });
    }

    if policy.allow_sudo
        && let Some(sudo) = lookup("sudo")
    {
        return Ok(ElevatedCommand {
            program: sudo,
            args: elevated_args(&target, &plan.args),
            elevation: ElevationKind::Sudo,
        });
    }

    Err(UninstallError::ElevationUnavailable)
}

/// Resolves the exact command that would be executed, respecting the elevation policy.
///
/// # Errors
///
/// Returns [`UninstallError::ProgramNotFound`] when the target program is
/// missing, and [`UninstallError::ElevationUnavailable`] when elevation is
/// required but no permitted tool is available.
pub fn resolve_command(
    plan: &UninstallPlan,
    policy: ElevationPolicy,
) -> Result<ElevatedCommand, UninstallError> {
    resolve_command_with(plan, policy, &find_program)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

    use std::path::PathBuf;

    use super::{ElevationKind, ElevationPolicy, resolve_command_with};
    use crate::desktop::uninstall::UninstallPlan;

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

    #[test]
    fn resolves_direct_and_pkexec_commands() {
        let direct =
            resolve_command_with(&root_plan(false), ElevationPolicy::cli(false), &lookup).unwrap();

        assert_eq!(direct.elevation, ElevationKind::Direct);
        assert_eq!(direct.program, PathBuf::from("/bin/pacman"));
        assert_eq!(direct.command_line(), "/bin/pacman -R vim");

        let pkexec =
            resolve_command_with(&root_plan(true), ElevationPolicy::cli(true), &lookup).unwrap();

        assert_eq!(pkexec.elevation, ElevationKind::Pkexec);
        assert_eq!(pkexec.program, PathBuf::from("/bin/pkexec"));
        assert_eq!(pkexec.args, ["/bin/pacman", "-R", "vim"]);
    }
}
