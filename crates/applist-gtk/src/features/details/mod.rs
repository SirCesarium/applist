use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;
use std::thread::spawn;

use adw::prelude::*;
use adw::{ActionRow, ExpanderRow, NavigationPage, PreferencesGroup};
use applist_core::desktop::{AppMetadata, DesktopEntry, menu_hide_reason};
use applist_shell::details::{DetailValue, collect_detail_fields};
use applist_shell::tasks;
use gtk::glib::WeakRef;
use gtk::{Box, Builder, Button, Image, Label};

use crate::app::Ui;
use crate::features::actions::{ask_confirmation, begin_uninstall, launch_app, toggle_visibility};
use crate::widgets::{app_display_name, apply_named_icon, clear_box, template_object};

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
    let page: NavigationPage = template_object(&builder, "details_page");
    let icon: Image = template_object(&builder, "details_icon");
    let name: Label = template_object(&builder, "details_name");
    let actions: Box = template_object(&builder, "details_actions");
    let fields: Box = template_object(&builder, "details_content");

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

    tasks::request_metadata(ui.tx.clone(), &mut ui.state.borrow_mut(), app.clone());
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
            if let Some(nav) = ui.nav.upgrade()
                && nav.visible_page().as_ref() == Some(&page)
            {
                nav.pop();
            }

            *ui.details.current.borrow_mut() = None;
        }

        return;
    };

    let details = ui.details.current.borrow();

    if let Some(refs) = details.as_ref()
        && refs.app_id == app_id
    {
        fill_details(ui, refs, &app);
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
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToString::to_string);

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

    for field in collect_detail_fields(app, desktops, metadata) {
        let title = field.title;
        let widget = match field.value {
            DetailValue::Text(value) => row(title, &value),
            DetailValue::Website(url) => website_row(title, &url),
            DetailValue::InstallDate { raw, formatted } => {
                install_date_row(title, &raw, &formatted)
            }
        };

        details.add(&widget);
    }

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

fn install_date_row(title: &str, raw: &str, formatted: &str) -> ActionRow {
    let row = row(title, formatted);

    if formatted != raw {
        row.set_tooltip_text(Some(raw));
    }

    row
}

fn website_row(title: &str, url: &str) -> ActionRow {
    let row = row(title, url);
    row.set_activatable(true);
    row.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
    let url = url.to_string();
    row.connect_activated(move |_| {
        let url = url.clone();
        spawn(move || {
            let _ = Command::new("xdg-open").arg(url).spawn();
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
