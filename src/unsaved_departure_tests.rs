//! Regression fixtures for departure-modal ownership and actual confirmation clicks.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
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
        // No recovery write into the real user profile during these fixtures.
        self.app.last_autosave = Instant::now();
        let mut input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1800., 1000.),
            )),
            events,
            dropped_files: drop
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
fn untitled_save_cannot_overwrite_the_document_already_queued_to_open() {
    let mut f = Fixture::new();
    f.request_new();
    f.frame(vec![], false, None);
    assert!(f.app.file_path.is_none());
    let edited = f.edit();
    f.app.project.name = "開く作品".into();
    let requested = f.root.0.join("開く作品.morph");
    std::fs::rename(&f.other, &requested).unwrap();
    f.other = requested;
    let backup = f
        .root
        .0
        .join(".nodes-backups/開く作品.morph/previous.morph");
    let previous =
        persistence::encode_normal_copy(&Project::new("前版", Graph::default())).unwrap();
    std::fs::create_dir_all(backup.parent().unwrap()).unwrap();
    std::fs::write(&backup, &previous).unwrap();

    f.begin(Destination::Open);
    f.click("保存して進む");
    assert!(matches!(&f.app.after_save, Some(PendingAction::Open(path)) if path == &f.other));
    assert!(
        f.app
            .file_picker
            .as_ref()
            .is_some_and(|p| p.task == FileTask::Save)
    );
    // Select a private directory, just as in the existing untitled-save
    // fixture. The product picker, confirmation and writer still run.
    f.app.file_picker = Some(FilePicker::new(
        FileTask::Save,
        f.root.0.clone(),
        "開く作品.morph".into(),
    ));
    f.click("保存");
    let confirmed = f.frame(vec![], false, None);
    assert!(find_text(&confirmed, "このファイルの内容を置き換えますか？").is_some());
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
    f.click("上書きする");
    assert_eq!(
        std::fs::read(&f.other).unwrap(),
        f.other_bytes,
        "Untitled Save overwrote the document already queued to open"
    );
    assert_eq!(std::fs::read(&backup).unwrap(), previous);
    assert!(matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other));
    assert!(f.app.file_picker.is_none() && f.app.after_save.is_none());
    assert!(
        f.app
            .toast
            .active()
            .is_some_and(|t| t.error && t.message.contains("これから開く作品"))
    );
    f.assert_kept(&edited, None);

    f.click("保存して進む");
    assert!(matches!(&f.app.after_save, Some(PendingAction::Open(path)) if path == &f.other));
    let fresh = f.root.0.join("別名の退避先.morph");
    f.app.file_picker = Some(FilePicker::new(
        FileTask::Save,
        f.root.0.clone(),
        "別名の退避先.morph".into(),
    ));
    assert!(!fresh.exists());
    let out = f.click("保存");
    f.assert_departed(Destination::Open, &out);
    assert_eq!(persistence::load(&fresh).unwrap().graph, edited);
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
    assert_eq!(std::fs::read(&backup).unwrap(), previous);
    assert_eq!(std::fs::read(&f.source).unwrap(), f.original);
}

#[test]
fn save_copy_cannot_overwrite_the_document_queued_by_a_same_frame_drop() {
    let mut f = Fixture::new();
    let edited = f.edit();
    let backup = f.root.0.join(".nodes-backups/other.morph/previous.morph");
    let previous =
        persistence::encode_normal_copy(&Project::new("前版", Graph::default())).unwrap();
    std::fs::create_dir_all(backup.parent().unwrap()).unwrap();
    std::fs::write(&backup, &previous).unwrap();

    f.app
        .execute_command(CommandAction::SaveProjectCopy, &f.ctx);
    assert_eq!(f.app.file_picker.as_ref().unwrap().task, FileTask::SaveCopy);
    // Use the real picker and overwrite confirmation against the file queued
    // to open, with only the private test directory injected.
    f.app.file_picker = Some(FilePicker::new(
        FileTask::SaveCopy,
        f.root.0.clone(),
        "other.morph".into(),
    ));
    f.click("コピーを保存");
    assert!(f.app.file_picker.is_some());
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);

    // Deliver the OS drop in the same frame that approves overwrite. Before
    // the guard, the queued Open target was replaced by this Save Copy.
    f.click_with_drop("上書きする", Some(f.other.clone()));
    assert_eq!(
        std::fs::read(&f.other).unwrap(),
        f.other_bytes,
        "Save Copy overwrote the document queued to open"
    );
    assert_eq!(std::fs::read(&backup).unwrap(), previous);
    assert!(matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other));
    assert!(f.app.file_picker.is_none() && f.app.after_save.is_none());
    assert!(
        f.app
            .toast
            .active()
            .is_some_and(|t| t.error && t.message.contains("これから開く作品"))
    );
    f.assert_kept(&edited, Some(&f.source));
    // The drop queues the confirmation after this frame's modal pass, so the
    // next frame registers the modal and the following paint exposes it.
    f.frame(vec![], false, None);
    assert!(find_text(&f.frame(vec![], false, None), "保存して進む").is_some());

    // A copy to another path remains legitimate while the pending Open stays.
    let copy = f.root.0.join("控え.morph");
    assert!(!copy.exists());
    assert!(f.app.save_copy_to(copy.clone()));
    assert_eq!(persistence::load(&copy).unwrap().graph, edited);
    assert!(f.app.file_picker.is_none());
    assert!(matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other));
    f.assert_kept(&edited, Some(&f.source));
    assert_eq!(std::fs::read(&backup).unwrap(), previous);

    // Backing out of the pending Open and opening Save Copy again still works.
    f.click("戻る");
    assert!(f.app.confirm_action.is_none());
    f.app
        .execute_command(CommandAction::SaveProjectCopy, &f.ctx);
    let fresh = f.root.0.join("正常なコピー.morph");
    f.app.file_picker = Some(FilePicker::new(
        FileTask::SaveCopy,
        f.root.0.clone(),
        "正常なコピー.morph".into(),
    ));
    assert!(!fresh.exists());
    f.click("コピーを保存");
    assert_eq!(persistence::load(&fresh).unwrap().graph, edited);
    assert!(f.app.file_picker.is_none());
    f.assert_kept(&edited, Some(&f.source));
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
    assert_eq!(std::fs::read(&backup).unwrap(), previous);
}

#[test]
fn save_copy_drop_closes_the_snapshot_picker_and_direct_copy_is_refused() {
    let mut f = Fixture::new();
    let edited = f.edit();
    f.app
        .execute_command(CommandAction::SaveProjectCopy, &f.ctx);
    assert_eq!(f.app.file_picker.as_ref().unwrap().task, FileTask::SaveCopy);

    f.frame(vec![], false, Some(f.other.clone()));
    assert!(matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other));
    assert!(f.app.file_picker.is_none());
    f.assert_kept(&edited, Some(&f.source));

    assert!(!f.app.save_copy_to(f.other.clone()));
    assert_eq!(std::fs::read(&f.other).unwrap(), f.other_bytes);
    assert!(matches!(&f.app.confirm_action, Some(PendingAction::Open(path)) if path == &f.other));
    assert!(f.app.file_picker.is_none() && f.app.after_save.is_none());
    assert!(
        f.app
            .toast
            .active()
            .is_some_and(|t| t.error && t.message.contains("これから開く作品"))
    );
    f.assert_kept(&edited, Some(&f.source));
}
