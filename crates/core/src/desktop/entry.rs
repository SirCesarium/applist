use std::path::PathBuf;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DesktopEntry {
    pub path: PathBuf,
    pub name: Option<String>,
    pub is_hidden: bool,
    pub icon: Option<String>,
    pub exec: Option<String>,
}
