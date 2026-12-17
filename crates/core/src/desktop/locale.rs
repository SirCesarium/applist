use std::env;

pub fn current_locale_candidates() -> (Option<String>, Option<String>) {
    let raw = env::var("LC_ALL")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| env::var("LC_MESSAGES").ok().filter(|v| !v.is_empty()))
        .or_else(|| env::var("LANG").ok().filter(|v| !v.is_empty()));

    let Some(raw) = raw else {
        return (None, None);
    };

    let base = raw.split('.').next().unwrap_or(&raw);
    let base = base.split('@').next().unwrap_or(base);

    if base.is_empty() || base == "C" || base == "POSIX" {
        return (None, None);
    }

    let full = base.to_string();
    let lang = base
        .split('_')
        .next()
        .filter(|l| !l.is_empty())
        .map(str::to_string);

    (Some(full), lang)
}
