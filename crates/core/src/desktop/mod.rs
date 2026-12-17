pub mod discovery;
pub mod hide;
pub mod entry;
pub mod icon;
pub mod kind;
pub mod package;
pub mod parser;
pub mod source;
pub mod uninstall;

pub use discovery::{applications, applications_in_dir};
pub use hide::{hide_entry, show_entry};
pub use entry::DesktopEntry;
pub use icon::{is_raster_image, resolve_icon, resolve_raster_icon};
pub use kind::kind_for;
pub use package::{package_for_path, resolve_packages};
pub use parser::parse_desktop_entry;
pub use source::source_for_path;
pub use uninstall::{plan_uninstall, UninstallPlan};
