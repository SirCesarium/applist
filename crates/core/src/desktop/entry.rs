use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::source::Source;

/// Application ID and desktop entry ID used by Application Manager itself.
pub const APP_ID: &str = "io.github.sircesarium.Applist";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopEntry {
    pub path: PathBuf,
    pub id: String,
    pub name: Option<String>,
    pub generic_name: Option<String>,
    pub comment: Option<String>,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    pub is_hidden: bool,
    pub no_display: bool,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    pub icon: Option<String>,
    pub exec: Option<String>,
    pub try_exec: Option<String>,
    pub source: Source,
    pub package_name: Option<String>,
    pub kind: String,
    pub overrides: Vec<PathBuf>,
}

impl DesktopEntry {
    /// Returns whether this entry belongs to Application Manager itself.
    #[must_use]
    pub fn is_self(&self) -> bool {
        self.id == APP_ID
    }
}
