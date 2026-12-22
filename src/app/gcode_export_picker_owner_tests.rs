use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
enum Surface {
    Inspector,
    Vase,
    Picker,
}

fn draw(
    app: &mut NodesApp,
    ctx: &egui::Context,
    surface: Surface,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1350., 1150.),
            )),
            events,
            ..Default::default()
        },
        |ctx| match surface {
            Surface::Inspector => {
                egui::CentralPanel::default().show(ctx, |ui| app.inspector(ui));
            }
            Surface::Vase => app.gcode_dialog(ctx),
            Surface::Picker => app.file_dialog(ctx),
        },
    )
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn click(app: &mut NodesApp, ctx: &egui::Context, surface: Surface, label: &str) {
    fn locate(shape: &egui::Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                let bounds = text.visual_bounding_rect();
                clip.contains_rect(bounds).then_some(bounds.center())
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| locate(s, clip, label)),
            _ => None,
        }
    }
    draw(app, ctx, surface, vec![]);
    let frame = draw(app, ctx, surface, vec![]);
    let pos = frame
        .shapes
        .iter()
        .find_map(|s| locate(&s.shape, s.clip_rect, label))
        .unwrap_or_else(|| panic!("real visible button not found: {label}"));
    draw(app, ctx, surface, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(
            app,
            ctx,
            surface,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}

fn finish_picker(app: &mut NodesApp, ctx: &egui::Context, action: egui::Key) {
    assert!(matches!(
        app.file_picker.as_ref().map(|picker| picker.task),
        Some(FileTask::ExportGcode)
    ));
    draw(app, ctx, Surface::Picker, vec![]);
    draw(app, ctx, Surface::Picker, vec![key(action)]);
    assert!(
        app.file_picker.is_none(),
        "actual G-code file picker did not end for {action:?}"
    );
}

#[test]
fn canceled_node_gcode_does_not_replace_the_vase_export() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "nodes-gcode-picker-owner-{}-{}",
        std::process::id(),
        nonce.as_nanos(),
    )));
    std::fs::create_dir(&scratch.0).unwrap();
    let project_file = scratch.0.join("保存済み.morph");
    let output_file = scratch.0.join("花瓶テスト.gcode");
    let node_reference = scratch.0.join("ノード参照.gcode");

    let mut graph = Graph::default();
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let printer = graph.add(NodeKind::GcodePrinter, [0., 0.]).unwrap();
    let slice = graph.add(NodeKind::GcodeSlice, [0., 0.]).unwrap();
    let spiral = graph.add(NodeKind::GcodeSpiral, [0., 0.]).unwrap();
    let writer = graph.add(NodeKind::GcodeWrite, [0., 0.]).unwrap();
    let output = graph.add(NodeKind::Output, [0., 0.]).unwrap();
    for (from, to, port) in [
        (cube, slice, "mesh"),
        (printer, slice, "job"),
        (slice, spiral, "job"),
        (spiral, writer, "job"),
        (cube, output, "geometry"),
    ] {
        graph.connect(from, to, port).unwrap();
    }
    let project = Project::new("花瓶テスト", graph);
    persistence::save(&project_file, &project).unwrap();
    let original_bytes = std::fs::read(&project_file).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        Some(project_file.clone()),
        Some(scratch.0.join("unused.png")),
    );
    assert_eq!(app.project.graph, project.graph);
    app.workspace_mode = WorkspaceMode::Mixed;
    app.canvas.select_only(writer);
    app.evaluation = Some(Evaluator::default().evaluate(&app.project.graph, &|| false));
    app.result_revision = app.revision;
    app.pending_compute = false;

    // References are derived independently of the application's picker dispatch.
    // Both are standard local text files; nothing is sent to a machine.
    let job = app.gcode_node_job(writer).expect("fixture G-code node job");
    nodes::gcode_nodes::write_job(&node_reference, &job).expect("fixture node text");
    let node_bytes = std::fs::read(&node_reference).unwrap();
    let trees = app.result_trees().expect("fixture ordinary vase geometry");
    let (vase_text, _) = gcode::generate(&trees, app.gcode.settings()).expect("fixture vase text");
    assert_ne!(
        node_bytes,
        vase_text.as_bytes(),
        "fixture must distinguish the two legitimate writers"
    );

    // Ordinary node save still uses that node's actual result.
    click(&mut app, &ctx, Surface::Inspector, ".gcode を書き出す…");
    assert_eq!(app.gcode_node, Some(writer));
    finish_picker(&mut app, &ctx, egui::Key::Enter);
    assert_eq!(std::fs::read(&output_file).unwrap(), node_bytes);
    std::fs::remove_file(&output_file).unwrap();

    // Cancel a second real node picker, then choose the real vase dialog
    // estimate and save controls.  The opener below is the file menu action.
    let cancel_ctx = egui::Context::default();
    click(
        &mut app,
        &cancel_ctx,
        Surface::Inspector,
        ".gcode を書き出す…",
    );
    assert_eq!(app.gcode_node, Some(writer));
    finish_picker(&mut app, &cancel_ctx, egui::Key::Escape);
    assert!(!output_file.exists(), "Cancel must not write a file");

    let vase_ctx = egui::Context::default();
    app.gcode.open();
    click(&mut app, &vase_ctx, Surface::Vase, "見積もりを計算");
    assert!(app.gcode.is_open() && app.file_picker.is_none());
    click(&mut app, &vase_ctx, Surface::Vase, "G-code として保存…");
    assert!(!app.gcode.is_open());
    finish_picker(&mut app, &vase_ctx, egui::Key::Enter);
    assert_eq!(std::fs::read(&project_file).unwrap(), original_bytes);
    assert_eq!(app.project.graph, project.graph);
    let observed = std::fs::read(&output_file).expect("vase picker must produce a local file");
    if observed == node_bytes {
        panic!("vase picker wrote the canceled node G-code instead of vase G-code");
    }
    assert_eq!(observed, vase_text.as_bytes());
    assert!(app.gcode_node.is_none());
}
