//! Tree Branch-specific diagnostics and selector boundaries, stacked on #1558.
use nodes::data_tree_nodes::run_tree;
use nodes::model::{Graph, MAX_ITEMS, NodeKind, Tree, Value};

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| {
                (
                    path.to_vec(),
                    values.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn select(source: &Tree, paths: Tree) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::TreeBranch, [0., 0.]).unwrap();
    run_tree(
        graph.node(id).unwrap(),
        &[source.clone(), paths],
        &|| false,
    )
}

#[test]
fn missing_exact_path_is_reported_after_populated_and_empty_selections() {
    let source = numbers(&[(&[2], &[11.]), (&[2, 7, 1], &[99.]), (&[9], &[])]);
    let paths = numbers(&[(&[1], &[2.]), (&[4], &[9.]), (&[8], &[2., 7.])]);
    assert_eq!(
        select(&source, paths),
        Err("指定した枝 {2;7} がありません。".into())
    );

    let valid = numbers(&[(&[1], &[2.]), (&[4], &[9.])]);
    assert_eq!(
        select(&source, valid),
        Ok(numbers(&[(&[2], &[11.]), (&[9], &[])]))
    );
}

#[test]
fn signed_32_bit_path_boundary_is_exact_and_never_saturates() {
    let max = i32::MAX as u32;
    let source = Tree {
        branches: [
            (vec![max], vec![Value::Point([3., 4., 5.])]),
            (vec![0], vec![Value::Number(17.)]),
        ]
        .into(),
    };
    assert_eq!(
        select(&source, Tree::single(Value::Number(f64::from(max)))),
        Ok(Tree {
            branches: [(vec![max], vec![Value::Point([3., 4., 5.])])].into(),
        })
    );
    for invalid in [
        -1.,
        0.5,
        f64::from(max) + 1.,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(select(&source, Tree::single(Value::Number(invalid))).is_err());
    }
}

#[test]
fn repeated_path_cannot_exceed_the_output_item_budget() {
    let selectors = numbers(&[(&[0], &[5.]), (&[1], &[5.])]);
    let exact = Tree {
        branches: [(vec![5], vec![Value::Number(8.); MAX_ITEMS / 2])].into(),
    };
    let expected = Tree {
        branches: [(vec![5], vec![Value::Number(8.); MAX_ITEMS])].into(),
    };
    assert_eq!(select(&exact, selectors.clone()), Ok(expected));

    let too_many = Tree {
        branches: [(vec![5], vec![Value::Number(8.); MAX_ITEMS / 2 + 1])].into(),
    };
    assert!(
        select(&too_many, selectors)
            .unwrap_err()
            .contains("上限")
    );
}
