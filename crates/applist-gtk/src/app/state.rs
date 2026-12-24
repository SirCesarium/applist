use std::cell::RefCell;
use std::rc::Rc;

use adw::{ApplicationWindow, NavigationView, ToastOverlay, ViewStack};
use applist_core::desktop::AppWatcher;
use async_channel::Sender;
use gtk::Box;
use gtk::glib::WeakRef;

pub use applist_shell::state::{DetailsReady, Loaded, Msg, Scope, State, ViewCache, ViewData};

use crate::features::applications::ApplicationsUi;
use crate::features::details::DetailsUi;
use crate::features::doctor::DoctorUi;
use crate::features::filters::FiltersUi;
use crate::features::overrides::OverridesUi;
use crate::features::overview::OverviewUi;
use crate::features::preferences::PreferencesUi;
use crate::features::search::SearchUi;

#[derive(Clone)]
#[allow(clippy::struct_field_names)]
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
    pub(crate) preferences: Rc<RefCell<PreferencesUi>>,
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

    pub fn preferences(&self) -> PreferencesUi {
        self.preferences.borrow().clone()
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

    pub(crate) fn set_preferences(&self, value: PreferencesUi) {
        *self.preferences.borrow_mut() = value;
    }
}
