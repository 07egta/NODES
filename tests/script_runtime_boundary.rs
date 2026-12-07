//! Regression tests for the script-only host boundary.
use nodes::model::{Curve, Graph, MAX_ITEMS, Mesh, NodeKind, Value};
use nodes::script::{ScriptInputs, run_script};
use std::sync::Arc;

fn run(source: &str) -> Result<nodes::model::Tree, String> {
    run_script(source, &ScriptInputs::default(), &|| false)
}

#[test]
fn explicit_outputs_preserve_order_and_empty_branches() {
    let source = "#{outputs: [42, [1, 2], [], point(3, 4, 5)]}";
    let tree = run(source).unwrap();
    assert_eq!(tree.branches.len(), 4);
    assert_eq!(tree.branches[&vec![0]], vec![Value::Number(42.)]);
    assert_eq!(
        tree.branches[&vec![1]],
        vec![Value::Number(1.), Value::Number(2.)]
    );
    assert!(tree.branches[&vec![2]].is_empty());
    assert_eq!(tree.branches[&vec![3]], vec![Value::Point([3., 4., 5.])]);
    assert_eq!(run(source).unwrap(), tree);
    assert_eq!(run("[1, 2]").unwrap().branches.len(), 1);
}

#[test]
fn multiple_results_are_atomic_and_restricted_to_explicit_map() {
    for source in [
        "#{outputs: []}",
        "#{outputs: 1}",
        "#{outputs: [1, true]}",
        "#{outputs: [1], extra: 2}",
        "#{other: [1]}",
        "[[1, 2], [3]]",
        "let x = []; for i in 0..257 { x.push(i); } #{outputs: x}",
    ] {
        assert!(run(source).is_err(), "{source}");
    }
}

#[test]
fn multiple_results_reach_the_existing_graph_as_a_tree() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Script, [0., 0.]).unwrap();
    graph.node_mut(id).unwrap().script = "#{outputs: [a, [b, c], point(1, 2, 3)]}".into();
    let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.branches[&vec![0]], vec![Value::Number(8.)]);
    assert_eq!(
        tree.branches[&vec![1]],
        vec![Value::Number(30.), Value::Number(25.)]
    );
    assert_eq!(tree.branches[&vec![2]], vec![Value::Point([1., 2., 3.])]);
}

#[test]
fn direct_host_inputs_are_bounded_even_if_the_script_ignores_them() {
    for list in [vec![0.; MAX_ITEMS + 1], vec![f64::NAN], vec![f64::INFINITY]] {
        let mut inputs = ScriptInputs::default();
        inputs.numbers[0] = list;
        assert!(run_script("1", &inputs, &|| false).is_err());
    }
    let mut inputs = ScriptInputs::default();
    inputs.numbers[0] = vec![0.; MAX_ITEMS];
    assert!(run_script("a.len()", &inputs, &|| false).is_ok());
    inputs.geometry = Some(vec![Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.]; MAX_ITEMS + 1],
        ..Curve::default()
    }))]);
    assert!(run_script("1", &inputs, &|| false).is_err());
}

#[test]
fn invalid_host_geometry_is_rejected_before_native_merge() {
    let inputs = ScriptInputs {
        geometry: Some(vec![Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.]],
            triangles: vec![[u32::MAX, 0, 0]],
        }))]),
        ..ScriptInputs::default()
    };
    let error = run_script("mesh_merge(g, g)", &inputs, &|| false).unwrap_err();
    assert!(error.contains("頂点番号"), "{error}");
}

#[test]
fn cancellation_during_input_validation_does_not_publish_a_result() {
    let inputs = ScriptInputs {
        numbers: [vec![1.; 1024], vec![], vec![], vec![]],
        geometry: None,
    };
    let calls = std::cell::Cell::new(0);
    let result = run_script("1", &inputs, &|| {
        calls.set(calls.get() + 1);
        calls.get() > 20
    });
    assert!(result.unwrap_err().contains("停止"));
}

#[test]
fn runtime_and_parse_errors_include_location_when_available() {
    for source in ["let x = 1;\nlet y = ;", "let x = 1;\nmissing + x"] {
        let error = run(source).unwrap_err();
        assert!(error.contains("2 行目"), "{error}");
        assert!(error.contains("列目"), "{error}");
    }
}

#[test]
fn native_array_budget_is_cumulative() {
    let error = run("for i in 0..100 { let x = linspace(0, 1, 16384); } 1")
        .unwrap_err();
    assert!(error.contains("合計") || error.contains("上限"), "{error}");
}

#[test]
fn external_capabilities_are_not_registered() {
    for source in [
        "read_file(\"test.txt\")",
        "write_file(\"test.txt\", \"x\")",
        "http_get(\"https://example.com\")",
        "getenv(\"PATH\")",
        "system(\"echo test\")",
        "eval(\"1 + 2\")",
        "import \"test\" as t; 1",
        "timestamp()",
    ] {
        assert!(run(source).is_err(), "{source}");
    }
}
