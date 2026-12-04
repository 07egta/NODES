//! End-to-end workflow for `ExactTrimByFace`: a planar sheet cut by a box face, saved and
//! reloaded. The trimmed result is deliberately an open sheet.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence::{self, Project};

fn area(brep: &nodes::kernel_bridge::BrepValue) -> f64 {
    brep.body()
        .faces(1e-3)
        .unwrap()
        .iter()
        .map(|face| face.area)
        .sum()
}

fn output_brep(
    evaluation: &nodes::engine::Evaluation,
    id: nodes::model::NodeId,
) -> std::sync::Arc<nodes::kernel_bridge::BrepValue> {
    match &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] {
        Value::Brep(brep) => std::sync::Arc::clone(brep),
        other => panic!("expected a B-rep, got {other:?}"),
    }
}

#[test]
fn planar_sheet_trimmed_by_a_box_face_survives_save_and_reload() {
    let mut graph = Graph::default();
    let rectangle = graph.add(NodeKind::Rectangle, [0., 0.]).unwrap();
    graph
        .node_mut(rectangle)
        .unwrap()
        .params
        .insert("width".into(), 100.);
    graph
        .node_mut(rectangle)
        .unwrap()
        .params
        .insert("depth".into(), 100.);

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

    let trim = graph.add(NodeKind::ExactTrimByFace, [400., 100.]).unwrap();
    graph.connect(sheet, trim, "brep").unwrap();
    graph.connect(tool, trim, "tool").unwrap();
    for (key, value) in [("x", 40.), ("y", 0.), ("z", 0.)] {
        graph
            .node_mut(trim)
            .unwrap()
            .params
            .insert(key.into(), value);
    }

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
    assert_eq!(trimmed.face_count(), 1);
    // Sheet x = -50..50 cut at x = 30, keeping x > 30: 20 x 100.
    let out_area = area(&trimmed);
    assert!((out_area - 2000.).abs() < 1e-6, "area {out_area}");
    assert!(trimmed.volume().is_none());

    let project = Project::new("面でトリムの保存", graph);
    let path =
        std::env::temp_dir().join(format!("nodes-trim-by-face-{}.morph", std::process::id()));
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
