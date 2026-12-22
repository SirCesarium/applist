use applist_core::desktop::{
    AppRegistry, DesktopEntry, FilterResult, current_desktops, filter_apps_with_sizes,
};
use clap::Args;
use serde_json::to_string_pretty;

use super::filter::{FilterArgs, print_facets};

#[derive(Args)]
pub struct Search {
    /// Text to fuzzy-match against name, ID and package
    query: String,

    /// Maximum number of results
    #[arg(short, long, default_value_t = 20)]
    limit: usize,

    /// Print the full entries as JSON
    #[arg(short, long)]
    json: bool,

    #[command(flatten)]
    filter: FilterArgs,
}

impl Search {
    pub fn run(self) {
        let registry = AppRegistry::load();
        let apps = registry.apps();
        let desktops = current_desktops();
        let filter = self.filter.to_filter().with_query(self.query.as_str());
        let sizes = self.filter.sizes_for(apps);
        let result = filter_apps_with_sizes(apps, &desktops, &filter, &sizes);
        let FilterResult { apps, facets } = result;
        let apps: Vec<&DesktopEntry> = apps.into_iter().take(self.limit).collect();
        let show_facets = self.filter.wants_facets();

        if self.json {
            let output = if show_facets {
                to_string_pretty(&FilterResult { apps, facets })
            } else {
                to_string_pretty(&apps)
            }
            .expect("serialize applications");
            println!("{output}");
            return;
        }

        for entry in &apps {
            let name = entry.name.as_deref().unwrap_or("Unnamed");
            println!("{name}  [{}]  ({}/{})", entry.id, entry.source, entry.kind);
        }

        if show_facets {
            print_facets(&facets);
        }
    }
}
