//! Graph-level tests for Mission 04; compiled by cargo test --all-targets.
use NodeKind::*;
use nodes::{
    engine::Evaluator,
    math_nodes,
    model::{Graph, NodeId, NodeKind, Value},
    persistence::Project,
};

fn node(g: &mut Graph, kind: NodeKind, settings: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0.0, 0.0]).unwrap();
    for &(key, value) in settings {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}
fn link(g: &mut Graph, from: NodeId, to: NodeId, key: &str) {
    g.connect(from, to, key).unwrap();
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} != {b}");
}

#[test]
fn registered_specs_have_stable_unique_serde_names() {
    let mut names = std::collections::BTreeSet::new();
    let mut count = 0;
    for &kind in NodeKind::all() {
        let name = serde_json::to_string(&kind).unwrap();
        assert!(names.insert(name.clone()), "duplicate identity {name}");
        assert_eq!(serde_json::from_str::<NodeKind>(&name).unwrap(), kind);
        if let Some(spec) = math_nodes::spec(kind) {
            count += 1;
            assert!(!spec.label.is_empty());
            assert_eq!(kind.spec().label, spec.label);
        }
    }
    // Keep a floor instead of an exact count while independent math families are added.
    assert!(
        count >= 90,
        "math node registry unexpectedly shrank: {count}"
    );
    assert_eq!(serde_json::to_string(&Range).unwrap(), "\"range\"");
    assert_eq!(serde_json::to_string(&Sine).unwrap(), "\"sine\"");
}

#[test]
fn gh_range_uses_step_count_and_preserves_old_range() {
    let mut g = Graph::default();
    let a = node(
        &mut g,
        GhRange,
        &[("start", 0.0), ("end", 1.0), ("steps", 4.0)],
    );
    let b = node(
        &mut g,
        Range,
        &[("start", 0.0), ("end", 1.0), ("count", 4.0)],
    );
    let ev = Evaluator::default().evaluate(&g, &|| false);
    let a = &ev.outputs[&a].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(a, &[0.0, 0.25, 0.5, 0.75, 1.0].map(Value::Number));
    assert_eq!(ev.outputs[&b].as_ref().unwrap().item_count(), 4);
}

#[test]
fn branch_paths_and_broadcast_are_preserved() {
    let mut g = Graph::default();
    let a = node(
        &mut g,
        GhRange,
        &[("start", 0.0), ("end", 1.0), ("steps", 4.0)],
    );
    let graft = node(&mut g, Graft, &[]);
    link(&mut g, a, graft, "geometry");
    let sum = node(&mut g, Summation, &[]);
    link(&mut g, graft, sum, "values");
    let add = node(&mut g, Add, &[("b", 10.0)]);
    link(&mut g, sum, add, "a");
    g.validate().unwrap();
    let ev = Evaluator::default().evaluate(&g, &|| false);
    let tree = ev.outputs[&add].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 5);
    for j in 0..5 {
        let values = &tree.branches[&vec![0, j]];
        assert_eq!(values.len(), 1);
        close(values[0].number().unwrap(), 10.0 + j as f64 * 0.25);
    }
}

#[test]
fn numeric_domain_and_vector_are_composable() {
    let mut g = Graph::default();
    let interval = node(&mut g, ConstructDomain, &[("start", 2.0), ("end", 10.0)]);
    let param = node(&mut g, GhRange, &[("steps", 2.0)]);
    let eval = node(&mut g, EvaluateDomain, &[]);
    link(&mut g, interval, eval, "domain");
    link(&mut g, param, eval, "t");
    let x = node(&mut g, UnitX, &[]);
    let y = node(&mut g, UnitY, &[]);
    let cross = node(&mut g, CrossProduct, &[]);
    link(&mut g, x, cross, "a");
    link(&mut g, y, cross, "b");
    let ev = Evaluator::default().evaluate(&g, &|| false);
    let v = &ev.outputs[&eval].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(v, &[2.0, 6.0, 10.0].map(Value::Number));
    assert_eq!(
        ev.outputs[&cross].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Point([0.0, 0.0, 1.0])]
    );
}

#[test]
fn boolean_gate_truth_tables_cover_binary_operators() {
    fn evaluate(kind: NodeKind, values: &[f64]) -> f64 {
        let owned: Vec<Value> = values.iter().copied().map(Value::Number).collect();
        let refs: Vec<&Value> = owned.iter().collect();
        math_nodes::run_item(kind, &refs, &|| false).unwrap()[0]
            .number()
            .unwrap()
    }

    let cases = [
        (0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0),
        (0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0),
        (1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0),
        (1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0),
    ];
    for (a, b, and, or, xor, nand, nor, xnor) in cases {
        for (kind, expected) in [
            (BoolAnd, and),
            (BoolOr, or),
            (BoolXor, xor),
            (BoolNand, nand),
            (BoolNor, nor),
            (BoolXnor, xnor),
        ] {
            assert_eq!(evaluate(kind, &[a, b]), expected, "{kind:?} for ({a}, {b})");
        }
    }
    for (input, expected) in [(0.0, 1.0), (1.0, 0.0)] {
        assert_eq!(evaluate(BoolNot, &[input]), expected);
    }

    for kind in [
        BoolAnd, BoolOr, BoolXor, BoolNot, BoolNand, BoolNor, BoolXnor,
    ] {
        assert!(
            NodeKind::all().contains(&kind),
            "{kind:?} missing from catalog"
        );
        assert!(math_nodes::spec(kind).is_some(), "{kind:?} has no spec");
        assert!(
            kind.spec()
                .inputs
                .iter()
                .all(|input| { !input.integer && input.min == -1e12 && input.max == 1e12 }),
            "{kind:?} must accept the ParamBoolean numeric domain"
        );
    }
    assert_eq!(serde_json::to_string(&BoolNand).unwrap(), "\"bool_nand\"");
    assert_eq!(serde_json::to_string(&BoolNor).unwrap(), "\"bool_nor\"");
    assert_eq!(serde_json::to_string(&BoolXnor).unwrap(), "\"bool_xnor\"");
}

#[test]
fn boolean_gates_match_param_boolean_nonzero_conversion() {
    let cases = [
        (0.0, 0.0),
        (-0.0, 0.0),
        (1.0, 1.0),
        (-1.0, 1.0),
        (0.5, 1.0),
        (-0.5, 1.0),
        (f64::from_bits(1), 1.0),
        (-f64::from_bits(1), 1.0),
    ];
    let mut graph = Graph::default();
    let mut checks = Vec::new();
    for (input, expected) in cases {
        let source = node(&mut graph, Number, &[("value", input)]);
        let cast = node(&mut graph, ParamBoolean, &[]);
        let not = node(&mut graph, BoolNot, &[]);
        link(&mut graph, source, cast, "value");
        link(&mut graph, source, not, "x");
        checks.push((cast, not, expected));
    }
    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    for (cast, not, expected) in checks {
        assert_eq!(
            evaluated.outputs[&cast].as_ref().unwrap().branches[&vec![0]],
            vec![Value::Number(expected)]
        );
        assert_eq!(
            evaluated.outputs[&not].as_ref().unwrap().branches[&vec![0]],
            vec![Value::Number(1.0 - expected)]
        );
    }

    let half = Value::Number(0.5);
    let negative = Value::Number(-2.0);
    let zero = Value::Number(0.0);
    assert_eq!(
        math_nodes::run_item(BoolAnd, &[&half, &negative], &|| false).unwrap(),
        vec![Value::Number(1.0)]
    );
    assert_eq!(
        math_nodes::run_item(BoolXor, &[&half, &zero], &|| false).unwrap(),
        vec![Value::Number(1.0)]
    );
}

#[test]
fn boolean_gates_reject_nonfinite_wrong_type_and_missing_inputs() {
    let zero = Value::Number(0.0);
    let invalid_values = [
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Number(f64::NEG_INFINITY),
        Value::Point([0.0; 3]),
    ];
    for invalid in invalid_values {
        for kind in [BoolAnd, BoolOr, BoolXor, BoolNand, BoolNor, BoolXnor] {
            assert!(
                math_nodes::run_item(kind, &[&invalid, &zero], &|| false).is_err(),
                "{kind:?} accepted {invalid:?}"
            );
        }
        assert!(
            math_nodes::run_item(BoolNot, &[&invalid], &|| false).is_err(),
            "NOT accepted {invalid:?}"
        );
    }
    assert!(math_nodes::run_item(BoolAnd, &[], &|| false).is_err());
    assert!(math_nodes::run_item(BoolAnd, &[&zero], &|| false).is_err());
    assert!(math_nodes::run_item(BoolNot, &[], &|| false).is_err());
}

#[test]
fn boolean_gate_graph_maps_two_inputs_and_preserves_empty_branches() {
    let mut graph = Graph::default();
    let a = node(
        &mut graph,
        Series,
        &[("start", 0.0), ("step", 1.0), ("count", 2.0)],
    );
    let b = node(
        &mut graph,
        Series,
        &[("start", 1.0), ("step", -1.0), ("count", 2.0)],
    );
    let and = node(&mut graph, BoolAnd, &[]);
    let or = node(&mut graph, BoolOr, &[]);
    let xor = node(&mut graph, BoolXor, &[]);
    let nand = node(&mut graph, BoolNand, &[]);
    let nor = node(&mut graph, BoolNor, &[]);
    let xnor = node(&mut graph, BoolXnor, &[]);
    let not = node(&mut graph, BoolNot, &[]);
    for gate in [and, or, xor, nand, nor, xnor] {
        link(&mut graph, a, gate, "a");
        link(&mut graph, b, gate, "b");
    }
    link(&mut graph, a, not, "x");
    graph.validate().unwrap();

    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    for (gate, expected) in [
        (and, vec![0.0, 0.0]),
        (or, vec![1.0, 1.0]),
        (xor, vec![1.0, 1.0]),
        (nand, vec![1.0, 1.0]),
        (nor, vec![0.0, 0.0]),
        (xnor, vec![0.0, 0.0]),
        (not, vec![1.0, 0.0]),
    ] {
        assert_eq!(
            evaluated.outputs[&gate].as_ref().unwrap().branches[&vec![0]],
            expected.into_iter().map(Value::Number).collect::<Vec<_>>()
        );
    }

    graph
        .node_mut(a)
        .unwrap()
        .params
        .insert("count".into(), 0.0);
    let empty = Evaluator::default().evaluate(&graph, &|| false);
    for gate in [and, or, xor, nand, nor, xnor, not] {
        let tree = empty.outputs[&gate].as_ref().unwrap();
        assert_eq!(tree.item_count(), 0, "{gate:?}");
        assert_eq!(tree.branches.len(), 1, "{gate:?}");
        assert!(
            tree.branches[&vec![0]].is_empty(),
            "{gate:?} must preserve the empty branch"
        );
    }
}

#[test]
fn mapper_recomputes_downstream_and_round_trips_project() {
    let mut g = Graph::default();
    let m = node(&mut g, GraphMapper, &[("x", 0.5), ("mode", 0.0)]);
    let p = node(&mut g, Point, &[]);
    link(&mut g, m, p, "x");
    g.validate().unwrap();
    let mut engine = Evaluator::default();
    let first = engine.evaluate(&g, &|| false);
    close(
        first.outputs[&m].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap(),
        0.5,
    );
    g.node_mut(m).unwrap().params.insert("mode".into(), 2.0);
    let second = engine.evaluate(&g, &|| false);
    close(
        second.outputs[&m].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap(),
        1.0,
    );
    assert_ne!(first.outputs[&p], second.outputs[&p]);
    let project = Project::new("数学", g);
    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded: Project = serde_json::from_slice(&bytes).unwrap();
    loaded.validate().unwrap();
    assert_eq!(project, loaded);
    let third = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_eq!(second.outputs[&p], third.outputs[&p]);
}

#[test]
fn graph_error_propagation_and_seed_repeatability() {
    let mut g = Graph::default();
    let a = node(&mut g, Root, &[("x", -1.0), ("degree", 2.0)]);
    let b = node(&mut g, Negate, &[]);
    link(&mut g, a, b, "x");
    let r = node(&mut g, RandomNormal, &[("count", 16.0), ("seed", 42.0)]);
    let s = node(&mut g, RandomNormal, &[("count", 16.0), ("seed", 42.0)]);
    let ev = Evaluator::default().evaluate(&g, &|| false);
    assert!(ev.outputs[&a].is_err());
    assert!(ev.outputs[&b].is_err());
    let expected = ev.outputs[&r].as_ref().unwrap();
    assert_eq!(expected.item_count(), 16);
    assert!(
        expected
            .branches
            .values()
            .flatten()
            .all(|v| v.number().is_ok_and(f64::is_finite))
    );
    assert_eq!(expected, ev.outputs[&s].as_ref().unwrap());
    g.node_mut(s).unwrap().params.insert("seed".into(), 43.0);
    let ev = Evaluator::default().evaluate(&g, &|| false);
    let changed = ev.outputs[&s].as_ref().unwrap();
    assert_eq!(changed.item_count(), 16);
    assert_ne!(ev.outputs[&r].as_ref().unwrap(), changed);
}

#[test]
fn normal_zero_sigma_is_exactly_the_requested_mean() {
    let mut g = Graph::default();
    let id = node(
        &mut g,
        RandomNormal,
        &[
            ("count", 5.0),
            ("mean", -7.25),
            ("sigma", 0.0),
            ("seed", 42.0),
        ],
    );
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&g, &|| false);
    assert_eq!(
        first.outputs[&id].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(-7.25); 5]
    );
    g.node_mut(id).unwrap().params.insert("mean".into(), 3.5);
    let second = evaluator.evaluate(&g, &|| false);
    assert_eq!(
        second.outputs[&id].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(3.5); 5]
    );
}

/// Regression tests moved from mirror_array_budget_graph.rs.
mod mirror_array_budget_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_reflect_only_array_does_not_require_a_second_mesh_budget() {
        let mut document =
            persistence::decode_project(include_bytes!("fixtures/mirror-array-budget.morph"))
                .unwrap();
        let mut evaluator = Evaluator::default();
        let mut run = |p: &persistence::Project| {
            let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
            evaluator.evaluate(&reopened.graph, &|| false)
        };
        let output = run(&document);
        let original = output.outputs[&2].as_ref().unwrap();
        let reflected = output.outputs[&3].as_ref().unwrap();
        let [Value::Mesh(original)] = original.branches[&vec![0]].as_slice() else {
            panic!("expected one merged mesh");
        };
        let [Value::Mesh(reflected)] = reflected.branches[&vec![0]].as_slice() else {
            panic!("expected one reflected mesh");
        };
        assert_eq!(
            (original.vertices.len(), original.triangles.len()),
            (110600, 220800)
        );
        assert_eq!(reflected.vertices.len(), original.vertices.len());
        assert_eq!(reflected.triangles.len(), original.triangles.len());
        assert!(
            original
                .vertices
                .iter()
                .zip(&reflected.vertices)
                .all(|(a, b)| { [-a[0], a[1], a[2]] == *b })
        );
        assert!(
            original
                .triangles
                .iter()
                .zip(&reflected.triangles)
                .all(|(a, b)| { [a[0], a[2], a[1]] == *b })
        );

        document
            .graph
            .node_mut(3)
            .unwrap()
            .params
            .insert("keep".into(), 1.);
        let output = run(&document);
        assert!(
            output.outputs[&3]
                .as_ref()
                .unwrap_err()
                .contains("生成前に停止")
        );
    }
}
