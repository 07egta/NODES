use nodes::design_study::{
    Interpolation, MAX_CANDIDATES, MAX_PREVIEW_POINTS, Metrics, Study, Timeline, report_html,
    report_markdown,
};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::persistence::{self, History, Project};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn set(project: &mut Project, id: NodeId, key: &str, value: f64) {
    project
        .graph
        .node_mut(id)
        .unwrap()
        .params
        .insert(key.into(), value);
}

fn value(project: &Project, id: NodeId, key: &str) -> f64 {
    project.graph.node(id).unwrap().params[key]
}

fn scalar(evaluation: &nodes::engine::Evaluation, id: NodeId) -> f64 {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    tree.branches
        .values()
        .flatten()
        .next()
        .unwrap()
        .number()
        .unwrap()
}

#[test]
fn hundred_variants_sort_filter_duplicate_and_roundtrip_with_native_undo() {
    let start = Instant::now();
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [10., 0.]).unwrap();
    graph.connect(number, point, "x").unwrap();
    let mut project = Project::new("comparison", graph);
    let mut study = Study::default();
    let metrics = Metrics {
        objective: Some(number),
        constraint: Some((number, 49.)),
    };
    let mut evaluator = Evaluator::default();
    for index in 0..MAX_CANDIDATES {
        set(&mut project, number, "value", index as f64);
        let result = evaluator.evaluate(&project.graph, &|| false);
        study
            .gallery
            .capture(&project, &result, metrics, Some(point))
            .unwrap();
    }
    let result = evaluator.evaluate(&project.graph, &|| false);
    assert!(
        study
            .gallery
            .capture(&project, &result, metrics, Some(point))
            .is_err()
    );
    assert_eq!(
        study.gallery.order(false, false),
        (0..100).collect::<Vec<_>>()
    );
    assert_eq!(
        study.gallery.order(true, true),
        (0..50).rev().collect::<Vec<_>>()
    );
    assert_eq!(study.gallery.candidates()[23].preview, vec![[23., 0.]]);
    assert!(
        study
            .gallery
            .candidates()
            .iter()
            .all(|c| c.preview.len() <= MAX_PREVIEW_POINTS)
    );
    assert!(study.gallery.duplicate(0).is_err());
    study.gallery.remove(99).unwrap();
    study.gallery.duplicate(0).unwrap();

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = format!(
        "{nonce}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let directory =
        std::env::temp_dir().join(format!("nodes-study-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    let sidecar = directory.join("project.nodesstudy.json");
    let native = directory.join("project.morph");
    study.save(&sidecar).unwrap();
    let reopened = Study::load(&sidecar).unwrap();
    assert_eq!(study.encode().unwrap(), reopened.encode().unwrap());
    let before = project.clone();
    let mut history = History::default();
    history.checkpoint(&project);
    reopened.gallery.candidates()[23]
        .adopt(&mut project)
        .unwrap();
    assert_eq!(value(&project, number, "value"), 23.);
    persistence::save(&native, &project).unwrap();
    assert_eq!(persistence::load(&native).unwrap(), project);
    assert!(history.undo(&mut project));
    assert_eq!(project, before);
    assert!(history.redo(&mut project));
    assert_eq!(value(&project, number, "value"), 23.);
    println!(
        "100 variants: snapshots={} bytes, roundtrip/adopt/undo fixture {:?}",
        study.gallery.snapshot_bytes(),
        start.elapsed()
    );
}

#[test]
fn failures_remain_visible_and_changed_graph_or_metric_contract_is_rejected() {
    let mut graph = Graph::default();
    let division = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
    let mut project = Project::new("division", graph);
    let mut study = Study::default();
    let metrics = Metrics {
        objective: Some(division),
        constraint: Some((division, 1.)),
    };
    let mut engine = Evaluator::default();
    let result = engine.evaluate(&project.graph, &|| false);
    study
        .gallery
        .capture(&project, &result, metrics, None)
        .unwrap();
    set(&mut project, division, "b", 0.);
    let failed = engine.evaluate(&project.graph, &|| false);
    assert!(failed.outputs[&division].is_err());
    study
        .gallery
        .capture(&project, &failed, metrics, None)
        .unwrap();
    assert!(!study.gallery.candidates()[1].complete());
    assert_eq!(
        study.gallery.candidates()[1].constraint_violated(metrics),
        None
    );
    assert_eq!(study.gallery.order(true, false), vec![0, 1]);
    assert_eq!(study.gallery.order(false, true), vec![0]);
    assert!(
        study
            .gallery
            .capture(&project, &failed, Metrics::default(), None)
            .is_err()
    );
    project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let before = project.clone();
    assert!(study.gallery.candidates()[0].adopt(&mut project).is_err());
    assert_eq!(before, project);
}

#[test]
fn fixed_frames_and_timer_use_exact_source_without_mutating_the_document() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let timer = graph.add(NodeKind::Timer, [10., 0.]).unwrap();
    let other = graph.add(NodeKind::Number, [20., 0.]).unwrap();
    let mut project = Project::new("fixed time", graph);
    set(&mut project, timer, "run", 1.);
    set(&mut project, timer, "interval", 0.5);
    let original = persistence::encode_normal_copy(&project).unwrap();
    let mut timeline = Timeline::new(&project, 2, 4).unwrap();
    timeline
        .record(number, "value", 4, 9., Interpolation::Linear)
        .unwrap();
    timeline
        .record(number, "value", 0, 1., Interpolation::Linear)
        .unwrap();
    timeline
        .record(timer, "elapsed", 0, 0., Interpolation::Linear)
        .unwrap();
    timeline
        .record(timer, "elapsed", 4, 2., Interpolation::Linear)
        .unwrap();
    timeline
        .record(timer, "run", 0, 1., Interpolation::Hold)
        .unwrap();
    timeline
        .record(timer, "run", 3, 0., Interpolation::Hold)
        .unwrap();
    assert!(
        timeline
            .record(timer, "run", 2, 1., Interpolation::Linear)
            .is_err()
    );
    assert!(
        timeline
            .record(number, "value", 2, f64::NAN, Interpolation::Hold)
            .is_err()
    );
    assert!(timeline.snapshot(5).is_err());
    assert_eq!(timeline.frame_seconds(3).unwrap(), 1.5);
    let expected = [(1., 0.), (3., 1.), (5., 2.), (7., 0.), (9., 0.)];
    let mut first = Vec::new();
    timeline
        .visit_frames(&|| false, |frame, snapshot, evaluation| {
            assert_eq!(value(snapshot, number, "value"), expected[frame as usize].0);
            assert_eq!(scalar(evaluation, timer), expected[frame as usize].1);
            first.push(evaluation.outputs.clone());
            Ok(())
        })
        .unwrap();
    let mut study = Study::default();
    study.timeline = Some(timeline);
    let bytes = study.encode().unwrap();
    let mut reopened = Study::decode(&bytes).unwrap();
    assert_eq!(bytes, reopened.encode().unwrap());
    let timeline = reopened.timeline.take().unwrap();
    timeline
        .visit_frames(&|| false, |frame, _, evaluation| {
            assert_eq!(evaluation.outputs, first[frame as usize]);
            Ok(())
        })
        .unwrap();
    assert_eq!(persistence::encode_normal_copy(&project).unwrap(), original);
    let cancelled = AtomicBool::new(false);
    let mut visited = 0;
    assert!(
        timeline
            .visit_frames(&|| cancelled.load(Ordering::Relaxed), |_, _, _| {
                visited += 1;
                cancelled.store(true, Ordering::Relaxed);
                Ok(())
            })
            .is_err()
    );
    assert_eq!(visited, 1);
    timeline.adopt(2, &mut project).unwrap();
    assert_eq!(value(&project, number, "value"), 5.);
    set(&mut project, other, "value", 123.);
    let before = persistence::encode_normal_copy(&project).unwrap();
    assert!(timeline.adopt(1, &mut project).is_err());
    assert_eq!(persistence::encode_normal_copy(&project).unwrap(), before);
}

#[test]
fn connected_inputs_rejected_and_signed_zero_endpoints_roundtrip() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let add = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    graph.connect(number, add, "a").unwrap();
    let project = Project::new("timeline", graph);
    let mut timeline = Timeline::new(&project, 24, 3).unwrap();
    assert!(
        timeline
            .record(add, "a", 1, 4., Interpolation::Linear)
            .is_err()
    );
    assert!(
        timeline
            .record(number, "value", 4, 4., Interpolation::Linear)
            .is_err()
    );
    timeline
        .record(number, "value", 0, -0., Interpolation::Linear)
        .unwrap();
    timeline
        .record(number, "value", 3, 3., Interpolation::Linear)
        .unwrap();
    assert_eq!(
        value(&timeline.snapshot(0).unwrap(), number, "value").to_bits(),
        (-0_f64).to_bits()
    );
    assert_eq!(value(&timeline.snapshot(3).unwrap(), number, "value"), 3.);
}

#[test]
fn existing_seeded_optimizer_results_are_recorded_not_reimplemented() {
    let mut graph = Graph::default();
    let solver = graph.add(NodeKind::OptAnnealing, [0., 0.]).unwrap();
    let mut project = Project::new("seeded", graph);
    set(&mut project, solver, "seed", 42.);
    set(&mut project, solver, "steps", 32.);
    set(&mut project, solver, "time_ms", 2000.);
    let mut study = Study::default();
    let metrics = Metrics {
        objective: Some(solver),
        constraint: None,
    };
    let a = Evaluator::default().evaluate(&project.graph, &|| false);
    assert!(a.outputs[&solver].is_ok());
    study.gallery.capture(&project, &a, metrics, None).unwrap();
    let saved = Study::decode(&study.encode().unwrap()).unwrap();
    let snapshot = saved.gallery.candidates()[0].project().unwrap();
    assert_eq!(value(&snapshot, solver, "seed"), 42.);
    let b = Evaluator::default().evaluate(&snapshot.graph, &|| false);
    assert_eq!(a.outputs[&solver], b.outputs[&solver]);
    assert_eq!(
        saved.gallery.candidates()[0].objective,
        Some(scalar(&a, solver))
    );
}

#[test]
fn report_matches_connections_formulas_units_errors_without_user_data() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let division = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let timer = graph.add(NodeKind::Timer, [0., 0.]).unwrap();
    graph.connect(number, division, "a").unwrap();
    graph.node_mut(number).unwrap().name = "C:/private/secret-file.txt".into();
    let mut project = Project::new("<secret project>", graph);
    set(&mut project, number, "value", 12345.125);
    set(&mut project, division, "b", 0.);
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    let private = report_markdown(&project, Some(&result), false);
    assert!(private.contains(&format!("n{number} --> n{division}")));
    assert!(private.contains("A / B"));
    assert!(private.contains("単位: mm"));
    assert!(private.contains("単位: 秒"));
    assert!(private.contains(&format!("### #{timer}")));
    assert!(private.contains(&format!("### #{point}")));
    assert!(private.contains("計算エラー"));
    assert!(!private.contains("secret"));
    assert!(!private.contains("12345.125"));
    let public = report_markdown(&project, Some(&result), true);
    assert!(public.contains("12345.125"));
    assert_eq!(public, report_markdown(&project, Some(&result), true));
    assert!(report_markdown(&project, None, false).contains("未評価"));
    let html = report_html(&project, Some(&result), false);
    assert!(html.contains("<svg"));
    assert!(html.contains("<line"));
    assert!(!html.contains("secret"));
    assert!(!html.contains("12345.125"));
    assert_eq!(html, report_html(&project, Some(&result), false));
}

#[test]
fn scrub_summary_and_remove_keys_preserve_original_and_reject_unknown_objectives() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let range = graph.add(NodeKind::Range, [0., 0.]).unwrap();
    let mut project = Project::new("study", graph);
    set(&mut project, range, "count", 3.);
    let original = persistence::encode_normal_copy(&project).unwrap();
    let mut timeline = Timeline::new(&project, 24, 10).unwrap();
    timeline
        .record(number, "value", 0, 1., Interpolation::Linear)
        .unwrap();
    timeline
        .record(number, "value", 10, 11., Interpolation::Linear)
        .unwrap();
    let summary = timeline.track_summary(5).unwrap();
    assert_eq!(summary[0].frames, vec![0, 10]);
    assert_eq!(summary[0].value, 6.);
    assert_eq!(timeline.fps(), 24);
    assert!(timeline.remove_key(number, "value", 5).is_err());
    timeline.remove_key(number, "value", 10).unwrap();
    assert_eq!(timeline.track_summary(5).unwrap()[0].value, 1.);
    timeline.remove_key(number, "value", 0).unwrap();
    assert!(timeline.track_summary(5).unwrap().is_empty());
    assert_eq!(original, persistence::encode_normal_copy(&project).unwrap());

    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    assert!(evaluation.outputs[&range].is_ok());
    assert!(evaluation.outputs[&range].as_ref().unwrap().item_count() > 1);
    let mut study = Study::default();
    study
        .gallery
        .capture(
            &project,
            &evaluation,
            Metrics {
                objective: Some(range),
                constraint: None,
            },
            None,
        )
        .unwrap();
    assert_eq!(study.gallery.candidates()[0].objective, None);
    assert!(study.gallery.order(false, true).is_empty());
    assert_eq!(study.gallery.order(false, false), vec![0]);
}
