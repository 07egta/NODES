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
fn examples_dialog_lists_every_example_and_escape_closes_only_the_front_dialog() {
    fn texts(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) if clip.contains_rect(t.visual_bounding_rect()) => {
                out.push(t.galley.text().to_owned());
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, clip, out)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    let frame = |key: Option<egui::Key>, show: &mut dyn FnMut(&egui::Context)| {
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
        let input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200., 720.),
            )),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| show(ctx));
        let mut seen = Vec::new();
        for s in &output.shapes {
            texts(&s.shape, s.clip_rect, &mut seen);
        }
        seen
    };
    let root = Scratch::new();
    let mut app = app_for(&egui::Context::default(), &root, None);
    app.template_open = true;
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen = frame(None, &mut |ctx| app.template_dialog(ctx));
    }
    // The first card used to fill the whole list and hide every other example.
    let visible = templates::TEMPLATES
        .iter()
        .filter(|t| seen.iter().any(|s| s == t.name))
        .count();
    assert!(
        visible >= 4,
        "only {visible} examples are visible: {seen:?}"
    );

    // A dialog opened on top takes the first Escape; the next one reaches the examples.
    app.shortcuts_open = true;
    for _ in 0..3 {
        frame(None, &mut |ctx| {
            app.template_dialog(ctx);
            app.shortcuts_dialog(ctx);
        });
    }
    frame(Some(egui::Key::Escape), &mut |ctx| {
        app.template_dialog(ctx);
        app.shortcuts_dialog(ctx);
    });
    assert!(app.template_open && !app.shortcuts_open);
    frame(None, &mut |ctx| app.template_dialog(ctx));
    frame(Some(egui::Key::Escape), &mut |ctx| app.template_dialog(ctx));
    assert!(!app.template_open);
}
