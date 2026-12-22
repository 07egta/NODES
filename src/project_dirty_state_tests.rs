//! Savepoint regression fixtures at the actual desktop state boundary.
//! Real project writes use a private temporary directory; no fault injection.
use super::*;
use nodes::subd::{EditOp, edits_text};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    app: NodesApp,
    ctx: egui::Context,
    root: Scratch,
    source: PathBuf,
}

impl Fixture {
    fn new(project: &Project) -> Self {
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
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-dirty-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let source = root.0.join("source.morph");
        persistence::save(&source, project).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        assert!(!app.dirty);
        assert_eq!(app.file_path.as_ref(), Some(&source));
        Self {
            app,
            ctx,
            root,
            source,
        }
    }

    fn record(&mut self) {
        let _ = self.app.finish_document_edits(false);
        self.app.suppress_history = false;
    }

    fn undo(&mut self) {
        let _ = self
            .ctx
            .run(egui::RawInput::default(), |ctx| self.app.undo(ctx));
        self.record();
    }

    fn redo(&mut self) {
        let _ = self
            .ctx
            .run(egui::RawInput::default(), |ctx| self.app.redo(ctx));
        self.record();
    }

    fn request(&mut self, action: PendingAction) {
        let _ = self.ctx.run(egui::RawInput::default(), |ctx| {
            self.app.request(action.clone(), ctx);
        });
    }

    fn choose_save(&mut self, path: &Path) {
        let picker = self.app.file_picker.take().expect("Save As picker");
        assert!(picker.task == FileTask::Save);
        let _ = self.ctx.run(egui::RawInput::default(), |ctx| {
            self.app
                .finish_save_picker(path.to_path_buf(), &SaveDestination::Unused, ctx);
        });
    }

    fn cancel_picker(&mut self) {
        // Exercise the existing modal event route, including after_save cleanup.
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [vec![], vec![], vec![escape]] {
            let _ = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| self.app.file_dialog(ctx),
            );
        }
        assert!(self.app.file_picker.is_none());
        assert!(self.app.after_save.is_none());
    }

    fn confirm_save(&mut self) {
        let action = self
            .app
            .confirm_action
            .clone()
            .expect("pending confirmation");
        let _ = self.ctx.run(egui::RawInput::default(), |ctx| {
            self.app.confirm_action = None;
            self.app.save_before_pending_action(action.clone(), ctx);
        });
    }

    fn close_frame(&mut self) -> egui::FullOutput {
        // Keep autosave out of this fixture; it must never touch the user profile.
        self.app.last_autosave = Instant::now();
        let mut input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1800., 900.),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let mut frame = eframe::Frame::_new_kittest();
        self.ctx.run(input, |ctx| {
            eframe::App::update(&mut self.app, ctx, &mut frame);
        })
    }
}

fn cancels_close(output: &egui::FullOutput) -> bool {
    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|viewport| {
            viewport
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
        })
}

#[test]
fn undo_and_redo_cross_the_actual_savepoint_in_both_directions() {
    let before = Project::new("Baseline", Graph::default());
    let mut f = Fixture::new(&before);
    let rev = f.app.revision;
    f.app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    f.record();
    assert!(f.app.dirty);
    assert_eq!(f.app.revision, rev.wrapping_add(1));
    let edited = f.app.project.graph.clone();

    f.undo();
    assert_eq!(f.app.project.graph, before.graph);
    assert!(!f.app.dirty);
    assert_ne!(f.app.revision, rev);
    f.redo();
    assert_eq!(f.app.project.graph, edited);
    assert!(f.app.dirty);
    assert!(f.app.save(false));
    assert!(!f.app.dirty);
    assert_eq!(persistence::load(&f.source).unwrap().graph, edited);

    f.undo();
    assert!(f.app.dirty);
    assert_eq!(f.app.project.graph, before.graph);
    f.redo();
    assert!(!f.app.dirty);
    assert_eq!(f.app.project.graph, edited);

    // The existing evaluation revision is deliberately not a saved-state key.
    let revision = f.app.revision;
    f.app.project.name = "Renamed".into();
    f.record();
    assert!(f.app.dirty);
    assert_eq!(f.app.revision, revision);
    f.undo();
    assert_eq!(f.app.project.name, "Baseline");
    assert!(!f.app.dirty);
}

#[test]
fn successful_save_before_tracker_finish_stays_clean_and_preserves_signed_zero() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), 0.0);
    let mut f = Fixture::new(&Project::new("Signed zero", graph));
    f.app
        .project
        .graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), -0.0);
    assert!(f.app.save(false));
    f.record();
    assert!(!f.app.dirty);
    assert!(f.app.history.can_undo());
    let persisted = persistence::load(&f.source).unwrap();
    assert_eq!(
        persisted.graph.node(id).unwrap().params["value"].to_bits(),
        (-0.0f64).to_bits()
    );
    f.undo();
    assert!(f.app.dirty);
    assert_eq!(
        f.app.project.graph.node(id).unwrap().params["value"].to_bits(),
        0.0f64.to_bits()
    );
    f.redo();
    assert!(!f.app.dirty);

    f.app.project.pan = [80., 90.];
    f.app.project.zoom = 1.5;
    f.record();
    assert!(!f.app.dirty, "view-only changes are not document edits");
}

#[test]
fn save_as_failure_and_success_preserve_the_source_and_move_only_the_savepoint() {
    let mut f = Fixture::new(&Project::new("Save As", Graph::default()));
    let original = std::fs::read(&f.source).unwrap();
    f.app.project.graph.add(NodeKind::Add, [20., 30.]).unwrap();
    f.record();
    let edited = f.app.project.graph.clone();

    assert!(!f.app.save(true));
    assert!(f.app.dirty);
    assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
    f.cancel_picker();
    assert!(f.app.dirty);
    assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
    assert_eq!(std::fs::read(&f.source).unwrap(), original);

    assert!(!f.app.save(true));
    let missing = f.root.0.join("missing").join("bad.morph");
    f.choose_save(&missing);
    assert!(f.app.dirty);
    assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
    assert!(!missing.exists());
    assert_eq!(std::fs::read(&f.source).unwrap(), original);

    assert!(!f.app.save(true));
    let copy = f.root.0.join("copy.morph");
    f.choose_save(&copy);
    assert!(!f.app.dirty);
    assert_eq!(f.app.file_path.as_ref(), Some(&copy));
    assert_eq!(persistence::load(&copy).unwrap().graph, edited);
    assert_eq!(std::fs::read(&f.source).unwrap(), original);
    f.undo();
    assert!(f.app.dirty);
    assert_eq!(f.app.file_path.as_ref(), Some(&copy));
    f.redo();
    assert!(!f.app.dirty);
}

#[test]
fn departure_before_frame_tracking_cannot_discard_an_edit() {
    let mut f = Fixture::new(&Project::new("Visible", Graph::default()));
    f.app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let edited = f.app.project.graph.clone();
    assert!(!f.app.dirty, "the frame tracker has not run yet");
    f.request(PendingAction::New);
    assert!(matches!(f.app.confirm_action, Some(PendingAction::New)));
    assert!(f.app.dirty);
    assert_eq!(f.app.project.name, "Visible");
    assert_eq!(f.app.project.graph, edited);
    f.record();
    assert!(f.app.history.can_undo());
}

#[test]
fn native_close_is_cancelled_for_dirty_document_and_save_failure_never_exits() {
    let mut f = Fixture::new(&Project::new("Exit", Graph::default()));
    let original = std::fs::read(&f.source).unwrap();
    f.app.project.name = "Unsaved".into();
    let output = f.close_frame();
    assert!(cancels_close(&output));
    assert!(matches!(f.app.confirm_action, Some(PendingAction::Exit)));
    assert!(!f.app.allow_close);

    // Use a normal, deterministic filesystem error (destination is a directory).
    // Preserve the original bytes in this fixture's private directory.
    let moved = f.root.0.join("original.morph");
    std::fs::rename(&f.source, &moved).unwrap();
    std::fs::create_dir(&f.source).unwrap();
    f.confirm_save();
    assert!(f.app.dirty);
    assert!(!f.app.allow_close);
    assert!(f.app.after_save.is_none());
    assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
    assert_eq!(std::fs::read(&moved).unwrap(), original);

    std::fs::remove_dir(&f.source).unwrap();
    std::fs::rename(&moved, &f.source).unwrap();
    f.request(PendingAction::Exit);
    f.confirm_save();
    assert!(f.app.allow_close);
    assert!(!f.app.dirty);
    assert_eq!(persistence::load(&f.source).unwrap().name, "Unsaved");

    let mut clean = Fixture::new(&Project::new("Clean", Graph::default()));
    assert!(!cancels_close(&clean.close_frame()));
    assert!(clean.app.confirm_action.is_none());
}

#[test]
fn untitled_exit_waits_for_a_successful_picker_save() {
    let mut f = Fixture::new(&Project::new("Old", Graph::default()));
    f.request(PendingAction::New);
    f.record();
    assert!(f.app.file_path.is_none());
    f.app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    f.record();
    f.request(PendingAction::Exit);
    f.confirm_save();
    assert!(matches!(f.app.after_save, Some(PendingAction::Exit)));
    assert!(!f.app.allow_close);
    f.cancel_picker();
    assert!(f.app.dirty);
    assert!(f.app.file_path.is_none());
    assert!(!f.app.allow_close);

    f.request(PendingAction::Exit);
    f.confirm_save();
    let bad = f.root.0.join("absent").join("bad.morph");
    f.choose_save(&bad);
    assert!(f.app.dirty);
    assert!(f.app.file_path.is_none());
    assert!(f.app.after_save.is_none());
    assert!(!f.app.allow_close);

    f.request(PendingAction::Exit);
    f.confirm_save();
    let target = f.root.0.join("new.morph");
    f.choose_save(&target);
    assert!(f.app.allow_close);
    assert!(!f.app.dirty);
    assert_eq!(f.app.file_path.as_ref(), Some(&target));
    let saved = persistence::load(&target).unwrap();
    assert_eq!(saved.graph, f.app.project.graph);
}

#[test]
fn existing_subd_cage_edit_payload_is_document_content_not_view_state() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::SubdCylinderCage, [0., 0.]).unwrap();
    let edit = graph.add(NodeKind::SubdCageEdit, [180., 0.]).unwrap();
    graph.connect(source, edit, "cage").unwrap();
    let mut f = Fixture::new(&Project::new("Cage", graph));
    let old_script = f.app.project.graph.node(edit).unwrap().script.clone();
    // Same persisted payload written by CageEdit::handle when a drag commits.
    // This fixture tests the document boundary, not pointer/geometry math.
    let script = edits_text(&[EditOp::Move {
        verts: vec![0],
        d: [1., 2., 3.],
        sym: None,
    }]);
    f.app.project.graph.node_mut(edit).unwrap().script = script.clone();
    f.record();
    assert!(f.app.dirty);
    f.undo();
    assert!(!f.app.dirty);
    assert_eq!(f.app.project.graph.node(edit).unwrap().script, old_script);
    f.redo();
    assert!(f.app.dirty);
    assert_eq!(f.app.project.graph.node(edit).unwrap().script, script);
    assert!(f.app.save(false));
    assert!(!f.app.dirty);
    assert_eq!(
        persistence::load(&f.source)
            .unwrap()
            .graph
            .node(edit)
            .unwrap()
            .script,
        script
    );
}
