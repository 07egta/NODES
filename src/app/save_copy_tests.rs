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

    // save_copy_to is the same handler used after explicit overwrite approval.
    assert!(app.save_copy_to(target.clone()));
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
fn confirmed_copy_cannot_overwrite_the_managed_previous_version() {
    let root = Scratch::new();
    let ctx = egui::Context::default();
    let source = fixture(&root, "source.morph");
    let source_bytes = std::fs::read(&source).unwrap();
    let managed = root.path(".nodes-backups/source.morph/previous.morph");
    std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
    persistence::save(&managed, &Project::new("Previous", Graph::default())).unwrap();
    let previous = std::fs::read(&managed).unwrap();
    let ordinary = fixture(&root, "控え.morph");
    let ordinary_previous = std::fs::read(&ordinary).unwrap();
    let mut app = app_for(&ctx, &root, Some(source.clone()));
    edit(&mut app);
    let active = app.project.clone();
    let last_autosave = app.last_autosave;
    let slot = persistence::RecoverySlot::new(&root.path("autosave.morph")).unwrap();
    slot.save(&app.project).unwrap();
    let recovery_path = slot.path().to_path_buf();
    let recovery_bytes = std::fs::read(&recovery_path).unwrap();
    app.recovery_slot = Some(slot);

    fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(children) => children.iter().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    let frame = |app: &mut NodesApp, events| {
        ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 1000.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.file_dialog(ctx),
        )
    };
    let click = |app: &mut NodesApp, label: &str| {
        let _ = frame(app, vec![]);
        let output = frame(app, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, label).filter(|p| s.clip_rect.contains(*p)))
            .unwrap_or_else(|| panic!("expected the painted picker button {label:?}"));
        let _ = frame(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let _ = frame(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    };
    let overwrite = |app: &mut NodesApp, target: &Path| {
        app.execute_command(CommandAction::SaveProjectCopy, &ctx);
        assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::SaveCopy);
        // Only the private test location is injected; UI confirms the real write.
        app.file_picker = Some(FilePicker::new(
            FileTask::SaveCopy,
            target.parent().unwrap().to_path_buf(),
            target.file_name().unwrap().to_str().unwrap().into(),
        ));
        let old = std::fs::read(target).unwrap();
        click(app, "コピーを保存");
        assert!(
            app.file_picker.is_some(),
            "first click must ask before writing"
        );
        assert_eq!(std::fs::read(target).unwrap(), old);
        click(app, "上書きする");
        assert!(
            app.file_picker.is_none(),
            "button must dispatch the picker result; notice {:?}",
            app.toast.active().map(|t| (&t.message, t.error)),
        );
    };

    // Calibrate the exact pointer route and prove ordinary confirmed Copy still works.
    overwrite(&mut app, &ordinary);
    assert_eq!(persistence::load(&ordinary).unwrap().graph, active.graph);
    assert_eq!(
        std::fs::read(root.path(".nodes-backups/控え.morph/previous.morph")).unwrap(),
        ordinary_previous,
    );
    assert!(app.toast.active().is_some_and(|t| !t.error));
    app.toast = Default::default();

    overwrite(&mut app, &managed);
    assert_eq!(
        std::fs::read(&managed).unwrap(),
        previous,
        "Save Copy overwrote the managed previous version; notice {:?}",
        app.toast.active().map(|t| (&t.message, t.error)),
    );
    assert!(
        app.toast
            .active()
            .is_some_and(|t| t.error && t.message.contains("自動管理されるバックアップ先")),
        "managed-path refusal must explain the result: {:?}",
        app.toast.active().map(|t| (&t.message, t.error))
    );
    assert_eq!(app.project, active);
    assert!(app.dirty);
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert_eq!(app.last_autosave, last_autosave);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&recovery_path).unwrap(), recovery_bytes);
}

#[test]
fn ordinary_save_as_cannot_adopt_or_replace_a_managed_previous_version() {
    // Prove the same actual buttons can save over a regular, existing file.
    // Every arm has its own project, recovery slot, context and directory.
    for managed in [false, true] {
        let root = Scratch::new();
        let ctx = egui::Context::default();
        let source = fixture(&root, "source.morph");
        let source_bytes = std::fs::read(&source).unwrap();
        let previous = root.path(".nodes-backups/source.morph/previous.morph");
        std::fs::create_dir_all(previous.parent().unwrap()).unwrap();
        persistence::save(&previous, &Project::new("元の前版", Graph::default())).unwrap();
        let previous_bytes = std::fs::read(&previous).unwrap();
        let destination = if managed {
            previous.clone()
        } else {
            fixture(&root, "通常の別名.morph")
        };
        let prior_destination = std::fs::read(&destination).unwrap();

        let mut app = app_for(&ctx, &root, Some(source.clone()));
        edit(&mut app);
        let edited = app.project.clone();
        let last_autosave = app.last_autosave;
        let slot = persistence::RecoverySlot::new(&root.path("autosave.morph")).unwrap();
        slot.save(&app.project).unwrap();
        let recovery_path = slot.path().to_path_buf();
        let recovery_bytes = std::fs::read(&recovery_path).unwrap();
        app.recovery_slot = Some(slot);
        app.toast = Default::default();
        assert_ne!(persistence::load(&destination).unwrap().graph, edited.graph);

        let frame = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1800., 1000.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.file_dialog(ctx),
            )
        };
        fn at(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(children) => children.iter().find_map(|shape| at(shape, label)),
                _ => None,
            }
        }
        let find = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| at(&shape.shape, label).filter(|p| shape.clip_rect.contains(*p)))
        };
        let click = |app: &mut NodesApp, label: &str| {
            let _ = frame(app, vec![]);
            let output = frame(app, vec![]);
            let pos =
                find(&output, label).unwrap_or_else(|| panic!("missing picker button {label:?}"));
            let _ = frame(app, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let _ = frame(
                    app,
                    vec![egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };

        app.execute_command(CommandAction::SaveProjectAs, &ctx);
        assert_eq!(app.file_picker.as_ref().unwrap().task, FileTask::Save);
        assert!(app.confirm_action.is_none() && app.after_save.is_none());
        // Only the destination location is supplied by the test. Actual picker
        // confirmation, dispatch, active-path update and disk publication are not mocked.
        app.file_picker = Some(FilePicker::new(
            FileTask::Save,
            destination.parent().unwrap().to_path_buf(),
            destination.file_name().unwrap().to_str().unwrap().into(),
        ));
        click(&mut app, "保存");
        let _ = frame(&mut app, vec![]);
        let prompt = frame(&mut app, vec![]);
        assert!(find(&prompt, "このファイルの内容を置き換えますか？").is_some());
        assert_eq!(std::fs::read(&destination).unwrap(), prior_destination);
        click(&mut app, "上書きする");
        assert!(app.file_picker.is_none());
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

        if managed {
            assert_eq!(
                std::fs::read(&previous).unwrap(),
                previous_bytes,
                "Ordinary Save As overwrote the managed previous version; active {:?}; notice {:?}",
                app.file_path,
                app.toast.active().map(|t| (&t.message, t.error))
            );
            assert!(
                app.toast.active().is_some_and(|t| t.error),
                "must refuse, not dismiss"
            );
            assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
            assert_eq!(app.project, edited);
            assert!(app.dirty);
            assert_eq!(app.last_autosave, last_autosave);
            assert_eq!(app.recovery_slot.as_ref().unwrap().path(), recovery_path);
            assert_eq!(std::fs::read(&recovery_path).unwrap(), recovery_bytes);
            assert!(!previous.parent().unwrap().join(".nodes-backups").exists());
        } else {
            assert_eq!(app.file_path.as_deref(), Some(destination.as_path()));
            assert!(!app.dirty);
            assert_eq!(persistence::load(&destination).unwrap().graph, edited.graph);
            assert_eq!(
                std::fs::read(root.path(".nodes-backups/通常の別名.morph/previous.morph")).unwrap(),
                prior_destination
            );
            assert_eq!(std::fs::read(&previous).unwrap(), previous_bytes);
            assert!(app.toast.active().is_some_and(|t| !t.error));
        }
    }
}
