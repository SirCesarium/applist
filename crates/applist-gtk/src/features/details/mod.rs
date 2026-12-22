use std::cell::RefCell;
use std::rc::Rc;
use std::thread::spawn;

use adw::prelude::*;
use adw::{ActionRow, ExpanderRow, NavigationPage, PreferencesGroup};
use applist_core::desktop::{
    AppMetadata, DesktopEntry, MenuHide, describe_app, kind_description, menu_hide_reason,
};
use gtk::glib::WeakRef;
use gtk::{Box, Builder, Button, Image, Label};

use crate::app::{Msg, Ui};
use crate::features::actions::{ask_confirmation, begin_uninstall, launch_app, toggle_visibility};
use crate::widgets::{app_display_name, apply_named_icon, clear_box};

pub(crate) struct DetailsRefs {
    pub(crate) app_id: String,
    page: WeakRef<NavigationPage>,
    icon: WeakRef<Image>,
    name: WeakRef<Label>,
    actions: WeakRef<Box>,
    fields: WeakRef<Box>,
}

#[derive(Clone, Default)]
pub struct DetailsUi {
    pub current: Rc<RefCell<Option<DetailsRefs>>>,
}

pub fn open_details(ui: &Ui, app: &DesktopEntry) {
    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/details.ui")));
    let page: NavigationPage = builder.object("details_page").unwrap();
    let icon: Image = builder.object("details_icon").unwrap();
    let name: Label = builder.object("details_name").unwrap();
    let actions: Box = builder.object("details_actions").unwrap();
    let fields: Box = builder.object("details_content").unwrap();

    {
        let mut details = ui.details.current.borrow_mut();
        *details = Some(DetailsRefs {
            app_id: app.id.clone(),
            page: page.downgrade(),
            icon: icon.downgrade(),
            name: name.downgrade(),
            actions: actions.downgrade(),
            fields: fields.downgrade(),
        });

        if let Some(refs) = details.as_ref() {
            fill_details(ui, refs, app);
        }
    }

    if let Some(nav) = ui.nav.upgrade() {
        nav.push(&page);
    }

    let needs_fetch = {
        let mut state = ui.state.borrow_mut();
        !state.metadata.contains_key(&app.id) && state.metadata_pending.insert(app.id.clone())
    };

    if needs_fetch {
        let tx = ui.tx.clone();
        let app_request = app.clone();

        spawn(move || {
            let metadata = describe_app(&app_request);

            let _ = tx.send_blocking(Msg::DetailsMetadata {
                app_id: app_request.id.clone(),
                metadata,
            });
        });
    }
}

pub fn refresh_open_details(ui: &Ui) {
    let Some(app_id) = ui
        .details
        .current
        .borrow()
        .as_ref()
        .map(|refs| refs.app_id.clone())
    else {
        return;
    };

    let app = {
        let state = ui.state.borrow();
        state.apps.iter().find(|app| app.id == app_id).cloned()
    };

    let Some(app) = app else {
        let page = {
            let details = ui.details.current.borrow();
            details
                .as_ref()
                .filter(|refs| refs.app_id == app_id)
                .and_then(|refs| refs.page.upgrade())
        };

        if let Some(page) = page {
            if let Some(nav) = ui.nav.upgrade() {
                if nav.visible_page().as_ref() == Some(&page) {
                    nav.pop();
                }
            }

            *ui.details.current.borrow_mut() = None;
        }

        return;
    };

    let details = ui.details.current.borrow();

    if let Some(refs) = details.as_ref() {
        if refs.app_id == app_id {
            fill_details(ui, refs, &app);
        }
    }
}

fn fill_details(ui: &Ui, refs: &DetailsRefs, app: &DesktopEntry) {
    let display_name = app_display_name(app);
    let (desktops, metadata) = {
        let state = ui.state.borrow();
        (
            state.desktops.clone(),
            state.metadata.get(&app.id).cloned().unwrap_or_default(),
        )
    };
    let hidden = menu_hide_reason(app, &desktops).is_some();

    fill_header(ui, refs, app, &display_name);
    fill_actions(ui, refs, app, &display_name, hidden);
    fill_fields(refs, app, &desktops, &metadata, hidden);
}

fn fill_header(ui: &Ui, refs: &DetailsRefs, app: &DesktopEntry, display_name: &str) {
    if let Some(page) = refs.page.upgrade() {
        page.set_title(display_name);
    }

    if let Some(name) = refs.name.upgrade() {
        name.set_label(display_name);
    }

    let Some(icon) = refs.icon.upgrade() else {
        return;
    };
    let icon_path = ui.state.borrow().icons.get(&app.id).cloned();
    let icon_name = app
        .icon
        .as_deref()
        .map(|value| value.trim())
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string());

    if let Some(path) = icon_path {
        icon.set_from_file(Some(path));
    } else if let Some(icon_name) = icon_name {
        apply_named_icon(&icon, &icon_name, 84);
    }
}

fn fill_actions(ui: &Ui, refs: &DetailsRefs, app: &DesktopEntry, display_name: &str, hidden: bool) {
    let Some(actions) = refs.actions.upgrade() else {
        return;
    };
    clear_box(&actions);

    let open_button = Button::with_label("Launch app");
    open_button.add_css_class("suggested-action");
    let ui_open = ui.clone();
    let app_open = app.clone();
    open_button.connect_clicked(move |_| launch_app(&ui_open, &app_open, None));
    actions.append(&open_button);

    let visibility_button = Button::with_label(if hidden {
        "Show in app menu"
    } else {
        "Hide from app menu"
    });
    let ui_visibility = ui.clone();
    let app_visibility = app.clone();
    let visibility_name = display_name.to_string();
    visibility_button.connect_clicked(move |_| {
        let (heading, body, accept_label) = if hidden {
            (
                format!("Show {visibility_name} in the app menu?"),
                "This updates the local desktop entry override so the application appears in menus again.",
                "Show",
            )
        } else {
            (
                format!("Hide {visibility_name} from the app menu?"),
                "This creates a local desktop entry override. You can show the application again from this screen.",
                "Hide",
            )
        };
        let ui_confirm = ui_visibility.clone();
        let app_confirm = app_visibility.clone();
        ask_confirmation(
            &ui_visibility,
            &heading,
            body,
            accept_label,
            false,
            move || toggle_visibility(&ui_confirm, &app_confirm),
        );
    });
    actions.append(&visibility_button);

    let uninstall_button = Button::with_label("Uninstall");
    uninstall_button.add_css_class("destructive-action");
    let ui_uninstall = ui.clone();
    let app_uninstall = app.clone();
    uninstall_button.connect_clicked(move |_| {
        begin_uninstall(&ui_uninstall, &app_uninstall);
    });
    actions.append(&uninstall_button);
}

fn fill_fields(
    refs: &DetailsRefs,
    app: &DesktopEntry,
    desktops: &[String],
    metadata: &AppMetadata,
    hidden: bool,
) {
    let Some(fields) = refs.fields.upgrade() else {
        return;
    };
    clear_box(&fields);

    let details = PreferencesGroup::builder().title("Details").build();

    if let Some(comment) = app
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        details.add(&row("Description", comment));
    }

    if let Some(version) = metadata.version.as_deref() {
        details.add(&row("Version", version));
    }

    if let Some(size) = metadata.size_label() {
        details.add(&row("Size on disk", &size));
    }

    if let Some(license) = metadata.license.as_deref() {
        details.add(&row("License", license));
    }

    if let Some(homepage) = metadata.homepage.as_deref() {
        details.add(&website_row(homepage));
    }

    if !app.categories.is_empty() {
        details.add(&row("Categories", &app.categories.join(", ")));
    }

    if let Some(installed) = metadata.install_date.as_deref() {
        details.add(&install_date_row(installed));
    }

    details.add(&row(
        "Installed via",
        &app.source.install_summary(app.package_name.as_deref()),
    ));
    details.add(&row("App type", &kind_description(&app.kind)));

    if !app.overrides.is_empty() {
        details.add(&row(
            "Custom changes",
            "Local changes override the original desktop file.",
        ));
    }

    details.add(&row(
        "Shown in app menu",
        &menu_visibility_text(hidden, menu_hide_reason(app, desktops)),
    ));

    fields.append(&details);

    let advanced_group = PreferencesGroup::new();
    advanced_group.add(&build_advanced(app, desktops, hidden));
    fields.append(&advanced_group);
}

fn build_advanced(app: &DesktopEntry, desktops: &[String], hidden: bool) -> ExpanderRow {
    let advanced = ExpanderRow::builder()
        .title("Advanced details")
        .subtitle("Raw values from the desktop file")
        .build();

    add_optional(&advanced, "Generic name", app.generic_name.as_deref());
    advanced.add_row(&key_value_row("Desktop ID", &app.id));
    advanced.add_row(&key_value_row(
        "Desktop file",
        &app.path.display().to_string(),
    ));
    advanced.add_row(&key_value_row("Source", app.source.as_str()));
    add_optional(&advanced, "Package", app.package_name.as_deref());
    advanced.add_row(&key_value_row("Kind", &app.kind));
    add_optional(&advanced, "Exec", app.exec.as_deref());
    add_optional(&advanced, "TryExec", app.try_exec.as_deref());
    add_optional(&advanced, "Icon", app.icon.as_deref());
    advanced.add_row(&key_value_row(
        "Hidden",
        if app.is_hidden { "yes" } else { "no" },
    ));
    advanced.add_row(&key_value_row(
        "NoDisplay",
        if app.no_display { "yes" } else { "no" },
    ));

    if !app.only_show_in.is_empty() {
        advanced.add_row(&key_value_row("OnlyShowIn", &app.only_show_in.join(";")));
    }

    if !app.not_show_in.is_empty() {
        advanced.add_row(&key_value_row("NotShowIn", &app.not_show_in.join(";")));
    }

    if !app.keywords.is_empty() {
        advanced.add_row(&key_value_row("Keywords", &app.keywords.join(";")));
    }

    advanced.add_row(&key_value_row(
        "In menu",
        &if hidden {
            match menu_hide_reason(app, desktops) {
                Some(reason) => format!("no ({})", reason.reason()),
                None => "yes".to_string(),
            }
        } else {
            "yes".to_string()
        },
    ));

    if !app.overrides.is_empty() {
        let paths = app
            .overrides
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        advanced.add_row(&key_value_row("Overrides", &paths));
    }

    advanced
}

fn row(title: &str, subtitle: &str) -> ActionRow {
    ActionRow::builder()
        .use_markup(false)
        .title(title)
        .subtitle(subtitle)
        .title_selectable(false)
        .subtitle_selectable(false)
        .build()
}

fn install_date_row(raw: &str) -> ActionRow {
    let formatted = format_install_date(raw);
    let row = row("Installed on", &formatted);

    if formatted != raw {
        row.set_tooltip_text(Some(raw));
    }

    row
}

/// Renders package-manager install timestamps as `Dec 20, 2026 · 19:48`.
fn format_install_date(raw: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    let tokens: Vec<&str> = raw.split_whitespace().collect();
    let Some(month) = tokens.iter().find_map(|token| {
        MONTHS
            .iter()
            .find(|name| name.eq_ignore_ascii_case(token))
            .copied()
    }) else {
        return raw.to_string();
    };

    let Some(time_index) = tokens.iter().position(|token| token.contains(':')) else {
        return raw.to_string();
    };
    let time_parts: Vec<&str> = tokens[time_index].split(':').collect();
    let Some(hour) = time_parts.first().and_then(|v| v.parse::<u32>().ok()) else {
        return raw.to_string();
    };
    let Some(minute) = time_parts.get(1).and_then(|v| v.parse::<u32>().ok()) else {
        return raw.to_string();
    };
    let meridiem = tokens
        .get(time_index + 1)
        .filter(|token| token.eq_ignore_ascii_case("AM") || token.eq_ignore_ascii_case("PM"))
        .copied();
    let hour = match meridiem {
        Some(mark) if mark.eq_ignore_ascii_case("PM") && hour < 12 => hour + 12,
        Some(mark) if mark.eq_ignore_ascii_case("AM") && hour == 12 => 0,
        _ => hour,
    };

    let year = tokens.iter().find_map(|token| {
        (token.len() == 4)
            .then(|| token.parse::<u32>().ok())
            .flatten()
    });
    let day = tokens.iter().find_map(|token| {
        if token.len() > 2 {
            return None;
        }

        let value = token.parse::<u32>().ok()?;
        (1..=31).contains(&value).then_some(value)
    });
    let (Some(year), Some(day)) = (year, day) else {
        return raw.to_string();
    };

    format!("{month} {day}, {year} · {hour:02}:{minute:02}")
}

fn website_row(url: &str) -> ActionRow {
    let row = row("Website", url);
    row.set_activatable(true);
    row.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
    let url = url.to_string();
    row.connect_activated(move |_| {
        let url = url.clone();
        spawn(move || {
            let _ = std::process::Command::new("xdg-open").arg(url).spawn();
        });
    });

    row
}

fn key_value_row(key: &str, value: &str) -> ActionRow {
    ActionRow::builder()
        .use_markup(false)
        .title(key)
        .subtitle(value)
        .title_selectable(true)
        .subtitle_selectable(true)
        .build()
}

fn add_optional(advanced: &ExpanderRow, key: &str, value: Option<&str>) {
    if let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) {
        advanced.add_row(&key_value_row(key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::format_install_date;

    #[test]
    fn formats_pacman_install_dates() {
        assert_eq!(
            format_install_date("Sun Dec 20 19:48:09 2026"),
            "Dec 20, 2026 · 19:48"
        );
    }

    #[test]
    fn formats_rpm_install_dates() {
        assert_eq!(
            format_install_date("Sat 20 Dec 2026 07:12:34 PM CET"),
            "Dec 20, 2026 · 19:12"
        );
    }

    #[test]
    fn keeps_unknown_dates_unchanged() {
        assert_eq!(
            format_install_date("2026-12-20T19:48:09Z"),
            "2026-12-20T19:48:09Z"
        );
    }
}

fn menu_visibility_text(hidden: bool, reason: Option<MenuHide>) -> String {
    if !hidden {
        return "Shown".to_string();
    }

    match reason {
        Some(MenuHide::Hidden) => "Hidden from the app menu".to_string(),
        Some(MenuHide::NoDisplay) => "Configured not to appear in menus".to_string(),
        Some(MenuHide::NotShowIn) => "Excluded from this desktop environment".to_string(),
        Some(MenuHide::OnlyShowIn) => "Only shown in another desktop environment".to_string(),
        Some(MenuHide::MissingTryExec) => "Program not installed or not runnable".to_string(),
        None => "Shown".to_string(),
    }
}
