use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::spawn;

use applist_core::desktop::{
    AppFilter, AppMetadata, AppSizes, DesktopEntry, Health, app_sizes,
    applications_without_packages, current_desktops, describe_app, doctor_report_with_health,
    list_overrides, package_names_for,
};
use async_channel::Sender;

use crate::state::{DetailsReady, Loaded, Msg, Scope, State, ViewCache, ViewData};
use crate::view::{build_view_cache, collect_problem_count, compute_view};

pub type IconPrewarmer = Arc<dyn Fn(Vec<PathBuf>, i32) + Send + Sync>;

pub struct LoadJob {
    load_id: u64,
    filter: AppFilter,
    overview_filter: AppFilter,
    query: String,
    filter_revision: u64,
    index_generation: u64,
    prior_sizes: Arc<AppSizes>,
}

/// Resets load tracking and snapshots the inputs for the background load.
pub fn begin_load(state: &mut State, query: String) -> LoadJob {
    state.load_generation = state.load_generation.wrapping_add(1);
    state.loaded = false;
    state.diagnostics_ready = false;
    state.report = None;
    state.health.clear();
    state.sizes_loaded = false;
    state.sizes_pending = false;
    state.index_generation = state.index_generation.wrapping_add(1);
    state.view_generation = state.view_generation.wrapping_add(1);
    state.view_cache = None;

    let filter = state.effective_filter(Scope::Applications);
    let overview_filter = state.effective_filter(Scope::Overview);

    LoadJob {
        load_id: state.load_generation,
        filter,
        overview_filter,
        query,
        filter_revision: state.filter_revision,
        index_generation: state.index_generation,
        prior_sizes: state.sizes.clone(),
    }
}

/// Loads applications, packages and diagnostics in two background stages.
pub fn spawn_load(tx: Sender<Msg>, job: LoadJob, prewarm_icons: IconPrewarmer) {
    spawn(move || {
        let mut apps = Arc::new(applications_without_packages());
        let desktops = current_desktops();
        let icons = collect_icons(&apps);
        let cache = Arc::new(build_view_cache(
            job.index_generation,
            apps.clone(),
            &desktops,
            &[],
            job.prior_sizes,
        ));
        let computed = compute_view(&cache, &job.filter, &job.overview_filter, &job.query);
        let overview_icons: Vec<PathBuf> = computed
            .overview_indices
            .iter()
            .take(12)
            .filter_map(|&index| icons.get(&apps[index].id).cloned())
            .collect();

        prewarm_icons(overview_icons, 54);

        let all_icons: Vec<PathBuf> = icons.values().cloned().collect();
        let loaded = Loaded {
            apps: apps.clone(),
            desktops: desktops.clone(),
            icons,
            view: computed,
            cache,
            filter_revision: job.filter_revision,
            query: job.query,
        };

        if tx
            .send_blocking(Msg::Loaded {
                load_id: job.load_id,
                loaded,
            })
            .is_err()
        {
            return;
        }

        let prewarm_all = prewarm_icons.clone();
        spawn(move || prewarm_all(all_icons, 64));

        let packages = package_names_for(&apps);

        for app in Arc::make_mut(&mut apps).iter_mut() {
            app.package_name = packages.get(&app.path).cloned();
        }

        let overrides = list_overrides();
        let (report, health) = doctor_report_with_health(&apps, &desktops, &overrides);
        let details = DetailsReady {
            packages,
            overrides,
            report,
            health,
        };

        let _ = tx.send_blocking(Msg::DetailsReady {
            load_id: job.load_id,
            details,
        });
    });
}

fn collect_icons(apps: &[DesktopEntry]) -> HashMap<String, PathBuf> {
    let mut icons = HashMap::new();

    for app in apps {
        let Some(icon) = app.icon.as_deref().map(|value| value.trim()) else {
            continue;
        };
        let path = Path::new(icon);

        if path.is_absolute() && path.is_file() {
            icons.insert(app.id.clone(), path.to_path_buf());
        }
    }

    icons
}

/// Applies a loaded snapshot to the state, returning whether the view was ready.
pub fn apply_loaded(state: &mut State, load_id: u64, loaded: Loaded, query: &str) -> Option<bool> {
    let apps = loaded.apps;
    let app_index = apps
        .iter()
        .enumerate()
        .map(|(index, app)| (app.id.clone(), index))
        .collect();

    if !state.is_current_load(load_id) {
        return None;
    }

    let filter_matches = state.filter_revision == loaded.filter_revision && query == loaded.query;
    let data_generation = state.data_generation.wrapping_add(1);

    state.apps = apps.clone();
    state.app_index = app_index;
    state.desktops = loaded.desktops;
    state.overrides = Arc::new(Vec::new());
    state.report = None;
    state.health.clear();
    state.icons = loaded.icons;
    state.loaded = true;
    state.diagnostics_ready = false;
    state.data_generation = data_generation;

    if loaded.cache.generation == state.index_generation {
        state.view_cache = Some(loaded.cache);
    }

    if !filter_matches {
        state.view = None;
        return Some(false);
    }

    let filter_revision = state.filter_revision;

    state.rendered_apps_revision = filter_revision;
    state.rendered_overview_generation = data_generation;
    state.view = Some(ViewData {
        filter_revision,
        data_generation,
        apps,
        app_indices: loaded.view.app_indices,
        total: loaded.view.total,
        search_indices: loaded.view.search_indices,
        search_total: loaded.view.search_total,
        facets: loaded.view.facets,
        base_facets: loaded.view.base_facets,
        overview_indices: loaded.view.overview_indices,
        overview_hidden: loaded.view.overview_hidden,
        problem_count: 0,
    });

    Some(true)
}

pub struct ViewJob {
    load_id: u64,
    generation: u64,
    filter_revision: u64,
    data_generation: u64,
    index_generation: u64,
    apps: Arc<Vec<DesktopEntry>>,
    desktops: Vec<String>,
    health: Vec<Health>,
    sizes: Arc<AppSizes>,
    filter: AppFilter,
    overview_filter: AppFilter,
    query: String,
    problem_count: usize,
    cache: Option<Arc<ViewCache>>,
}

pub struct ViewApplied {
    pub refresh_apps: bool,
    pub refresh_overview_page: bool,
}

fn begin_view(state: &mut State, query: String) -> Option<ViewJob> {
    if !state.loaded {
        return None;
    }

    state.view_generation = state.view_generation.wrapping_add(1);
    let generation = state.view_generation;
    let filter = state.effective_filter(Scope::Applications);
    let overview_filter = state.effective_filter(Scope::Overview);
    let cache = state
        .view_cache
        .as_ref()
        .filter(|cache| cache.generation == state.index_generation)
        .cloned();

    Some(ViewJob {
        load_id: state.load_generation,
        generation,
        filter_revision: state.filter_revision,
        data_generation: state.data_generation,
        index_generation: state.index_generation,
        apps: state.apps.clone(),
        desktops: state.desktops.clone(),
        health: state.health.clone(),
        sizes: state.sizes.clone(),
        filter,
        overview_filter,
        query,
        problem_count: collect_problem_count(state.report.as_deref()),
        cache,
    })
}

fn spawn_view(tx: Sender<Msg>, job: ViewJob) {
    spawn(move || {
        let cache = job.cache.unwrap_or_else(|| {
            Arc::new(build_view_cache(
                job.index_generation,
                job.apps,
                &job.desktops,
                &job.health,
                job.sizes,
            ))
        });
        let computed = compute_view(&cache, &job.filter, &job.overview_filter, &job.query);
        let view = ViewData {
            filter_revision: job.filter_revision,
            data_generation: job.data_generation,
            apps: cache.apps.clone(),
            app_indices: computed.app_indices,
            total: computed.total,
            search_indices: computed.search_indices,
            search_total: computed.search_total,
            facets: computed.facets,
            base_facets: computed.base_facets,
            overview_indices: computed.overview_indices,
            overview_hidden: computed.overview_hidden,
            problem_count: job.problem_count,
        };

        let _ = tx.send_blocking(Msg::ViewReady {
            load_id: job.load_id,
            generation: job.generation,
            view,
            cache: Some(cache),
        });
    });
}

/// Recomputes the views after an application or filter mutation.
pub fn request_view(tx: Sender<Msg>, state: &mut State, query: String) {
    state.filter_revision = state.filter_revision.wrapping_add(1);

    if let Some(job) = begin_view(state, query) {
        spawn_view(tx, job);
    }
}

/// Recomputes facets and health-dependent views without rebuilding app cards.
pub fn refresh_view_data(tx: Sender<Msg>, state: &mut State, query: String) {
    if let Some(job) = begin_view(state, query) {
        spawn_view(tx, job);
    }
}

/// Recomputes only the search results after the query text changed.
pub fn request_search(tx: Sender<Msg>, state: &mut State, query: String) {
    if let Some(job) = begin_view(state, query) {
        spawn_view(tx, job);
    }
}

/// Applies a computed view snapshot when it is still current.
pub fn apply_view(
    state: &mut State,
    load_id: u64,
    generation: u64,
    view: ViewData,
    cache: Option<Arc<ViewCache>>,
) -> Option<ViewApplied> {
    if !state.is_current_view(load_id, generation) {
        return None;
    }

    if let Some(cache) = cache {
        if cache.generation != state.index_generation {
            return None;
        }

        state.view_cache = Some(cache);
    }

    let refresh_apps = state.rendered_apps_revision != view.filter_revision;
    let overview_order_changed = state
        .view
        .as_ref()
        .is_none_or(|current| current.overview_indices != view.overview_indices);
    let refresh_overview_page =
        state.rendered_overview_generation != view.data_generation || overview_order_changed;

    if refresh_apps {
        state.rendered_apps_revision = view.filter_revision;
    }

    if refresh_overview_page {
        state.rendered_overview_generation = view.data_generation;
    }

    state.view = Some(view);

    Some(ViewApplied {
        refresh_apps,
        refresh_overview_page,
    })
}

/// Resolves installed sizes in the background for size badges and ordering.
pub fn request_sizes(tx: Sender<Msg>, state: &mut State) {
    if state.sizes_loaded || state.sizes_pending || !state.loaded || !state.diagnostics_ready {
        return;
    }

    state.sizes_pending = true;
    let load_id = state.load_generation;
    let apps = state.apps.clone();

    spawn(move || {
        let sizes = app_sizes(&apps);
        let _ = tx.send_blocking(Msg::SizesReady { load_id, sizes });
    });
}

pub fn apply_sizes(state: &mut State, load_id: u64, sizes: AppSizes) -> bool {
    if !state.is_current_load(load_id) {
        return false;
    }

    state.sizes = Arc::new(sizes);
    state.sizes_loaded = true;
    state.sizes_pending = false;
    state.index_generation = state.index_generation.wrapping_add(1);
    state.data_generation = state.data_generation.wrapping_add(1);
    state.view_cache = None;

    true
}

pub fn apply_details(state: &mut State, load_id: u64, details: DetailsReady) -> bool {
    let problem_count = details.report.problem_count();

    if !state.is_current_load(load_id) {
        return false;
    }

    let apps = Arc::make_mut(&mut state.apps);

    for app in apps.iter_mut() {
        app.package_name = details.packages.get(&app.path).cloned();
    }

    state.overrides = Arc::new(details.overrides);
    state.report = Some(Arc::new(details.report));
    state.health = details.health;
    state.diagnostics_ready = true;
    state.index_generation = state.index_generation.wrapping_add(1);
    state.view_cache = None;

    let apps = state.apps.clone();

    if let Some(view) = state.view.as_mut() {
        view.apps = apps;
        view.problem_count = problem_count;
    }

    true
}

/// Fetches metadata for an application unless it is cached or already pending.
pub fn request_metadata(tx: Sender<Msg>, state: &mut State, app: DesktopEntry) -> bool {
    if state.metadata.contains_key(&app.id) || !state.metadata_pending.insert(app.id.clone()) {
        return false;
    }

    spawn(move || {
        let metadata = describe_app(&app);

        let _ = tx.send_blocking(Msg::DetailsMetadata {
            app_id: app.id.clone(),
            metadata,
        });
    });

    true
}

pub fn apply_metadata(state: &mut State, app_id: &str, metadata: AppMetadata) {
    state.metadata_pending.remove(app_id);
    state.metadata.insert(app_id.to_string(), metadata);
}

/// Applies a visibility change to the cached entries and invalidates the view.
pub fn apply_visibility(state: &mut State, app_id: &str, hidden: bool) {
    state.data_generation = state.data_generation.wrapping_add(1);

    if let Some(app) = Arc::make_mut(&mut state.apps)
        .iter_mut()
        .find(|app| app.id == app_id)
    {
        app.no_display = hidden;
    }
}
