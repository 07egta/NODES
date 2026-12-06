//! Exercise graph operations on Rhino 9-authored, archive-80 planar B-reps.
use nodes::engine::{Evaluation, Evaluator};
use nodes::export_3dm::encode_scene;
use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::{self, Project};
use std::path::Path;
use std::sync::Arc;

fn import_fixture(graph: &mut Graph, name: &str) -> NodeId {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/rhino")
        .join(name);
    let id = graph.add(NodeKind::Exact3dmImport, [0., 0.]).unwrap();
    graph.node_mut(id).unwrap().script = path.to_str().unwrap().to_owned();
    id
}

fn output(evaluation: &Evaluation, id: NodeId) -> &Value {
    let tree = evaluation.outputs[&id].as_ref().expect("node evaluates");
    let [value] = tree.branches[&vec![0]].as_slice() else {
        panic!("expected one value from {id:?}");
    };
    value
}

fn brep(evaluation: &Evaluation, id: NodeId) -> &Arc<BrepValue> {
    match output(evaluation, id) {
        Value::Brep(brep) => brep,
        other => panic!("expected B-rep, got {other:?}"),
    }
}

fn assert_trimmed_sheet(sheet: &BrepValue) {
    assert!(!sheet.is_closed());
    assert!(sheet.volume().is_none());
    assert_eq!(sheet.face_count(), 1);
    assert_eq!(sheet.edge_count(), 4);
    let faces = sheet.body().faces(1e-3).unwrap();
    // Original rectangle spans x = 0..20, y = 0..15. Keep the side containing x = 18.
    let expected_area = (20. - 6.) * 15.;
    let area = faces[0].area;
    assert!((area - expected_area).abs() < 1e-6, "kept area: {area}");
}

#[test]
fn rhino_sheet_trim_survives_project_reload_and_nodes_3dm_round_trip() {
    let mut graph = Graph::default();
    let sheet = import_fixture(&mut graph, "sheet_rhino8_a80.3dm");
    let tool = graph.add(NodeKind::ExactBox, [0., 200.]).unwrap();
    let params = &mut graph.node_mut(tool).unwrap().params;
    for (key, value) in [("width", 12.), ("depth", 40.), ("height", 20.)] {
        params.insert(key.into(), value);
    }
    let initial = Evaluator::default().evaluate(&graph, &|| false);
    let face = brep(&initial, tool)
        .body()
        .faces(1e-3)
        .unwrap()
        .into_iter()
        .find(|face| (face.centroid.x - 6.).abs() < 1e-6)
        .expect("box has a +X face at x = 6");

    let trim = graph.add(NodeKind::ExactTrimByFace, [220., 100.]).unwrap();
    graph.connect(sheet, trim, "brep").unwrap();
    graph.connect(tool, trim, "tool").unwrap();
    let params = &mut graph.node_mut(trim).unwrap().params;
    for (key, value) in [
        ("face", face.index as f64),
        ("x", 18.),
        ("y", 7.),
        ("z", 0.),
    ] {
        params.insert(key.into(), value);
    }
    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    assert_trimmed_sheet(brep(&evaluated, trim));

    let path = std::env::temp_dir().join(format!(
        "nodes-rhino-sheet-trim-{}.morph",
        std::process::id()
    ));
    persistence::save(&path, &Project::new("Rhino sheet trim", graph)).unwrap();
    let loaded = persistence::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let evaluated = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let trimmed = brep(&evaluated, trim);
    assert_trimmed_sheet(trimmed);

    let (bytes, summary) = encode_scene(&[], std::slice::from_ref(trimmed)).unwrap();
    assert_eq!(summary.breps_written, 1);
    assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);
    let imported = parse_3dm_breps(&bytes, &|| false).unwrap();
    assert_eq!(imported.len(), 1);
    assert_trimmed_sheet(&imported[0]);
}

#[test]
fn rhino_box_reports_certified_area_and_volume_through_graph_nodes() {
    let mut graph = Graph::default();
    let solid = import_fixture(&mut graph, "box_rhino8_a80.3dm");
    let area = graph.add(NodeKind::ExactArea, [220., 0.]).unwrap();
    let volume = graph.add(NodeKind::ExactVolume, [220., 200.]).unwrap();
    graph.connect(solid, area, "brep").unwrap();
    graph.connect(solid, volume, "brep").unwrap();

    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    let body = brep(&evaluated, solid).body();
    assert_eq!(body.certified_planar_area(&|| false), Some(2200.));
    let Value::Number(area) = output(&evaluated, area) else {
        panic!("expected numeric area")
    };
    assert_eq!(*area, 2200.);
    let Value::Number(volume) = output(&evaluated, volume) else {
        panic!("expected numeric volume")
    };
    assert!((volume - 6000.).abs() < 1e-6, "volume: {volume}");
}
