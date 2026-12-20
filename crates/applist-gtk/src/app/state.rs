use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use adw::{ApplicationWindow, NavigationView, ToastOverlay, ViewStack};
use applist_core::desktop::{
    AppFilter, AppMetadata, AppOverride, DesktopEntry, DoctorReport, Facet, FacetKind, Health,
    UninstallPlan,
};
use async_channel::Sender;
use gtk::glib::WeakRef;

use crate::features::applications::ApplicationsUi;
use crate::features::details::DetailsUi;
use crate::features::doctor::DoctorUi;
use crate::features::filters::FiltersUi;
use crate::features::overrides::OverridesUi;
use crate::features::overview::OverviewUi;
use crate::features::search::SearchUi;

pub enum Msg {
    Loaded(Loaded),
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
        generation: u64,
        view: ViewData,
    },
    DetailsMetadata {
        app_id: String,
        metadata: AppMetadata,
    },
}

pub struct Loaded {
    pub apps: Vec<DesktopEntry>,
    pub desktops: Vec<String>,
    pub overrides: Vec<AppOverride>,
    pub report: DoctorReport,
    pub health: Vec<Health>,
    pub icons: HashMap<String, PathBuf>,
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
    pub search_generation: u64,
    pub filter_revision: u64,
    pub data_generation: u64,
    pub rendered_apps_revision: u64,
    pub rendered_overview_generation: u64,
    pub view_generation: u64,
    pub view: Option<ViewData>,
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
            search_generation: 0,
            filter_revision: 0,
            data_generation: 0,
            rendered_apps_revision: 0,
            rendered_overview_generation: 0,
            view_generation: 0,
            view: None,
        }
    }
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
    pub applications: ApplicationsUi,
    pub search: SearchUi,
    pub overrides: OverridesUi,
    pub doctor: DoctorUi,
    pub filters: FiltersUi,
    pub details: DetailsUi,
}

pub fn default_filter() -> AppFilter {
    AppFilter::new().with_facet(FacetKind::Status, ["visible"])
}
