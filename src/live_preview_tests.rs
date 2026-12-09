//! Scheduling and adoption rules for live intermediate previews (#776).
use super::*;

#[test]
fn intermediate_results_are_adopted_while_the_latest_revision_is_pending() {
    let current = 5;
    let last = 2;
    assert!(adoptable_result(current, last, 3, true, true));
    assert!(adoptable_result(current, last, 4, true, true));
    assert!(adoptable_result(current, last, 5, true, true));
    assert!(
        stale_state(false, 4, current, false),
        "an intermediate adoption is never exportable yet"
    );
    assert!(!interactions_are_current(stale_state(
        false, 4, current, false
    )));
}

#[test]
fn older_results_never_replace_a_newer_adopted_result() {
    assert!(
        !adoptable_result(5, 3, 2, true, false),
        "a delayed older result must be ignored"
    );
    assert!(
        !adoptable_result(5, 3, 3, true, false),
        "the already adopted revision must not be re-applied as an intermediate"
    );
    assert!(
        !adoptable_result(5, 3, 6, true, false),
        "a result newer than the current revision cannot be adopted"
    );
    assert!(adoptable_result(5, 3, 5, true, false));
}

#[test]
fn first_intermediate_result_uses_the_max_sentinel_only_when_submitted() {
    // Startup: the first snapshot may finish after edits advanced the revision.
    assert!(adoptable_result(5, u64::MAX, 0, false, true));
    // A result from before the submission (for example a replaced document) is
    // not the snapshot in flight and must be ignored.
    assert!(!adoptable_result(5, u64::MAX, 0, false, false));
    // After a document switch, the new document's own first snapshot may also
    // finish after further edits. It is safe because it matches in_flight.
    assert!(adoptable_result(6, 4, 5, false, true));
    assert!(!adoptable_result(6, 4, 5, false, false));
    assert!(adoptable_result(6, 4, 6, false, true));
}

#[test]
fn queued_edits_coalesce_until_the_running_snapshot_finishes() {
    assert!(
        !queue_publishes_latest(true, Some(3)),
        "editing a document must not cancel its running snapshot"
    );
    assert!(
        !queue_publishes_latest(false, Some(0)),
        "the first evaluation must also survive edits before its result"
    );
    assert!(
        queue_publishes_latest(false, None),
        "a document boundary publishes the replacement revision"
    );

    let submit_after = Duration::from_millis(35);
    assert!(!may_submit(false, None, submit_after));
    assert!(!may_submit(true, Some(3), submit_after));
    assert!(!may_submit(true, None, Duration::from_millis(34)));
    assert!(may_submit(true, None, submit_after));
}

#[test]
fn document_switch_cancels_and_rejects_the_previous_result() {
    // The boundary clears in_flight, so the replacement publishes immediately.
    assert!(queue_publishes_latest(false, None));
    // Its old in-flight result is older than the new document revision and must
    // not become visible or keep the replacement from being submitted.
    assert!(!adoptable_result(7, 4, 6, false, false));
    // The replacement's submitted intermediate snapshot is safe to adopt, and
    // its exact latest revision clears the pending state.
    assert!(adoptable_result(7, 4, 6, false, true));
    assert!(adoptable_result(7, 4, 7, false, true));
}

#[test]
fn export_and_interaction_wait_for_the_latest_revision() {
    assert!(stale_state(false, 4, 5, false));
    assert!(!interactions_are_current(true));
    assert!(stale_state(false, 5, 5, true));
    assert!(!interactions_are_current(true));
    assert!(!stale_state(false, 5, 5, false));
    assert!(interactions_are_current(false));
    assert!(stale_state(true, 5, 5, false));
}


// Geometry import runs through the ordinary evaluator, not the file picker.
// Keep the fixtures here so they can exercise the real app/worker boundary
// without adding a new production scheduler or changing any codec.
mod large_import {
    use super::*;
    use std::io::{BufWriter, Write};
    use std::sync::{Mutex, atomic::AtomicUsize, mpsc};
    use std::time::{SystemTime, UNIX_EPOCH};

    const SIDE: u32 = 320;
    const TRIANGLES: u32 = SIDE * SIDE * 2;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "nodes-large-import-{}-{stamp}-{serial}",
                std::process::id()
            ));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // A 10,240,084-byte binary STL: 204,800 nondegenerate triangles, with
    // 103,041 welded vertices. All counts stay within the actual import limits.
    fn write_grid(path: &Path) {
        let mut out = BufWriter::new(std::fs::File::create(path).unwrap());
        out.write_all(&[0; 80]).unwrap();
        out.write_all(&TRIANGLES.to_le_bytes()).unwrap();
        let mut triangle = |corners: [[f32; 3]; 3]| {
            out.write_all(&[0; 12]).unwrap();
            for coordinate in corners.into_iter().flatten() {
                out.write_all(&coordinate.to_le_bytes()).unwrap();
            }
            out.write_all(&[0; 2]).unwrap();
        };
        for y in 0..SIDE {
            for x in 0..SIDE {
                let (x, y) = (x as f32, y as f32);
                let a = [x, y, 0.];
                let b = [x + 1., y, 0.];
                let c = [x + 1., y + 1., 0.];
                let d = [x, y + 1., 0.];
                triangle([a, b, c]);
                triangle([a, c, d]);
            }
        }
        out.flush().unwrap();
        assert_eq!(
            std::fs::metadata(path).unwrap().len(),
            84 + u64::from(TRIANGLES) * 50
        );
    }

    fn fixture(ctx: &egui::Context) -> (Scratch, NodesApp, NodeId, PathBuf) {
        let scratch = Scratch::new();
        let stl = scratch.0.join("large.stl");
        write_grid(&stl);
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::ImportMesh, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = stl.to_str().unwrap().to_owned();
        let path = scratch.0.join("import.morph");
        persistence::save(&path, &Project::new("large import", graph)).unwrap();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = NodesApp::new(&cc, Some(path), Some(scratch.0.join("unused.png")));
        (scratch, app, id, stl)
    }

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1800., 900.),
            )),
            events,
            ..Default::default()
        }
    }

    fn status_frame(
        app: &mut NodesApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(input(events), |ctx| {
            app.compute_tick(ctx);
            app.statusbar(ctx);
        })
    }

    fn text_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains(label) => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    fn assert_pending(output: &egui::FullOutput) {
        assert!(text_position(output, "計算中…").is_some());
        assert!(text_position(output, "更新済み").is_none());
    }

    fn wait_for_current(app: &mut NodesApp, ctx: &egui::Context) -> egui::FullOutput {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let output = status_frame(app, ctx, vec![]);
            assert!(!app.worker_failed, "import evaluator stopped");
            if !app.stale() {
                assert_eq!(app.result_revision, app.revision);
                return output;
            }
            assert_pending(&output);
            assert!(Instant::now() < deadline, "import did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn large_import_real_worker_reports_pending_success_and_failure() {
        let ctx = egui::Context::default();
        let (scratch, mut app, id, stl) = fixture(&ctx);

        // compute_tick submits after draining results, so even a very fast
        // worker cannot be adopted during this first pending frame.
        let first = status_frame(&mut app, &ctx, vec![]);
        assert_pending(&first);
        assert_eq!(app.in_flight, Some(app.revision));
        let completed = wait_for_current(&mut app, &ctx);
        assert!(text_position(&completed, "更新済み").is_some());
        let result = app.evaluation.as_ref().unwrap().outputs[&id]
            .as_ref()
            .unwrap();
        let value = result.branches.values().flatten().next().unwrap();
        let nodes::model::Value::Mesh(mesh) = value else {
            panic!("expected imported mesh");
        };
        assert_eq!(mesh.triangles.len(), TRIANGLES as usize);
        assert_eq!(mesh.vertices.len(), ((SIDE + 1) * (SIDE + 1)) as usize);

        // Truncate an otherwise identical large file. A previous successful
        // result must not masquerade as completion of this failed revision.
        let broken = scratch.0.join("truncated.stl");
        let bytes = std::fs::copy(&stl, &broken).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&broken)
            .unwrap()
            .set_len(bytes - 1)
            .unwrap();
        app.project.graph.node_mut(id).unwrap().script = broken.to_str().unwrap().to_owned();
        app.queue_compute();
        assert_pending(&status_frame(&mut app, &ctx, vec![]));
        assert!(app.result_trees().is_err());
        let failed = wait_for_current(&mut app, &ctx);
        assert!(text_position(&failed, "個の入力を確認").is_some());
        assert!(text_position(&failed, "更新済み").is_none());
        assert!(app.evaluation.as_ref().unwrap().outputs[&id].is_err());
        assert!(!app.evaluation.as_ref().unwrap().cancelled);
    }

    #[test]
    fn large_import_gated_evaluation_keeps_gui_live_and_observes_document_cancel() {
        let ctx = egui::Context::default();
        let (_scratch, mut app, id, _stl) = fixture(&ctx);

        // The real GUI submits to its normal mailbox. Substitute a gated
        // evaluator only for this fixture, so no assertion depends on how fast
        // the disk/CPU happens to be. The gate is inside real Evaluator::evaluate.
        let (sender, requests) = latest_channel::channel::<ComputeRequest>();
        let (results, receiver) = latest_channel::channel::<ComputeResult>();
        let latest = Arc::new(AtomicU64::new(0));
        app.worker = Worker {
            sender,
            receiver,
            latest: Arc::clone(&latest),
        };
        assert_pending(&status_frame(&mut app, &ctx, vec![]));
        let request = requests.try_recv().unwrap();
        let old_revision = request.revision;
        assert_eq!(request.graph.node(id).unwrap().kind, NodeKind::ImportMesh);

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let worker = std::thread::spawn(move || {
            let polls = AtomicUsize::new(0);
            let evaluation = Evaluator::default().evaluate(&request.graph, &|| {
                // The 10 MB file requires more than 64 read-chunk polls.
                if polls.fetch_add(1, Ordering::Relaxed) == 63 {
                    entered_tx.send(()).unwrap();
                    release_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(60))
                        .unwrap();
                }
                latest.load(Ordering::Relaxed) != old_revision
            });
            // Keep the result mailbox connected while evaluation is gated.
            drop(results);
            evaluation
        });
        entered_rx.recv_timeout(Duration::from_secs(60)).unwrap();

        let output = status_frame(&mut app, &ctx, vec![]);
        assert_pending(&output);
        let pos = text_position(&output, "診断").expect("diagnostic button must be visible");
        let _ = status_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let _ = status_frame(
                &mut app,
                &ctx,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(app.diagnostics_window.open);
        assert_eq!(app.in_flight, Some(old_revision));

        // Exercise an entire GUI update as well, not just a scheduler helper.
        let mut frame = eframe::Frame::_new_kittest();
        let output = ctx.run(input(vec![]), |ctx| {
            eframe::App::update(&mut app, ctx, &mut frame);
        });
        assert_pending(&output);
        assert!(app.diagnostics_window.open);

        // Existing document replacement is the cooperative cancellation
        // boundary. It must signal the active evaluator before it can resume.
        let _ = ctx.run(input(vec![]), |ctx| {
            app.perform(PendingAction::New, ctx);
        });
        assert_ne!(app.revision, old_revision);
        assert_eq!(app.worker.latest.load(Ordering::Relaxed), app.revision);
        assert!(app.in_flight.is_none());
        assert!(app.evaluation.is_none());
        assert!(app.pending_compute);
        assert!(app.project.graph.nodes.is_empty());
        release_tx.send(()).unwrap();
        let cancelled = worker.join().unwrap();
        assert!(cancelled.cancelled);
        assert!(!cancelled.outputs.contains_key(&id));
    }
}
