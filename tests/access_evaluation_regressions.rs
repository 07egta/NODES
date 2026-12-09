//! Independent adapter contracts at the graph boundary, including empty lists.
//! These regressions require the root engine/API fixes; they do not claim GH parity.
//!
//! Input presence comparison (#1042): the public GH1 SDK distinguishes source
//! collection from unconnected/custom collection, persistent defaults, and
//! optional inputs. References (consulted 2026-12-08 JST):
//! - <https://developer.rhino3d.com/api/grasshopper/html/T_Grasshopper_Kernel_GH_Param_1.htm>
//! - <https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_Kernel_GH_Component_GH_InputParamManager_AddIntegerParameter_1.htm>
//! - <https://developer.rhino3d.com/api/grasshopper/html/P_Grasshopper_Kernel_GH_Param_1_Optional.htm>
//! - <https://grasshopperdocs.com/components/grasshoppersets/shiftList.html>
//!
//! The numeric defaults, exact paths, error representation and zero-length
//! list result asserted below are NODES contracts, not observed GH captures.
//! GH component-specific optional flags, empty-branch topology, and null items
//! require separate GH1 runtime fixtures; do not infer them from the SDK alone.
use nodes::{
    engine::Evaluator,
    graph_api::{self, API_VERSION, Edit, Request},
    model::{Graph, NodeId, NodeKind as K, Tree, Value},
};

fn connect(graph: &mut Graph, source: NodeId, target: NodeId, input: usize) {
    let key = graph.node(target).unwrap().kind.spec().inputs[input].key;
    graph.connect(source, target, key).unwrap();
}

fn numeric_lists() -> (Graph, NodeId, NodeId) {
    let mut graph = Graph::default();
    let source = graph.add(K::Series, [0.; 2]).unwrap();
    graph.node_mut(source).unwrap().params.extend([
        ("start".into(), 10.),
        ("step".into(), 10.),
        ("count".into(), 2.),
    ]);
    let empty = graph.add(K::SubList, [200., 0.]).unwrap();
    connect(&mut graph, source, empty, 0);
    graph
        .node_mut(empty)
        .unwrap()
        .params
        .insert("count".into(), 0.);
    (graph, source, empty)
}

fn output(graph: &Graph, id: NodeId) -> Result<Tree, String> {
    graph.validate().unwrap();
    let mut evaluation = Evaluator::default().evaluate(graph, &|| false);
    assert!(!evaluation.cancelled);
    evaluation.outputs.remove(&id).expect("node was evaluated")
}

#[test]
fn no_cull_replace_or_insert_indices_preserve_the_original_list() {
    for kind in [K::CullIndex, K::ReplaceItems, K::InsertItems] {
        let (mut graph, source, empty) = numeric_lists();
        let target = graph.add(kind, [400., 0.]).unwrap();
        connect(&mut graph, source, target, 0);
        connect(&mut graph, empty, target, 1);
        if kind != K::CullIndex {
            connect(&mut graph, source, target, 2);
        }
        let result = output(&graph, target).unwrap();
        assert_eq!(
            result.branches,
            [(vec![0], vec![Value::Number(10.), Value::Number(20.)])].into(),
            "an empty index list must perform zero edits: {kind:?}"
        );
    }
}

#[test]
fn no_curve_shatter_parameters_preserve_one_complete_exact_curve() {
    let (mut graph, _, empty) = numeric_lists();
    let circle = graph.add(K::Circle, [0., 200.]).unwrap();
    graph
        .node_mut(circle)
        .unwrap()
        .params
        .insert("radius".into(), 2.);
    let shatter = graph.add(K::CurveShatter, [400., 200.]).unwrap();
    connect(&mut graph, circle, shatter, 0);
    connect(&mut graph, empty, shatter, 1);
    let result = output(&graph, shatter).unwrap();
    let branch = result.branches.get(&vec![0]).unwrap();
    assert_eq!(
        branch.len(),
        1,
        "zero cuts produce one curve, not zero curves"
    );
    let Value::Curve(curve) = &branch[0] else {
        panic!("expected a curve")
    };
    assert!(curve.geometry.is_some());
    let length = graph.add(K::CurveLength, [600., 200.]).unwrap();
    connect(&mut graph, shatter, length, 0);
    let length = output(&graph, length).unwrap().branches[&vec![0]][0]
        .number()
        .unwrap();
    assert!((length - 2. * std::f64::consts::TAU).abs() < 1e-8);
}

#[test]
fn an_empty_first_item_setting_still_propagates_an_empty_branch() {
    let (mut graph, source, empty) = numeric_lists();
    let shifted = graph.add(K::ShiftList, [400., 0.]).unwrap();
    connect(&mut graph, source, shifted, 0);
    connect(&mut graph, empty, shifted, 1);
    assert_eq!(
        output(&graph, shifted).unwrap().branches,
        [(vec![0], vec![])].into()
    );
}

#[test]
fn single_item_shape_access_rejects_empty_and_multiple_shapes() {
    let (mut graph, _, empty) = numeric_lists();
    let point = graph.add(K::Point, [0., 200.]).unwrap();
    let circle = graph.add(K::Circle, [0., 400.]).unwrap();
    let two = graph.add(K::LinearArray, [200., 400.]).unwrap();
    graph
        .node_mut(two)
        .unwrap()
        .params
        .insert("count".into(), 2.);
    connect(&mut graph, circle, two, 0);
    for shapes in [empty, two] {
        let array = graph.add(K::PointArray, [400., 200.]).unwrap();
        connect(&mut graph, point, array, 0);
        connect(&mut graph, shapes, array, 1);
        assert!(
            output(&graph, array).is_err(),
            "SingleItem requires exactly one shape"
        );
    }
}

#[test]
fn api_rejects_duplicate_connections_through_legacy_aliases_atomically() {
    for (alias, canonical) in [("points", "candidates"), ("targets", "queries")] {
        let mut graph = Graph::default();
        let first = graph.add(K::Point, [0.; 2]).unwrap();
        let second = graph.add(K::Point, [0., 200.]).unwrap();
        let closest = graph.add(K::ClosestPoint, [200., 0.]).unwrap();
        let before = graph.clone();
        let request = Request {
            api_version: API_VERSION,
            edits: vec![
                Edit::Connect {
                    from: first.to_string(),
                    to: closest.to_string(),
                    input: alias.into(),
                },
                Edit::Connect {
                    from: second.to_string(),
                    to: closest.to_string(),
                    input: canonical.into(),
                },
            ],
        };
        assert!(
            graph_api::apply(&mut graph, &request).is_err(),
            "both spellings name one input"
        );
        assert_eq!(graph, before, "rejection must preserve the caller's graph");
    }
}

#[test]
fn required_list_presence_distinguishes_no_wire_empty_branch_and_no_branches() {
    let (mut graph, source, empty) = numeric_lists();
    let length = graph.add(K::ListLength, [400., 0.]).unwrap();

    assert!(
        output(&graph, length).is_err(),
        "required input has no wire"
    );
    graph.connect(source, length, "list").unwrap();
    assert_eq!(
        output(&graph, length).unwrap(),
        Tree::single(Value::Number(2.))
    );

    // Prove the producer's explicit empty branch independently of List Length.
    assert_eq!(
        output(&graph, empty).unwrap().branches,
        [(vec![0], vec![])].into()
    );
    graph.connect(empty, length, "list").unwrap();
    assert_eq!(
        output(&graph, length).unwrap(),
        Tree::single(Value::Number(0.))
    );

    // A disabled source produces no branches, not one empty list.
    graph.node_mut(empty).unwrap().off = true;
    assert_eq!(output(&graph, empty).unwrap(), Tree::default());
    assert_eq!(output(&graph, length).unwrap(), Tree::default());

    graph.disconnect(length, "list");
    assert!(
        output(&graph, length).is_err(),
        "disconnect is not an empty tree"
    );
}

#[test]
fn item_input_uses_local_default_only_without_a_wire() {
    let (mut graph, _, empty) = numeric_lists();
    let add = graph.add(K::Add, [400., 0.]).unwrap();
    let zero = graph.add(K::Number, [200., 200.]).unwrap();
    graph
        .node_mut(zero)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    graph.node_mut(add).unwrap().params.insert("a".into(), 3.);
    graph.node_mut(add).unwrap().params.remove("b");

    // Hard-coded arithmetic oracle: B's NODES declaration defaults to 10.
    assert_eq!(
        output(&graph, add).unwrap(),
        Tree::single(Value::Number(13.))
    );
    graph.node_mut(add).unwrap().params.insert("b".into(), 5.);
    assert_eq!(
        output(&graph, add).unwrap(),
        Tree::single(Value::Number(8.))
    );

    // A connected zero is a value; a connected empty branch is not zero.
    graph.connect(zero, add, "b").unwrap();
    assert_eq!(
        output(&graph, add).unwrap(),
        Tree::single(Value::Number(3.))
    );
    graph.connect(empty, add, "b").unwrap();
    assert_eq!(
        output(&graph, add).unwrap().branches,
        [(vec![0], vec![])].into()
    );

    // The retained local value is restored only after disconnecting.
    assert_eq!(graph.node(add).unwrap().params.get("b"), Some(&5.));
    graph.disconnect(add, "b");
    assert_eq!(
        output(&graph, add).unwrap(),
        Tree::single(Value::Number(8.))
    );
}

#[test]
fn first_item_setting_distinguishes_default_zero_empty_and_failed_source() {
    let (mut graph, source, empty) = numeric_lists();
    let shifted = graph.add(K::ShiftList, [400., 0.]).unwrap();
    graph.connect(source, shifted, "list").unwrap();
    graph.node_mut(shifted).unwrap().params.remove("offset");

    // NODES defaults: shift by 1 and wrap. Explicit zero means no shift.
    let rotated = Tree {
        branches: [(vec![0], vec![Value::Number(20.), Value::Number(10.)])].into(),
    };
    let unchanged = Tree {
        branches: [(vec![0], vec![Value::Number(10.), Value::Number(20.)])].into(),
    };
    assert_eq!(output(&graph, shifted).unwrap(), rotated);
    graph
        .node_mut(shifted)
        .unwrap()
        .params
        .insert("offset".into(), 0.);
    assert_eq!(output(&graph, shifted).unwrap(), unchanged);

    // Retain a nonzero local offset while connecting an empty source.
    graph
        .node_mut(shifted)
        .unwrap()
        .params
        .insert("offset".into(), 1.);
    graph.connect(empty, shifted, "offset").unwrap();
    assert_eq!(
        output(&graph, shifted).unwrap().branches,
        [(vec![0], vec![])].into()
    );
    graph.node_mut(empty).unwrap().off = true;
    assert_eq!(output(&graph, empty).unwrap(), Tree::default());
    assert_eq!(
        output(&graph, shifted).unwrap().branches,
        [(vec![0], vec![])].into()
    );

    let bad = graph.add(K::Divide, [200., 200.]).unwrap();
    graph.node_mut(bad).unwrap().params.insert("b".into(), 0.);
    assert!(output(&graph, bad).is_err());
    graph.connect(bad, shifted, "offset").unwrap();
    assert!(
        output(&graph, shifted).is_err(),
        "upstream error must not use the default"
    );
    graph.disconnect(shifted, "offset");
    assert_eq!(output(&graph, shifted).unwrap(), rotated);
}
