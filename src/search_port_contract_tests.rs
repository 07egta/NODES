//! Independent desktop-search and explicit endpoint contract fixtures.
//! Do not import or duplicate the IME, ranking, canvas or graph implementation.
use crate::ui_polish::{Recent, first_compatible_input, rank};
use nodes::model::{DataType, Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT, declared_outputs,
};
use nodes::persistence::Project;
use std::collections::BTreeSet;

const TYPES: [DataType; 16] = [
    DataType::Number,
    DataType::Point,
    DataType::Curve,
    DataType::Mesh,
    DataType::Geometry,
    DataType::Any,
    DataType::Surface,
    DataType::Solid,
    DataType::DisplayGeometry,
    DataType::Brep,
    DataType::Cage,
    DataType::Gcode,
    DataType::Plane,
    DataType::Path,
    DataType::Null,
    DataType::Text,
];

// Explicit compatibility oracle for the current legacy declaration contract.
// Acceptance is NOT evidence that a lossless value conversion exists.
fn expected_accepts(target: DataType, source: DataType) -> bool {
    use DataType::*;
    match target {
        Number => matches!(source, Number | Any),
        Point => matches!(source, Point | Geometry | DisplayGeometry | Any),
        Curve => matches!(source, Curve | Geometry | DisplayGeometry | Any),
        Mesh => matches!(source, Mesh | Geometry | DisplayGeometry | Any),
        Geometry => matches!(
            source,
            Point | Curve | Mesh | Geometry | DisplayGeometry | Any
        ),
        Any => true,
        Surface => matches!(source, Surface | DisplayGeometry | Any),
        Solid => matches!(source, Solid | DisplayGeometry | Any),
        DisplayGeometry => !matches!(source, Number | Gcode | Plane | Path | Null | Text),
        Brep => matches!(source, Brep | DisplayGeometry | Any),
        Cage => matches!(source, Cage | DisplayGeometry | Any),
        Gcode => matches!(source, Gcode | Any),
        Plane => matches!(source, Plane | Any),
        Path => matches!(source, Path | Any),
        Null => matches!(source, Null | Any),
        Text => matches!(source, Text | Any),
    }
}

#[test]
fn declared_matrix_and_entire_catalog_wire_search_agree_with_oracle() {
    let library = NodeKind::library();
    let recent = Recent::default();
    for source in TYPES {
        for target in TYPES {
            assert_eq!(
                target.accepts(source),
                expected_accepts(target, source),
                "{source:?} -> {target:?}"
            );
        }
        let expected: BTreeSet<_> = library
            .iter()
            .copied()
            .filter(|kind| {
                kind.spec()
                    .inputs
                    .iter()
                    .any(|input| expected_accepts(input.kind, source))
            })
            .collect();
        let ranked = rank(&library, "", &recent, Some(source));
        let actual: BTreeSet<_> = ranked.iter().copied().collect();
        assert_eq!(actual, expected, "source: {source:?}");
        assert_eq!(ranked.len(), actual.len(), "duplicate candidates");
        for &kind in &library {
            let expected_input = kind
                .spec()
                .inputs
                .iter()
                .find(|input| expected_accepts(input.kind, source))
                .map(|input| input.key);
            assert_eq!(
                first_compatible_input(kind, source),
                expected_input,
                "{kind:?}, {source:?}"
            );
        }
    }
}

#[test]
fn multilingual_search_and_wire_context_are_composed() {
    use NodeKind::*;
    let base = [CurveLength, Circle, Point, Number, Add, Multiply];
    let library = NodeKind::library();
    let recent = Recent::default();
    for (query, expected) in [
        ("Addition", Add),
        ("ＡＤＤＩＴＩＯＮ", Add),
        ("足し算", Add),
        ("加算", Add),
        ("Multiplication", Multiply),
        ("掛け算", Multiply),
        ("ring", Circle),
        ("えん", Circle),
        ("エン", Circle),
        ("Construct Point", Point),
    ] {
        assert_eq!(
            rank(&base, query, &recent, None).first(),
            Some(&expected),
            "{query}"
        );
        assert!(
            rank(&library, query, &recent, None).contains(&expected),
            "{query}"
        );
    }
    assert_eq!(
        rank(&base, "足し算", &recent, Some(DataType::Number)),
        vec![Add]
    );
    assert!(rank(&base, "足し算", &recent, Some(DataType::Point)).is_empty());
    assert_eq!(
        rank(&base, "曲線長", &recent, Some(DataType::Curve)),
        vec![CurveLength]
    );
    assert!(rank(&base, "曲線長", &recent, Some(DataType::Number)).is_empty());
}

#[test]
fn selected_output_identity_not_primary_type_drives_candidate_contract() {
    let outputs = declared_outputs(NodeKind::Point);
    let base = [NodeKind::Add, NodeKind::CurveLength, NodeKind::Point];
    let recent = Recent::default();
    for (port, expected) in [
        (0, DataType::Point),
        (X_PORT, DataType::Number),
        (Y_PORT, DataType::Number),
        (Z_PORT, DataType::Number),
    ] {
        let output = outputs.iter().find(|output| output.id == port).unwrap();
        assert_eq!(output.kind, expected);
        let ranked = rank(&base, "足し算", &recent, Some(output.kind));
        if port == 0 {
            assert!(ranked.is_empty());
        } else {
            assert_eq!(ranked, vec![NodeKind::Add]);
        }
    }
    assert_eq!(outputs.len(), 4);
    assert!(!outputs.iter().any(|output| output.id == 999));
}

#[test]
fn stale_same_node_output_and_failed_rewire_preserve_document() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let sum = graph.add(NodeKind::Add, [400., 0.]).unwrap();
    let multiply = graph.add(NodeKind::Multiply, [200., 0.]).unwrap();
    let p = graph.node_mut(point).unwrap();
    p.params.insert("x".into(), 3.);
    p.params.insert("y".into(), 7.);
    p.params.insert("z".into(), 11.);
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    let sum_out = PortRef::primary(sum);
    let mul_out = PortRef::primary(multiply);
    let mut document = PortProject::from_legacy(Project::new("wire audit", graph)).unwrap();
    document.connect(x, sum, "a").unwrap();
    document.connect(y, sum, "b").unwrap();
    let mut evaluator = PortEvaluator::default();
    let initial = evaluator
        .evaluate(&document, &[y, z, x], &|| false)
        .unwrap();
    assert_eq!(
        initial.outputs[&sum_out],
        Ok(Tree::single(Value::Number(10.)))
    );
    assert!(
        document
            .replace_input_wire(Some(x), Some(z), sum, "a")
            .unwrap()
    );
    let before = document.encode().unwrap();
    assert!(
        document
            .replace_input_wire(Some(x), Some(y), sum, "a")
            .is_err()
    );
    assert!(
        document
            .replace_input_wire(Some(z), Some(PortRef::primary(point)), sum, "a")
            .is_err()
    );
    assert!(
        document
            .replace_input_wire(
                Some(z),
                Some(PortRef {
                    node: point,
                    port: 999,
                }),
                sum,
                "a",
            )
            .is_err()
    );
    assert_eq!(document.encode().unwrap(), before);
    assert!(
        !document
            .replace_input_wire(Some(z), Some(z), sum, "a")
            .unwrap()
    );
    assert_eq!(document.encode().unwrap(), before);
    let changed = evaluator
        .evaluate(&document, &[x, y, z], &|| false)
        .unwrap();
    assert_eq!(
        changed.outputs[&sum_out],
        Ok(Tree::single(Value::Number(18.)))
    );

    // Fixture only: stage a two-edge insertion, never publish a partial edit.
    // This does not assert that the normal canvas implements tagged insertion.
    let mut rejected = document.clone();
    rejected.connect(z, multiply, "a").unwrap();
    assert!(
        rejected
            .replace_input_wire(Some(x), Some(mul_out), sum, "a")
            .is_err()
    );
    assert_eq!(document.encode().unwrap(), before);
    let mut inserted = document.clone();
    inserted.connect(z, multiply, "a").unwrap();
    assert!(
        inserted
            .replace_input_wire(Some(z), Some(mul_out), sum, "a")
            .unwrap()
    );
    let reopened = PortProject::decode(&inserted.encode().unwrap()).unwrap();
    assert_eq!(reopened, inserted);
    assert!(reopened.to_legacy().is_err());
    let result = evaluator
        .evaluate(&reopened, &[z, x, y], &|| false)
        .unwrap();
    assert_eq!(result.outputs[&x], Ok(Tree::single(Value::Number(3.))));
    assert_eq!(result.outputs[&y], Ok(Tree::single(Value::Number(7.))));
    assert_eq!(result.outputs[&z], Ok(Tree::single(Value::Number(11.))));
    assert_eq!(
        result.outputs[&mul_out],
        Ok(Tree::single(Value::Number(22.)))
    );
    assert_eq!(
        result.outputs[&sum_out],
        Ok(Tree::single(Value::Number(29.)))
    );
    assert!(
        reopened
            .wires
            .iter()
            .any(|wire| { wire.from == y && wire.to == sum && wire.input == "b" })
    );
}

#[test]
fn wildcard_acceptance_does_not_convert_curve_to_number() {
    let mut graph = Graph::default();
    let curve = graph.add(NodeKind::Circle, [0., 0.]).unwrap();
    let relay = graph.add(NodeKind::Reroute, [200., 0.]).unwrap();
    let sum = graph.add(NodeKind::Add, [400., 0.]).unwrap();
    graph.connect(curve, relay, "value").unwrap();
    graph.connect(relay, sum, "a").unwrap();
    let doc = PortProject::from_legacy(Project::new("wildcard", graph)).unwrap();
    let before = doc.encode().unwrap();
    let result = PortEvaluator::default()
        .evaluate(&doc, &[PortRef::primary(sum)], &|| false)
        .unwrap();
    assert!(result.outputs[&PortRef::primary(relay)].is_ok());
    assert!(result.outputs[&PortRef::primary(sum)].is_err());
    assert_eq!(doc.encode().unwrap(), before);
}
