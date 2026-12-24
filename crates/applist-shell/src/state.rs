use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use applist_core::desktop::{
    AppFilter, AppMetadata, AppOverride, AppSizes, AppSort, DesktopEntry, DoctorReport, Facet,
    FacetKind, Health, OwnedFilterIndex, SortKey, UninstallPlan,
};

use crate::preferences;

/// Sort keys exposed in the shells' sort menus.
pub const SORT_KEYS: [SortKey; 3] = [SortKey::Name, SortKey::Health, SortKey::Size];

/// UI area with its own persisted ordering and filter state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Applications,
    Overview,
}

pub enum Msg {
    Loaded {
        load_id: u64,
        loaded: Loaded,
    },
    DetailsReady {
        load_id: u64,
        details: DetailsReady,
    },
    ActionDone {
        message: String,
        reload: bool,
    },
    UninstallReady {
        app: Box<DesktopEntry>,
        plan: UninstallPlan,
        command: String,
    },
    DoctorFixed {
        message: String,
    },
    VisibilityChanged {
        app_id: String,
        hidden: bool,
        message: String,
    },
    ViewReady {
        load_id: u64,
        generation: u64,
        view: ViewData,
        cache: Option<Arc<ViewCache>>,
    },
    DetailsMetadata {
        app_id: String,
        metadata: AppMetadata,
    },
    SizesReady {
        load_id: u64,
        sizes: AppSizes,
    },
    ExternalChange,
}

pub struct Loaded {
    pub apps: Arc<Vec<DesktopEntry>>,
    pub desktops: Vec<String>,
    pub icons: HashMap<String, PathBuf>,
    pub view: ComputedView,
    pub cache: Arc<ViewCache>,
    pub filter_revision: u64,
    pub query: String,
}

pub struct DetailsReady {
    pub packages: HashMap<PathBuf, String>,
    pub overrides: Vec<AppOverride>,
    pub report: DoctorReport,
    pub health: Vec<Health>,
}

pub struct ComputedView {
    pub app_indices: Arc<Vec<usize>>,
    pub total: usize,
    pub search_indices: Arc<Vec<usize>>,
    pub search_total: usize,
    pub facets: Vec<Facet>,
    pub base_facets: Vec<Facet>,
    pub overview_indices: Arc<Vec<usize>>,
    pub overview_hidden: usize,
}

/// Index and filter-independent data reused across filter and search requests.
pub struct ViewCache {
    pub generation: u64,
    pub apps: Arc<Vec<DesktopEntry>>,
    pub index: OwnedFilterIndex,
    pub base_facets: Vec<Facet>,
    pub overview_hidden: usize,
}

pub struct ViewData {
    pub filter_revision: u64,
    pub data_generation: u64,
    pub apps: Arc<Vec<DesktopEntry>>,
    pub app_indices: Arc<Vec<usize>>,
    pub total: usize,
    pub search_indices: Arc<Vec<usize>>,
    pub search_total: usize,
    pub facets: Vec<Facet>,
    pub base_facets: Vec<Facet>,
    pub overview_indices: Arc<Vec<usize>>,
    pub overview_hidden: usize,
    pub problem_count: usize,
}

/// Presentation-agnostic state shared by the graphical shells.
// Each flag tracks an independent asynchronous request or persisted setting.
#[allow(clippy::struct_excessive_bools)]
pub struct State {
    pub apps: Arc<Vec<DesktopEntry>>,
    pub desktops: Vec<String>,
    pub overrides: Arc<Vec<AppOverride>>,
    pub report: Option<Arc<DoctorReport>>,
    pub health: Vec<Health>,
    pub icons: HashMap<String, PathBuf>,
    pub app_index: HashMap<String, usize>,
    pub metadata: HashMap<String, AppMetadata>,
    pub metadata_pending: HashSet<String>,
    pub sizes: Arc<AppSizes>,
    pub sizes_loaded: bool,
    pub sizes_pending: bool,
    pub filter: AppFilter,
    pub filters_enabled: bool,
    pub overview_filter: AppFilter,
    pub overview_filters_enabled: bool,
    pub apps_sort_same_as_overview: bool,
    pub overview_sort_same_as_apps: bool,
    pub apps_filter_same_as_overview: bool,
    pub overview_filter_same_as_apps: bool,
    pub show_overrides: bool,
    pub show_problems: bool,
    pub loaded: bool,
    pub diagnostics_ready: bool,
    pub load_generation: u64,
    pub search_generation: u64,
    pub filter_revision: u64,
    pub data_generation: u64,
    pub index_generation: u64,
    pub rendered_apps_revision: u64,
    pub rendered_overview_generation: u64,
    pub view_generation: u64,
    pub preferences_generation: u64,
    pub view: Option<ViewData>,
    pub view_cache: Option<Arc<ViewCache>>,
}

impl State {
    #[must_use]
    pub fn new() -> Self {
        Self::from_loaded_preferences(preferences::load())
    }

    fn from_loaded_preferences(preferences: preferences::LoadedPreferences) -> Self {
        Self {
            apps: Arc::new(Vec::new()),
            desktops: Vec::new(),
            overrides: Arc::new(Vec::new()),
            report: None,
            health: Vec::new(),
            icons: HashMap::new(),
            app_index: HashMap::new(),
            metadata: HashMap::new(),
            metadata_pending: HashSet::new(),
            sizes: Arc::new(AppSizes::new()),
            sizes_loaded: false,
            sizes_pending: false,
            filter: preferences.applications,
            filters_enabled: preferences.applications_filters_enabled,
            overview_filter: preferences.overview,
            overview_filters_enabled: preferences.overview_filters_enabled,
            apps_sort_same_as_overview: preferences.applications_sort_same,
            overview_sort_same_as_apps: preferences.overview_sort_same,
            apps_filter_same_as_overview: preferences.applications_filter_same,
            overview_filter_same_as_apps: preferences.overview_filter_same,
            show_overrides: preferences.show_overrides,
            show_problems: preferences.show_problems,
            loaded: false,
            diagnostics_ready: false,
            load_generation: 0,
            search_generation: 0,
            filter_revision: 0,
            data_generation: 0,
            index_generation: 0,
            rendered_apps_revision: 0,
            rendered_overview_generation: 0,
            view_generation: 0,
            preferences_generation: 0,
            view: None,
            view_cache: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_default() -> Self {
        Self::from_loaded_preferences(preferences::defaults())
    }

    #[must_use]
    pub fn is_current_load(&self, load_id: u64) -> bool {
        self.load_generation == load_id
    }

    #[must_use]
    pub fn is_current_view(&self, load_id: u64, generation: u64) -> bool {
        self.load_generation == load_id && self.view_generation == generation
    }

    #[must_use]
    pub fn own_filter(&self, scope: Scope) -> &AppFilter {
        match scope {
            Scope::Applications => &self.filter,
            Scope::Overview => &self.overview_filter,
        }
    }

    pub fn own_filter_mut(&mut self, scope: Scope) -> &mut AppFilter {
        match scope {
            Scope::Applications => &mut self.filter,
            Scope::Overview => &mut self.overview_filter,
        }
    }

    #[must_use]
    pub fn own_sort(&self, scope: Scope) -> AppSort {
        self.own_filter(scope)
            .sort()
            .unwrap_or(AppSort::new(SortKey::Name, false))
    }

    pub fn set_own_sort(&mut self, scope: Scope, sort: AppSort) {
        self.own_filter_mut(scope).set_sort(Some(sort));
    }

    #[must_use]
    pub fn own_filters_enabled(&self, scope: Scope) -> bool {
        match scope {
            Scope::Applications => self.filters_enabled,
            Scope::Overview => self.overview_filters_enabled,
        }
    }

    pub fn set_own_filters_enabled(&mut self, scope: Scope, enabled: bool) {
        match scope {
            Scope::Applications => self.filters_enabled = enabled,
            Scope::Overview => self.overview_filters_enabled = enabled,
        }
    }

    #[must_use]
    pub fn follows_other_sort(&self, scope: Scope) -> bool {
        match scope {
            Scope::Applications => self.apps_sort_same_as_overview,
            Scope::Overview => self.overview_sort_same_as_apps,
        }
    }

    #[must_use]
    pub fn follows_other_filter(&self, scope: Scope) -> bool {
        match scope {
            Scope::Applications => self.apps_filter_same_as_overview,
            Scope::Overview => self.overview_filter_same_as_apps,
        }
    }

    /// Links or unlinks sort following, clearing the opposite link to avoid cycles.
    pub fn set_follow_sort(&mut self, scope: Scope, follow: bool) {
        match scope {
            Scope::Applications => {
                self.apps_sort_same_as_overview = follow;

                if follow {
                    self.overview_sort_same_as_apps = false;
                }
            }
            Scope::Overview => {
                self.overview_sort_same_as_apps = follow;

                if follow {
                    self.apps_sort_same_as_overview = false;
                }
            }
        }
    }

    /// Links or unlinks filter following, clearing the opposite link to avoid cycles.
    pub fn set_follow_filter(&mut self, scope: Scope, follow: bool) {
        match scope {
            Scope::Applications => {
                self.apps_filter_same_as_overview = follow;

                if follow {
                    self.overview_filter_same_as_apps = false;
                }
            }
            Scope::Overview => {
                self.overview_filter_same_as_apps = follow;

                if follow {
                    self.apps_filter_same_as_overview = false;
                }
            }
        }
    }

    fn sort_source(&self, scope: Scope) -> Scope {
        if self.follows_other_sort(scope) {
            match scope {
                Scope::Applications => Scope::Overview,
                Scope::Overview => Scope::Applications,
            }
        } else {
            scope
        }
    }

    fn filter_source(&self, scope: Scope) -> Scope {
        if self.follows_other_filter(scope) {
            match scope {
                Scope::Applications => Scope::Overview,
                Scope::Overview => Scope::Applications,
            }
        } else {
            scope
        }
    }

    #[must_use]
    pub fn effective_sort(&self, scope: Scope) -> AppSort {
        self.own_sort(self.sort_source(scope))
    }

    #[must_use]
    pub fn effective_filters_enabled(&self, scope: Scope) -> bool {
        self.own_filters_enabled(self.filter_source(scope))
    }

    /// Resolves linked sort and filters into the filter sent to the core index.
    #[must_use]
    pub fn effective_filter(&self, scope: Scope) -> AppFilter {
        let source = self.filter_source(scope);
        // Overview only has custom filters when it stops following Applications,
        // and those filters are always active while configured.
        let enabled = source == Scope::Overview || self.own_filters_enabled(source);
        let mut filter = if enabled {
            self.own_filter(source).clone()
        } else {
            AppFilter::new()
        };

        filter.query.clear();
        filter.set_sort(Some(self.effective_sort(scope)));

        filter
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

#[must_use]
pub fn default_filter() -> AppFilter {
    AppFilter::new().with_facet(FacetKind::Status, ["visible"])
}
