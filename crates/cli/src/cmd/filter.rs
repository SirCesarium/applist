use applist_core::desktop::{
    AppFilter, AppSizes, DesktopEntry, Facet, FacetKind, SortKey, app_sizes,
};
use clap::Args;
use console::style;

/// Facet filters shared by `list` and `search`.
#[derive(Args)]
pub struct FilterArgs {
    /// Only show entries from these sources (comma-separated)
    #[arg(long, value_delimiter = ',', value_name = "SOURCE")]
    source: Vec<String>,

    /// Only show entries from these kinds (comma-separated)
    #[arg(long, value_delimiter = ',', value_name = "KIND")]
    kind: Vec<String>,

    /// Only show entries from these unified types (comma-separated)
    #[arg(long = "type", value_delimiter = ',', value_name = "TYPE")]
    app_type: Vec<String>,

    /// Only show entries with this computed menu status
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "STATUS",
        value_parser = ["visible", "hidden"]
    )]
    status: Vec<String>,

    /// Filter by the raw `NoDisplay` field
    #[arg(
        long = "no-display",
        value_delimiter = ',',
        value_name = "BOOL",
        value_parser = ["true", "false"]
    )]
    no_display: Vec<String>,

    /// Filter by the raw Hidden field
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "BOOL",
        value_parser = ["true", "false"]
    )]
    hidden: Vec<String>,

    /// Filter by whether `OnlyShowIn` rules are defined
    #[arg(
        long = "only-show-in",
        value_delimiter = ',',
        value_name = "STATE",
        value_parser = ["none", "present"]
    )]
    only_show_in: Vec<String>,

    /// Filter by whether `NotShowIn` rules are defined
    #[arg(
        long = "not-show-in",
        value_delimiter = ',',
        value_name = "STATE",
        value_parser = ["none", "present"]
    )]
    not_show_in: Vec<String>,

    /// Filter by `TryExec` resolvability
    #[arg(
        long = "try-exec",
        value_delimiter = ',',
        value_name = "STATE",
        value_parser = ["unset", "present", "missing"]
    )]
    try_exec: Vec<String>,

    /// Filter by shadowed desktop entries
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "STATE",
        value_parser = ["none", "present"]
    )]
    overrides: Vec<String>,

    /// Filter by diagnostic health
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "HEALTH",
        value_parser = ["ok", "warning", "error"]
    )]
    health: Vec<String>,

    /// Sort results by name, id, source, kind, type, status, health or size
    #[arg(long, value_name = "KEY")]
    sort: Option<SortKey>,

    /// Reverse the sort order
    #[arg(long, requires = "sort")]
    reverse: bool,

    /// Print per-facet option counts for the current query and filters
    #[arg(long)]
    facets: bool,
}

impl FilterArgs {
    pub fn to_filter(&self) -> AppFilter {
        let mut filter = AppFilter::new()
            .with_facet(FacetKind::Source, self.source.iter().cloned())
            .with_facet(FacetKind::Kind, self.kind.iter().cloned())
            .with_facet(FacetKind::Type, self.app_type.iter().cloned())
            .with_facet(FacetKind::Status, self.status.iter().cloned())
            .with_facet(FacetKind::NoDisplay, self.no_display.iter().cloned())
            .with_facet(FacetKind::Hidden, self.hidden.iter().cloned())
            .with_facet(FacetKind::OnlyShowIn, self.only_show_in.iter().cloned())
            .with_facet(FacetKind::NotShowIn, self.not_show_in.iter().cloned())
            .with_facet(FacetKind::TryExec, self.try_exec.iter().cloned())
            .with_facet(FacetKind::Overrides, self.overrides.iter().cloned())
            .with_facet(FacetKind::Health, self.health.iter().cloned());

        if let Some(key) = self.sort {
            filter = filter.with_sort(key, self.reverse);
        }

        filter
    }

    pub fn wants_facets(&self) -> bool {
        self.facets
    }

    /// Resolves installed sizes only when results are ordered by size.
    pub fn sizes_for(&self, apps: &[DesktopEntry]) -> AppSizes {
        if self.sort == Some(SortKey::Size) {
            app_sizes(apps)
        } else {
            AppSizes::new()
        }
    }
}

/// Prints facet option counts, marking selected values with brackets.
pub fn print_facets(facets: &[Facet]) {
    let width = facets
        .iter()
        .map(|facet| facet.label.chars().count())
        .max()
        .unwrap_or(0);

    println!();
    println!("{}", style("Facets").bold());

    for facet in facets {
        let values = if facet.options.is_empty() {
            style("none").dim().to_string()
        } else {
            facet
                .options
                .iter()
                .map(|option| {
                    let text = format!("{} {}", option.label, option.count);

                    if option.selected {
                        style(format!("[{text}]")).cyan().bold().to_string()
                    } else {
                        text
                    }
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };

        println!(
            "  {}  {values}",
            style(format!("{:<width$}", facet.label)).bold()
        );
    }
}
