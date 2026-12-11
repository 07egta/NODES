//! Exercise the real recovery dialog with published files left by a subprocess.
use super::*;
use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const CHILD_ROOT: &str = "NODES_TEST_CRASH_RECOVERY_DIALOG_CHILD_ROOT";
const TEST_NAME: &str = "app::crash_recovery_dialog_tests::published_checkpoint_recovery_dialog";
const ABRUPT_EXIT: i32 = 73;
const SKIP: &str = "今回は開かない（復旧ファイルを保持）";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("nodes-recov-{}-{nonce}", std::process::id()));
        // Do not take ownership of a pre-existing directory.
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str, x: f32) -> Project {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [x, 50.]).unwrap();
    graph.node_mut(id).unwrap().name = name.to_owned();
    let mut project = Project::new(name, graph);
    project.pan = [x, 100.];
    project.zoom = 1.25;
    project
}

fn publish_and_exit(root: &Path) -> ! {
    let legacy = root.join("recovery.morph");
    let slot = persistence::RecoverySlot::new(&legacy).unwrap();
    slot.save(&project("fallback", 10.)).unwrap();
    slot.save(&project("latest", 20.)).unwrap();
    let other = persistence::RecoverySlot::new(&legacy).unwrap();
    other.save(&project("other", 30.)).unwrap();
    let _empty = persistence::RecoverySlot::new(&legacy).unwrap();
    // Deliberately bypass Rust destructors and orderly application shutdown.
    // This is an exit after publication, not a power-loss or mid-write test.
    std::process::exit(ABRUPT_EXIT);
}

fn frame(app: &mut NodesApp, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200., 900.),
            )),
            events,
            ..Default::default()
        },
        |ctx| app.recovery_dialog(ctx),
    )
}

fn label_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                let pos = text.pos + text.galley.size() * 0.5;
                clip.contains(pos).then_some(pos)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
            _ => None,
        }
    }

    output
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
}

fn click(app: &mut NodesApp, ctx: &egui::Context, label: &str) {
    frame(app, ctx, vec![]);
    let output = frame(app, ctx, vec![]);
    let pos = label_position(&output, label).expect("visible recovery dialog button");
    frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}

fn assert_files_unchanged(files: &[(PathBuf, Vec<u8>)]) {
    for (path, before) in files {
        assert_eq!(&fs::read(path).unwrap(), before, "changed: {path:?}");
    }
}

#[test]
fn published_checkpoint_recovery_dialog() {
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        publish_and_exit(&PathBuf::from(root));
    }

    let scratch = Scratch::new();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(CHILD_ROOT, &scratch.0)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(ABRUPT_EXIT));

    let legacy = scratch.0.join("recovery.morph");
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 3, "only completed snapshots");
    let path_for = |name: &str| {
        candidates
            .iter()
            .find(|path| persistence::load(path).unwrap().name == name)
            .unwrap()
            .clone()
    };
    let latest = path_for("latest");
    let fallback = path_for("fallback");
    let other = path_for("other");
    assert_eq!(fallback, latest.with_file_name("previous.morph"));
    assert_ne!(other.parent(), latest.parent());

    // Damage a completed snapshot independently of the subprocess exit.
    // A temporary staging residue is not a completed candidate.
    fs::write(&latest, b"{truncated").unwrap();
    let staging = latest.with_file_name(".morphlet-interrupted.tmp");
    fs::write(&staging, b"{partial").unwrap();
    // Explicit timestamps avoid sleeps and filesystem clock-resolution races.
    for (path, seconds) in [
        (&latest, 1_700_000_300),
        (&fallback, 1_700_000_200),
        (&other, 1_700_000_100),
    ] {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }
    let expected = vec![latest.clone(), fallback.clone(), other.clone()];
    assert_eq!(persistence::list_recovery_paths(&legacy).unwrap(), expected);
    assert!(persistence::load(&latest).is_err());
    assert_eq!(
        persistence::load(&fallback).unwrap(),
        project("fallback", 10.)
    );
    assert_eq!(persistence::load(&other).unwrap(), project("other", 30.));

    let source = scratch.0.join("source.morph");
    let original = project("original", 40.);
    persistence::save(&source, &original).unwrap();
    let files: Vec<_> = [&latest, &fallback, &other, &staging, &source]
        .into_iter()
        .map(|path| (path.to_path_buf(), fs::read(path).unwrap()))
        .collect();

    // First dismiss after a failed attempt, then instantiate a fresh app and
    // rediscover the same candidates. Finally select the good second row.
    for skip in [true, false] {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // A scratch explicit-open path and screenshot mode prevent discovery
        // against the real user profile. Only the discovered list is injected.
        // Calling the real modal directly also avoids autosave/update side effects.
        let mut app = NodesApp::new(
            &cc,
            Some(source.clone()),
            Some(scratch.0.join("unused.png")),
        );
        assert!(app.recovery.is_empty());
        assert_eq!(app.project, original);
        assert!(!app.dirty);
        app.history.checkpoint(&original);
        app.recovery = persistence::list_recovery_paths(&legacy).unwrap();
        assert_eq!(app.recovery, expected);
        let revision = app.revision;
        let autosave = app.last_autosave;

        click(&mut app, &ctx, "復旧ファイル 1 を開く");
        assert!(app.toast.as_ref().is_some_and(|(message, error, _)| {
            *error && message.starts_with("復旧できませんでした:")
        }));
        assert_eq!(app.recovery, expected);
        assert_eq!(app.project, original);
        assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
        assert!(!app.dirty);
        assert!(app.history.can_undo());
        assert_eq!(app.revision, revision);
        assert_eq!(app.last_autosave, autosave);
        assert!(!app.replaced_document_this_frame);
        assert_files_unchanged(&files);

        if skip {
            click(&mut app, &ctx, SKIP);
            assert!(app.recovery.is_empty());
            assert_eq!(app.project, original);
            assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
            assert!(!app.dirty);
            assert!(app.history.can_undo());
            assert_eq!(app.revision, revision);
            assert_eq!(app.last_autosave, autosave);
            assert!(!app.replaced_document_this_frame);
            assert!(label_position(&frame(&mut app, &ctx, vec![]), SKIP).is_none());
        } else {
            click(&mut app, &ctx, "復旧ファイル 2 を開く");
            assert_eq!(app.project, project("fallback", 10.));
            assert!(
                app.file_path.is_none(),
                "recover as a separate unsaved work"
            );
            assert!(app.dirty);
            assert!(!app.history.can_undo());
            assert!(app.recovery.is_empty());
            assert!(app.recovery_slot.is_none());
            assert!(app.replaced_document_this_frame);
            assert_ne!(app.revision, revision);
        }
        assert_files_unchanged(&files);
        assert_eq!(persistence::list_recovery_paths(&legacy).unwrap(), expected);
        assert!(!legacy.exists());
    }
}
