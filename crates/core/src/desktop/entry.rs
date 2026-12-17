use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct DesktopEntry {
    pub path: PathBuf,
    pub name: Option<String>,
    pub is_application: bool,
    pub is_hidden: bool,
    pub icon: Option<String>,
    pub exec: Option<String>,
}
