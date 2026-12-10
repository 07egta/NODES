//! Ownership-level regression for accepted and rejected document replacements.
use super::*;
use nodes::model::{Mesh, Value};

#[test]
fn repeated_document_replacements_release_cpu_preview_payload() {
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-cpu-lifecycle-{}-{stamp}",
        std::process::id()
    )));
    std::fs::create_dir(&root.0).unwrap();
    let path = root.0.join("replacement.morph");
    let broken = root.0.join("broken.morph");
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let replacement = Project::new("replacement", graph);
    persistence::save(&path, &replacement).unwrap();
    std::fs::write(&broken, b"invalid project").unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
    let mut retired_bytes = 0;
    for cycle in 0..24 {
        if app.project.graph.nodes.is_empty() {
            app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        }
        let id = app.project.graph.nodes[0].id;
        app.canvas.select_only(id);
        app.preview_mode = 0;
        let mesh = Arc::new(Mesh {
            vertices: vec![[0., 0., 0.]; 100_000],
            triangles: vec![[0, 1, 2]; 60_000],
        });
        let payload_bytes = mesh.vertices.capacity() * std::mem::size_of::<[f64; 3]>()
            + mesh.triangles.capacity() * std::mem::size_of::<[u32; 3]>();
        let weak = Arc::downgrade(&mesh);
        let mut evaluation = Evaluation::default();
        evaluation
            .outputs
            .insert(id, Ok(Tree::single(Value::Mesh(mesh))));
        app.evaluation = Some(evaluation);
        drop(app.previews().unwrap());
        assert_eq!(weak.strong_count(), 2);

        app.file_picker = Some(FilePicker::new(
            FileTask::ImportMesh,
            root.0.clone(),
            String::new(),
        ));
        app.import_target = Some(id);
        app.gcode_node = Some(id);
        app.part_target = Some(id);
        app.step_export = Some((id, app.revision));
        app.gcode.open();

        // A failed open must not retire anything from the live document.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.perform(PendingAction::Open(broken.clone()), ctx);
        });
        assert_eq!(weak.strong_count(), 2);
        assert!(app.file_picker.is_some());
        assert_eq!(app.import_target, Some(id));

        let serial = app.evaluation_serial;
        let _ = ctx.run(egui::RawInput::default(), |ctx| match cycle % 3 {
            0 => app.perform(PendingAction::Open(path.clone()), ctx),
            1 => app.perform(PendingAction::New, ctx),
            _ => app.install_recovered_project(persistence::load(&path).unwrap(), ctx),
        });
        assert!(
            weak.upgrade().is_none(),
            "cycle {cycle}: old mesh is retained"
        );
        assert!(app.preview_cache.is_none());
        assert!(app.evaluation.is_none());
        assert_eq!(app.evaluation_serial, serial.wrapping_add(1));
        assert!(app.file_picker.is_none());
        assert!(app.import_target.is_none());
        assert!(app.gcode_node.is_none());
        assert!(app.part_target.is_none());
        assert!(app.step_export.is_none());
        assert!(!app.gcode.is_open());
        assert_eq!(app.edits.previous.graph, app.project.graph);
        retired_bytes += payload_bytes;
        eprintln!("cycle={cycle} before_payload_bytes={payload_bytes} after_payload_bytes=0");
    }
    eprintln!("total_retired_payload_bytes={retired_bytes}");
}
