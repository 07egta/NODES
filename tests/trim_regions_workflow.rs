//! End-to-end workflow for `ExactTrimRegions`: a planar sheet cut by a box face while keeping the
//! regions two points pick, saved and reloaded. The trimmed result is deliberately an open sheet
//! with two faces (one per kept region).
use nodes::engine::{Evaluation, Evaluator};
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::{self, Project};
use std::sync::Arc;

fn area(brep: &BrepValue) -> f64 {
    brep.body()
        .faces(1e-3)
        .unwrap()
        .iter()
        .map(|face| face.area)
        .sum()
}

fn point(graph: &mut Graph, x: f64, y: f64, z: f64) -> NodeId {
    let id = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (key, value) in [("x", x), ("y", y), ("z", z)] {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn concat(graph: &mut Graph, first: NodeId, second: NodeId, at: [f32; 2]) -> NodeId {
    let id = graph.add(NodeKind::ConcatList, at).unwrap();
    graph.connect(first, id, "a").unwrap();
    graph.connect(second, id, "b").unwrap();
    id
}

fn output_brep(evaluation: &Evaluation, id: NodeId) -> Arc<BrepValue> {
    match &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] {
        Value::Brep(brep) => Arc::clone(brep),
        other => panic!("expected a B-rep, got {other:?}"),
    }
}

#[test]
fn sheet_with_two_kept_regions_survives_save_and_reload() {
    let mut graph = Graph::default();

    let rectangle = graph.add(NodeKind::Rectangle, [0., 0.]).unwrap();
    for (key, value) in [("width", 100.), ("depth", 100.)] {
        graph
            .node_mut(rectangle)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let sheet = graph.add(NodeKind::ExactPatch, [200., 0.]).unwrap();
    graph.connect(rectangle, sheet, "curve").unwrap();

    let tool = graph.add(NodeKind::ExactBox, [200., 200.]).unwrap();
    for (key, value) in [("width", 60.), ("depth", 60.), ("height", 60.)] {
        graph
            .node_mut(tool)
            .unwrap()
            .params
            .insert(key.into(), value);
    }

    // Two points, one on each side of the tool's x = +30 face, joined into one list.
    let low = point(&mut graph, -10., 0., 0.);
    let high = point(&mut graph, 40., 0., 0.);
    let keep = concat(&mut graph, low, high, [300., 100.]);

    let trim = graph.add(NodeKind::ExactTrimRegions, [400., 100.]).unwrap();
    graph.connect(sheet, trim, "brep").unwrap();
    graph.connect(tool, trim, "tool").unwrap();
    graph.connect(keep, trim, "keep").unwrap();

    // Pick the box's +X face from the evaluated tool so the test does not depend on face order.
    let first = Evaluator::default().evaluate(&graph, &|| false);
    let tool_brep = output_brep(&first, tool);
    let face = tool_brep
        .body()
        .faces(1e-3)
        .unwrap()
        .into_iter()
        .find(|face| (face.centroid.x - 30.).abs() < 1e-6)
        .expect("the box has a face at x = +30")
        .index;
    graph
        .node_mut(trim)
        .unwrap()
        .params
        .insert("face".into(), face as f64);

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let trimmed = output_brep(&evaluation, trim);
    assert!(!trimmed.is_closed());
    assert!(!trimmed.native_is_closed());
    assert_eq!(trimmed.face_count(), 2);
    // Sheet x = -50..50 cut at x = 30; keeping both sides covers the whole 100 x 100 sheet.
    let out_area = area(&trimmed);
    assert!((out_area - 10000.).abs() < 1e-6, "area {out_area}");
    assert!(trimmed.volume().is_none());

    let project = Project::new("面でトリム（複数領域）の保存", graph);
    let path =
        std::env::temp_dir().join(format!("nodes-trim-regions-{}.morph", std::process::id()));
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let again = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let reloaded = output_brep(&again, trim);
    assert!(!reloaded.is_closed());
    assert_eq!(reloaded.face_count(), trimmed.face_count());
    let reloaded_area = area(&reloaded);
    assert!(
        (reloaded_area - out_area).abs() < 1e-6,
        "area {reloaded_area} != {out_area}"
    );
    assert!(reloaded.volume().is_none());
}

#[test]
fn missing_inputs_report_a_japanese_error_after_reload() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::ExactTrimRegions, [0., 0.]).unwrap();
    let path = std::env::temp_dir().join(format!(
        "nodes-trim-regions-invalid-{}.morph",
        std::process::id()
    ));
    let project = Project::new("面でトリム（複数領域）の入力不足", graph);
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let error = evaluation.outputs[&node].as_ref().unwrap_err();
    assert!(error.contains("B-rep"), "{error}");
    let spec = NodeKind::ExactTrimRegions.spec();
    assert_eq!(spec.label, "面でトリム（複数領域）");
    assert_eq!(spec.inputs.len(), 4);
    assert_eq!(spec.inputs[0].key, "brep");
    assert_eq!(spec.inputs[1].key, "tool");
    assert_eq!(spec.inputs[3].key, "keep");
}
