//! Existing settings: disk writes and independent normal-launch constructor reads.
use super::{NodesApp, WorkspaceMode, egui, theme, ui_polish};
use crate::canvas::WireFocus;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ROOT_ENV: &str = "NODES_TEST_SETTINGS_ROUNDTRIP_ROOT";
const PHASE_ENV: &str = "NODES_TEST_SETTINGS_ROUNDTRIP_PHASE";
const TEST_NAME: &str = "app::app_settings_roundtrip_tests::configured_profile_roundtrip";
const UNKNOWN: &str = "future.preference=日本語=a=b";
const SEED: &str = concat!(
    "# keep this comment\n",
    "future.preference=日本語=a=b\n",
    "unrecognized line\n",
    "theme=light\n",
    "ui_scale=1.00\n",
    "grid=on\n",
    "hover_labels=on\n",
    "navigation_preset=mouse\n",
    "wire_focus=off\n",
    "wire_focus=faint\n",
    "workspace_mode=standard\n",
    "workspace_standard=1,0,1\n",
    "adaptive_nodes=on;\n",
    "tutorial=done\n",
);
const MALFORMED: &str = concat!(
    "future.preference=日本語=a=b\n",
    "unrecognized line\n",
    "theme=unknown\n",
    "ui_scale=NaN\n",
    "grid=invalid\n",
    "hover_labels=invalid\n",
    "navigation_preset=invalid\n",
    "wire_focus=invalid\n",
    "workspace_mode=invalid\n",
    "workspace_beginner=1,2,0\n",
    "workspace_standard=0,1,0\n",
    "adaptive_nodes=invalid\n",
    "tutorial=done\n",
);

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn profile_settings(root: &Path) -> PathBuf {
    root.join(if cfg!(windows) { "NODES" } else { "morphlet" })
        .join("settings.txt")
}

fn run_phase(root: &Path, phase: &str) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
        .env(ROOT_ENV, root)
        .env(PHASE_ENV, phase)
        .env("LOCALAPPDATA", root)
        .env("XDG_DATA_HOME", root)
        .env("HOME", root)
        .spawn()
        .expect("start isolated settings test");
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(status.success(), "{phase}: {status}");
                break;
            }
            Ok(None) if started.elapsed() < Duration::from_secs(120) => {
                thread::sleep(Duration::from_millis(25));
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{phase}: timed out or could not poll: {result:?}");
            }
        }
    }
    assert_eq!(
        fs::read_to_string(root.join(format!("{phase}.receipt"))).unwrap(),
        phase
    );
}

fn panels(app: &NodesApp) -> (bool, bool, bool) {
    (app.show_library, app.show_workspace, app.show_inspector)
}

fn assert_unknown(text: &str) {
    assert_eq!(text.lines().filter(|line| *line == UNKNOWN).count(), 1);
    assert!(text.lines().any(|line| line == "unrecognized line"));
}

fn assert_reloaded(app: &NodesApp) {
    assert_eq!(app.theme_mode, theme::Mode::Oled);
    assert_eq!(theme::mode(), theme::Mode::Oled);
    assert_eq!(app.ui_scale, 1.25);
    assert!(app.canvas.hide_grid);
    assert_eq!(app.canvas.wire_focus, WireFocus::Fainter);
    assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Trackpad);
    assert!(!ui_polish::hover_labels_enabled());
    assert!(!app.shelf.recommendations_enabled());
    assert_eq!(app.workspace_mode, WorkspaceMode::Expert);
    assert_eq!(panels(app), (false, true, false));
    assert_eq!(app.saved_workspace, panels(app));
    assert_eq!(
        NodesApp::load_workspace_layout(WorkspaceMode::Advanced),
        (true, false, true)
    );
}

fn isolated_phase(root: &Path, phase: &str) {
    assert_eq!(
        fs::read_to_string(root.join("fixture-owner")).unwrap(),
        TEST_NAME
    );
    let settings = profile_settings(root);
    assert_eq!(
        ui_polish::settings_path().as_deref(),
        Some(settings.as_path())
    );
    let before = fs::read_to_string(&settings).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, None);
    assert_eq!(fs::read_to_string(&settings).unwrap(), before);
    assert!(!app.dirty);
    match phase {
        "edit" => {
            assert_eq!(before, SEED);
            assert_eq!(app.theme_mode, theme::Mode::Light);
            assert_eq!(app.ui_scale, 1.);
            assert!(!app.canvas.hide_grid);
            // Existing parser reads the first duplicate.
            assert_eq!(app.canvas.wire_focus, WireFocus::Off);
            assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Mouse);
            assert!(ui_polish::hover_labels_enabled());
            assert!(app.shelf.recommendations_enabled());
            assert_eq!(app.workspace_mode, WorkspaceMode::Advanced);
            assert_eq!(panels(&app), (true, false, true));

            // Existing application actions and the same settings writers used
            // by the menu/help controls (not simulated native pointer events).
            app.set_theme(theme::Mode::Oled, &ctx);
            app.toggle_canvas_grid();
            ui_polish::set_nav_preset(ui_polish::NavPreset::Trackpad);
            ui_polish::save_nav_preset(ui_polish::NavPreset::Trackpad).unwrap();
            ui_polish::set_hover_labels(false);
            ui_polish::save_hover_labels(false).unwrap();
            app.ui_scale = 1.25;
            app.canvas.wire_focus = WireFocus::Fainter;
            ui_polish::save_setting_line(&format!("ui_scale={:.2}", app.ui_scale)).unwrap();
            ui_polish::save_setting_line(&format!(
                "wire_focus={}",
                app.canvas.wire_focus.setting()
            ))
            .unwrap();
            app.switch_workspace(WorkspaceMode::Expert);
            app.show_library = false;
            app.show_workspace = true;
            app.show_inspector = false;
            app.persist_workspace();
            app.shelf.set_recommendations(false);
            app.shelf.persist_usage().unwrap();

            let after = fs::read_to_string(&settings).unwrap();
            assert_unknown(&after);
            assert!(after.lines().any(|line| line == "# keep this comment"));
            assert_eq!(
                after
                    .lines()
                    .filter(|line| line.starts_with("wire_focus="))
                    .count(),
                1
            );
            let snapshot = ui_polish::SettingsSnapshot::load();
            assert_eq!(snapshot.get("tutorial").as_deref(), Some("done"));
            assert_eq!(snapshot.get("workspace_standard").as_deref(), Some("1,0,1"));
            assert_eq!(snapshot.get("adaptive_nodes").as_deref(), Some("off;"));
            assert_reloaded(&app);
        }
        "reload" => {
            assert_unknown(&before);
            assert_reloaded(&app);
            // No-op application actions cannot rewrite a settled profile.
            app.set_theme(theme::Mode::Oled, &ctx);
            app.switch_workspace(WorkspaceMode::Expert);
            app.persist_workspace();
            app.shelf.persist_usage().unwrap();
            assert_eq!(fs::read_to_string(&settings).unwrap(), before);
        }
        "malformed" => {
            assert_eq!(before, MALFORMED);
            assert_eq!(app.theme_mode, theme::Mode::Melt);
            assert_eq!(app.ui_scale, 1.);
            assert!(!app.canvas.hide_grid);
            assert_eq!(app.canvas.wire_focus, WireFocus::Faint);
            assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Standard);
            assert!(ui_polish::hover_labels_enabled());
            assert!(app.shelf.recommendations_enabled());
            assert_eq!(app.workspace_mode, WorkspaceMode::Easy);
            assert_eq!(panels(&app), (false, true, true));
            assert_eq!(
                NodesApp::load_workspace_layout(WorkspaceMode::Advanced),
                (false, true, false)
            );
            // Correct only edited keys; do not erase unknown or other invalid
            // settings just because one value was changed.
            app.toggle_canvas_grid();
            ui_polish::save_hover_labels(false).unwrap();
            let after = fs::read_to_string(&settings).unwrap();
            assert_unknown(&after);
            assert!(after.lines().any(|line| line == "ui_scale=NaN"));
            assert!(after.lines().any(|line| line == "theme=unknown"));
        }
        "malformed_reload" => {
            assert_unknown(&before);
            assert_eq!(app.theme_mode, theme::Mode::Melt);
            assert_eq!(app.ui_scale, 1.);
            assert!(app.canvas.hide_grid);
            assert!(!ui_polish::hover_labels_enabled());
            assert_eq!(app.workspace_mode, WorkspaceMode::Easy);
            assert_eq!(panels(&app), (false, true, true));
        }
        _ => panic!("unknown isolated phase: {phase}"),
    }
    assert!(!app.dirty, "application settings must not dirty a project");
    fs::write(root.join(format!("{phase}.receipt")), phase).unwrap();
}

#[test]
fn configured_profile_roundtrip() {
    if let Some(root) = std::env::var_os(ROOT_ENV) {
        let phase = std::env::var(PHASE_ENV).expect("isolated phase");
        isolated_phase(&PathBuf::from(root), &phase);
        return;
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "nodes-settings-roundtrip-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    let root = Scratch(root);
    fs::write(root.0.join("fixture-owner"), TEST_NAME).unwrap();
    let settings = profile_settings(&root.0);
    fs::create_dir(settings.parent().unwrap()).unwrap();
    fs::write(&settings, SEED).unwrap();
    run_phase(&root.0, "edit");
    run_phase(&root.0, "reload");
    fs::write(&settings, MALFORMED).unwrap();
    run_phase(&root.0, "malformed");
    run_phase(&root.0, "malformed_reload");
}
