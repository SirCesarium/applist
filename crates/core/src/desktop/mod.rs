pub mod discovery;
pub mod entry;
pub mod locale;
pub mod parser;

pub use discovery::applications_in_dir;
pub use entry::DesktopEntry;
pub use parser::parse_desktop_entry;
