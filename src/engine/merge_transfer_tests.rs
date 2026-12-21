use super::*;

fn triangle(x: f64) -> Arc<Mesh> {
    Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    })
}

#[test]
fn singleton_merge_shares_geometry_and_transform_does_not_mutate_source() {
    let original = triangle(0.);
    let input = Value::Mesh(Arc::clone(&original));
    let merged = merge_meshes(std::slice::from_ref(&input), &|| false).unwrap();
    assert!(Arc::ptr_eq(&merged, &original));
    let moved = map_shape(
        &Value::Mesh(Arc::clone(&merged)),
        |p| [p[0] + 5., p[1], p[2]],
        &|| false,
    )
    .unwrap();
    let Value::Mesh(moved) = moved else {
        panic!("expected mesh");
    };
    assert!(!Arc::ptr_eq(&moved, &original));
    assert_eq!(moved.as_ref(), triangle(5.).as_ref());
    assert_eq!(original.as_ref(), triangle(0.).as_ref());
    assert!(Arc::ptr_eq(&merged, &original));
}

#[test]
fn multiple_meshes_keep_order_offsets_and_duplicate_instances() {
    let a = triangle(0.);
    let b = triangle(10.);
    let values = [
        Value::Mesh(Arc::clone(&a)),
        Value::Mesh(Arc::clone(&b)),
        Value::Mesh(Arc::clone(&a)),
    ];
    let merged = merge_meshes(&values, &|| false).unwrap();
    assert_eq!(
        merged.vertices,
        vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [10., 0., 0.],
            [11., 0., 0.],
            [10., 1., 0.],
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
        ]
    );
    assert_eq!(merged.triangles, vec![[0, 1, 2], [3, 4, 5], [6, 7, 8]]);
    validate_mesh(&merged, &|| false).unwrap();
    assert_eq!(a.as_ref(), triangle(0.).as_ref());
    assert_eq!(b.as_ref(), triangle(10.).as_ref());
}

#[test]
fn merge_keeps_branch_paths_empty_branches_and_output_validation() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Plane, [0., 0.]).unwrap();
    let merge = graph.add(NodeKind::Merge, [200., 0.]).unwrap();
    graph.connect(source, merge, "geometry").unwrap();
    let node = graph.node_mut(merge).unwrap();
    let a = triangle(0.);
    let b = triangle(10.);
    let input = Tree {
        branches: BTreeMap::from([
            (vec![2, 1], vec![Value::Mesh(Arc::clone(&a))]),
            (vec![4], vec![]),
            (
                vec![7],
                vec![Value::Mesh(Arc::clone(&a)), Value::Mesh(Arc::clone(&b))],
            ),
        ]),
    };
    let mut outputs = Outputs::new();
    outputs.insert(source, Ok(input));
    let result = evaluate_node(node, &outputs, &|| false).unwrap();
    assert_eq!(result.branches.len(), 3);
    let Value::Mesh(single) = &result.branches[&vec![2, 1]][0] else {
        panic!("expected shared mesh");
    };
    assert!(Arc::ptr_eq(single, &a));
    assert!(result.branches[&vec![4]].is_empty());
    let Value::Mesh(multiple) = &result.branches[&vec![7]][0] else {
        panic!("expected merged mesh");
    };
    assert_eq!(multiple.triangles, vec![[0, 1, 2], [3, 4, 5]]);

    let malformed = Arc::new(Mesh {
        vertices: a.vertices.clone(),
        triangles: vec![[0, 1, 99]],
    });
    let mut invalid = Outputs::new();
    invalid.insert(source, Ok(Tree::single(Value::Mesh(malformed))));
    assert!(evaluate_node(node, &invalid, &|| false).is_err());
}

#[test]
fn merge_keeps_size_type_and_cancellation_guards() {
    let a = triangle(0.);
    let values = [Value::Mesh(Arc::clone(&a)), Value::Mesh(Arc::clone(&a))];
    assert!(merge_meshes(&values[..1], &|| true).is_err());
    let polls = std::cell::Cell::new(0);
    assert!(
        merge_meshes(&values, &|| {
            polls.set(polls.get() + 1);
            polls.get() >= 3
        })
        .is_err()
    );
    assert!(merge_meshes(&values, &|| false).is_ok());
    assert!(merge_meshes(&[Value::Number(1.)], &|| false).is_err());
    let large = Arc::new(Mesh {
        vertices: vec![[0.; 3]; MAX_VERTICES / 2 + 1],
        triangles: vec![],
    });
    let over_budget = [Value::Mesh(Arc::clone(&large)), Value::Mesh(large)];
    assert!(merge_meshes(&over_budget, &|| false).is_err());
}

fn mesh_of(ev: &Evaluation, id: NodeId) -> Arc<Mesh> {
    match &ev.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] {
        Value::Mesh(mesh) => Arc::clone(mesh),
        _ => panic!("expected mesh"),
    }
}

#[test]
fn parallel_fanout_and_fresh_edit_share_only_the_current_source() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Plane, [0., 0.]).unwrap();
    let mut merges = Vec::new();
    for _ in 0..8 {
        let id = graph.add(NodeKind::Merge, [200., 0.]).unwrap();
        graph.connect(source, id, "geometry").unwrap();
        merges.push(id);
    }
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(8);
    let initial = evaluator.evaluate(&graph, &|| false);
    let first = mesh_of(&initial, source);
    for &id in &merges {
        assert!(Arc::ptr_eq(&first, &mesh_of(&initial, id)));
    }
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("width".into(), 200.);
    let edited = evaluator.evaluate(&graph, &|| false);
    let second = mesh_of(&edited, source);
    assert!(!Arc::ptr_eq(&first, &second));
    assert_ne!(first.vertices, second.vertices);
    for id in merges {
        assert!(Arc::ptr_eq(&second, &mesh_of(&edited, id)));
        assert!(Arc::ptr_eq(&first, &mesh_of(&initial, id)));
    }
    assert_eq!(
        edited.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );
}
