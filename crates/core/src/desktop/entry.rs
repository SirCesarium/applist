use std::path::PathBuf;

use serde::Serialize;

use super::source::Source;

#[derive(Debug, Clone, Serialize)]
pub struct DesktopEntry {
    pub path: PathBuf,
    pub id: String,
    pub name: Option<String>,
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
