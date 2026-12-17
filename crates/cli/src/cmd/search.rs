use applist_core::desktop::{applications, DesktopEntry};
use clap::Args;
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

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

fn entry_id(entry: &DesktopEntry) -> String {
    entry
        .path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn score(matcher: &SkimMatcherV2, entry: &DesktopEntry, query: &str) -> Option<i64> {
    let id = entry_id(entry);
    let candidates = [
        entry.name.as_deref(),
        Some(id.as_str()),
        entry.package_name.as_deref(),
    ];

    candidates
        .into_iter()
        .flatten()
        .filter_map(|candidate| matcher.fuzzy_match(candidate, query))
        .max()
}

impl Search {
    pub fn run(self) {
        let matcher = SkimMatcherV2::default().smart_case();
        let mut matches: Vec<(i64, DesktopEntry)> = applications()
            .into_iter()
            .filter_map(|entry| score(&matcher, &entry, &self.query).map(|score| (score, entry)))
            .collect();

        matches.sort_by(|a, b| b.0.cmp(&a.0));
        matches.truncate(self.limit);

        if self.json {
            let entries: Vec<_> = matches.into_iter().map(|(_, entry)| entry).collect();
            let output = serde_json::to_string_pretty(&entries).expect("serialize applications");
            println!("{output}");
            return;
        }

        for (_, entry) in matches {
            let name = entry.name.as_deref().unwrap_or("Unnamed");
            let id = entry_id(&entry);
            println!(
                "{name}  [{id}]  ({}/{})",
                entry.source, entry.kind
            );
        }
    }
}
