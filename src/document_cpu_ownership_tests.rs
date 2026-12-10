//! CPU ownership regression through the actual desktop document/worker boundary.
use super::*;
use nodes::model::{Mesh, Value};
use std::io::Write;
use std::sync::Weak;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settle(app: &mut NodesApp, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.compute_tick(ctx));
        assert!(!app.worker_failed, "worker stopped");
        if !app.stale() {
            assert!(app.evaluation.is_some());
            return;
        }
        assert!(Instant::now() < deadline, "worker did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn tracked_meshes(app: &NodesApp) -> Vec<(Weak<Mesh>, usize)> {
    app.evaluation
        .as_ref()
        .unwrap()
        .outputs
        .values()
        .filter_map(|output| output.as_ref().ok())
        .flat_map(|tree| tree.branches.values().flatten())
        .filter_map(|value| match value {
            Value::Mesh(mesh) => Some((
                Arc::downgrade(mesh),
                mesh.vertices.capacity() * std::mem::size_of::<[f64; 3]>()
                    + mesh.triangles.capacity() * std::mem::size_of::<[u32; 3]>(),
            )),
            _ => None,
        })
        .collect()
}

fn retained_bytes(meshes: &[(Weak<Mesh>, usize)]) -> usize {
    meshes
        .iter()
        .filter(|(mesh, _)| mesh.strong_count() != 0)
        .map(|(_, bytes)| bytes)
        .sum()
}

#[test]
fn repeated_real_file_switch_releases_cpu_meshes_and_reused_node_ids() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-document-ownership-{}-{stamp}",
        std::process::id()
    )));
    std::fs::create_dir(&root.0).unwrap();
    let first = root.0.join("first.morph");
    let second = root.0.join("second.morph");
    let mut graph = Graph::default();
    for i in 0..8 {
        let id = graph.add(NodeKind::Sphere, [0., i as f32 * 80.]).unwrap();
        let node = graph.node_mut(id).unwrap();
        node.params.insert("segments".into(), 48.);
        node.params.insert("rings".into(), 24.);
    }
    let number = graph.add(NodeKind::Number, [300., 0.]).unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 11.);
    persistence::save(&first, &Project::new("first", graph.clone())).unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 29.);
    persistence::save(&second, &Project::new("second", graph)).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(first.clone()), Some(root.0.join("unused.png")));
    settle(&mut app, &ctx);

    // Same-document edits retain the existing warm-cache behavior.
    app.queue_compute();
    settle(&mut app, &ctx);
    assert_eq!(app.evaluation.as_ref().unwrap().cached, 9);

    for cycle in 0..12 {
        app.canvas.select_only(app.project.graph.nodes[0].id);
        let preview = app.previews().unwrap();
        assert!(!preview.is_empty());
        let old_preview = Arc::downgrade(&preview);
        drop(preview);
        let old = tracked_meshes(&app);
        assert_eq!(old.len(), 8);
        let before = retained_bytes(&old);
        assert!(before > 0);
        let (path, expected) = if cycle % 2 == 0 {
            (&second, 29.)
        } else {
            (&first, 11.)
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.perform(PendingAction::Open(path.clone()), ctx);
        });
        assert_eq!(app.file_path.as_ref(), Some(path));
        assert!(app.evaluation.is_none());
        assert!(app.diagnostics.is_none());
        assert!(old_preview.upgrade().is_none());
        settle(&mut app, &ctx);
        let evaluation = app.evaluation.as_ref().unwrap();
        assert_eq!(evaluation.cached, 0, "new document must be cold");
        assert_eq!(
            evaluation.outputs.get(&number).unwrap().as_ref().unwrap(),
            &Tree::single(Value::Number(expected))
        );
        let after = retained_bytes(&old);
        // Write directly so successful CI test logs contain the measurement.
        writeln!(
            std::io::stdout().lock(),
            "document cycle={cycle} old_mesh_buffer_bytes_before={before} after={after}"
        )
        .unwrap();
        assert_eq!(after, 0, "previous document still owns mesh buffers");
    }

    let old = tracked_meshes(&app);
    let before = retained_bytes(&old);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        app.perform(PendingAction::New, ctx);
    });
    settle(&mut app, &ctx);
    let after = retained_bytes(&old);
    writeln!(
        std::io::stdout().lock(),
        "document close old_mesh_buffer_bytes_before={before} after={after}"
    )
    .unwrap();
    assert_eq!(after, 0);
    assert!(app.project.graph.nodes.is_empty());
    assert!(app.evaluation.as_ref().unwrap().outputs.is_empty());
}
