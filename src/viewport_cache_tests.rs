//! Render the actual application panel and viewport across evaluation revisions.
use super::*;
use nodes::model::{Mesh, Value};

#[cfg(test)]
#[path = "stock_preview_bench_tests.rs"]
mod stock_preview_bench_tests;

#[cfg(test)]
#[path = "result_refresh_tests.rs"]
mod result_refresh_tests;

struct PreviewTest {
    context: egui::Context,
    app: NodesApp,
    evaluator: Evaluator,
    results: LatestSender<ComputeResult>,
    _requests: LatestReceiver<ComputeRequest>,
    number: NodeId,
    subdivide: NodeId,
    output: NodeId,
}

impl PreviewTest {
    fn new(segments: usize) -> Self {
        let mut graph = Graph::default();
        let sphere = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
        graph
            .node_mut(sphere)
            .unwrap()
            .params
            .insert("segments".into(), segments as f64);
        graph
            .node_mut(sphere)
            .unwrap()
            .params
            .insert("rings".into(), (segments / 2) as f64);
        let subdivide = graph.add(NodeKind::MeshSubdivide, [280., 0.]).unwrap();
        graph.connect(sphere, subdivide, "mesh").unwrap();
        let output = graph.add(NodeKind::Output, [560., 0.]).unwrap();
        graph.connect(subdivide, output, "geometry").unwrap();
        let number = graph.add(NodeKind::Number, [0., 250.]).unwrap();
        let mut evaluator = Evaluator::default();
        let evaluation = evaluator.evaluate(&graph, &|| false);
        assert!(evaluation.outputs.values().all(Result::is_ok));

        let context = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(context.clone());
        // A screenshot argument only suppresses recovery-file loading. We call
        // right_panel, never App::update, so no screenshots or autosaves run.
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-preview-test.png")));
        let (sender, requests) = latest_channel::channel();
        let (results, receiver) = latest_channel::channel();
        // Feed actual completion mailboxes deterministically, without sleeps or
        // a competing evaluator thread during the viewport measurements.
        app.worker = Worker {
            sender,
            receiver,
            latest: Arc::new(AtomicU64::new(0)),
        };
        app.project = Project::new("preview cache", graph);
        app.edits = EditTracker::new(&app.project);
        app.evaluation = Some(evaluation);
        app.revision = 0;
        app.result_revision = 0;
        app.pending_compute = false;
        app.canvas.selected.clear();
        app.preview_mode = 0;
        app.studio.view_options = true; // Exercise the expanded controls in this fixture.
        let result = Self {
            context,
            app,
            evaluator,
            results,
            _requests: requests,
            number,
            subdivide,
            output,
        };
        // Sphere has 2*S*(R-1) triangles; midpoint subdivision makes four per face.
        assert_eq!(
            result.mesh().triangles.len(),
            8 * segments * (segments / 2 - 1)
        );
        result
    }

    fn mesh(&self) -> Arc<Mesh> {
        mesh_from(self.app.evaluation.as_ref().unwrap(), self.output)
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.frame_mod(egui::Modifiers::NONE, events)
    }

    fn frame_mod(
        &mut self,
        modifiers: egui::Modifiers,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        self.context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 800.),
                )),
                modifiers,
                events,
                ..Default::default()
            },
            |context| self.app.right_panel(context),
        )
    }

    fn begin_unrelated_edit(&mut self) {
        *self
            .app
            .project
            .graph
            .node_mut(self.number)
            .unwrap()
            .params
            .get_mut("value")
            .unwrap() += 1.;
        self.app.queue_compute();
        // The request has been accepted by a worker, but no result has arrived.
        self.app.in_flight = Some(self.app.revision);
        self.app.pending_compute = false;
        assert!(self.app.stale());
    }

    fn evaluate(&mut self) -> Evaluation {
        self.evaluator.evaluate(&self.app.project.graph, &|| false)
    }

    fn complete(&mut self, evaluation: Evaluation) {
        // The deterministic fixture stands in for submission of this snapshot.
        self.app.in_flight = Some(self.app.revision);
        self.results
            .send(ComputeResult {
                performance: Default::default(),
                revision: self.app.revision,
                diagnostics: nodes::diagnostics::diagnose(&self.app.project.graph, &evaluation),
                evaluation,
            })
            .unwrap_or_else(|_| panic!("completion mailbox closed"));
        self.app.compute_tick(&self.context);
        assert!(!self.app.stale());
        // This fixture publishes the same graph it passed to the worker.
        self.app.edits = EditTracker::new(&self.app.project);
    }
}

fn mesh_from(evaluation: &Evaluation, node: NodeId) -> Arc<Mesh> {
    let tree = evaluation.outputs[&node].as_ref().unwrap();
    let Some(Value::Mesh(mesh)) = tree.branches.values().flatten().next() else {
        panic!("expected a mesh output");
    };
    Arc::clone(mesh)
}

#[test]
fn pending_unrelated_edit_retains_the_actual_viewport_scene_and_diagnostics() {
    let mut test = PreviewTest::new(24);
    test.frame(vec![]);
    let before = test.app.viewport.test_cache_state();
    let original = test.mesh();
    assert!(before.has_bounds && before.triangles > 2_000);
    assert_eq!(before.work.completed_diagnostics, 1);

    test.begin_unrelated_edit();
    let completed = test.evaluate();
    assert_eq!(completed.computed, 1);
    assert!(Arc::ptr_eq(&original, &mesh_from(&completed, test.output)));
    assert!(
        test.app.result_trees().is_err(),
        "pending data must not become exportable"
    );
    // The F/menu fit path must preserve the same scene as normal rendering.
    test.app.fit_preview();
    assert_eq!(test.app.viewport.test_cache_state().work, before.work);
    let pending_output = test.frame(vec![]);
    let pending = test.app.viewport.test_cache_state();
    assert_eq!(
        pending.triangles, before.triangles,
        "pending is not a completed empty result"
    );
    assert_eq!(pending.work, before.work);
    assert!(
        !pending_output.shapes.iter().any(
            |shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text.contains("前回の形状"))
        ),
        "the adopted scene is rendered directly, not as a previous-scene fallback"
    );
    test.complete(completed);
    test.frame(vec![]);
    assert_eq!(test.app.viewport.test_cache_state().work, before.work);
    assert!(Arc::ptr_eq(&original, &test.mesh()));
    assert!(test.app.result_trees().is_ok());
}

#[test]
fn completed_empty_and_error_clear_previous_geometry_even_after_hidden_completion() {
    for error in [false, true] {
        for hidden in [false, true] {
            let mut test = PreviewTest::new(16);
            test.frame(vec![]);
            if error {
                test.app.project.graph.disconnect(test.subdivide, "mesh");
            } else {
                test.app.project.graph.node_mut(test.output).unwrap().off = true;
            }
            test.begin_unrelated_edit();
            let completed = test.evaluate();
            if error {
                assert!(completed.outputs[&test.output].is_err());
            } else {
                assert_eq!(
                    completed.outputs[&test.output]
                        .as_ref()
                        .unwrap()
                        .item_count(),
                    0
                );
            }
            test.complete(completed);
            if hidden {
                // No frame was drawn for this completed empty/error evaluation.
                // Reshowing while the next edit is pending must not resurrect it.
                test.begin_unrelated_edit();
            }
            test.frame(vec![]);
            let scene = test.app.viewport.test_cache_state();
            assert_eq!(scene.triangles, 0, "error={error}, hidden={hidden}");
            assert!(!scene.has_bounds);
            test.app.fit_preview();
            test.frame(vec![]);
            assert_eq!(test.app.viewport.test_cache_state().work, scene.work);
        }
    }
    // Completion is installed even when a temporarily tiny viewport cannot draw;
    // otherwise the caller's revision marker could certify an older scene.
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    let _ = test.context.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1., 1.),
            )),
            ..Default::default()
        },
        |context| {
            egui::CentralPanel::default().show(context, |ui| {
                test.app.viewport.show(ui, &[]);
            });
        },
    );
    assert!(!test.app.viewport.test_cache_state().has_bounds);
}

#[test]
fn pending_camera_controls_work_and_stale_worker_results_are_not_published() {
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    let before = test.app.viewport.test_cache_state();
    let original = test.mesh();
    test.begin_unrelated_edit();
    test.results
        .send(ComputeResult {
            performance: Default::default(),
            revision: test.app.revision.wrapping_sub(1),
            diagnostics: nodes::diagnostics::diagnose(
                &test.app.project.graph,
                &Evaluation::default(),
            ),
            evaluation: Evaluation::default(),
        })
        .unwrap_or_else(|_| panic!("completion mailbox closed"));
    test.app.compute_tick(&test.context);
    assert!(test.app.stale());
    assert!(Arc::ptr_eq(&original, &test.mesh()));
    test.frame(vec![
        egui::Event::PointerMoved(egui::pos2(800., 200.)),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., 40.),
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let pending = test.app.viewport.test_cache_state();
    assert_ne!(
        pending.camera, before.camera,
        "pending must not freeze camera controls"
    );
    assert_eq!(pending.triangles, before.triangles);
    assert_eq!(pending.selected_triangles, before.selected_triangles);
    assert_eq!(pending.work, before.work);
}

#[test]
fn viewport_ignores_old_pick_when_edit_precedes_compute_queue_in_same_frame() {
    for modified in [false, true] {
        let mut test = PreviewTest::new(16);
        test.app.canvas.select_only(test.number);
        let old_mesh = test.mesh();
        test.frame(vec![]);
        test.frame(vec![]);
        let point = test
            .app
            .viewport
            .test_pick_point()
            .expect("actual retained viewport hit");
        let rect = test.app.viewport.test_viewport_rect().unwrap();
        assert!(rect.contains(point));
        let click = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        test.frame(vec![egui::Event::PointerMoved(point), click(true)]);
        let ctx = test.context.clone();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 800.),
                )),
                events: vec![egui::Event::PointerMoved(point), click(false)],
                ..Default::default()
            },
            |ctx| {
                if modified {
                    // Stage a geometry edit at the same boundary used by the
                    // app: before the panel, with queueing still deferred.
                    let sphere = test
                        .app
                        .project
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.kind == NodeKind::Sphere)
                        .unwrap();
                    sphere.params.insert("segments".into(), 20.);
                    assert!(!same_calculation(
                        &test.app.edits.previous.graph,
                        &test.app.project.graph
                    ));
                    assert!(!test.app.stale());
                    assert_eq!(test.app.revision, test.app.result_revision);
                }
                test.app.right_panel(ctx);
            },
        );
        if modified {
            assert_eq!(
                test.app.canvas.selected,
                BTreeSet::from([test.number]),
                "staged viewport edit still accepted a pick from previous geometry"
            );
            assert!(
                Arc::ptr_eq(&old_mesh, &test.mesh()),
                "pending change must leave the adopted geometry in place"
            );
            assert!(test.app.viewport.test_cache_state().triangles > 0);
        } else {
            assert_eq!(
                test.app.canvas.selected,
                BTreeSet::from([test.output]),
                "control click selects the actual output"
            );
        }
    }
}

#[test]
fn pending_pick_cannot_select_from_the_adopted_scene_after_undo() {
    let mut test = PreviewTest::new(16);
    let before_add = test.app.project.clone();
    let original = test
        .app
        .project
        .graph
        .add(NodeKind::Sphere, [700., 0.])
        .unwrap();
    test.app.preview_mode = 1;
    test.app.canvas.select_only(original);
    test.app.history.checkpoint_owned(before_add);
    test.app.queue_compute();
    test.app.pending_compute = false;
    let evaluation = test.evaluate();
    test.complete(evaluation);
    test.frame(vec![]);

    // Positive control: a completed current preview still selects live nodes.
    test.app.preview_mode = 2;
    test.app.canvas.selected.clear();
    test.frame(vec![]);
    let current_point = test.app.viewport.test_pick_point().unwrap();
    for pressed in [true, false] {
        test.frame(vec![
            egui::Event::PointerMoved(current_point),
            egui::Event::PointerButton {
                pos: current_point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert!(!test.app.canvas.selected.is_empty());
    assert!(
        test.app
            .canvas
            .selected
            .iter()
            .all(|id| test.app.project.graph.node(*id).is_some())
    );
    test.app.preview_mode = 1;
    test.app.canvas.select_only(original);
    test.frame(vec![]);
    let previous_triangles = test.app.viewport.test_cache_state().triangles;
    assert!(previous_triangles > 0);

    test.app.undo(&test.context);
    let replacement = test
        .app
        .project
        .graph
        .add(NodeKind::Number, [700., 0.])
        .unwrap();
    assert_eq!(
        replacement, original,
        "Undo restores next_id as part of the graph"
    );
    test.app.queue_compute();
    test.app.pending_compute = false;
    assert!(test.app.stale());
    assert!(test.app.canvas.selected.is_empty());
    // The adopted scene stays visible during the pending undo. Clicking it must
    // not select any node while the current revision is still pending.
    test.app.preview_mode = 0;
    test.frame(vec![]);
    assert!(test.app.viewport.test_cache_state().triangles > 0);
    // Advance only the synthetic input clock, so this is a single click rather
    // than a double-click after the positive control. No wall-clock wait is needed.
    let later = test.context.input(|input| input.time) + 1.;
    let _ = test.context.run(
        egui::RawInput {
            time: Some(later),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000., 800.),
            )),
            ..Default::default()
        },
        |context| test.app.right_panel(context),
    );
    let point = test.app.viewport.test_pick_point().unwrap();
    for pressed in [true, false] {
        test.frame(vec![
            egui::Event::PointerMoved(point),
            egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert!(
        test.app.canvas.selected.is_empty(),
        "a pending adopted scene must not become pickable"
    );
}

#[test]
fn superseded_result_keeps_last_accepted_scene_unpickable_until_latest() {
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    let previous = test.mesh();
    let serial = test.app.evaluation_serial;
    test.app.queue_compute();
    test.app.in_flight = Some(1);
    test.app.pending_compute = false;
    let intermediate = test.evaluate();
    // A second edit arrives while revision 1 is still running. Its result must
    // not replace the last accepted scene or expose stale picking.
    test.app.queue_compute();
    assert!(test.app.stale());
    test.results
        .send(ComputeResult {
            performance: Default::default(),
            revision: 1,
            diagnostics: nodes::diagnostics::diagnose(&test.app.project.graph, &intermediate),
            evaluation: intermediate,
        })
        .unwrap_or_else(|_| panic!("completion mailbox closed"));
    test.app.compute_tick(&test.context);
    assert_eq!(test.app.result_revision, 0);
    assert_eq!(test.app.evaluation_serial, serial);
    assert!(Arc::ptr_eq(&previous, &test.mesh()));
    assert!(test.app.stale(), "revision 2 is still pending");
    assert!(
        test.app.previews().is_some_and(|items| !items.is_empty()),
        "the last accepted geometry must remain renderable"
    );

    test.app.preview_mode = 2;
    test.app.canvas.selected.clear();
    test.frame(vec![]);
    assert_eq!(test.app.preview_revision, Some(0));
    assert!(test.app.viewport.test_cache_state().triangles > 0);
    let point = test.app.viewport.test_pick_point().unwrap();
    for pressed in [true, false] {
        test.frame(vec![
            egui::Event::PointerMoved(point),
            egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert!(
        test.app.canvas.selected.is_empty(),
        "a retained stale preview must not become pickable"
    );
}

#[test]
fn document_switch_cancels_in_flight_and_ignores_the_previous_result() {
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    let previous = test.evaluate();
    let diagnostics = nodes::diagnostics::diagnose(&test.app.project.graph, &previous);
    test.app.in_flight = Some(test.app.revision);
    test.app.perform(PendingAction::New, &test.context);
    assert_eq!(test.app.in_flight, None);
    assert!(test.app.evaluation.is_none());
    assert!(test.app.previews().is_none());

    test.results
        .send(ComputeResult {
            performance: Default::default(),
            revision: 0,
            diagnostics,
            evaluation: previous,
        })
        .unwrap_or_else(|_| panic!("completion mailbox closed"));
    test.app.compute_tick(&test.context);
    assert!(
        test.app.evaluation.is_none(),
        "a previous document's result must not leak into the new one"
    );
    assert!(test.app.previews().is_none());
    assert!(test.app.stale());
}

#[test]
fn box_selection_applies_contains_add_subtract_and_stale_gate() {
    fn drag(
        test: &mut PreviewTest,
        modifiers: egui::Modifiers,
        start: egui::Pos2,
        end: egui::Pos2,
    ) {
        test.frame_mod(modifiers, vec![egui::Event::PointerMoved(start)]);
        test.frame_mod(
            modifiers,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            }],
        );
        test.frame_mod(modifiers, vec![egui::Event::PointerMoved(end)]);
        test.frame_mod(
            modifiers,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            }],
        );
    }

    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    let output = test.output;
    let subdivide = test.subdivide;
    let bounds = test
        .app
        .viewport
        .test_node_screen_rect(output)
        .unwrap_or_else(|| panic!("output geometry is not projected"));
    let viewport = test
        .app
        .viewport
        .test_viewport_rect()
        .unwrap_or_else(|| panic!("viewport rect is missing"));
    let pad = 14.0;
    let start = egui::pos2(
        (bounds.min.x - pad).max(viewport.min.x + 2.0),
        (bounds.min.y - pad).max(viewport.min.y + 2.0),
    );
    let end = egui::pos2(
        (bounds.max.x + pad).min(viewport.max.x - 2.0),
        (bounds.max.y + pad).min(viewport.max.y - 2.0),
    );
    assert!(start.x < end.x && start.y < end.y);
    let alt = egui::Modifiers {
        alt: true,
        ..Default::default()
    };
    let shift = egui::Modifiers {
        alt: true,
        shift: true,
        ..Default::default()
    };
    let ctrl = egui::Modifiers {
        alt: true,
        ctrl: true,
        command: true,
        ..Default::default()
    };

    test.app.canvas.selected.clear();
    drag(&mut test, alt, start, end);
    assert_eq!(test.app.canvas.selected, BTreeSet::from([output]));

    test.app.canvas.select_only(subdivide);
    drag(&mut test, shift, start, end);
    assert_eq!(
        test.app.canvas.selected,
        BTreeSet::from([subdivide, output])
    );

    drag(&mut test, ctrl, start, end);
    assert_eq!(test.app.canvas.selected, BTreeSet::from([subdivide]));

    drag(&mut test, alt, start, end);
    assert_eq!(test.app.canvas.selected, BTreeSet::from([output]));

    // The adopted scene stays visible while a newer revision is pending, but
    // it must not become a box-selection source.
    test.begin_unrelated_edit();
    test.frame(vec![]);
    let adopted = test.app.canvas.selected.clone();
    drag(&mut test, alt, start, end);
    assert_eq!(
        test.app.canvas.selected, adopted,
        "a stale scene must not box-select"
    );
}

fn display_label_pos(frame: &egui::FullOutput, label: &str) -> egui::Pos2 {
    frame
        .shapes
        .iter()
        .find_map(|shape| {
            if let egui::Shape::Text(text) = &shape.shape
                && text.galley.job.text == label
            {
                let pos = text.pos + text.galley.size() * 0.5;
                return shape.clip_rect.contains(pos).then_some(pos);
            }
            None
        })
        .unwrap_or_else(|| panic!("missing visible display label: {label}"))
}

fn click_display_choice(test: &mut PreviewTest, label: &str) {
    let frame = test.frame(vec![]);
    let pos = display_label_pos(&frame, label);
    assert!(
        !test
            .app
            .viewport
            .test_viewport_rect()
            .unwrap()
            .contains(pos)
    );
    test.frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        test.frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
}

#[test]
fn preview_display_controls_preserve_selection_and_scene() {
    for (count, accurate_depth) in [(0, true), (1, false), (2, true)] {
        let mut test = PreviewTest::new(16);
        test.app.show_inspector = false;
        test.app.viewport.accurate_depth = accurate_depth;
        let selection = match count {
            0 => BTreeSet::new(),
            1 => BTreeSet::from([test.output]),
            _ => BTreeSet::from([test.subdivide, test.output]),
        };
        test.app.canvas.selected = selection.clone();
        let filter = if count == 0 { 0 } else { 1 };
        test.app.preview_mode = filter;
        test.frame(vec![]);
        let initial = test.frame(vec![]);
        display_label_pos(&initial, "現在：シェード");
        let before = test.app.viewport.test_cache_state();
        let mesh = test.mesh();
        let revision = test.app.revision;
        let result_revision = test.app.result_revision;
        let serial = test.app.evaluation_serial;
        assert!(before.has_bounds && before.triangles > 0);

        for (label, wireframe, current) in [
            ("ワイヤー", true, "現在：ワイヤー"),
            ("シェード", false, "現在：シェード"),
            ("シェード", false, "現在：シェード"),
        ] {
            click_display_choice(&mut test, label);
            let frame = test.frame(vec![]);
            display_label_pos(&frame, current);
            assert_eq!(test.app.viewport.wireframe, wireframe);
            assert_eq!(test.app.viewport.accurate_depth, accurate_depth);
            assert_eq!(test.app.preview_mode, filter);
            assert_eq!(test.app.canvas.selected, selection);
            assert_eq!(test.app.revision, revision);
            assert_eq!(test.app.result_revision, result_revision);
            assert_eq!(test.app.evaluation_serial, serial);
            assert!(!test.app.pending_compute);
            assert!(Arc::ptr_eq(&mesh, &test.mesh()));
            let after = test.app.viewport.test_cache_state();
            assert_eq!(after.work, before.work);
            assert_eq!(after.triangles, before.triangles);
            assert_eq!(after.selected_triangles, before.selected_triangles);
            assert_eq!(after.camera, before.camera);
            assert!(test.app.viewport.test_pick_point().is_some());
        }
    }
}

#[test]
fn preview_display_controls_follow_existing_command_during_pending_evaluation() {
    let mut test = PreviewTest::new(16);
    test.app.show_inspector = false;
    test.app.preview_mode = 1;
    test.app.canvas.select_only(test.output);
    test.frame(vec![]);
    test.begin_unrelated_edit();
    test.frame(vec![]);
    let selection = test.app.canvas.selected.clone();
    let before = test.app.viewport.test_cache_state();
    let revision = test.app.revision;
    let result_revision = test.app.result_revision;
    test.app
        .execute_command(CommandAction::ToggleWireframe, &test.context);
    let frame = test.frame(vec![]);
    display_label_pos(&frame, "現在：ワイヤー");
    assert!(test.app.viewport.wireframe);

    click_display_choice(&mut test, "シェード");
    let frame = test.frame(vec![]);
    display_label_pos(&frame, "現在：シェード");
    assert!(!test.app.viewport.wireframe);
    assert!(test.app.stale());
    assert_eq!(test.app.canvas.selected, selection);
    assert_eq!(test.app.revision, revision);
    assert_eq!(test.app.result_revision, result_revision);
    assert!(!test.app.pending_compute);
    let after = test.app.viewport.test_cache_state();
    assert_eq!(after.work, before.work);
    assert_eq!(after.triangles, before.triangles);
    assert_eq!(after.selected_triangles, before.selected_triangles);
    assert_eq!(after.camera, before.camera);
}

/// cargo test --locked --bin NODES benchmark_pending_preview -- --ignored --nocapture --test-threads=1
#[test]
#[ignore = "manual measurement of actual app/viewport pending and completion frames"]
fn benchmark_pending_preview() {
    for segments in [24, 192] {
        let mut test = PreviewTest::new(segments);
        test.frame(vec![]);
        test.frame(vec![]); // Fonts, layout and the first projection are warm.
        let mesh = test.mesh();
        let before = test.app.viewport.test_cache_state().work;
        let mut pending_ms = Vec::new();
        let mut completed_ms = Vec::new();
        let mut retained = Vec::new();
        for _ in 0..7 {
            test.begin_unrelated_edit();
            let result = test.evaluate();
            assert_eq!(result.computed, 1);
            assert!(Arc::ptr_eq(&mesh, &mesh_from(&result, test.output)));
            let start = Instant::now();
            test.frame(vec![]);
            pending_ms.push(start.elapsed().as_secs_f64() * 1e3);
            retained.push(test.app.viewport.test_cache_state().triangles == mesh.triangles.len());
            test.complete(result);
            let start = Instant::now();
            test.frame(vec![]);
            completed_ms.push(start.elapsed().as_secs_f64() * 1e3);
        }
        let mut p = pending_ms.clone();
        let mut c = completed_ms.clone();
        p.sort_by(f64::total_cmp);
        c.sort_by(f64::total_cmp);
        println!(
            "{}",
            serde_json::json!({
                "scenario": "sphere_midpoint_subdivision_and_unconnected_number",
                "segments": segments,
                "vertices": mesh.vertices.len(),
                "triangles": mesh.triangles.len(),
                "cycles": 7,
                "screen_points": [1000, 800],
                "mode": "completed_outputs",
                "accurate_depth": test.app.viewport.accurate_depth,
                "mesh_arc_identity_verified": true,
                "work_before": before,
                "work_after": test.app.viewport.test_cache_state().work,
                "retained_pending_scene": retained,
                "pending_ms": pending_ms,
                "completed_ms": completed_ms,
                "pending_median_ms": p[3],
                "completed_median_ms": c[3],
                "timed": "egui Context::run -> actual NodesApp::right_panel -> Viewport::show, excluding evaluation and mailbox delivery"
            })
        );
    }
}

/// The actual 3D preview header must drive the same display-only Ctrl+Q action.
/// Run with: cargo test --locked --bin NODES node_preview_toggle
fn click_node_preview_header(test: &mut PreviewTest, label: &str) {
    fn label_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| label_center(shape, label)),
            _ => None,
        }
    }
    let output = test.frame(vec![]);
    let point = output
        .shapes
        .iter()
        .find_map(|shape| label_center(&shape.shape, label))
        .unwrap_or_else(|| panic!("preview header button {label:?} was not painted"));
    test.frame(vec![egui::Event::PointerMoved(point)]);
    for pressed in [true, false] {
        test.frame(vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
}

#[test]
fn node_preview_toggle_mixed_selection_reuses_completed_evaluation() {
    let mut test = PreviewTest::new(16);
    let sphere = test
        .app
        .project
        .graph
        .nodes
        .iter()
        .find(|node| node.kind == NodeKind::Sphere)
        .unwrap()
        .id;
    let output = test.output;
    for node in &mut test.app.project.graph.nodes {
        node.preview = false;
    }
    test.app.project.graph.node_mut(output).unwrap().preview = true;
    test.app.canvas.selected = BTreeSet::from([sphere, output]);
    test.app.preview_mode = 2;
    let selection = test.app.canvas.selected.clone();
    let revision = test.app.revision;
    let result_revision = test.app.result_revision;
    let serial = test.app.evaluation_serial;
    let original_mesh = test.mesh();
    let output_count = test.app.evaluation.as_ref().unwrap().outputs.len();

    let initial = test.app.previews().unwrap();
    assert_eq!(
        initial.iter().map(|item| item.node_id).collect::<Vec<_>>(),
        vec![output],
    );
    click_node_preview_header(&mut test, "選択を表示");
    assert!(test.app.project.graph.node(sphere).unwrap().preview);
    assert!(test.app.project.graph.node(output).unwrap().preview);
    let showing = test.app.previews().unwrap();
    assert_eq!(
        showing
            .iter()
            .map(|item| item.node_id)
            .collect::<BTreeSet<_>>(),
        selection,
    );
    assert!(showing.iter().all(|item| item.selected));
    test.frame(vec![]);
    assert!(test.app.viewport.test_cache_state().triangles > 0);

    click_node_preview_header(&mut test, "選択を隠す");
    assert!(!test.app.project.graph.node(sphere).unwrap().preview);
    assert!(!test.app.project.graph.node(output).unwrap().preview);
    assert!(test.app.previews().unwrap().is_empty());
    test.frame(vec![]);
    assert_eq!(test.app.viewport.test_cache_state().triangles, 0);

    // A third toggle of a single member must not change its unselected peer.
    test.app.canvas.select_only(sphere);
    test.app.toggle_preview_selected();
    assert!(test.app.project.graph.node(sphere).unwrap().preview);
    assert!(!test.app.project.graph.node(output).unwrap().preview);
    assert_eq!(test.app.previews().unwrap().len(), 1);

    assert_eq!(test.app.revision, revision);
    assert_eq!(test.app.result_revision, result_revision);
    assert_eq!(test.app.evaluation_serial, serial);
    assert_eq!(
        test.app.evaluation.as_ref().unwrap().outputs.len(),
        output_count
    );
    assert!(Arc::ptr_eq(&original_mesh, &test.mesh()));
    assert!(!test.app.pending_compute);
    assert!(!test.app.dirty);
    assert!(!test.app.history.can_undo());
    assert!(test.app.result_trees().is_ok());
}

#[test]
fn node_preview_toggle_multiple_output_nodes_keep_results_and_mode_contracts() {
    let mut test = PreviewTest::new(16);
    let other_output = test
        .app
        .project
        .graph
        .add(NodeKind::Output, [560., 230.])
        .unwrap();
    test.app
        .project
        .graph
        .connect(test.subdivide, other_output, "geometry")
        .unwrap();
    // Adopt a real evaluator result for the changed graph, rather than
    // fabricating a per-node output or changing the evaluation implementation.
    test.begin_unrelated_edit();
    let evaluation = test.evaluate();
    assert!(evaluation.outputs[&other_output].is_ok());
    test.complete(evaluation);

    for node in &mut test.app.project.graph.nodes {
        node.preview = false;
    }
    test.app
        .project
        .graph
        .node_mut(test.output)
        .unwrap()
        .preview = true;
    test.app
        .project
        .graph
        .node_mut(other_output)
        .unwrap()
        .preview = true;
    test.app.canvas.select_only(test.output);
    test.app.preview_mode = 2;
    let output_a = test.output;
    let serial = test.app.evaluation_serial;
    let revision = test.app.revision;
    let first_mesh = test.mesh();
    let second_mesh = mesh_from(test.app.evaluation.as_ref().unwrap(), other_output);
    assert!(Arc::ptr_eq(&first_mesh, &second_mesh));
    assert_eq!(test.app.previews().unwrap().len(), 2);

    test.app.toggle_preview_selected();
    assert!(!test.app.project.graph.node(output_a).unwrap().preview);
    assert!(test.app.project.graph.node(other_output).unwrap().preview);
    let visible = test.app.previews().unwrap();
    assert_eq!(
        visible.iter().map(|item| item.node_id).collect::<Vec<_>>(),
        vec![other_output],
    );
    test.frame(vec![]);
    assert!(test.app.viewport.test_cache_state().triangles > 0);

    // These are explicit inspection modes: selected ignores the eye flag,
    // and completed output shows all Output nodes irrespective of it.
    test.app.preview_mode = 1;
    assert_eq!(test.app.previews().unwrap()[0].node_id, output_a);
    test.app.preview_mode = 0;
    let complete = test.app.previews().unwrap();
    assert_eq!(
        complete
            .iter()
            .map(|item| item.node_id)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([output_a, other_output]),
    );

    test.app.preview_mode = 2;
    test.app.canvas.select_only(other_output);
    test.app.toggle_preview_selected();
    assert!(test.app.previews().unwrap().is_empty());
    test.frame(vec![]);
    assert_eq!(test.app.viewport.test_cache_state().triangles, 0);

    assert_eq!(test.app.revision, revision);
    assert_eq!(test.app.evaluation_serial, serial);
    assert!(Arc::ptr_eq(&first_mesh, &test.mesh()));
    assert!(Arc::ptr_eq(
        &second_mesh,
        &mesh_from(test.app.evaluation.as_ref().unwrap(), other_output),
    ));
    assert!(!test.app.stale());
    assert!(test.app.result_trees().is_ok());
}
#[test]
fn node_preview_toggle_history_tracks_presentation_without_recalculation() {
    let mut test = PreviewTest::new(12);
    let output = test.output;
    test.app.canvas.select_only(output);
    test.app.preview_mode = 2;
    let before = test.app.project.clone();
    let mesh = test.mesh();
    let serial = test.app.evaluation_serial;
    let revision = test.app.revision;
    let mut tracker = EditTracker::new(&test.app.project);
    let mut history = History::default();

    tracker.begin(&test.app.project, false);
    test.app.toggle_preview_selected();
    assert_ne!(
        test.app.project.graph.node(output).unwrap().preview,
        before.graph.node(output).unwrap().preview
    );
    assert_eq!(
        tracker.finish(&test.app.project, false, false, &mut history),
        (true, false),
        "preview is a persisted undoable edit, not an evaluation input",
    );
    assert!(history.can_undo());
    assert!(!test.app.stale());
    assert_eq!(test.app.revision, revision);
    assert_eq!(test.app.evaluation_serial, serial);
    assert!(Arc::ptr_eq(&mesh, &test.mesh()));

    assert!(history.undo(&mut test.app.project));
    assert_eq!(test.app.project, before);
    assert!(!history.can_undo());
    assert!(history.can_redo());
    assert!(history.redo(&mut test.app.project));
    assert_ne!(test.app.project, before);
    assert_eq!(test.app.revision, revision);
    assert_eq!(test.app.evaluation_serial, serial);
    assert!(Arc::ptr_eq(&mesh, &test.mesh()));
}

#[test]
fn viewport_display_mode_header_and_command_preserve_selection() {
    fn visible_label(output: &egui::FullOutput, caption: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, clip: egui::Rect, caption: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == caption => {
                    let pos = text.visual_bounding_rect().center();
                    clip.contains(pos).then_some(pos)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, clip, caption)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, shape.clip_rect, caption))
    }

    fn assert_mode(output: &egui::FullOutput, wireframe: bool) {
        let (current, other) = if wireframe {
            ("現在: ワイヤー（面＋辺）", "現在: シェーディング")
        } else {
            ("現在: シェーディング", "現在: ワイヤー（面＋辺）")
        };
        assert!(visible_label(output, current).is_some(), "{current}");
        assert!(visible_label(output, other).is_none(), "{other}");
    }

    fn click_toggle(test: &mut PreviewTest) -> egui::FullOutput {
        test.frame(vec![]);
        let output = test.frame(vec![]);
        let pos = visible_label(&output, "表示切替").expect("display control must be visible");
        test.frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            test.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        test.frame(vec![])
    }

    let mut test = PreviewTest::new(16);
    test.app.show_inspector = false;
    test.app.viewport.wireframe = false;
    let graph = test.app.project.graph.clone();
    let mesh = test.mesh();
    let output = test.output;
    let subdivide = test.subdivide;
    for selection in [
        BTreeSet::new(),
        BTreeSet::from([output]),
        BTreeSet::from([output, subdivide]),
    ] {
        test.app.canvas.selected = selection.clone();
        // In selected-only mode, a switch must not change the preview filter
        // or the geometry highlighted for the actual selected outputs.
        let filter = if selection.is_empty() { 0 } else { 1 };
        test.app.preview_mode = filter;
        test.frame(vec![]);
        let frame = test.frame(vec![]);
        assert_mode(&frame, false);
        let before = test.app.viewport.test_cache_state();
        assert!(before.triangles > 0);
        // The final shape keeps its own colour until its node is selected.
        assert_eq!(before.selected_triangles > 0, !selection.is_empty());
        let revision = test.app.revision;
        let serial = test.app.evaluation_serial;
        let pending = test.app.pending_compute;
        let dirty = test.app.dirty;
        let undo = test.app.history.can_undo();
        let depth = test.app.viewport.accurate_depth;

        let transitions = [(true, false), (false, false), (true, true), (false, true)];
        for (wireframe, via_command) in transitions {
            let frame = if via_command {
                test.app
                    .execute_command(CommandAction::ToggleWireframe, &test.context);
                test.frame(vec![])
            } else {
                click_toggle(&mut test)
            };
            assert_eq!(test.app.viewport.wireframe, wireframe);
            assert_mode(&frame, wireframe);
            assert_eq!(test.app.canvas.selected, selection);
            assert_eq!(test.app.preview_mode, filter);
            assert_eq!(test.app.viewport.accurate_depth, depth);
            assert_eq!(test.app.project.graph, graph);
            assert_eq!(test.app.revision, revision);
            assert_eq!(test.app.evaluation_serial, serial);
            assert_eq!(test.app.pending_compute, pending);
            assert_eq!(test.app.dirty, dirty);
            assert_eq!(test.app.history.can_undo(), undo);
            assert!(Arc::ptr_eq(&mesh, &test.mesh()));
            let after = test.app.viewport.test_cache_state();
            assert_eq!(after.triangles, before.triangles);
            assert_eq!(after.selected_triangles, before.selected_triangles);
            assert_eq!(after.work, before.work);
        }
    }
}
