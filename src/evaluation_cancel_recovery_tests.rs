//! Desktop cancellation boundary: real app methods, real graph evaluation and
//! explicitly ordered completion delivery. No production scheduler changes.
use super::*;
use nodes::model::Value;

fn app(ctx: &egui::Context) -> NodesApp {
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    NodesApp::new(&cc, None, Some(PathBuf::from("unused-cancel-test.png")))
}

fn number(graph: &mut Graph, value: f64) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    set_number(graph, id, value);
    id
}

fn set_number(graph: &mut Graph, id: NodeId, value: f64) {
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), value);
}

fn assert_number(app: &NodesApp, id: NodeId, expected: f64) {
    let tree = app.evaluation.as_ref().unwrap().outputs[&id]
        .as_ref()
        .unwrap();
    assert!(matches!(
        tree.branches.values().flatten().next(),
        Some(Value::Number(actual)) if *actual == expected
    ));
}

fn ready_to_submit(app: &mut NodesApp) {
    // Advance only the existing debounce gate; no sleeping or wall-clock race.
    app.last_submit = Instant::now() - Duration::from_secs(1);
}

fn completion(request: &ComputeRequest, evaluator: &mut Evaluator) -> ComputeResult {
    let evaluation = evaluator.evaluate(&request.graph, &|| false);
    assert!(!evaluation.cancelled);
    let diagnostics = diagnostics::diagnose(&request.graph, &evaluation);
    ComputeResult {
        import_warnings: Default::default(),
        revision: request.revision,
        evaluation,
        diagnostics,
    }
}

fn deliver(sender: &LatestSender<ComputeResult>, result: ComputeResult) {
    sender
        .send(result)
        .unwrap_or_else(|_| panic!("completion mailbox closed"));
}

#[test]
fn replaced_document_recovers_through_pending_edit_and_late_results() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let (sender, requests) = latest_channel::channel();
    let (results, receiver) = latest_channel::channel();
    app.worker = Worker {
        sender,
        receiver,
        latest: Arc::new(AtomicU64::new(0)),
    };
    let mut evaluator = Evaluator::default();

    let mut old_graph = Graph::default();
    let old_id = number(&mut old_graph, 11.);
    app.project = Project::new("cancelled document", old_graph);
    app.compute_tick(&ctx);
    let old = requests.try_recv().expect("old snapshot submitted");
    assert_eq!(app.in_flight, Some(old.revision));
    let late = completion(&old, &mut evaluator);

    // Simulate a result already computed but not yet delivered when the user
    // replaces the document. This is the race after the worker's final check.
    app.perform(PendingAction::New, &ctx);
    assert!(app.evaluation.is_none());
    assert!(app.diagnostics.is_none());
    assert!(app.in_flight.is_none());
    assert_ne!(app.worker.latest.load(Ordering::Relaxed), old.revision);
    assert!(app.pending_compute);

    let id = number(&mut app.project.graph, 41.);
    assert_eq!(id, old_id, "independent documents reuse node IDs");
    let extra = number(&mut app.project.graph, 100.);
    app.queue_compute();
    ready_to_submit(&mut app);
    app.compute_tick(&ctx);
    let first = requests.try_recv().expect("replacement submitted");
    assert_eq!(app.in_flight, Some(first.revision));
    assert_eq!(app.worker.latest.load(Ordering::Relaxed), first.revision);

    let serial = app.evaluation_serial;
    deliver(&results, late);
    app.compute_tick(&ctx);
    assert_eq!(app.in_flight, Some(first.revision));
    assert_eq!(app.evaluation_serial, serial);
    assert!(app.evaluation.is_none());
    assert!(app.diagnostics.is_none());
    assert!(!interactions_are_current(app.stale()));

    // Non-result UI commands and graph edits remain possible. A normal edit
    // coalesces; it does not cancel the replacement document's active snapshot.
    let inspector_before = app.show_inspector;
    app.execute_command(CommandAction::ToggleInspector, &ctx);
    assert_ne!(app.show_inspector, inspector_before);
    set_number(&mut app.project.graph, id, 42.);
    app.queue_compute();
    assert_eq!(app.worker.latest.load(Ordering::Relaxed), first.revision);
    assert!(app.pending_compute);
    ready_to_submit(&mut app);
    app.compute_tick(&ctx);
    assert!(matches!(
        requests.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));

    // Only the current revision may publish: the superseded replacement
    // snapshot releases its slot without replacing the (empty) preview.
    let serial = app.evaluation_serial;
    deliver(&results, completion(&first, &mut evaluator));
    app.compute_tick(&ctx);
    assert_eq!(app.evaluation_serial, serial);
    assert!(app.evaluation.is_none());
    assert!(app.diagnostics.is_none());
    assert!(app.stale());
    assert!(!interactions_are_current(app.stale()));
    let latest = requests.try_recv().expect("coalesced edit submitted");
    assert_eq!(app.in_flight, Some(latest.revision));
    assert_eq!(latest.revision, app.revision);

    // A late result from the cancelled document must not publish either.
    let serial = app.evaluation_serial;
    deliver(&results, completion(&old, &mut evaluator));
    app.compute_tick(&ctx);
    assert_eq!(app.evaluation_serial, serial);
    assert_eq!(app.in_flight, Some(latest.revision));
    assert!(app.evaluation.is_none());

    let fresh = completion(&latest, &mut evaluator);
    // Compare actual reused-evaluator outputs with a clean evaluator.
    let oracle = Evaluator::default().evaluate(&latest.graph, &|| false);
    assert_eq!(fresh.evaluation.outputs, oracle.outputs);
    deliver(&results, fresh);
    app.compute_tick(&ctx);
    assert!(!app.stale());
    assert!(!app.worker_failed);
    assert!(interactions_are_current(app.stale()));
    assert!(app.in_flight.is_none());
    assert!(!app.pending_compute);
    assert_number(&app, id, 42.);
    assert_number(&app, extra, 100.);
    let report = &app.diagnostics.as_ref().unwrap().summary;
    assert_eq!(report.node_count, 2);
    assert!(report.complete);
    assert!(!report.cancelled);

    let serial = app.evaluation_serial;
    for obsolete in [&old, &first] {
        deliver(&results, completion(obsolete, &mut evaluator));
        app.compute_tick(&ctx);
        assert_eq!(app.evaluation_serial, serial);
        assert_eq!(app.result_revision, latest.revision);
        assert!(!app.stale());
        assert_number(&app, id, 42.);
        assert_eq!(app.diagnostics.as_ref().unwrap().summary.node_count, 2);
    }
}

#[test]
fn real_worker_accepts_a_new_document_after_invalidation() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let mut graph = Graph::default();
    let old_id = number(&mut graph, 11.);
    graph.add(NodeKind::Vase, [100., 0.]).unwrap();
    app.project = Project::new("obsolete worker input", graph);
    app.compute_tick(&ctx);
    let obsolete = app.in_flight.expect("old request submitted");

    // No timing claim: the old request may be queued, running, or already
    // completed. In all cases the real worker must settle the replacement.
    app.perform(PendingAction::New, &ctx);
    let id = number(&mut app.project.graph, 99.);
    assert_eq!(id, old_id);
    app.queue_compute();
    assert_ne!(app.worker.latest.load(Ordering::Relaxed), obsolete);
    ready_to_submit(&mut app);

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        app.compute_tick(&ctx);
        assert!(!app.worker_failed);
        if !app.stale() {
            break;
        }
        assert!(Instant::now() < deadline, "replacement did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.result_revision, app.revision);
    assert!(app.in_flight.is_none());
    assert!(!app.pending_compute);
    assert!(interactions_are_current(app.stale()));
    assert_number(&app, id, 99.);
    let report = &app.diagnostics.as_ref().unwrap().summary;
    assert_eq!(report.node_count, 1);
    assert!(report.complete);
    assert!(!report.cancelled);
}
