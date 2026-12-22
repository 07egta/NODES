//! Regression fixtures for departure-modal ownership and actual confirmation clicks.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    New,
    Open,
    Exit,
}

struct Fixture {
    app: NodesApp,
    ctx: egui::Context,
    root: Scratch,
    source: PathBuf,
    other: PathBuf,
    original: Vec<u8>,
    other_bytes: Vec<u8>,
}

impl Fixture {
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
        let root = (0..64)
            .find_map(|attempt| {
                let path = std::env::temp_dir().join(format!(
                    "nodes-departure-{}-{nonce}-{attempt}",
                    std::process::id()
                ));
                match std::fs::create_dir(&path) {
                    Ok(()) => Some(Scratch(path)),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(e) => panic!("create scratch: {e}"),
                }
            })
            .expect("exclusive scratch directory");
        let source_dir = root.0.join("source");
        std::fs::create_dir(&source_dir).unwrap();
        let source = source_dir.join("work.morph");
        let other = root.0.join("other.morph");
        persistence::save(&source, &Project::new("Current", Graph::default())).unwrap();
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [10., 20.]).unwrap();
        persistence::save(&other, &Project::new("Other", graph)).unwrap();
        let original = std::fs::read(&source).unwrap();
        let other_bytes = std::fs::read(&other).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        app.recovery.clear();
        let mut f = Self {
            app,
            ctx,
            root,
            source,
            other,
            original,
            other_bytes,
        };
        f.frame(vec![], false, None);
        assert!(!f.app.dirty);
        f
    }

    fn frame(
        &mut self,
        events: Vec<egui::Event>,
        close: bool,
        drop: Option<PathBuf>,
    ) -> egui::FullOutput {
        self.frame_with_drops(events, close, drop.into_iter().collect())
    }

    fn frame_with_drops(
        &mut self,
        events: Vec<egui::Event>,
        close: bool,
        drops: Vec<PathBuf>,
    ) -> egui::FullOutput {
        // No recovery write into the real user profile during these fixtures.
        self.app.last_autosave = Instant::now();
        let mut input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1800., 1000.),
            )),
            events,
            dropped_files: drops
                .into_iter()
                .map(|path| egui::DroppedFile {
                    path: Some(path),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        if close {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        let mut frame = eframe::Frame::_new_kittest();
        self.ctx.run(input, |ctx| {
            eframe::App::update(&mut self.app, ctx, &mut frame);
        })
    }

    fn edit(&mut self) -> Graph {
        self.app
            .project
            .graph
            .add(NodeKind::Add, [100., 100.])
            .unwrap();
        self.frame(vec![], false, None);
        assert!(self.app.dirty);
        self.app.project.graph.clone()
    }

    fn request_new(&mut self) {
        let _ = self.ctx.run(egui::RawInput::default(), |ctx| {
            self.app.request(PendingAction::New, ctx);
        });
    }

    fn begin(&mut self, destination: Destination) {
        match destination {
            Destination::New => self.request_new(),
            Destination::Open => {
                self.frame(vec![], false, Some(self.other.clone()));
            }
            Destination::Exit => {
                let output = self.frame(vec![], true, None);
                assert!(has_command(&output, true));
            }
        }
        assert!(match (&self.app.confirm_action, destination) {
            (Some(PendingAction::New), Destination::New)
            | (Some(PendingAction::Exit), Destination::Exit) => true,
            (Some(PendingAction::Open(path)), Destination::Open) => path == &self.other,
            _ => false,
        });
    }

    fn click(&mut self, label: &str) -> egui::FullOutput {
        self.click_with_drop(label, None)
    }

    fn click_with_drop(&mut self, label: &str, drop: Option<PathBuf>) -> egui::FullOutput {
        // The first modal frame registers its layer; use the following paint
        // output to locate the real localized button, not a fixed coordinate.
        self.frame(vec![], false, None);
        let painted = self.frame(vec![], false, None);
        let pos = find_text(&painted, label).expect("visible confirmation/picker button");
        self.frame(vec![egui::Event::PointerMoved(pos)], false, None);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![button(true)], false, None);
        self.frame(vec![button(false)], false, drop)
    }

    fn assert_kept(&self, edited: &Graph, path: Option<&Path>) {
        assert_eq!(&self.app.project.graph, edited);
        assert_eq!(self.app.file_path.as_deref(), path);
        assert!(self.app.dirty);
        assert!(!self.app.allow_close);
        assert_eq!(std::fs::read(&self.other).unwrap(), self.other_bytes);
    }

    fn assert_departed(&self, destination: Destination, output: &egui::FullOutput) {
        assert!(self.app.confirm_action.is_none());
        assert!(self.app.after_save.is_none());
        assert!(self.app.file_picker.is_none());
        match destination {
            Destination::New => {
                assert!(self.app.file_path.is_none());
                assert!(self.app.project.graph.nodes.is_empty());
                assert!(!self.app.dirty && !self.app.allow_close);
            }
            Destination::Open => {
                assert_eq!(self.app.file_path.as_ref(), Some(&self.other));
                assert_eq!(self.app.project.name, "Other");
                assert_eq!(
                    self.app.project.graph,
                    persistence::load(&self.other).unwrap().graph
                );
                assert!(!self.app.dirty && !self.app.allow_close);
            }
            Destination::Exit => {
                assert!(self.app.allow_close);
                assert!(has_command(output, false));
            }
        }
        assert_eq!(std::fs::read(&self.other).unwrap(), self.other_bytes);
    }
}

fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(shapes) => shapes.iter().rev().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    // Modals paint above the toolbar, which may have similarly named buttons.
    output
        .shapes
        .iter()
        .rev()
        .find_map(|shape| find(&shape.shape, label))
}

fn has_command(output: &egui::FullOutput, cancel: bool) -> bool {
    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|viewport| {
            viewport.commands.iter().any(|command| {
                if cancel {
                    matches!(command, egui::ViewportCommand::CancelClose)
                } else {
                    matches!(command, egui::ViewportCommand::Close)
                }
            })
        })
}

#[test]
fn named_document_confirmation_clicks_save_discard_and_back() {
    for destination in [Destination::New, Destination::Open, Destination::Exit] {
        for label in ["保存して進む", "保存せず進む", "戻る"] {
            let mut f = Fixture::new();
            let edited = f.edit();
            f.begin(destination);
            let output = f.click(label);
            if label == "戻る" {
                f.assert_kept(&edited, Some(&f.source));
                assert!(f.app.confirm_action.is_none());
                assert!(!has_command(&output, false));
                assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
            } else {
                f.assert_departed(destination, &output);
                if label == "保存して進む" {
                    assert_eq!(persistence::load(&f.source).unwrap().graph, edited);
                } else {
                    assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
                }
            }
        }
    }
}

#[test]
fn named_save_failure_cannot_execute_any_deferred_destination() {
    for destination in [Destination::New, Destination::Open, Destination::Exit] {
        let mut f = Fixture::new();
        let edited = f.edit();
        f.begin(destination);
        let parent = f.source.parent().unwrap().to_path_buf();
        let moved = f.root.0.join("moved");
        std::fs::rename(&parent, &moved).unwrap();

        let output = f.click("保存して進む");
        f.assert_kept(&edited, Some(&f.source));
        // Main keeps the same departure on the confirmation so the user can
        // retry (or go back) after a failed save; it must not run yet.
        assert!(match (&f.app.confirm_action, destination) {
            (Some(PendingAction::New), Destination::New)
            | (Some(PendingAction::Exit), Destination::Exit) => true,
            (Some(PendingAction::Open(path)), Destination::Open) => path == &f.other,
            _ => false,
        });
        assert!(f.app.after_save.is_none());
        assert!(!has_command(&output, false));
        assert!(f.app.toast.active().is_some_and(|t| t.error));
        assert_eq!(std::fs::read(moved.join("work.morph")).unwrap(), f.original);

        std::fs::rename(&moved, &parent).unwrap();
        f.begin(destination);
        let output = f.click("保存して進む");
        f.assert_departed(destination, &output);
        assert_eq!(persistence::load(&f.source).unwrap().graph, edited);
    }
}

#[test]
fn native_close_does_not_replace_a_visible_new_or_open_confirmation() {
    for destination in [Destination::New, Destination::Open] {
        let mut f = Fixture::new();
        let edited = f.edit();
        f.begin(destination);
        let output = f.frame(vec![], true, None);
        assert!(has_command(&output, true));
        assert!(match (&f.app.confirm_action, destination) {
            (Some(PendingAction::New), Destination::New) => true,
            (Some(PendingAction::Open(path)), Destination::Open) => path == &f.other,
            _ => false,
        });
        f.click("戻る");
        f.assert_kept(&edited, Some(&f.source));
        assert!(f.app.confirm_action.is_none());
        assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
    }
}

#[test]
fn deferred_untitled_save_retains_its_destination_through_close_and_drop() {
    for cancel in [true, false] {
        let mut f = Fixture::new();
        f.request_new();
        f.frame(vec![], false, None);
        assert!(f.app.file_path.is_none());
        let edited = f.edit();
        f.begin(Destination::Open);
        f.click("保存して進む");
        assert!(matches!(
            &f.app.after_save,
            Some(PendingAction::Open(path)) if path == &f.other
        ));
        assert!(
            f.app
                .file_picker
                .as_ref()
                .is_some_and(|p| p.task == FileTask::Save)
        );

        let close = f.frame(vec![], true, None);
        assert!(has_command(&close, true));
        f.frame(vec![], false, Some(f.source.clone()));
        assert!(f.app.confirm_action.is_none());
        assert!(matches!(
            &f.app.after_save,
            Some(PendingAction::Open(path)) if path == &f.other
        ));
        f.assert_kept(&edited, None);

        if cancel {
            f.click("キャンセル");
            f.assert_kept(&edited, None);
            assert!(f.app.after_save.is_none() && f.app.file_picker.is_none());
            assert!(f.app.confirm_action.is_none());
        } else {
            // Simulate choosing a private destination directory; the real
            // picker button and file_dialog still handle the save/dispatch.
            let saved = f.root.0.join("chosen.morph");
            f.app.file_picker = Some(FilePicker::new(
                FileTask::Save,
                f.root.0.clone(),
                "chosen.morph".into(),
            ));
            let output = f.click("保存");
            f.assert_departed(Destination::Open, &output);
            assert_eq!(persistence::load(&saved).unwrap().graph, edited);
        }
        assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
    }
}

#[test]
fn same_frame_confirmation_completion_drop_keeps_the_chosen_destination() {
    for destination in [Destination::New, Destination::Open, Destination::Exit] {
        for label in ["保存して進む", "保存せず進む"] {
            let mut f = Fixture::new();
            let edited = f.edit();
            f.begin(destination);
            let third = f.root.0.join("third.morph");
            persistence::save(&third, &Project::new("Third", Graph::default())).unwrap();

            let output = f.click_with_drop(label, Some(third));
            f.assert_departed(destination, &output);
            if label == "保存して進む" {
                assert_eq!(persistence::load(&f.source).unwrap().graph, edited);
            } else {
                assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
            }
            if destination == Destination::Exit {
                assert_eq!(f.app.project.graph, edited);
                assert_eq!(f.app.file_path.as_deref(), Some(f.source.as_path()));
            }
        }
    }
}

#[test]
fn geometry_drop_does_not_edit_behind_a_confirmation_or_save_as() {
    let stl = b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";

    let mut f = Fixture::new();
    let edited = f.edit();
    f.begin(Destination::Open);
    let confirmation = f.root.0.join("part.stl");
    std::fs::write(&confirmation, stl).unwrap();
    f.frame(vec![], false, Some(confirmation));
    assert_eq!(f.app.project.graph, edited);
    assert!(f.app.dirty);
    assert!(matches!(
        &f.app.confirm_action,
        Some(PendingAction::Open(path)) if path == &f.other
    ));

    let mut f = Fixture::new();
    f.request_new();
    f.frame(vec![], false, None);
    let edited = f.edit();
    f.begin(Destination::Open);
    f.click("保存して進む");
    assert!(matches!(
        &f.app.after_save,
        Some(PendingAction::Open(path)) if path == &f.other
    ));
    assert!(
        f.app
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.task == FileTask::Save)
    );
    let save_as = f.root.0.join("save-as.stl");
    std::fs::write(&save_as, stl).unwrap();
    f.frame(vec![], false, Some(save_as));
    assert_eq!(f.app.project.graph, edited);
    assert!(f.app.dirty);
    assert!(matches!(
        &f.app.after_save,
        Some(PendingAction::Open(path)) if path == &f.other
    ));
    assert!(
        f.app
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.task == FileTask::Save)
    );
}

#[test]
fn close_request_without_modal_blocks_project_drop_on_clean_document() {
    let mut f = Fixture::new();
    let before = f.app.project.graph.clone();
    let other = f.other.clone();
    let output = f.frame_with_drops(vec![], true, vec![other]);
    assert_eq!(f.app.project.graph, before);
    assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
    assert!(f.app.confirm_action.is_none());
    assert!(!f.app.dirty);
    assert!(!has_command(&output, true));
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
}

#[test]
fn close_request_without_modal_blocks_project_drop_and_asks_exit_when_dirty() {
    let mut f = Fixture::new();
    let edited = f.edit();
    let other = f.other.clone();
    let output = f.frame_with_drops(vec![], true, vec![other]);
    assert!(has_command(&output, true));
    assert!(matches!(f.app.confirm_action, Some(PendingAction::Exit)));
    assert!(!matches!(
        f.app.confirm_action,
        Some(PendingAction::Open(_))
    ));
    assert_eq!(f.app.project.graph, edited);
    assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
    assert!(f.app.dirty);
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
}

#[test]
fn close_request_blocks_mixed_geometry_and_project_drops_in_both_orders() {
    let stl = b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
    for order in 0..2 {
        let mut f = Fixture::new();
        let edited = f.edit();
        let mesh = f.root.0.join(format!("close-drop-{order}.stl"));
        std::fs::write(&mesh, stl).unwrap();
        let mesh_bytes = std::fs::read(&mesh).unwrap();
        let drops = if order == 0 {
            vec![mesh.clone(), f.other.clone()]
        } else {
            vec![f.other.clone(), mesh.clone()]
        };

        let output = f.frame_with_drops(vec![], true, drops);

        assert!(has_command(&output, true));
        assert!(matches!(f.app.confirm_action, Some(PendingAction::Exit)));
        assert!(!matches!(
            f.app.confirm_action,
            Some(PendingAction::Open(_))
        ));
        assert_eq!(f.app.project.graph, edited);
        assert_eq!(f.app.file_path.as_ref(), Some(&f.source));
        assert!(f.app.dirty);
        assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
        assert_eq!(std::fs::read(&mesh).unwrap(), mesh_bytes);
    }
}

#[test]
fn failed_save_with_same_frame_drop_keeps_the_pending_destination() {
    let mut f = Fixture::new();
    let edited = f.edit();
    f.begin(Destination::Open);
    let parent = f.source.parent().unwrap().to_path_buf();
    let moved = f.root.0.join("moved");
    std::fs::rename(&parent, &moved).unwrap();
    let third = f.root.0.join("third.morph");
    persistence::save(&third, &Project::new("Third", Graph::default())).unwrap();

    let output = f.click_with_drop("保存して進む", Some(third));
    f.assert_kept(&edited, Some(&f.source));
    assert!(matches!(
        &f.app.confirm_action,
        Some(PendingAction::Open(path)) if path == &f.other
    ));
    assert!(f.app.after_save.is_none());
    assert!(!has_command(&output, false));
    assert!(f.app.toast.active().is_some_and(|toast| toast.error));

    std::fs::rename(&moved, &parent).unwrap();
    assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
}

#[test]
fn external_edit_allows_explicit_save_as_before_opening_the_queued_project() {
    for cancel in [Some(false), Some(true), None] {
        let mut f = Fixture::new();
        let edited = f.edit();
        f.app.project.name = "退避した作品".into();
        let external = Project::new("外で更新", Graph::default());
        persistence::save(&f.source, &external).unwrap();
        let external_bytes = std::fs::read(&f.source).unwrap();
        assert_ne!(external_bytes, f.original);
        let saved_as = f.source.parent().unwrap().join("退避した作品.morph");
        assert!(!saved_as.exists());
        f.begin(Destination::Open);
        f.click("保存して進む");
        f.assert_kept(&edited, Some(&f.source));
        assert!(f.app.toast.active().is_some_and(|t| t.error));
        assert!(
            matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other)
        );
        assert!(f.app.file_picker.is_none());
        assert_eq!(std::fs::read(&f.source).unwrap(), external_bytes);
        assert!(
            find_text(&f.frame(vec![], false, None), "名前を付けて保存して進む").is_some(),
            "the save conflict dialog has no Save As continuation"
        );
        f.click("名前を付けて保存して進む");
        assert!(f.app.confirm_action.is_none());
        assert!(matches!(&f.app.after_save, Some(PendingAction::Open(path)) if path == &f.other));
        assert!(
            f.app
                .file_picker
                .as_ref()
                .is_some_and(|p| p.task == FileTask::Save)
        );
        assert!(
            !saved_as.exists(),
            "merely opening the picker must not save"
        );
        f.assert_kept(&edited, Some(&f.source));
        if let Some(via_escape) = cancel {
            if via_escape {
                // Wait until the newly drawn picker is the top modal; the
                // button release can share a frame with the preceding dialog.
                f.frame(vec![], false, None);
                let painted = f.frame(vec![], false, None);
                assert!(find_text(&painted, "キャンセル").is_some());
                assert_eq!(
                    f.ctx.memory(|m| m.top_modal_layer().map(|layer| layer.id)),
                    Some(egui::Id::new("morphlet_file_picker"))
                );
                let escape = egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: Some(egui::Key::Escape),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                f.frame(vec![escape], false, None);
                f.frame(vec![], false, None);
            } else {
                f.click("キャンセル");
            }
            f.assert_kept(&edited, Some(&f.source));
            assert!(
                f.app.after_save.is_none() && f.app.file_picker.is_none(),
                "cancel must drop both picker and queued Open (Escape: {via_escape})"
            );
            assert!(f.app.confirm_action.is_none());
            assert!(!saved_as.exists());
        } else {
            let output = f.click("保存");
            f.assert_departed(Destination::Open, &output);
            let saved = persistence::load(&saved_as).unwrap();
            assert_eq!(saved.name, "退避した作品");
            assert_eq!(saved.graph, edited);
        }
        assert_eq!(std::fs::read(&f.source).unwrap(), external_bytes);
        assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
    }
}

#[test]
fn named_save_as_handoff_focuses_filename_for_immediate_keyboard_entry() {
    let mut f = Fixture::new();
    let edited = f.edit();
    let saved = f.source.with_file_name("キーボード退避.morph");
    assert!(!saved.exists());
    f.begin(Destination::Open);
    f.click("名前を付けて保存して進む");
    f.frame(vec![], false, None);
    let picker = f.frame(vec![], false, None);
    assert!(find_text(&picker, "ファイル名").is_some());
    assert_eq!(
        f.ctx.memory(|m| m.top_modal_layer().map(|layer| layer.id)),
        Some(egui::Id::new("morphlet_file_picker"))
    );
    assert!(matches!(&f.app.after_save, Some(PendingAction::Open(path)) if path == &f.other));
    let filename = f.ctx.memory(|m| m.focused());
    assert!(
        filename.is_some_and(|id| egui::TextEdit::load_state(&f.ctx, id).is_some()),
        "picker is top and visible but did not autofocus the filename; focused {filename:?}"
    );
    let key = |key, pressed, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    };
    f.frame(
        vec![
            key(egui::Key::A, true, egui::Modifiers::COMMAND),
            egui::Event::Paste("キーボード退避.morph".into()),
        ],
        false,
        None,
    );
    f.frame(
        vec![key(egui::Key::A, false, egui::Modifiers::COMMAND)],
        false,
        None,
    );
    f.assert_kept(&edited, Some(&f.source));
    assert!(!saved.exists());
    let output = f.frame(
        vec![key(egui::Key::Enter, true, egui::Modifiers::NONE)],
        false,
        None,
    );
    f.assert_departed(Destination::Open, &output);
    assert_eq!(persistence::load(&saved).unwrap().graph, edited);
    assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
}

#[test]
fn held_enter_does_not_submit_the_new_save_as_picker() {
    let mut f = Fixture::new();
    let edited = f.edit();
    f.app.project.name = "キー長押し退避".into();
    let saved = f.source.with_file_name("キー長押し退避.morph");
    let key = |pressed| egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    f.frame(vec![key(true)], false, Some(f.other.clone()));
    assert!(matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other));
    f.click("名前を付けて保存して進む");
    f.frame(vec![], false, None);
    let picker = f.frame(vec![], false, None);
    assert!(find_text(&picker, "ファイル名").is_some());
    assert!(
        f.ctx
            .memory(|m| m.focused())
            .is_some_and(|id| egui::TextEdit::load_state(&f.ctx, id).is_some()),
        "the new picker actually owns the filename focus"
    );
    assert!(f.ctx.input(|input| input.key_down(egui::Key::Enter)));
    // egui normalizes a second down event without a release into a repeat.
    f.frame(vec![key(true)], false, None);
    assert!(
        !saved.exists()
            && matches!(&f.app.after_save, Some(PendingAction::Open(path)) if path == &f.other),
        "held Enter submitted the new Save As picker"
    );
    f.assert_kept(&edited, Some(&f.source));
    assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
    f.frame(vec![key(false)], false, None);
    let output = f.frame(vec![key(true)], false, None);
    f.assert_departed(Destination::Open, &output);
    assert_eq!(persistence::load(&saved).unwrap().graph, edited);
    assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
}
