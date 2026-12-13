//! Scheduling and latest-only publication rules for desktop previews.
use super::*;

#[test]
fn only_the_current_outstanding_revision_is_adoptable() {
    for revision in [0, 2, 3, 4, 6, u64::MAX] {
        assert!(!adoptable_result(5, revision, true));
        assert!(!adoptable_result(5, revision, false));
    }
    assert!(adoptable_result(5, 5, true));
    assert!(!adoptable_result(5, 5, false));
    // Startup does not rely on the last-result u64::MAX sentinel.
    assert!(adoptable_result(0, 0, true));
    assert!(!adoptable_result(1, 0, true));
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
    assert!(!adoptable_result(7, 6, false));
    // Even the replacement's own superseded request cannot publish.
    assert!(!adoptable_result(7, 6, true));
    assert!(adoptable_result(7, 7, true));
}

/// Drive the production result mailbox and tick with explicitly ordered
/// completions. Real graph results are computed from the submitted snapshots;
/// no sleeps or assumptions about worker/OS timing are involved.
#[test]
fn superseded_completions_never_publish_during_continuous_edits() {
    use nodes::model::Value;

    fn set_number(graph: &mut Graph, id: NodeId, value: f64) {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), value);
    }

    fn deliver(
        sender: &LatestSender<ComputeResult>,
        request: &ComputeRequest,
        evaluator: &mut Evaluator,
    ) {
        let evaluation = evaluator.evaluate(&request.graph, &|| false);
        assert!(!evaluation.cancelled);
        let diagnostics = diagnostics::diagnose(&request.graph, &evaluation);
        sender
            .send(ComputeResult {
                import_warnings: Default::default(),
                revision: request.revision,
                evaluation,
                diagnostics,
            })
            .unwrap_or_else(|_| panic!("completion mailbox closed"));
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

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-latest-test.png")));
    let (sender, requests) = latest_channel::channel();
    let (results, receiver) = latest_channel::channel();
    app.worker = Worker {
        sender,
        receiver,
        latest: Arc::new(AtomicU64::new(0)),
    };
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    set_number(&mut graph, id, 10.);
    app.project = Project::new("latest publication", graph);
    let mut evaluator = Evaluator::default();

    app.compute_tick(&ctx);
    let first = requests.try_recv().expect("first request");
    assert_eq!(app.in_flight, Some(first.revision));
    set_number(&mut app.project.graph, id, 20.);
    app.queue_compute();
    let initial_serial = app.evaluation_serial;
    app.last_submit = Instant::now() - Duration::from_secs(1);
    deliver(&results, &first, &mut evaluator);
    app.compute_tick(&ctx);
    assert!(app.evaluation.is_none());
    assert!(app.diagnostics.is_none());
    assert_eq!(app.evaluation_serial, initial_serial);
    assert!(app.stale());
    let accepted = requests.try_recv().expect("coalesced first edit");
    assert_eq!(accepted.revision, app.revision);
    assert_eq!(app.in_flight, Some(accepted.revision));

    // A late duplicate of the old request cannot release the new request.
    deliver(&results, &first, &mut evaluator);
    app.compute_tick(&ctx);
    assert_eq!(app.in_flight, Some(accepted.revision));
    assert!(app.evaluation.is_none());
    deliver(&results, &accepted, &mut evaluator);
    app.compute_tick(&ctx);
    assert_number(&app, id, 20.);
    assert!(!app.stale());
    assert!(app.in_flight.is_none());
    assert_eq!(app.evaluation_serial, initial_serial.wrapping_add(1));
    let serial = app.evaluation_serial;
    let revision = app.result_revision;

    // Multiple edits while an evaluation is in flight must leave the last
    // accepted output, diagnostics and preview-cache serial untouched.
    set_number(&mut app.project.graph, id, 30.);
    app.queue_compute();
    app.last_submit = Instant::now() - Duration::from_secs(1);
    app.compute_tick(&ctx);
    let obsolete = requests.try_recv().expect("third snapshot");
    for value in [40., 50.] {
        set_number(&mut app.project.graph, id, value);
        app.queue_compute();
    }
    let extra = app.project.graph.add(NodeKind::Number, [0., 80.]).unwrap();
    set_number(&mut app.project.graph, extra, 99.);
    app.queue_compute();
    assert_eq!(app.worker.latest.load(Ordering::Relaxed), obsolete.revision);
    app.last_submit = Instant::now() - Duration::from_secs(1);
    deliver(&results, &obsolete, &mut evaluator);
    app.compute_tick(&ctx);
    assert_eq!(app.result_revision, revision);
    assert_eq!(app.evaluation_serial, serial);
    assert_number(&app, id, 20.);
    assert_eq!(app.diagnostics.as_ref().unwrap().summary.node_count, 1);
    assert!(app.stale());
    assert!(!interactions_are_current(app.stale()));

    let latest = requests.try_recv().expect("latest coalesced snapshot");
    assert_eq!(latest.revision, app.revision);
    assert_eq!(app.in_flight, Some(latest.revision));
    deliver(&results, &obsolete, &mut evaluator);
    app.compute_tick(&ctx);
    assert_eq!(app.in_flight, Some(latest.revision));
    assert_eq!(app.evaluation_serial, serial);
    deliver(&results, &latest, &mut evaluator);
    app.compute_tick(&ctx);
    assert_number(&app, id, 50.);
    assert_number(&app, extra, 99.);
    assert_eq!(app.diagnostics.as_ref().unwrap().summary.node_count, 2);
    assert_eq!(app.result_revision, latest.revision);
    assert_eq!(app.evaluation_serial, serial.wrapping_add(1));
    assert!(app.in_flight.is_none());
    assert!(!app.pending_compute);
    assert!(!app.stale());
    let oracle = Evaluator::default().evaluate(&app.project.graph, &|| false);
    assert_eq!(app.evaluation.as_ref().unwrap().outputs, oracle.outputs);

    // Even an exact-revision duplicate must not republish once the slot is gone.
    for request in [&obsolete, &latest] {
        deliver(&results, request, &mut evaluator);
        app.compute_tick(&ctx);
        assert_eq!(app.evaluation_serial, serial.wrapping_add(1));
        assert_eq!(app.result_revision, latest.revision);
        assert_number(&app, id, 50.);
        assert!(!app.stale());
    }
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

#[test]
fn repeated_deletion_boundaries_reject_pre_delete_evaluation_results() {
    for revision in 2..34 {
        let old = revision - 1;
        // Successful deletion clears evaluation and in_flight before queuing.
        assert!(queue_publishes_latest(false, None));
        assert!(!adoptable_result(revision, old, true));
        assert!(!adoptable_result(revision, old, false));
        assert!(stale_state(false, old, revision, true));
        assert!(adoptable_result(revision, revision, true));
    }
}

#[test]
fn idle_compute_wakes_only_for_a_pending_submission_deadline() {
    assert_eq!(compute_wake_delay(false, None, Duration::ZERO), None);
    assert_eq!(compute_wake_delay(false, Some(3), Duration::ZERO), None);
    assert_eq!(compute_wake_delay(true, Some(3), Duration::ZERO), None);
    assert_eq!(
        compute_wake_delay(true, None, Duration::from_millis(34)),
        Some(Duration::from_millis(1))
    );
    assert_eq!(
        compute_wake_delay(true, None, Duration::from_millis(35)),
        Some(Duration::ZERO)
    );
    assert_eq!(
        compute_wake_delay(true, None, Duration::from_secs(1)),
        Some(Duration::ZERO)
    );
}

#[test]
fn toast_and_recovery_wake_at_their_actual_deadlines() {
    assert_eq!(
        toast_wake_delay(false, Duration::from_millis(3900)),
        Some(Duration::from_millis(100))
    );
    assert_eq!(toast_wake_delay(false, Duration::from_secs(4)), None);
    assert_eq!(
        toast_wake_delay(true, Duration::from_secs(4)),
        Some(Duration::from_secs(5))
    );
    assert_eq!(toast_wake_delay(true, Duration::from_secs(9)), None);
    assert_eq!(recovery_wake_delay(false, Duration::ZERO), None);
    assert_eq!(
        recovery_wake_delay(true, Duration::from_secs(19)),
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        recovery_wake_delay(true, Duration::from_secs(21)),
        Some(Duration::ZERO)
    );
}

#[test]
fn worker_exit_wakes_after_result_channel_disconnect_even_on_unwind() {
    for should_panic in [false, true] {
        let (tx, rx) = latest_channel::channel::<()>();
        let disconnected = std::cell::Cell::new(false);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _wake_on_exit = WakeOnWorkerExit(|| {
                disconnected.set(matches!(
                    rx.try_recv(),
                    Err(std::sync::mpsc::TryRecvError::Disconnected)
                ));
            });
            let _result_sender = tx;
            assert!(!should_panic, "simulated worker failure");
        }));
        assert_eq!(result.is_err(), should_panic);
        assert!(disconnected.get());
    }
}
