//! Result-generation fixtures: a former mesh must never appear as a current success.
//! Drive the real app mailbox and native 3D panel without modifying the evaluator.
use super::*;

fn status(test: &mut PreviewTest) -> &'static str {
    let _ = test.app.previews();
    preview_result_label(
        test.app.stale(),
        test.app.worker_failed,
        test.app.evaluation.as_ref(),
        test.app
            .preview_cache
            .as_ref()
            .map(|cache| cache.key.as_slice())
            .unwrap_or(&[]),
    )
}

fn complete_current(test: &mut PreviewTest) -> u64 {
    test.app.queue_compute();
    let revision = test.app.revision;
    // Model the exact outstanding request. This works with either the current
    // intermediate-adoption rule or the pending latest-only publication PR.
    test.app.in_flight = Some(revision);
    test.app.pending_compute = false;
    assert_eq!(status(test), "更新中（前回の結果）");
    assert!(
        test.app.result_trees().is_err(),
        "old output is not exportable"
    );
    let evaluation = test.evaluate();
    assert!(!evaluation.cancelled);
    test.complete(evaluation);
    assert_eq!(test.app.result_revision, revision);
    assert!(!test.app.stale());
    revision
}

#[test]
fn removed_output_retires_the_previous_mesh_and_its_generation() {
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    assert!(test.app.viewport.test_cache_state().triangles > 0);
    assert_eq!(status(&mut test), "評価完了");
    let old_serial = test.app.evaluation_serial;
    test.app.project.graph.remove(test.output);
    let generation = complete_current(&mut test);
    test.frame(vec![]);
    assert!(test.app.evaluation_serial > old_serial);
    assert_eq!(test.app.preview_revision, Some(generation));
    assert_eq!(status(&mut test), "出力なし");
    assert!(test.app.previews().is_some_and(|items| items.is_empty()));
    let scene = test.app.viewport.test_cache_state();
    assert_eq!(scene.triangles, 0);
    assert!(!scene.has_bounds);
}

#[test]
fn disconnected_output_is_failed_not_current_success_and_reconnect_recovers() {
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    let old_mesh = test.mesh();
    test.app.project.graph.disconnect(test.output, "geometry");
    let broken = complete_current(&mut test);
    assert!(test.app.evaluation.as_ref().unwrap().outputs[&test.output].is_err());
    test.frame(vec![]);
    assert_eq!(status(&mut test), "計算失敗");
    assert_eq!(test.app.preview_revision, Some(broken));
    assert_eq!(test.app.viewport.test_cache_state().triangles, 0);
    assert!(test.app.result_trees().is_err());

    test.app
        .project
        .graph
        .connect(test.subdivide, test.output, "geometry")
        .unwrap();
    let recovered = complete_current(&mut test);
    assert!(recovered > broken);
    test.frame(vec![]);
    assert_eq!(status(&mut test), "評価完了");
    assert_eq!(test.app.preview_revision, Some(recovered));
    assert!(test.app.viewport.test_cache_state().triangles > 0);
    assert_eq!(test.mesh().triangles.len(), old_mesh.triangles.len());
}

#[test]
fn empty_output_and_worker_failure_never_claim_success() {
    let mut test = PreviewTest::new(16);
    test.frame(vec![]);
    test.app.project.graph.node_mut(test.output).unwrap().off = true;
    complete_current(&mut test);
    test.frame(vec![]);
    assert_eq!(status(&mut test), "出力なし");
    assert_eq!(test.app.viewport.test_cache_state().triangles, 0);

    test.app.project.graph.node_mut(test.output).unwrap().off = false;
    complete_current(&mut test);
    test.frame(vec![]);
    assert_eq!(status(&mut test), "評価完了");
    assert!(test.app.viewport.test_cache_state().triangles > 0);
    test.app.mark_worker_failed();
    assert_eq!(status(&mut test), "計算停止（前回の結果）");
    assert!(test.app.result_trees().is_err());
}

#[test]
fn healthy_sibling_remains_visible_but_partial_failure_is_not_success() {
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
    let healthy = test
        .app
        .project
        .graph
        .add(NodeKind::Output, [600., 160.])
        .unwrap();
    test.app
        .project
        .graph
        .connect(sphere, healthy, "geometry")
        .unwrap();
    test.app.project.graph.disconnect(test.output, "geometry");
    complete_current(&mut test);
    test.frame(vec![]);
    assert_eq!(status(&mut test), "一部失敗");
    assert!(test.app.evaluation.as_ref().unwrap().outputs[&test.output].is_err());
    assert!(test.app.evaluation.as_ref().unwrap().outputs[&healthy].is_ok());
    assert!(test.app.viewport.test_cache_state().triangles > 0);
    assert!(test.app.result_trees().is_err());
}

#[test]
fn worker_stopped_before_first_result_does_not_claim_a_previous_snapshot() {
    assert_eq!(
        preview_result_label(true, true, None, &[]),
        "計算停止（結果なし）"
    );
    let evaluation = Evaluation::default();
    assert_eq!(
        preview_result_label(true, true, Some(&evaluation), &[]),
        "計算停止（前回の結果）"
    );
}
