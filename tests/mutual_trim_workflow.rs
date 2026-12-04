//! End-to-end workflow for `ExactMutualTrim`: an XY sheet and a lofted YZ sheet cut each other,
//! the two open results are saved and reloaded. The YZ sheet ends on the XY sheet, so it is kept
//! whole while the XY sheet is cut in half.
use nodes::engine::Evaluator;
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

fn output_breps(evaluation: &nodes::engine::Evaluation, id: NodeId) -> Vec<Arc<BrepValue>> {
    match &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][..] {
        [Value::Brep(a), Value::Brep(b)] => vec![Arc::clone(a), Arc::clone(b)],
        other => panic!("expected two B-reps, got {other:?}"),
    }
}

#[test]
fn two_crossing_sheets_are_trimmed_and_survive_save_and_reload() {
    let mut graph = Graph::default();

    let rectangle = graph.add(NodeKind::Rectangle, [0., 0.]).unwrap();
    for (key, value) in [("width", 20.), ("depth", 10.)] {
        graph
            .node_mut(rectangle)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let sheet_a = graph.add(NodeKind::ExactPatch, [200., 0.]).unwrap();
    graph.connect(rectangle, sheet_a, "curve").unwrap();

    // A 10 x 10 sheet in the plane x = 0: a closed rectangle patched from four points.
    let p0 = point(&mut graph, 0., -5., 0.);
    let p1 = point(&mut graph, 0., 5., 0.);
    let p2 = point(&mut graph, 0., 5., 10.);
    let p3 = point(&mut graph, 0., -5., 10.);
    let bottom = concat(&mut graph, p0, p1, [200., 100.]);
    let top = concat(&mut graph, p2, p3, [200., 200.]);
    let both = concat(&mut graph, bottom, top, [300., 150.]);
    let outline = graph.add(NodeKind::CurvePolyline, [400., 150.]).unwrap();
    graph.connect(both, outline, "points").unwrap();
    graph
        .node_mut(outline)
        .unwrap()
        .params
        .insert("closed".into(), 1.);
    let sheet_b = graph.add(NodeKind::ExactPatch, [500., 150.]).unwrap();
    graph.connect(outline, sheet_b, "curve").unwrap();

    let trim = graph.add(NodeKind::ExactMutualTrim, [600., 80.]).unwrap();
    graph.connect(sheet_a, trim, "brep").unwrap();
    graph.connect(sheet_b, trim, "other").unwrap();
    for (key, value) in [
        ("ax", 5.),
        ("ay", 0.),
        ("az", 0.),
        ("bx", 0.),
        ("by", 0.),
        ("bz", 5.),
        ("extend", 0.),
    ] {
        graph
            .node_mut(trim)
            .unwrap()
            .params
            .insert(key.into(), value);
    }

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let trimmed = output_breps(&evaluation, trim);
    assert_eq!(trimmed.len(), 2);
    for brep in &trimmed {
        assert!(!brep.is_closed());
        assert_eq!(brep.face_count(), 1);
        assert!((area(brep) - 100.).abs() < 1e-6, "area {}", area(brep));
        assert!(brep.volume().is_none());
    }
    let areas: Vec<f64> = trimmed.iter().map(|brep| area(brep)).collect();

    let project = Project::new("相互トリムの保存", graph);
    let path = std::env::temp_dir().join(format!("nodes-mutual-trim-{}.morph", std::process::id()));
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let again = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let reloaded = output_breps(&again, trim);
    assert_eq!(reloaded.len(), trimmed.len());
    for (before, after) in trimmed.iter().zip(&reloaded) {
        assert_eq!(after.face_count(), before.face_count());
        assert!(
            (area(after) - area(before)).abs() < 1e-6,
            "area {} != {}",
            area(after),
            area(before)
        );
    }
    assert_eq!(
        areas,
        reloaded.iter().map(|brep| area(brep)).collect::<Vec<_>>()
    );
}

#[test]
fn an_invalid_input_reports_a_japanese_error_after_reload() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::ExactMutualTrim, [0., 0.]).unwrap();
    let path = std::env::temp_dir().join(format!(
        "nodes-mutual-trim-invalid-{}.morph",
        std::process::id()
    ));
    let project = Project::new("相互トリムの入力不足", graph);
    let _ = std::fs::remove_file(&path);
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let error = evaluation.outputs[&node].as_ref().unwrap_err();
    assert!(error.contains("B-rep"), "{error}");
    let spec = NodeKind::ExactMutualTrim.spec();
    assert_eq!(spec.label, "相互トリム");
    assert_eq!(spec.inputs.len(), 9);
    assert_eq!(spec.inputs[0].key, "brep");
    assert_eq!(spec.inputs[1].key, "other");
}
