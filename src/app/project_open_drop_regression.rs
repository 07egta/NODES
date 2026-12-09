//! Headless desktop regression: actual eframe file-drop dispatch on native v1.
//! Keep this separate from parser-only tests and proposed in-session error modals.

use super::*;
use serde_json::{Value, json};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-open-drop-regression-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CONTENT_ERROR: &str = "作品の内容を読み取れませんでした";

fn invalid_fixtures(project: &Project) -> Vec<(&'static str, Vec<u8>, &'static str)> {
    let document = serde_json::to_value(project).unwrap();
    let mut truncated = serde_json::to_vec(&document).unwrap();
    assert_eq!(truncated.pop(), Some(b'}'));

    let mut wrong_graph = document.clone();
    wrong_graph["graph"] = json!(42);

    let mut missing_name = document.clone();
    missing_name.as_object_mut().unwrap().remove("name");

    let mut missing_graph = document.clone();
    missing_graph.as_object_mut().unwrap().remove("graph");

    let mut unknown_node = document.clone();
    unknown_node["graph"]["nodes"][0]["kind"] = json!("not_a_supported_node_kind");

    let mut unknown_field = document.clone();
    unknown_field["not_a_supported_project_field"] = json!(true);

    let mut future = document;
    future["schema_version"] = json!(999);

    let encode = |value: &Value| serde_json::to_vec(value).unwrap();
    vec![
        ("truncated.MORPH", truncated, CONTENT_ERROR),
        ("null.morph", b"null".to_vec(), CONTENT_ERROR),
        ("wrong-graph.morph", encode(&wrong_graph), CONTENT_ERROR),
        ("missing-name.morph", encode(&missing_name), CONTENT_ERROR),
        ("missing-graph.morph", encode(&missing_graph), CONTENT_ERROR),
        ("unknown-node.morph", encode(&unknown_node), CONTENT_ERROR),
        ("unknown-field.morph", encode(&unknown_field), CONTENT_ERROR),
        ("future.morph", encode(&future), "形式 v999"),
    ]
}

fn frame(
    app: &mut NodesApp,
    ctx: &egui::Context,
    native_frame: &mut eframe::Frame,
    dropped: Option<PathBuf>,
) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1800., 900.),
            )),
            dropped_files: dropped
                .into_iter()
                .map(|path| egui::DroppedFile {
                    path: Some(path),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
        |ctx| eframe::App::update(app, ctx, native_frame),
    );
}

#[test]
fn malformed_project_drops_keep_saved_document_and_history() {
    let root = Scratch::new();
    let current = root.file("編集中.morph");
    let next = root.file("正常な作品.morph");
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [120., 180.]).unwrap();
    let project = Project::new("現在の作品", graph);
    persistence::save(&current, &project).unwrap();
    let original_bytes = fs::read(&current).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // Screenshot mode avoids first-run prompts and persistent layout writes;
    // no screenshot event is delivered and no image is produced.
    let mut app = NodesApp::new(&cc, Some(current.clone()), Some(root.file("unused.png")));
    app.recovery.clear();
    let mut native_frame = eframe::Frame::_new_kittest();
    frame(&mut app, &ctx, &mut native_frame, None);
    assert!(!app.dirty);
    assert_eq!(app.file_path.as_ref(), Some(&current));
    app.canvas.select_only(id);
    let before = app.project.clone();
    let selection = app.canvas.selected.clone();

    // A saved document may still have both undo and redo history. Seed
    // distinct snapshots without changing the active document or dirty flag.
    let mut earlier = before.clone();
    earlier.name = "以前の作品".into();
    let mut later = before.clone();
    later.name = "後の作品".into();
    app.history.checkpoint(&earlier);
    app.history.checkpoint(&before);
    let mut probe = later.clone();
    assert!(app.history.undo(&mut probe));
    assert_eq!(probe, before);
    assert!(app.history.can_undo() && app.history.can_redo());

    let cases = invalid_fixtures(&before);
    for (name, bytes, expected) in &cases {
        let path = root.file(name);
        fs::write(&path, bytes).unwrap();
        // Do not accept a stale notification from the previous fixture.
        app.toast = None;
        frame(&mut app, &ctx, &mut native_frame, Some(path.clone()));

        assert_eq!(app.project, before, "{name}");
        assert_eq!(app.file_path.as_ref(), Some(&current), "{name}");
        assert_eq!(app.canvas.selected, selection, "{name}");
        assert!(!app.dirty && !app.replaced_document_this_frame, "{name}");
        assert!(app.history.can_undo() && app.history.can_redo(), "{name}");
        assert!(app.confirm_action.is_none(), "{name}");
        let (message, error, _) = app.toast.as_ref().expect("fresh load error");
        assert!(*error && message.contains(*expected), "{name}: {message}");
        assert_eq!(&fs::read(&path).unwrap(), bytes, "{name}");
        assert_eq!(fs::read(&current).unwrap(), original_bytes, "{name}");
    }

    // Also exercise reopening the active path after an external truncation.
    // The app cannot undo the external write, but must keep the in-memory
    // project and must not rewrite the damaged bytes as a side effect.
    let truncated = &cases[0].1;
    fs::write(&current, truncated).unwrap();
    app.toast = None;
    frame(&mut app, &ctx, &mut native_frame, Some(current.clone()));
    assert_eq!(app.project, before);
    assert_eq!(app.file_path.as_ref(), Some(&current));
    assert_eq!(app.canvas.selected, selection);
    assert!(!app.dirty && !app.replaced_document_this_frame);
    assert!(app.history.can_undo() && app.history.can_redo());
    let (message, error, _) = app.toast.as_ref().expect("same-path load error");
    assert!(*error && message.contains(CONTENT_ERROR));
    assert_eq!(&fs::read(&current).unwrap(), truncated);

    // Check the actual retained history entries, not just nonempty stacks.
    let mut probe = before.clone();
    assert!(app.history.redo(&mut probe));
    assert_eq!(probe, later);
    assert!(app.history.undo(&mut probe));
    assert_eq!(probe, before);
    assert!(app.history.undo(&mut probe));
    assert_eq!(probe, earlier);

    // Optional v1 fields are not corruption. A legitimate old-style
    // document must still be accepted after the rejected attempts.
    let replacement = Project::new("再読込に成功", Graph::default());
    let mut legacy = serde_json::to_value(&replacement).unwrap();
    for field in ["pan", "zoom", "controls"] {
        legacy.as_object_mut().unwrap().remove(field);
    }
    let valid_bytes = serde_json::to_vec(&legacy).unwrap();
    fs::write(&next, &valid_bytes).unwrap();
    frame(&mut app, &ctx, &mut native_frame, Some(next.clone()));
    assert_eq!(app.file_path.as_ref(), Some(&next));
    assert_eq!(app.project.name, replacement.name);
    assert_eq!(app.project.graph, replacement.graph);
    assert!(app.replaced_document_this_frame);
    assert!(!app.dirty);
    assert!(!app.history.can_undo() && !app.history.can_redo());
    assert_eq!(fs::read(&next).unwrap(), valid_bytes);
    assert_eq!(&fs::read(&current).unwrap(), truncated);
}
