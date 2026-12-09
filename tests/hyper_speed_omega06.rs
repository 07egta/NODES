use nodes::data_tree::{flatten, flip_matrix, unflatten};
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Mesh, Tree, Value};
use std::sync::Arc;

#[test]
fn streaming_repack_preserves_order_empty_branches_and_shared_geometry() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[1., 2., 3.]],
        triangles: vec![],
    });
    let data = Tree {
        branches: [
            (vec![0], vec![Value::Number(-0.)]),
            (vec![1], vec![]),
            (
                vec![2],
                vec![Value::Mesh(Arc::clone(&mesh)), Value::Number(2.)],
            ),
        ]
        .into(),
    };
    let guide = Tree {
        branches: [
            (vec![3, 0], vec![]),
            (vec![3, 1], vec![Value::Number(99.); 2]),
            (vec![3, 2], vec![Value::Number(99.)]),
            (vec![3, 3], vec![]),
        ]
        .into(),
    };
    let flat = flatten(&data).unwrap();
    let result = unflatten(&data, &guide).unwrap();
    assert_eq!(flatten(&result).unwrap(), flat);
    assert!(result.branches[&vec![3, 0]].is_empty());
    assert!(result.branches[&vec![3, 3]].is_empty());
    assert_eq!(
        result.branches[&vec![3, 1]][0].number().unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );
    let Value::Mesh(shared) = &result.branches[&vec![3, 1]][1] else {
        panic!("expected shared mesh");
    };
    assert!(Arc::ptr_eq(shared, &mesh));
    assert_eq!(result.branches[&vec![3, 2]], vec![Value::Number(2.)]);
    assert!(unflatten(&data, &Tree::default()).is_err());
}

#[test]
fn empty_and_maximum_item_repacking() {
    let empty = Tree::default();
    assert_eq!(flatten(&empty).unwrap().branches.len(), 1);
    assert_eq!(unflatten(&empty, &empty).unwrap(), empty);
    assert_eq!(flip_matrix(&empty).unwrap(), empty);
    let wide = Tree {
        branches: [(vec![0], vec![Value::Number(1.); MAX_ITEMS])].into(),
    };
    let transposed = flip_matrix(&wide).unwrap();
    assert_eq!(transposed.branches.len(), MAX_ITEMS);
    assert_eq!(flip_matrix(&transposed).unwrap(), wide);
    assert_eq!(unflatten(&wide, &transposed).unwrap(), transposed);
}

#[test]
fn destination_weight_is_checked_before_copying_payloads() {
    // One shared payload makes a narrow input legal while its transposed
    // or repartitioned path overhead exceeds the logical tree budget.
    let count = 100;
    let mesh = Arc::new(Mesh {
        vertices: vec![[0.; 3]; (MAX_TOTAL_WEIGHT / 2 - 33) / count],
        triangles: vec![],
    });
    let data = Tree {
        branches: [(vec![0; 32], vec![Value::Mesh(Arc::clone(&mesh)); count])].into(),
    };
    let guide = Tree {
        branches: (0..count)
            .map(|i| {
                let mut path = vec![0; 32];
                path[31] = i as u32;
                (path, vec![Value::Number(0.)])
            })
            .collect(),
    };
    assert!(data.weight() <= MAX_TOTAL_WEIGHT / 2);
    let before = Arc::strong_count(&mesh);
    assert!(unflatten(&data, &guide).is_err());
    assert!(flip_matrix(&data).is_err());
    assert_eq!(Arc::strong_count(&mesh), before);
}

#[test]
#[ignore = "manual release timing and process memory observation"]
fn repeated_repacking_workload() {
    let data = Tree {
        branches: (0..128)
            .map(|i| (vec![i], vec![Value::Point([1., 2., 3.]); 128]))
            .collect(),
    };
    let start = std::time::Instant::now();
    for _ in 0..200 {
        let flat = flatten(std::hint::black_box(&data)).unwrap();
        let restored = unflatten(&flat, &data).unwrap();
        let flipped = flip_matrix(&restored).unwrap();
        std::hint::black_box(flipped);
    }
    eprintln!(
        "200 flatten/unflatten/transpose iterations: {:?}",
        start.elapsed()
    );
}
