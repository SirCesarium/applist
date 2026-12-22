use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use adw::{ApplicationWindow, NavigationView, ToastOverlay, ViewStack};
use applist_core::desktop::{
    AppFilter, AppMetadata, AppOverride, AppWatcher, DesktopEntry, DoctorReport, Facet, FacetKind,
    Health, OwnedFilterIndex, UninstallPlan,
};
use async_channel::Sender;
use gtk::Box;
use gtk::glib::WeakRef;

use crate::features::applications::ApplicationsUi;
use crate::features::details::DetailsUi;
use crate::features::doctor::DoctorUi;
use crate::features::filters::FiltersUi;
use crate::features::overrides::OverridesUi;
use crate::features::overview::OverviewUi;
use crate::features::search::SearchUi;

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
        app: DesktopEntry,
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
    pub overview_indices: Arc<Vec<usize>>,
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
    pub filter: AppFilter,
    pub filters_enabled: bool,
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
    pub view: Option<ViewData>,
    pub view_cache: Option<Arc<ViewCache>>,
}

impl State {
    pub(crate) fn new() -> Self {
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
            filter: default_filter(),
            filters_enabled: true,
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
            view: None,
            view_cache: None,
        }
    }
}

#[derive(Clone)]
pub struct LazyPages {
    pub applications_host: Box,
    pub overrides_host: Box,
    pub doctor_host: Box,
}

#[derive(Clone)]
pub struct Ui {
    pub state: Rc<RefCell<State>>,
    pub tx: Sender<Msg>,
    pub window: WeakRef<ApplicationWindow>,
    pub toast: WeakRef<ToastOverlay>,
    pub nav: WeakRef<NavigationView>,
    pub tabs: WeakRef<ViewStack>,
    pub overview: OverviewUi,
    pub(crate) applications: Rc<RefCell<ApplicationsUi>>,
    pub(crate) search: Rc<RefCell<SearchUi>>,
    pub(crate) overrides: Rc<RefCell<OverridesUi>>,
    pub(crate) doctor: Rc<RefCell<DoctorUi>>,
    pub pages: LazyPages,
    pub filters: FiltersUi,
    pub details: DetailsUi,
    pub(crate) _watcher: Option<Rc<AppWatcher>>,
}

impl Ui {
    pub fn applications(&self) -> ApplicationsUi {
        self.applications.borrow().clone()
    }

    pub fn search(&self) -> SearchUi {
        self.search.borrow().clone()
    }

    pub fn overrides(&self) -> OverridesUi {
        self.overrides.borrow().clone()
    }

    pub fn doctor(&self) -> DoctorUi {
        self.doctor.borrow().clone()
    }

    pub(crate) fn set_applications(&self, value: ApplicationsUi) {
        *self.applications.borrow_mut() = value;
    }

    pub(crate) fn set_search(&self, value: SearchUi) {
        *self.search.borrow_mut() = value;
    }

    pub(crate) fn set_overrides(&self, value: OverridesUi) {
        *self.overrides.borrow_mut() = value;
    }

    pub(crate) fn set_doctor(&self, value: DoctorUi) {
        *self.doctor.borrow_mut() = value;
    }
}

pub fn default_filter() -> AppFilter {
    AppFilter::new().with_facet(FacetKind::Status, ["visible"])
}
