pub mod diagnose;
pub mod discovery;
mod edit;
pub mod entry;
pub mod filter;
pub mod icon;
pub mod kind;
pub mod launch;
pub mod menu;
pub mod metadata;
pub mod overrides;
pub mod package;
pub mod parser;
mod portage;
mod process;
pub mod registry;
pub mod size;
pub mod source;
pub mod uninstall;
pub mod visibility;
pub mod watch;

pub use diagnose::{
    AppDiagnosis, DoctorReport, FixKind, FixOutcome, Health, Issue, IssueSeverity, OrphanOverride,
    apply_fixes, diagnose_app, doctor_report, doctor_report_with_health,
};
pub use discovery::{
    applications, applications_in_dir, applications_in_dirs, applications_without_packages,
    package_names_for,
};
pub use entry::{APP_ID, DesktopEntry};
pub use filter::{
    AppFilter, AppSort, Facet, FacetKind, FacetOption, FilterIndex, FilterResult, MenuStatus,
    OwnedFilterIndex, SortKey, filter_apps, filter_apps_with_health, filter_apps_with_sizes,
};
pub use icon::{
    IconCache, IconImage, clear_icon_caches, is_raster_image, load_icon, load_icon_file,
    resolve_icon, resolve_raster_icon, set_icon_theme,
};
pub use kind::{kind_description, kind_for, kind_label};
pub use launch::{
    LaunchAction, LaunchCommand, LaunchError, LaunchPlan, LaunchRequest, LaunchRunner,
    SystemLaunchRunner, execute_launch, execute_launch_with, launch_actions, plan_launch,
    plan_launch_with, resolve_launch, resolve_launch_with,
};
pub use menu::{MenuHide, current_desktops, menu_hide_reason, shown_in_desktop};
pub use metadata::{AppMetadata, describe_app, format_size};
pub use overrides::{
    AppOverride, OverrideError, OverrideKind, OverrideRemoval, list_overrides, list_overrides_in,
    remove_override, remove_overrides_for,
};
pub use package::{package_for_path, resolve_packages};
pub use parser::parse_desktop_entry;
pub use registry::{AppRegistry, LookupError, RegistryWatcher};
pub use size::{AppSizes, app_sizes};
pub use source::{PackageManager, Source, source_for_path};
pub use uninstall::{
    CommandRunner, ElevatedCommand, ElevationKind, ElevationPolicy, ExecutionReport, ProcessStatus,
    SystemRunner, UninstallError, UninstallPlan, execute_uninstall, execute_uninstall_with,
    plan_uninstall, resolve_command,
};
pub use visibility::{
    Visibility, VisibilityAction, VisibilityError, VisibilityOutcome, set_visibility,
    set_visibility_in,
};
pub use watch::{AppWatcher, watch_dirs};
