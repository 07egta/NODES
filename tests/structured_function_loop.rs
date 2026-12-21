use nodes::cluster::{ClusterDef, ClusterPort};
use nodes::function_graph::structured_loop::{LoopPlan, MAX_LOOP_STEPS, Termination};
use nodes::function_graph::{
    FunctionCall, FunctionDefinition, FunctionInput, FunctionLibrary, FunctionOutput, FunctionRef,
};
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Duration;

fn number(value: f64) -> Tree {
    Tree::single(Value::Number(value))
}

fn reference() -> FunctionRef {
    FunctionRef {
        id: "test.feedback".into(),
        major: 1,
        minor: 0,
    }
}

fn port(node: NodeId, key: &str) -> ClusterPort {
    ClusterPort {
        node,
        key: key.into(),
        label: key.into(),
        additional_targets: Vec::new(),
    }
}

fn nested() -> (Graph, Vec<FunctionInput>, Vec<FunctionOutput>) {
    let mut child = Graph::default();
    let add = child.add(NodeKind::Add, [0., 0.]).unwrap();
    child.node_mut(add).unwrap().params.insert("b".into(), 1.);
    let mut root = Graph::default();
    let x = root.add(NodeKind::Cluster, [0., 0.]).unwrap();
    let y = root.add(NodeKind::Cluster, [0., 100.]).unwrap();
    for id in [x, y] {
        root.node_mut(id).unwrap().cluster = Some(1);
    }
    let graph = Graph {
        clusters: vec![
            ClusterDef {
                id: 1,
                name: "Increment".into(),
                graph: child,
                inputs: vec![port(add, "a")],
                output: add,
            },
            ClusterDef {
                id: 2,
                name: "Two independent instances".into(),
                graph: root,
                inputs: vec![port(x, "in0"), port(y, "in0")],
                output: x,
            },
        ],
        ..Graph::default()
    };
    let inputs = ["x", "y"]
        .into_iter()
        .enumerate()
        .map(|(slot, name)| FunctionInput {
            name: name.into(),
            slot,
            kind: DataType::Number,
            default: None,
        })
        .collect();
    let outputs = [("next_x", x), ("next_y", y)]
        .into_iter()
        .map(|(name, node)| FunctionOutput {
            name: name.into(),
            node,
            kind: DataType::Number,
        })
        .collect();
    (graph, inputs, outputs)
}

fn library() -> FunctionLibrary {
    let (graph, inputs, outputs) = nested();
    let def = FunctionDefinition::from_cluster(&graph, 2, reference(), inputs, outputs).unwrap();
    let restored = FunctionDefinition::decode(&def.encode().unwrap()).unwrap();
    let mut library = FunctionLibrary::default();
    library.register(restored).unwrap();
    library
}

fn call(x: f64, y: f64) -> FunctionCall {
    FunctionCall {
        target: reference(),
        arguments: BTreeMap::from([("x".into(), number(x)), ("y".into(), number(y))]),
    }
}

fn plan() -> LoopPlan {
    LoopPlan {
        feedback: BTreeMap::from([("x".into(), "next_x".into()), ("y".into(), "next_y".into())]),
        max_steps: 3,
        time_limit: Duration::from_secs(2),
        stop_output: None,
    }
}

#[test]
fn nested_multi_output_feedback_is_simultaneous_and_calls_are_isolated() {
    let library = library();
    let mut plan = plan();
    // Cross the feedback paths: (x,y) -> (y+1,x+1).
    plan.feedback.insert("x".into(), "next_y".into());
    plan.feedback.insert("y".into(), "next_x".into());
    let first = library
        .invoke_loop(call(2., 10.), &plan, &|| false)
        .unwrap();
    assert_eq!(first.iterations, 3);
    assert_eq!(first.termination, Termination::FixedCount);
    assert_eq!(first.outputs["next_x"], number(5.));
    assert_eq!(first.outputs["next_y"], number(13.));
    let second = library
        .invoke_loop(call(20., 100.), &plan, &|| false)
        .unwrap();
    assert_eq!(second.outputs["next_x"], number(23.));
    assert_eq!(second.outputs["next_y"], number(103.));
    assert_eq!(
        library
            .invoke_loop(call(2., 10.), &plan, &|| false)
            .unwrap(),
        first
    );
}

#[test]
fn stop_is_post_update_and_exhaustion_is_not_convergence() {
    let library = library();
    let mut plan = plan();
    plan.stop_output = Some("next_x".into());
    let result = library
        .invoke_loop(call(-1., 10.), &plan, &|| false)
        .unwrap();
    assert_eq!(result.iterations, 2);
    assert_eq!(result.termination, Termination::ConditionMet);
    assert_eq!(result.outputs["next_x"], number(1.));
    assert_eq!(result.outputs["next_y"], number(12.));
    plan.max_steps = 1;
    assert!(
        library
            .invoke_loop(call(-1., 10.), &plan, &|| false)
            .unwrap_err()
            .contains("step limit")
    );
    assert_eq!(
        library
            .invoke_loop(call(2., 10.), &plan, &|| false)
            .unwrap()
            .iterations,
        1
    );
}

#[test]
fn invalid_bounds_feedback_and_stop_are_rejected() {
    let library = library();
    let mut invalid = plan();
    for steps in [0, MAX_LOOP_STEPS + 1] {
        invalid.max_steps = steps;
        assert!(
            library
                .invoke_loop(call(0., 0.), &invalid, &|| false)
                .is_err()
        );
    }
    invalid = plan();
    invalid.time_limit = Duration::ZERO;
    assert!(
        library
            .invoke_loop(call(0., 0.), &invalid, &|| false)
            .is_err()
    );
    invalid = plan();
    invalid.feedback.insert("x".into(), "absent".into());
    assert!(
        library
            .invoke_loop(call(0., 0.), &invalid, &|| false)
            .is_err()
    );
    invalid = plan();
    invalid.stop_output = Some("absent".into());
    assert!(
        library
            .invoke_loop(call(0., 0.), &invalid, &|| false)
            .is_err()
    );
}

#[test]
fn latched_cancellation_and_deadline_leave_no_state() {
    let library = library();
    let plan = plan();
    let checks = Cell::new(0);
    assert!(
        library
            .invoke_loop(call(1., 10.), &plan, &|| {
                checks.set(checks.get() + 1);
                checks.get() == 8
            })
            .is_err()
    );
    assert!(checks.get() >= 8);
    let mut short = plan.clone();
    short.time_limit = Duration::from_millis(1);
    let error = library
        .invoke_loop(call(1., 10.), &short, &|| {
            std::thread::sleep(Duration::from_millis(5));
            false
        })
        .unwrap_err();
    assert_eq!(error, nodes::optimization_nodes::TIMEOUT_ERROR);
    let result = library
        .invoke_loop(call(1., 10.), &plan, &|| false)
        .unwrap();
    assert_eq!(result.outputs["next_x"], number(4.));
    assert_eq!(result.outputs["next_y"], number(13.));
}

#[test]
fn recursive_snapshot_cannot_enter_loop_library() {
    let (mut graph, inputs, outputs) = nested();
    let child = &mut graph.clusters[0].graph;
    let back = child.add(NodeKind::Cluster, [100., 0.]).unwrap();
    child.node_mut(back).unwrap().cluster = Some(2);
    assert!(FunctionDefinition::from_cluster(&graph, 2, reference(), inputs, outputs).is_err());
}
