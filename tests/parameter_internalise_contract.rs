//! Parameter-specific fixtures for the existing "fix value" operation (Issue #76).
//! These exercise the public v1 graph/evaluator, not a new GH persistent-data API.
//! Literal expectations are independent of the captured output. No codec edits.
use nodes::{
    engine::Evaluator,
    model::{Curve, Graph, Mesh, NodeId, NodeKind as K, Tree, Value},
    persistence::{Project, decode_project},
};
use std::sync::Arc;

fn add(graph: &mut Graph, kind: K) -> Result<NodeId, String> {
    graph.add(kind, [0.; 2])
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) -> Result<(), String> {
    graph
        .node_mut(id)
        .ok_or("missing fixture node")?
        .params
        .insert(key.into(), value);
    Ok(())
}

fn output(evaluator: &mut Evaluator, graph: &Graph, id: NodeId) -> Result<Tree, String> {
    let mut evaluated = evaluator.evaluate(graph, &|| false);
    assert!(!evaluated.cancelled);
    evaluated
        .outputs
        .remove(&id)
        .ok_or_else(|| format!("missing output {id}"))?
}

fn numbers(values: &[f64]) -> Tree {
    let items = values.iter().copied().map(Value::Number).collect();
    Tree {
        branches: [(vec![0], items)].into(),
    }
}

#[test]
fn integer_parameter_retains_list_and_downstream_across_recalculation() -> Result<(), String> {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Series)?;
    let parameter = add(&mut graph, K::ParamInteger)?;
    let downstream = add(&mut graph, K::Number)?;
    set(&mut graph, source, "start", -3.)?;
    set(&mut graph, source, "step", 3.)?;
    set(&mut graph, source, "count", 4.)?;
    set(&mut graph, parameter, "value", 17.)?;
    graph.connect(source, parameter, "value")?;
    graph.connect(parameter, downstream, "value")?;
    let mut evaluator = Evaluator::default();
    let expected = numbers(&[-3., 0., 3., 6.]);
    let captured = output(&mut evaluator, &graph, parameter)?;
    assert_eq!(captured, expected);
    assert_eq!(output(&mut evaluator, &graph, downstream)?, expected);

    // Ordinary disconnection is not an internalise operation.
    graph.disconnect(parameter, "value");
    assert_eq!(
        output(&mut evaluator, &graph, parameter)?,
        Tree::single(Value::Number(17.))
    );
    graph.connect(source, parameter, "value")?;
    let captured = output(&mut evaluator, &graph, parameter)?;
    assert_eq!(captured, expected);
    graph.bake_node(parameter, &captured)?;
    let fixed = graph.node(parameter).ok_or("missing parameter")?;
    assert!(fixed.inputs.is_empty());
    let snapshot = fixed.baked.as_ref().ok_or("missing snapshot")?;
    assert_eq!(snapshot.inputs.get("value"), Some(&source));
    let consumer = graph.node(downstream).ok_or("missing downstream")?;
    assert_eq!(consumer.inputs.get("value"), Some(&parameter));
    set(&mut graph, source, "start", 30.)?;
    graph.validate()?;
    assert_eq!(output(&mut evaluator, &graph, parameter)?, expected);
    assert_eq!(output(&mut evaluator, &graph, downstream)?, expected);
    let fresh = output(&mut Evaluator::default(), &graph, downstream)?;
    assert_eq!(fresh, expected);

    // Use the existing v1 reader/writer without changing the codec.
    let project = Project::new("parameter snapshot", graph.clone());
    let bytes = serde_json::to_vec(&project).map_err(|error| error.to_string())?;
    let mut reopened = decode_project(&bytes)?.graph;
    let restored = output(&mut Evaluator::default(), &reopened, downstream)?;
    assert_eq!(restored, expected);
    reopened.unbake_node(parameter)?;
    let resumed = output(&mut Evaluator::default(), &reopened, downstream)?;
    assert_eq!(resumed, numbers(&[30., 33., 36., 39.]));

    // Current NODES unfix restores the old wire; it is not GH persistent fallback.
    graph.unbake_node(parameter)?;
    assert_eq!(
        output(&mut evaluator, &graph, downstream)?,
        numbers(&[30., 33., 36., 39.])
    );
    Ok(())
}

#[test]
fn point_parameter_needs_explicit_capture_and_survives_source_deletion() -> Result<(), String> {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Point)?;
    let parameter = add(&mut graph, K::ParamPoint)?;
    let downstream = add(&mut graph, K::ParamPoint)?;
    set(&mut graph, source, "x", -2.)?;
    set(&mut graph, source, "y", 4.)?;
    set(&mut graph, source, "z", 9.)?;
    graph.connect(source, parameter, "point")?;
    graph.connect(parameter, downstream, "point")?;
    let mut evaluator = Evaluator::default();
    let expected = Tree::single(Value::Point([-2., 4., 9.]));
    assert_eq!(output(&mut evaluator, &graph, downstream)?, expected);
    graph.disconnect(parameter, "point");
    assert!(output(&mut evaluator, &graph, parameter).is_err());
    assert!(output(&mut evaluator, &graph, downstream).is_err());

    graph.connect(source, parameter, "point")?;
    let captured = output(&mut evaluator, &graph, parameter)?;
    assert_eq!(captured, expected);
    graph.bake_node(parameter, &captured)?;
    let before = graph.clone();
    // Snapshot mode currently forbids reconnecting until unfix.
    assert!(graph.connect(source, parameter, "point").is_err());
    assert_eq!(graph, before);
    graph.remove(source);
    graph.validate()?;
    assert_eq!(output(&mut evaluator, &graph, downstream)?, expected);
    let fresh = output(&mut Evaluator::default(), &graph, downstream)?;
    assert_eq!(fresh, expected);
    graph.unbake_node(parameter)?;
    assert!(output(&mut evaluator, &graph, parameter).is_err());
    Ok(())
}

#[test]
fn sparse_point_snapshot_keeps_duplicates_and_empty_branches() -> Result<(), String> {
    // Synthetic typed snapshot: isolates storage from upstream path matching.
    let expected = Tree {
        branches: [
            (
                vec![2, 3],
                vec![
                    Value::Point([1., 2., 3.]),
                    Value::Point([-4., 0., 8.]),
                    Value::Point([1., 2., 3.]),
                ],
            ),
            (vec![5], vec![]),
            (vec![9, 1], vec![Value::Point([0., 0., -1.])]),
        ]
        .into(),
    };
    let mut graph = Graph::default();
    let parameter = add(&mut graph, K::ParamPoint)?;
    graph.bake_node(parameter, &expected)?;
    graph.validate()?;
    let mut evaluator = Evaluator::default();
    assert_eq!(output(&mut evaluator, &graph, parameter)?, expected);
    assert_eq!(output(&mut evaluator, &graph, parameter)?, expected);
    graph.unbake_node(parameter)?;
    let empty = Tree::default();
    graph.bake_node(parameter, &empty)?;
    assert_eq!(output(&mut evaluator, &graph, parameter)?, empty);
    graph.unbake_node(parameter)?;
    let empty_branch = Tree {
        branches: [(vec![5], vec![])].into(),
    };
    graph.bake_node(parameter, &empty_branch)?;
    assert_eq!(output(&mut evaluator, &graph, parameter)?, empty_branch);
    assert_ne!(empty, empty_branch);
    Ok(())
}

#[test]
fn typed_mesh_and_polyline_snapshots_are_not_coerced_to_numbers() -> Result<(), String> {
    // Synthetic source values; exact NURBS/B-rep persistence has separate owners.
    let mesh = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    let curve = Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [2., 1., 0.], [3., 4., 0.]],
        closed: false,
        geometry: None,
    }));
    for (kind, key, value) in [
        (K::ParamMesh, "mesh", mesh),
        (K::ParamCurve, "curve", curve),
    ] {
        let mut graph = Graph::default();
        let source = add(&mut graph, kind)?;
        let parameter = add(&mut graph, kind)?;
        let expected = Tree::single(value);
        graph.bake_node(source, &expected)?;
        graph.connect(source, parameter, key)?;
        let mut evaluator = Evaluator::default();
        let captured = output(&mut evaluator, &graph, parameter)?;
        assert_eq!(captured, expected);
        graph.bake_node(parameter, &captured)?;
        graph.remove(source);
        graph.validate()?;
        let fresh = output(&mut Evaluator::default(), &graph, parameter)?;
        assert_eq!(fresh, expected);
    }
    Ok(())
}

#[test]
fn invalid_numeric_snapshot_does_not_cut_live_parameter_wire() -> Result<(), String> {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Number)?;
    let parameter = add(&mut graph, K::ParamBoolean)?;
    set(&mut graph, source, "value", -2.)?;
    graph.connect(source, parameter, "value")?;
    let before = graph.clone();
    let invalid = Tree::single(Value::Number(f64::NAN));
    assert!(graph.bake_node(parameter, &invalid).is_err());
    assert_eq!(graph, before);
    assert_eq!(
        output(&mut Evaluator::default(), &graph, parameter)?,
        Tree::single(Value::Number(1.))
    );
    Ok(())
}

// Explicit future regression, intentionally not counted as a passing test.
// The low-level v1 bake API encodes a caller-provided Tree without checking
// the declared output type. It may bypass the typed Parameter evaluation.
#[test]
#[ignore = "known v1 typed-snapshot admission gap; coordinate with graph/persistence owners"]
fn wrong_type_snapshot_must_be_rejected_before_cutting_parameter_wire() -> Result<(), String> {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Point)?;
    let parameter = add(&mut graph, K::ParamPoint)?;
    graph.connect(source, parameter, "point")?;
    let before = graph.clone();
    let result = graph.bake_node(parameter, &Tree::single(Value::Number(42.)));
    assert!(
        result.is_err(),
        "point parameter admitted a numeric snapshot"
    );
    assert_eq!(graph, before);
    Ok(())
}
