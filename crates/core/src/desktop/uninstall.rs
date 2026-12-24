mod elevate;
mod execute;
mod plan;

use std::io;
use std::path::PathBuf;

use thiserror::Error;

pub use execute::ProcessStatus;

pub use elevate::{
    ElevatedCommand, ElevationKind, ElevationPolicy, resolve_command, resolve_command_with,
};
pub use execute::{
    CommandRunner, ExecutionReport, SystemRunner, execute_uninstall, execute_uninstall_with,
    execute_with_lookup,
};
pub use plan::{UninstallPlan, plan_uninstall};

/// Errors produced while planning or executing an uninstall.
#[derive(Debug, Error)]
pub enum UninstallError {
    #[error("could not determine the owning package for {id} ({source_name})")]
    MissingPackage { id: String, source_name: String },
    #[error("refusing to use invalid package name '{package}' for {id} ({source_name})")]
    InvalidPackage {
        id: String,
        source_name: String,
        package: String,
    },
    #[error("uninstalling from source '{0}' is not supported automatically")]
    UnsupportedSource(String),
    #[error("cannot determine the user applications directory")]
    LocalAppsDir,
    #[error("local entry {id} is outside the user applications directory: {}", path.display())]
    LocalOutsideAppsDir { id: String, path: PathBuf },
    #[error("refusing to remove local entry {id} with unsafe path: {}", path.display())]
    InvalidLocalPath { id: String, path: PathBuf },
    #[error("nix entry is not backed by a /nix/store path; remove it via NixOS or home-manager")]
    NixNotStore,
    #[error(
        "entry {id} is managed by a NixOS or home-manager profile; remove it from your Nix configuration"
    )]
    NixSystemProfile { id: String },
    #[error("failed to run nix-env: {0}")]
    NixEnv(#[source] io::Error),
    #[error(
        "nix-env query failed; this profile may be managed by NixOS, home-manager or nix profile"
    )]
    NixQuery,
    #[error(
        "package is not in nix-env or the current nix profile; remove it from NixOS or home-manager manually"
    )]
    NixNotInProfile,
    #[error("{} not found in PATH", .0)]
    ProgramNotFound(String),
    #[error("root privileges are required and neither pkexec nor sudo is available")]
    ElevationUnavailable,
    #[error("authentication was cancelled")]
    AuthenticationCancelled,
    #[error("pkexec could not authenticate and sudo fallback is disabled")]
    PkexecUnavailable,
    #[error("uninstall command exited with {0}")]
    CommandFailed(ProcessStatus),
    #[error("failed to run {}: {source}", program.display())]
    Spawn {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
}
