//! Remaining frozen Morphlet v0.1.0 release examples, independent of PR #1962.
use nodes::engine::Evaluator;
use nodes::model::{NodeId, Value};
use nodes::persistence::{Project, decode_project, encode_normal_copy};
use serde_json::Value as Json;

// The historic and current models store these view fields at f32 precision.
fn f32_bits(value: &mut Json) {
    *value = (value.as_f64().unwrap() as f32).to_bits().into();
}

fn storage_bits(document: &mut Json) {
    f32_bits(&mut document["zoom"]);
    for axis in document["pan"].as_array_mut().unwrap() {
        f32_bits(axis);
    }
    for node in document["graph"]["nodes"].as_array_mut().unwrap() {
        for axis in node["position"].as_array_mut().unwrap() {
            f32_bits(axis);
        }
        for parameter in node["params"].as_object_mut().unwrap().values_mut() {
            *parameter = parameter.as_f64().unwrap().to_bits().into();
        }
    }
}

fn check(source: &[u8], output: NodeId) -> Project {
    let original = decode_project(source).unwrap();
    let encoded = encode_normal_copy(&original).unwrap();
    let reopened = decode_project(&encoded).unwrap();
    let mut authored: Json = serde_json::from_slice(source).unwrap();
    let mut saved: Json = serde_json::from_slice(&encoded).unwrap();
    storage_bits(&mut authored);
    storage_bits(&mut saved);
    assert_eq!(authored, saved, "all authored fields, including defaults");
    assert_eq!(original, reopened);

    let before = Evaluator::default().evaluate(&original.graph, &|| false);
    let after = Evaluator::default().evaluate(&reopened.graph, &|| false);
    assert!(!before.cancelled && !after.cancelled);
    assert_eq!(before.outputs.len(), original.graph.nodes.len());
    for (id, result) in &before.outputs {
        assert!(result.is_ok(), "node {id}: {result:?}");
    }
    assert_eq!(before.outputs, after.outputs);
    assert!(before.outputs[&output].as_ref().unwrap().item_count() > 0);
    reopened
}

#[test]
fn release_helix_keeps_editable_document() {
    check(include_bytes!("fixtures/release_v010/04.morph"), 1);
}

#[test]
fn release_wave_keeps_editable_document() {
    check(include_bytes!("fixtures/release_v010/05.morph"), 3);
}

fn assert_circle_radii(project: &Project, expected: &[f64]) {
    let evaluated = Evaluator::default().evaluate(&project.graph, &|| false);
    let circles = evaluated.outputs[&2].as_ref().unwrap();
    let radii: Vec<_> = circles
        .branches
        .values()
        .flatten()
        .map(|value| match value {
            Value::Curve(curve) => {
                let [x, y, _] = curve.points[0];
                x.hypot(y)
            }
            other => panic!("expected circle, got {other:?}"),
        })
        .collect();
    assert_eq!(radii.len(), expected.len());
    for (radius, expected) in radii.into_iter().zip(expected) {
        assert!((radius - expected).abs() < 1e-9);
    }
}

#[test]
fn release_loft_keeps_dormant_radius_and_reconnects() {
    let mut project = check(include_bytes!("fixtures/release_v010/06.morph"), 5);
    let original = project.clone();
    assert_circle_radii(&project, &[14., 17., 20., 23., 26., 29.]);
    project.graph.disconnect(2, "radius");
    assert_eq!(project.graph.node(2).unwrap().params["radius"], 30.);
    assert_circle_radii(&project, &[30.]);
    project.graph.connect(0, 2, "radius").unwrap();
    assert_eq!(project, original);
    assert_circle_radii(&project, &[14., 17., 20., 23., 26., 29.]);
}
