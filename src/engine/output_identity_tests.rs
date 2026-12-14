//! Exact differential oracle pinned to b6e148016e1a7a6c5827b76f21647addb8bc2685.
use super::*;
use crate::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef};
use crate::persistence::Project;
use std::hint::black_box;

// Unmodified comparison from the pinned main, except for its name.
// Reuse a dependency revision only when equality is exact. Derived PartialEq
// treats +0.0 and -0.0 as equal; downstream numeric operations can distinguish
// them. Geometry payloads are shared and immutable, so pointer identity is
// sufficient; never perform expensive or approximate deep geometry comparisons.
fn baseline_same_output(a: &Tree, b: &Tree) -> bool {
    a.branches.len() == b.branches.len()
        && a.branches
            .iter()
            .zip(&b.branches)
            .all(|((pa, va), (pb, vb))| {
                pa == pb
                    && va.len() == vb.len()
                    && va.iter().zip(vb).all(|(a, b)| match (a, b) {
                        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
                        (Value::Point(a), Value::Point(b)) => {
                            a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
                        }
                        (Value::Curve(a), Value::Curve(b)) => Arc::ptr_eq(a, b),
                        (Value::Mesh(a), Value::Mesh(b)) => Arc::ptr_eq(a, b),
                        (Value::Surface(a), Value::Surface(b)) => Arc::ptr_eq(a, b),
                        (Value::Solid(a), Value::Solid(b)) => Arc::ptr_eq(a, b),
                        (Value::Brep(a), Value::Brep(b)) => Arc::ptr_eq(a, b),
                        (Value::Cage(a), Value::Cage(b)) => Arc::ptr_eq(a, b),
                        (Value::Gcode(a), Value::Gcode(b)) => Arc::ptr_eq(a, b),
                        _ => false,
                    })
            })
}

fn tree(items: Vec<Value>) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], items)]),
    }
}

fn numeric_list(count: usize) -> Tree {
    tree((0..count).map(|i| Value::Number(i as f64)).collect())
}

fn assert_equivalent(a: &Tree, b: &Tree, expected: bool) {
    assert_eq!(baseline_same_output(a, b), expected);
    assert_eq!(same_output(a, b), expected);
    assert_eq!(same_output(b, a), expected);
}

#[test]
fn list_equality_and_head_middle_tail_changes_match_original() {
    for count in [0, 1, 2, 63, 64, 65, 1_000, 16_384] {
        let a = numeric_list(count);
        assert_equivalent(&a, &a.clone(), true);
        if count == 0 {
            continue;
        }
        for i in [0, count / 2, count - 1] {
            let mut b = a.clone();
            b.branches.get_mut(&[0][..]).unwrap()[i] = Value::Number(-1.);
            assert_equivalent(&a, &b, false);
        }
        let mut b = a.clone();
        b.branches.get_mut(&[0][..]).unwrap().pop();
        assert_equivalent(&a, &b, false);
    }
}

#[test]
fn data_tree_paths_empty_branches_and_item_order_remain_exact() {
    let a = Tree {
        branches: BTreeMap::from([
            (vec![0, 2], vec![Value::Number(1.); 8_192]),
            (vec![4], vec![]),
            (vec![9, 0], vec![Value::Number(2.), Value::Number(3.)]),
        ]),
    };
    assert_equivalent(&a, &a.clone(), true);

    let mut b = a.clone();
    let tail = b.branches.remove(&[9, 0][..]).unwrap();
    b.branches.insert(vec![9, 1], tail);
    assert_equivalent(&a, &b, false);

    let mut b = a.clone();
    b.branches.get_mut(&[9, 0][..]).unwrap().swap(0, 1);
    assert_equivalent(&a, &b, false);

    let mut b = a.clone();
    b.branches
        .get_mut(&[4][..])
        .unwrap()
        .push(Value::Number(0.));
    assert_equivalent(&a, &b, false);

    let mut b = a.clone();
    b.branches.remove(&[4][..]);
    assert_equivalent(&a, &b, false);

    let mut b = a.clone();
    b.branches.get_mut(&[9, 0][..]).unwrap().clear();
    assert_equivalent(&a, &b, false);

    let empty = Tree::default();
    assert_equivalent(&empty, &empty.clone(), true);
    assert_equivalent(&empty, &tree(vec![]), false);
}

#[test]
fn exact_float_bits_variant_and_geometry_identity_are_preserved() {
    let nan = f64::from_bits(0x7ff8_0000_0000_0001);
    let other_nan = f64::from_bits(0x7ff8_0000_0000_0002);
    for (a, b, expected) in [
        (Value::Number(0.), Value::Number(-0.), false),
        (Value::Number(nan), Value::Number(nan), true),
        (Value::Number(nan), Value::Number(other_nan), false),
        (
            Value::Point([0., 1., 2.]),
            Value::Point([-0., 1., 2.]),
            false,
        ),
        (Value::Number(1.), Value::Point([1., 0., 0.]), false),
    ] {
        let mut left = vec![Value::Number(8.); 64];
        let mut right = left.clone();
        left[63] = a;
        right[63] = b;
        assert_equivalent(&tree(left), &tree(right), expected);
    }

    let mesh = Arc::new(Mesh {
        vertices: vec![[1., 2., 3.]; 100_000],
        triangles: vec![[0, 1, 2]; 100_000],
    });
    let a = tree(vec![Value::Mesh(Arc::clone(&mesh)); 64]);
    assert_equivalent(&a, &a.clone(), true);
    let mut copy_on_write = Arc::clone(&mesh);
    Arc::make_mut(&mut copy_on_write).vertices[99_999][0] = 9.;
    for replacement in [Arc::new((*mesh).clone()), copy_on_write] {
        let mut b = a.clone();
        b.branches.get_mut(&[0][..]).unwrap()[63] = Value::Mesh(replacement);
        // Even a separate allocation with identical vertices is conservative.
        assert_equivalent(&a, &b, false);
    }
}

#[test]
fn named_dispatch_tail_edit_keeps_only_unchanged_side_consumer_cached() {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let left = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let right = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let mut values = numeric_list(4_096);
    graph.bake_node(list, &values).unwrap();
    graph
        .bake_node(pattern, &tree(vec![Value::Number(1.), Value::Number(0.)]))
        .unwrap();

    let mut doc = PortProject::from_legacy(Project::new("tail identity", graph)).unwrap();
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    let left = PortRef::primary(left);
    let right = PortRef::primary(right);
    for (source, target, input) in [
        (PortRef::primary(list), dispatch, "list"),
        (PortRef::primary(pattern), dispatch, "pattern"),
        (a, left.node, "value"),
        (b, right.node, "value"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let mut evaluator = PortEvaluator::default();
    let before = evaluator.evaluate_safe(&doc, &[a, b], &|| false).unwrap();
    assert!(before.outputs.values().all(Result::is_ok));
    values.branches.get_mut(&[0][..]).unwrap()[4_095] = Value::Number(-123.);
    doc.project.graph.unbake_node(list).unwrap();
    doc.project.graph.bake_node(list, &values).unwrap();
    let edited = evaluator.evaluate_safe(&doc, &[a, b], &|| false).unwrap();
    let fresh = PortEvaluator::default()
        .evaluate_safe(&doc, &[a, b], &|| false)
        .unwrap();

    assert_eq!(edited.outputs, fresh.outputs);
    assert_eq!(edited.outputs[&a], before.outputs[&a]);
    assert_ne!(edited.outputs[&b], before.outputs[&b]);
    assert_eq!(edited.outputs[&left], edited.outputs[&a]);
    assert_eq!(edited.outputs[&right], edited.outputs[&b]);
    assert!(edited.timings[&left].cached);
    assert!(!edited.timings[&right].cached);
}

fn measure(compare: fn(&Tree, &Tree) -> bool, a: &Tree, b: &Tree, rounds: u32) -> f64 {
    let expected = baseline_same_output(a, b);
    let start = Instant::now();
    for _ in 0..rounds {
        assert_eq!(black_box(compare(black_box(a), black_box(b))), expected);
    }
    start.elapsed().as_secs_f64() * 1e9 / f64::from(rounds)
}

#[test]
#[ignore = "opt-in paired release timing; run with --ignored --nocapture"]
fn output_identity_benchmark() {
    let equal = numeric_list(16_384);
    let mut head = equal.clone();
    head.branches.get_mut(&[0][..]).unwrap()[0] = Value::Number(-1.);
    let mut tail = equal.clone();
    tail.branches.get_mut(&[0][..]).unwrap()[16_383] = Value::Number(-1.);
    let many = Tree {
        branches: (0..128)
            .map(|i| (vec![i], vec![Value::Number(f64::from(i)); 128]))
            .collect(),
    };
    let mut many_tail = many.clone();
    many_tail.branches.get_mut(&[127][..]).unwrap()[127] = Value::Number(-1.);
    let mut path_tail = many.clone();
    let last = path_tail.branches.remove(&[127][..]).unwrap();
    path_tail.branches.insert(vec![128], last);
    let mesh = Arc::new(Mesh {
        vertices: vec![[1., 2., 3.]; 250_000],
        triangles: vec![[0, 1, 2]; 250_000],
    });
    let shared_mesh = Tree::single(Value::Mesh(mesh));
    let shared_copy = shared_mesh.clone();
    let rounds = 1_000;
    for (label, a, b) in [
        ("equal_list", &equal, &equal.clone()),
        ("head_edit", &equal, &head),
        ("tail_edit", &equal, &tail),
        ("equal_tree", &many, &many.clone()),
        ("tree_tail_edit", &many, &many_tail),
        ("tree_last_path", &many, &path_tail),
        ("shared_mesh", &shared_mesh, &shared_copy),
    ] {
        let expected = baseline_same_output(a, b);
        assert_equivalent(a, b, expected);
        for trial in 0..5 {
            let (old, new) = if trial % 2 == 0 {
                (
                    measure(baseline_same_output, a, b, rounds),
                    measure(same_output, a, b, rounds),
                )
            } else {
                let new = measure(same_output, a, b, rounds);
                (measure(baseline_same_output, a, b, rounds), new)
            };
            println!(
                "case={label} trial={trial} rounds={rounds} baseline_ns={old:.1} candidate_ns={new:.1}"
            );
        }
    }
}
