use applist_core::desktop::AppRegistry;
use clap::Args;
use serde_json::to_string_pretty;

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
}

impl Search {
    pub fn run(self) {
        let registry = AppRegistry::load();
        let matches = registry.search(&self.query, self.limit);

        if self.json {
            let output = to_string_pretty(&matches).expect("serialize applications");
            println!("{output}");
            return;
        }

        for entry in matches {
            let name = entry.name.as_deref().unwrap_or("Unnamed");
            println!("{name}  [{}]  ({}/{})", entry.id, entry.source, entry.kind);
        }
    }
}
