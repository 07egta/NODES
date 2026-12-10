//! CPU ownership audit at real desktop document replacement boundaries.
use super::*;
use nodes::model::Value;

#[test]
fn repeated_open_new_and_recovery_release_departing_preview_payloads() {
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-doc-lifecycle-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir(&root.0).unwrap();
    let large = root.0.join("large.morph");
    let small = root.0.join("small.morph");
    let missing = root.0.join("missing.morph");

    let mut graph = Graph::default();
    let sphere = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
    graph
        .node_mut(sphere)
        .unwrap()
        .params
        .insert("segments".into(), 48.);
    graph
        .node_mut(sphere)
        .unwrap()
        .params
        .insert("rings".into(), 24.);
    let subdivide = graph.add(NodeKind::MeshSubdivide, [280., 0.]).unwrap();
    graph.connect(sphere, subdivide, "mesh").unwrap();
    let output = graph.add(NodeKind::Output, [560., 0.]).unwrap();
    graph.connect(subdivide, output, "geometry").unwrap();
    persistence::save(&large, &Project::new("large", graph)).unwrap();
    let mut small_graph = Graph::default();
    // Reuse the first ID deliberately, but with a different value type.
    let number = small_graph.add(NodeKind::Number, [0., 0.]).unwrap();
    assert_eq!(sphere, number);
    persistence::save(&small, &Project::new("small", small_graph)).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(large.clone()), Some(root.0.join("unused.png")));
    // No concurrent evaluator or repaint can retain the fixture's meshes.
    // Each iteration uses a fresh real evaluator and drops its cache before
    // observing the application-owned references.
    let (sender, _requests) = latest_channel::channel();
    let (_results, receiver) = latest_channel::channel();
    app.worker = Worker {
        sender,
        receiver,
        latest: Arc::new(AtomicU64::new(0)),
    };

    let mut total_payload = 0;
    for cycle in 0..32 {
        app.perform(PendingAction::Open(large.clone()), &ctx);
        assert_eq!(app.project.name, "large");
        app.evaluation = Some(Evaluator::default().evaluate(&app.project.graph, &|| false));
        app.result_revision = app.revision;
        app.pending_compute = false;
        app.fit_preview();
        let (old_preview, old_mesh, bytes) = {
            let preview = app.previews().unwrap();
            let item = preview.iter().find(|item| item.node_id == output).unwrap();
            let mesh = match item.tree.branches.values().flatten().next().unwrap() {
                Value::Mesh(mesh) => mesh,
                _ => panic!("expected mesh"),
            };
            assert!(mesh.triangles.len() > 8_000);
            let bytes = mesh.vertices.capacity() * std::mem::size_of::<[f64; 3]>()
                + mesh.triangles.capacity() * std::mem::size_of::<[u32; 3]>();
            (Arc::downgrade(&preview), Arc::downgrade(mesh), bytes)
        };
        total_payload += bytes;
        let serial = app.evaluation_serial;

        // A failed open is not a document boundary; it must preserve the data.
        app.perform(PendingAction::Open(missing.clone()), &ctx);
        assert_eq!(app.project.name, "large");
        assert_eq!(app.evaluation_serial, serial);
        assert!(old_mesh.strong_count() > 0);
        assert!(old_preview.strong_count() > 0);

        match cycle % 4 {
            0 => {
                app.perform(PendingAction::New, &ctx);
                assert!(app.project.graph.nodes.is_empty());
            }
            1 => {
                app.perform(PendingAction::Open(small.clone()), &ctx);
                assert_eq!(app.project.name, "small");
                assert_eq!(app.project.graph.nodes[0].kind, NodeKind::Number);
            }
            2 => {
                app.recover_project(&small, &ctx);
                assert_eq!(app.project.name, "small");
                assert_eq!(app.project.graph.nodes[0].kind, NodeKind::Number);
                assert!(app.dirty && app.file_path.is_none());
            }
            _ => {
                app.perform(PendingAction::Template(0), &ctx);
                assert!(app.file_path.is_none());
            }
        }
        // Inspect immediately, before any rendering or new evaluation can
        // accidentally overwrite the departing document's preview cache.
        let retained = if old_mesh.strong_count() == 0 {
            0
        } else {
            bytes
        };
        eprintln!("cycle={cycle} mesh_payload_before_bytes={bytes} retained_bytes={retained}");
        assert_eq!(retained, 0, "departing mesh still owned at cycle {cycle}");
        assert_eq!(old_preview.strong_count(), 0);
        assert!(app.preview_cache.is_none());
        assert!(app.evaluation.is_none() && app.diagnostics.is_none());
        assert!(app.preview_revision.is_none());
        assert!(app.previews().is_none());
        assert_eq!(app.evaluation_serial, serial.wrapping_add(1));
        assert!(app.stale());
    }
    eprintln!("32 replacements: total retired mesh payload bytes={total_payload}");
}
