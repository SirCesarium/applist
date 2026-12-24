#![allow(clippy::unwrap_used, clippy::expect_used, clippy::absolute_paths)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use applist_core::desktop::{
    IconCache, LaunchRequest, OverrideKind, Visibility, applications_in_dir, applications_in_dirs,
    doctor_report_with_health, list_overrides_in, plan_launch_with, remove_override,
    set_visibility_in,
};
use image::{DynamicImage, Rgba, RgbaImage};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "applist-it-{name}-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();

        Self(path)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);

        fs::create_dir_all(&path).unwrap();
        path
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_desktop(dir: &Path, id: &str, name: &str) -> PathBuf {
    let path = dir.join(format!("{id}.desktop"));

    fs::write(
        &path,
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/env\n"),
    )
    .unwrap();

    path
}

#[test]
fn shadow_chain_tracks_override_creation_and_removal() {
    let fixture = Fixture::new("shadow-chain");
    let apps = fixture.dir("applications");
    let high = fixture.dir("system-high");
    let low = fixture.dir("system-low");
    let low_path = write_desktop(&low, "demo", "Low Demo");
    let high_path = write_desktop(&high, "demo", "High Demo");
    let dirs = vec![apps.clone(), high.clone(), low.clone()];

    let initial = applications_in_dirs(&dirs);

    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].name.as_deref(), Some("High Demo"));
    assert_eq!(initial[0].path, high_path);
    assert_eq!(initial[0].overrides, [low_path.as_path()]);

    let hidden = set_visibility_in(&apps, &initial[0], Visibility::Hidden).unwrap();

    assert_eq!(hidden.path, apps.join("demo.desktop"));

    let shadowed = applications_in_dirs(&dirs);

    assert_eq!(shadowed.len(), 1);
    assert_eq!(shadowed[0].path, apps.join("demo.desktop"));
    assert_eq!(shadowed[0].overrides, [high_path.clone(), low_path.clone()]);

    let overrides = list_overrides_in(&apps, &dirs);

    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].kind, OverrideKind::Generated);
    assert_eq!(overrides[0].shadows.as_deref(), Some(high_path.as_path()));

    remove_override(&overrides[0]).unwrap();

    let restored = applications_in_dirs(&dirs);

    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].path, high_path);
    assert_eq!(restored[0].overrides, [low_path]);
}

#[test]
fn uninstall_leaves_orphan_override_that_doctor_reports_and_removal_cleans() {
    let fixture = Fixture::new("orphan");
    let apps = fixture.dir("applications");
    let system = fixture.dir("system");
    let system_path = write_desktop(&system, "demo", "Demo");
    let dirs = vec![apps.clone(), system.clone()];
    let app = applications_in_dirs(&dirs).remove(0);

    let hidden = set_visibility_in(&apps, &app, Visibility::Hidden).unwrap();

    assert!(hidden.path.exists());

    fs::remove_file(&system_path).unwrap();

    let overrides = list_overrides_in(&apps, &dirs);

    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].shadows, None);

    let remaining = applications_in_dirs(&dirs);
    let (report, _) = doctor_report_with_health(&remaining, &[], &overrides);

    assert_eq!(report.orphan_overrides.len(), 1);
    assert_eq!(report.orphan_overrides[0].id, "demo");
    assert_eq!(report.orphan_overrides[0].path, hidden.path);

    remove_override(&overrides[0]).unwrap();

    assert!(!hidden.path.exists());
    assert!(list_overrides_in(&apps, &dirs).is_empty());
}

#[test]
fn plan_launch_preserves_quoted_exec_and_expands_uris_and_actions() {
    let fixture = Fixture::new("exec");
    let apps = fixture.dir("applications");

    fs::write(
        apps.join("editor.desktop"),
        "[Desktop Entry]\nType=Application\nName=Complex Editor\nIcon=editor\nExec=/usr/bin/env EDITOR_MODE=test \"/opt/My App/editor\" --flag %U %i\nActions=new-window;\n\n[Desktop Action new-window]\nName=New Window\nExec=/usr/bin/env ACTION=new \"/opt/My App/editor\" --new-window %u\n",
    )
    .unwrap();

    let app = applications_in_dir(&apps).remove(0);
    let open = plan_launch_with(
        &app,
        &LaunchRequest {
            action: None,
            uris: vec!["file:///tmp/notes one.txt".to_string()],
        },
    )
    .unwrap();

    assert_eq!(open.program, "/usr/bin/env");
    assert_eq!(
        open.args,
        [
            "EDITOR_MODE=test",
            "/opt/My App/editor",
            "--flag",
            "file:///tmp/notes one.txt",
            "--icon",
            "editor",
        ]
    );

    let action = plan_launch_with(
        &app,
        &LaunchRequest {
            action: Some("new-window".to_string()),
            uris: vec!["file:///tmp/notes two.txt".to_string()],
        },
    )
    .unwrap();

    assert_eq!(action.action.as_deref(), Some("new-window"));
    assert_eq!(
        action.args,
        [
            "ACTION=new",
            "/opt/My App/editor",
            "--new-window",
            "file:///tmp/notes two.txt",
        ]
    );
}

#[test]
fn icon_cache_reloads_after_file_changes_and_removal() {
    let fixture = Fixture::new("icon-cache");
    let path = fixture.path().join("icon.png");
    let red = RgbaImage::from_pixel(16, 16, Rgba([255, 0, 0, 255]));

    DynamicImage::ImageRgba8(red).save(&path).unwrap();

    let cache = IconCache::new();
    let icon_value = path.to_string_lossy().into_owned();
    let first = cache.load_resolved(&icon_value, 16).unwrap();

    assert_eq!(&first.rgba[..4], &[255, 0, 0, 255]);

    thread::sleep(Duration::from_millis(20));

    let blue = RgbaImage::from_pixel(16, 16, Rgba([0, 0, 255, 255]));

    DynamicImage::ImageRgba8(blue).save(&path).unwrap();

    let second = cache.load_resolved(&icon_value, 16).unwrap();

    assert_eq!(&second.rgba[..4], &[0, 0, 255, 255]);
    assert!(!Arc::ptr_eq(&first, &second));

    fs::remove_file(&path).unwrap();

    assert!(cache.load_resolved(&icon_value, 16).is_none());
}

#[test]
fn discovery_reloads_desktop_entry_after_file_changes() {
    let fixture = Fixture::new("reparse");
    let apps = fixture.dir("applications");
    let path = write_desktop(&apps, "demo", "First");

    let first = applications_in_dir(&apps);

    assert_eq!(first.len(), 1);
    assert_eq!(first[0].name.as_deref(), Some("First"));

    fs::write(
        &path,
        "[Desktop Entry]\nType=Application\nName=Second Renamed\nExec=/usr/bin/env\n",
    )
    .unwrap();

    let second = applications_in_dir(&apps);

    assert_eq!(second.len(), 1);
    assert_eq!(second[0].name.as_deref(), Some("Second Renamed"));
}
