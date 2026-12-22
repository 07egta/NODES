//! Regression coverage for native project save-as versus snapshot copy.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root =
            std::env::temp_dir().join(format!("nodes-save-copy-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app_for(ctx: &egui::Context, root: &Scratch, path: Option<PathBuf>) -> NodesApp {
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    NodesApp::new(&cc, path, Some(root.path("unused.png")))
}

fn fixture(root: &Scratch, name: &str) -> PathBuf {
    let path = root.path(name);
    persistence::save(&path, &Project::new("Original", Graph::default())).unwrap();
    path
}

fn edit(app: &mut NodesApp) {
    app.project.graph.add(NodeKind::Add, [90., 120.]).unwrap();
    app.dirty = true;
}

fn picker_frame(app: &mut NodesApp, ctx: &egui::Context, key: Option<egui::Key>) {
    let events = key
        .map(|key| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        })
        .into_iter()
        .collect();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200., 800.),
            )),
            events,
            ..Default::default()
        },
        |ctx| app.file_dialog(ctx),
    );
}

#[test]
fn save_as_switches_active_path_and_later_save_only_updates_new_file() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let original_bytes = std::fs::read(&source).unwrap();
    let target = root.path("renamed.morph");
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);

    assert!(!app.save(true));
    assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::Save);
    app.file_picker = Some(FilePicker::new(
        FileTask::Save,
        root.0.clone(),
        "renamed.morph".into(),
    ));
    picker_frame(&mut app, &ctx, None);
    picker_frame(&mut app, &ctx, Some(egui::Key::Enter));
    assert!(app.file_picker.is_none());
    assert_eq!(app.file_path.as_deref(), Some(target.as_path()));
    assert!(!app.dirty);
    assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
    assert_eq!(std::fs::read(&source).unwrap(), original_bytes);

    edit(&mut app);
    assert!(app.save(false));
    assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
    assert_eq!(std::fs::read(&source).unwrap(), original_bytes);
}

#[test]
fn copy_picker_saves_edited_snapshot_without_changing_active_save_state() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let original_bytes = std::fs::read(&source).unwrap();
    let target = root.path("copy.morph");
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);

    let slot = persistence::RecoverySlot::new(&root.path("autosave.morph")).unwrap();
    slot.save(&app.project).unwrap();
    let recovery_path = slot.path().to_path_buf();
    let recovery_bytes = std::fs::read(&recovery_path).unwrap();
    app.recovery_slot = Some(slot);
    let last_autosave = app.last_autosave;

    app.execute_command(CommandAction::SaveProjectCopy, &ctx);
    assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::SaveCopy);
    app.file_picker = Some(FilePicker::new(
        FileTask::SaveCopy,
        root.0.clone(),
        "copy.morph".into(),
    ));
    picker_frame(&mut app, &ctx, None);
    picker_frame(&mut app, &ctx, Some(egui::Key::Enter));

    assert!(app.file_picker.is_none());
    assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert!(app.dirty);
    assert_eq!(app.last_autosave, last_autosave);
    assert_eq!(app.recovery_slot.as_ref().unwrap().path(), recovery_path);
    assert_eq!(std::fs::read(&recovery_path).unwrap(), recovery_bytes);
    assert_eq!(std::fs::read(&source).unwrap(), original_bytes);

    let copy_bytes = std::fs::read(&target).unwrap();
    edit(&mut app);
    assert!(app.save(false));
    assert_eq!(persistence::load(&source).unwrap().graph, app.project.graph);
    assert_eq!(std::fs::read(&target).unwrap(), copy_bytes);
    assert!(!app.dirty);
    assert!(app.recovery_slot.is_none());
}

#[test]
fn copy_overwrite_retains_destination_backup_and_refuses_active_path() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let original_bytes = std::fs::read(&source).unwrap();
    let target = fixture(&root, "copy.morph");
    let previous_copy_bytes = std::fs::read(&target).unwrap();
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);

    // Enter requests overwrite rather than writing. Escape cancels it.
    app.file_picker = Some(FilePicker::new(
        FileTask::SaveCopy,
        root.0.clone(),
        "copy.morph".into(),
    ));
    picker_frame(&mut app, &ctx, None);
    picker_frame(&mut app, &ctx, Some(egui::Key::Enter));
    assert!(app.file_picker.is_some());
    assert_eq!(std::fs::read(&target).unwrap(), previous_copy_bytes);
    picker_frame(&mut app, &ctx, Some(egui::Key::Escape));
    assert!(app.file_picker.is_none());
    assert_eq!(std::fs::read(&target).unwrap(), previous_copy_bytes);

    // Use the explicitly approved revision through checked persistence.
    assert!(app.save_copy_to_revision(target.clone(), Some(&previous_copy_bytes)));
    assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
    assert_eq!(
        std::fs::read(root.path(".nodes-backups/copy.morph/previous.morph")).unwrap(),
        previous_copy_bytes
    );
    assert!(!app.save_copy_to(source.clone()));
    assert!(!app.save_copy_to(root.path("./source.morph")));
    #[cfg(windows)]
    assert!(!app.save_copy_to(root.path("SOURCE.MORPH")));
    assert_eq!(std::fs::read(&source).unwrap(), original_bytes);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert!(app.dirty);
}

#[test]
fn copy_of_untitled_project_does_not_adopt_name_or_mark_clean() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let mut app = app_for(&ctx, &root, None);
    let target = root.path("untitled-copy.morph");
    edit(&mut app);
    let name = app.project.name.clone();

    assert!(app.save_copy_to(target.clone()));
    assert!(app.file_path.is_none());
    assert!(app.dirty);
    assert_eq!(app.project.name, name);
    assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
    assert!(!app.save(false));
    assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::Save);
}

#[test]
fn failures_preserve_editing_state_for_save_as_and_copy() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let original_bytes = std::fs::read(&source).unwrap();
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);
    let graph = app.project.graph.clone();
    let invalid = root.path("missing-directory/failure.morph");
    let last_autosave = app.last_autosave;
    let slot = persistence::RecoverySlot::new(&root.path("autosave.morph")).unwrap();
    slot.save(&app.project).unwrap();
    let recovery_path = slot.path().to_path_buf();
    let recovery_bytes = std::fs::read(&recovery_path).unwrap();
    app.recovery_slot = Some(slot);

    assert!(!app.save_to(invalid.clone()));
    assert!(!app.save_copy_to(invalid.clone()));
    assert!(!invalid.exists());
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert!(app.dirty);
    assert_eq!(app.project.graph, graph);
    assert_eq!(app.last_autosave, last_autosave);
    assert_eq!(app.recovery_slot.as_ref().unwrap().path(), recovery_path);
    assert_eq!(std::fs::read(&recovery_path).unwrap(), recovery_bytes);
    assert_eq!(std::fs::read(&source).unwrap(), original_bytes);

    // A clean source must also stay clean after a copy.
    app.dirty = false;
    assert!(app.save_copy_to(root.path("clean-copy.morph")));
    assert!(!app.dirty);
}

#[test]
fn copy_approval_cannot_publish_over_same_size_change_after_picker_accepts() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let original = std::fs::read(&source).unwrap();
    let target = root.path("作品の控え.morph");
    let backup = root.path(".nodes-backups/作品の控え.morph/previous.morph");
    persistence::save(&target, &Project::new("Revision A", Graph::default())).unwrap();
    let (_, approved) = persistence::load_with_bytes(&target).unwrap();
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);

    // Simulate a change after the picker has captured its approved bytes but
    // before the application enters the checked persistence transaction.
    persistence::save(&target, &Project::new("Revision B", Graph::default())).unwrap();
    let (_, newer) = persistence::load_with_bytes(&target).unwrap();
    assert_ne!(approved, newer);
    assert_eq!(approved.len(), newer.len());
    assert!(!app.save_copy_to_revision(target.clone(), Some(&approved)));
    assert_eq!(std::fs::read(&target).unwrap(), newer);
    assert!(!backup.exists());
    assert!(app.dirty);
    assert_eq!(app.file_path.as_ref(), Some(&source));
    assert_eq!(std::fs::read(&source).unwrap(), original);

    assert!(app.save_copy_to_revision(target.clone(), Some(&newer)));
    assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
    assert_eq!(std::fs::read(&backup).unwrap(), newer);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert!(app.dirty);
    assert_eq!(app.file_path.as_ref(), Some(&source));
}

#[test]
fn fresh_save_copy_does_not_overwrite_destination_created_after_picker_selection() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let source_bytes = std::fs::read(&source).unwrap();
    let target = root.path("控え.morph");
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);
    let edited = app.project.clone();
    let last_autosave = app.last_autosave;
    let slot = persistence::RecoverySlot::new(&root.path("autosave.morph")).unwrap();
    slot.save(&app.project).unwrap();
    let recovery = slot.path().to_path_buf();
    let recovery_bytes = std::fs::read(&recovery).unwrap();
    app.recovery_slot = Some(slot);

    assert!(!target.exists());
    let mut picker = FilePicker::new(FileTask::SaveCopy, root.0.clone(), "控え.morph".into());
    let mut selection = None;
    for events in [
        vec![],
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                if let Some(event) = picker.show(ctx) {
                    selection = Some(event);
                }
            },
        );
    }
    let Some(PickerEvent::Chosen(path)) = selection else {
        panic!("real Save Copy picker must select the unused path");
    };
    assert_eq!(path, target);
    assert!(!target.exists());
    persistence::save(&target, &Project::new("Another window", Graph::default())).unwrap();
    let competitor = std::fs::read(&target).unwrap();

    // Same save branch as dispatch of Chosen for FileTask::SaveCopy,
    // after the path was picked and before app persistence begins.
    let result = app.save_copy_to(path);
    assert_eq!(
        std::fs::read(&target).unwrap(),
        competitor,
        "unused Copy target overwrote a file created after picker selection"
    );
    assert!(!result);
    let backup = root.path(".nodes-backups/控え.morph");
    assert!(!backup.join("previous.morph").exists());
    assert!(!backup.join("save.lock").exists());
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&recovery).unwrap(), recovery_bytes);
    assert_eq!(app.project, edited);
    assert_eq!(app.file_path.as_ref(), Some(&source));
    assert_eq!(app.last_autosave, last_autosave);
    assert!(app.dirty);
}

#[test]
fn malformed_recent_settings_never_block_real_project_open_or_save() {
    const PROFILE: &str = "NODES_RECENT_GUARD_APP_PROFILE";
    const KEY: &str = "recent_projects_v1";
    if let Some(profile) = std::env::var_os(PROFILE) {
        let root = PathBuf::from(profile);
        assert_eq!(
            std::fs::read(root.join("guard-marker")).unwrap(),
            b"isolated"
        );
        let settings = ui_polish::settings_path().unwrap();
        assert!(settings.starts_with(&root));
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let broken = b"unrelated=keep\r\nrecent_projects_v1=[\"recoverable.morph\",42]\r\n";
        std::fs::write(&settings, broken).unwrap();

        let source = root.join("元作品.morph");
        let target = root.join("別名の作品.morph");
        persistence::save(&source, &Project::new("Original", Graph::default())).unwrap();
        let original = std::fs::read(&source).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new_with_recovery_path(&cc, Some(source.clone()), None, None);
        assert_eq!(app.file_path.as_ref(), Some(&source));
        assert_eq!(std::fs::read(&settings).unwrap(), broken);

        edit(&mut app);
        app.toast = toast::ToastQueue::default();
        assert!(app.save_to(target.clone()));
        assert_eq!(app.file_path.as_ref(), Some(&target));
        assert!(!app.dirty);
        assert_eq!(persistence::load(&target).unwrap().graph, app.project.graph);
        let saved = std::fs::read(&target).unwrap();
        let toast = app
            .toast
            .active()
            .expect("recent history error should be visible");
        assert!(
            toast.error
                && toast
                    .message
                    .contains("作品は保存済みですが、履歴を更新できません")
        );
        assert_eq!(std::fs::read(&settings).unwrap(), broken);
        assert_eq!(std::fs::read(&source).unwrap(), original);

        app.toast = toast::ToastQueue::default();
        app.request(PendingAction::Open(source.clone()), &ctx);
        assert_eq!(app.file_path.as_ref(), Some(&source));
        assert_eq!(std::fs::read(&settings).unwrap(), broken);
        let toast = app
            .toast
            .active()
            .expect("reopen history error should be visible");
        assert!(
            toast.error
                && toast
                    .message
                    .contains("作品は開きましたが、履歴を更新できません")
        );

        ui_polish::save_setting_line(&format!("{KEY}=[]")).unwrap();
        app.request(PendingAction::Open(target.clone()), &ctx);
        assert_eq!(app.file_path.as_ref(), Some(&target));
        let snapshot = ui_polish::SettingsSnapshot::load();
        assert_eq!(snapshot.get("unrelated").as_deref(), Some("keep"));
        let saved_history: Vec<PathBuf> =
            serde_json::from_str(&snapshot.get(KEY).unwrap()).unwrap();
        assert_eq!(saved_history.as_slice(), std::slice::from_ref(&target));
        assert_eq!(std::fs::read(&target).unwrap(), saved);
        assert_eq!(std::fs::read(&source).unwrap(), original);
        std::fs::write(root.join("guard-passed"), b"yes").unwrap();
        return;
    }
    let scratch = Scratch::new();
    std::fs::write(scratch.path("guard-marker"), b"isolated").unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app::save_copy_tests::malformed_recent_settings_never_block_real_project_open_or_save",
            "--nocapture",
        ])
        .env(PROFILE, &scratch.0)
        .env("XDG_DATA_HOME", &scratch.0)
        .env("LOCALAPPDATA", &scratch.0)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert_eq!(std::fs::read(scratch.path("guard-passed")).unwrap(), b"yes");
}
