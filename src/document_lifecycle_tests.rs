//! Actual desktop worker and successful replacement boundary regressions.
use super::*;
use nodes::model::{Mesh, Value};
use std::sync::Weak;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch() -> Scratch {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = format!(
        "{nonce}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-document-lifetime-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir(&root.0).unwrap();
    root
}

fn mesh_project(name: &str) -> (Project, NodeId) {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
    let node = graph.node_mut(id).unwrap();
    node.params.insert("segments".into(), 96.);
    node.params.insert("rings".into(), 48.);
    for row in 0..9 {
        let number = graph
            .add(NodeKind::Number, [500., row as f32 * 200.])
            .unwrap();
        let value = if name == "A" { 11. } else { 22. };
        graph
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), value);
    }
    (Project::new(name, graph), id)
}

fn settle(app: &mut NodesApp, ctx: &egui::Context) {
    app.last_submit = Instant::now() - Duration::from_secs(1);
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.stale() {
        app.compute_tick(ctx);
        assert!(!app.worker_failed, "worker stopped");
        assert!(Instant::now() < deadline, "evaluation did not settle");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn mesh(app: &NodesApp, id: NodeId) -> Arc<Mesh> {
    let evaluation = app.evaluation.as_ref().unwrap();
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    let Some(Value::Mesh(mesh)) = tree.branches.values().flatten().next() else {
        panic!("expected sphere mesh");
    };
    Arc::clone(mesh)
}

fn paint_then_hide_indices(app: &mut NodesApp, ctx: &egui::Context) {
    app.canvas.hide_minimap = false;
    app.diagnostics_window.open = true;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200., 800.),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.canvas
                    .show(ui, &mut app.project, app.evaluation.as_ref(), false);
            });
            let _ = app.diagnostics_window.show(
                ctx,
                app.diagnostics.as_ref(),
                app.evaluation.as_ref(),
                &app.project.graph,
                false,
                app.revision,
                None,
            );
        },
    );
    assert_eq!(app.canvas.document_cache_entries(), (10, 10));
    assert_eq!(app.diagnostics_window.document_index_entries(), 10);
    app.canvas.hide_minimap = true;
    app.diagnostics_window.open = false;
}

fn retained_mesh_bytes(retired: &[(Weak<Mesh>, usize)]) -> usize {
    retired
        .iter()
        .filter(|(weak, _)| weak.strong_count() != 0)
        .map(|(_, bytes)| *bytes)
        .sum()
}

fn process_memory() -> Option<String> {
    if cfg!(target_os = "windows") {
        let output = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "$p=Get-Process -Id {}; Write-Output \"$($p.WorkingSet64),$($p.PrivateMemorySize64)\"",
                    std::process::id()
                ),
            ])
            .output()
            .ok()?;
        return output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))
        .map(str::to_owned)
}

#[test]
fn repeated_document_open_and_recovery_release_cpu_payloads() {
    let root = scratch();
    let first = root.0.join("作品A.morph");
    let second = root.0.join("作品B.morph");
    let broken = root.0.join("broken.morph");
    let (a, id) = mesh_project("A");
    let (b, other_id) = mesh_project("B");
    assert_eq!(id, other_id);
    // Identical sphere keys with different document identities are intentional:
    // a revision-only worker would reuse the same mesh Arc. The independent
    // Number nodes have distinct values to catch cross-document publication.
    persistence::save(&first, &a).unwrap();
    persistence::save(&second, &b).unwrap();
    std::fs::write(&broken, b"not a project").unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(first.clone()), Some(root.0.join("unused.png")));
    settle(&mut app, &ctx);
    let mut retired = Vec::new();
    let measure_process = std::env::var_os("NODES_MEASURE_DOCUMENT_MEMORY").is_some();
    if measure_process {
        println!(
            "initial process={}",
            process_memory().expect("requested process memory sample")
        );
    }

    // Within the same document, an ordinary reevaluation still shares the
    // cached mesh. The lifetime boundary must not disable normal caching.
    let same_document = mesh(&app, id);
    app.queue_compute();
    settle(&mut app, &ctx);
    assert!(Arc::ptr_eq(&same_document, &mesh(&app, id)));
    assert_eq!(app.evaluation.as_ref().unwrap().cached, 10);
    drop(same_document);

    for cycle in 0..32 {
        paint_then_hide_indices(&mut app, &ctx);
        app.canvas.select_only(id);
        let payload = mesh(&app, id);
        let bytes = payload.vertices.capacity() * std::mem::size_of::<[f64; 3]>()
            + payload.triangles.capacity() * std::mem::size_of::<[u32; 3]>();
        assert!(bytes > 100_000);
        retired.push((Arc::downgrade(&payload), bytes));
        drop(payload);
        let items = app.previews().expect("completed preview");
        assert!(!items.is_empty());
        let old_items = Arc::downgrade(&items);
        drop(items);
        app.gcode.open();
        app.import_target = Some(id);
        app.gcode_node = Some(id);
        app.step_export = Some((id, app.revision));
        app.file_picker = Some(FilePicker::new(
            FileTask::ExportGcode,
            root.0.clone(),
            "old.gcode".into(),
        ));
        let epoch = app.document_epoch;

        app.perform(PendingAction::Open(broken.clone()), &ctx);
        assert_eq!(app.document_epoch, epoch);
        assert!(old_items.upgrade().is_some());
        assert!(app.file_picker.is_some());

        let path = if cycle % 2 == 0 { &second } else { &first };
        let expected = if cycle % 2 == 0 { "B" } else { "A" };
        if cycle % 4 == 0 {
            // Same successful recovery boundary used by recovery_dialog.
            app.install_document(persistence::load(path).unwrap(), None, true, &ctx);
            assert!(app.dirty);
            assert!(app.file_path.is_none());
        } else {
            app.perform(PendingAction::Open(path.clone()), &ctx);
            assert!(!app.dirty);
            assert_eq!(app.file_path.as_ref(), Some(path));
        }
        assert_eq!(app.project.name, expected);
        assert_ne!(app.document_epoch, epoch);
        assert!(app.evaluation.is_none() && app.preview_cache.is_none());
        assert!(app.diagnostics.is_none());
        assert!(old_items.upgrade().is_none());
        assert_eq!(app.canvas.document_cache_entries(), (0, 0));
        assert_eq!(app.diagnostics_window.document_index_entries(), 0);
        assert!(!app.gcode.is_open());
        assert!(app.file_picker.is_none());
        assert!(app.import_target.is_none() && app.gcode_node.is_none());
        assert!(app.step_export.is_none() && app.part_target.is_none());
        assert!(!app.history.can_undo());
        assert!(app.edits.gesture.is_none());
        assert_eq!(app.edits.previous.name, expected);

        settle(&mut app, &ctx);
        let evaluation = app.evaluation.as_ref().unwrap();
        assert_eq!(evaluation.cached, 0);
        assert_eq!(evaluation.computed, 10);
        let number_id = app.project.graph.nodes[1].id;
        let number = evaluation.outputs[&number_id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap();
        assert_eq!(number, if expected == "A" { 11. } else { 22. });
        assert_eq!(retained_mesh_bytes(&retired), 0, "cycle {cycle}");
        assert!(mesh(&app, id).triangles.len() > 1_000);
        if measure_process && cycle % 4 == 0 {
            println!(
                "cycle={cycle} retiring_bytes={bytes} retired_payload_bytes={} process={}",
                retained_mesh_bytes(&retired),
                process_memory().expect("requested process memory sample")
            );
        }
    }

    let payload = mesh(&app, id);
    let weak = Arc::downgrade(&payload);
    drop(payload);
    app.perform(PendingAction::New, &ctx);
    settle(&mut app, &ctx);
    assert!(app.project.graph.nodes.is_empty());
    assert!(app.evaluation.as_ref().unwrap().outputs.is_empty());
    assert_eq!(weak.strong_count(), 0);
    println!(
        "cycles=32 retired_meshes={} retired_buffer_bytes={} retained_payload_bytes={}",
        retired.len(),
        retired.iter().map(|(_, bytes)| *bytes).sum::<usize>(),
        retained_mesh_bytes(&retired)
    );
    if measure_process {
        println!(
            "final empty project process={}",
            process_memory().expect("requested process memory sample")
        );
    }
}
