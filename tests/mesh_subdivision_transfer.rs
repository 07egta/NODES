//! Independent node-boundary fixtures for subdivision ownership and geometry.
use nodes::model::{Mesh, NodeKind, Value};
use nodes::nodes_shape::run_item;
use std::cell::Cell;
use std::sync::Arc;

fn square() -> Arc<Mesh> {
    Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    })
}

fn evaluate(input: &Arc<Mesh>, levels: f64, stop: &dyn Fn() -> bool) -> Result<Arc<Mesh>, String> {
    let value = Value::Mesh(Arc::clone(input));
    let output = run_item(NodeKind::Subdivide, &[&value, &Value::Number(levels)], stop)?;
    match output.as_slice() {
        [Value::Mesh(mesh)] => Ok(Arc::clone(mesh)),
        other => panic!("expected one mesh: {other:?}"),
    }
}

#[test]
fn zero_steps_reuse_the_input_and_edits_are_isolated() {
    let input = square();
    let first = evaluate(&input, 0., &|| false).unwrap();
    let mut second = evaluate(&input, 0., &|| false).unwrap();
    assert!(Arc::ptr_eq(&input, &first));
    assert!(Arc::ptr_eq(&input, &second));
    Arc::make_mut(&mut second).vertices[0] = [99., 1., 2.];
    assert_eq!(input.vertices[0], [0., 0., 0.]);
    assert_eq!(first.vertices[0], [0., 0., 0.]);
    assert!(!Arc::ptr_eq(&second, &input));
}

#[test]
fn midpoint_order_shared_edges_and_all_supported_levels_are_unchanged() {
    let input = square();
    let output = evaluate(&input, 1., &|| false).unwrap();
    assert_eq!(
        output.vertices,
        vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 0.],
            [0., 2., 0.],
            [1., 0., 0.],
            [2., 1., 0.],
            [1., 1., 0.],
            [1., 2., 0.],
            [0., 1., 0.],
        ]
    );
    assert_eq!(
        output.triangles,
        vec![
            [0, 4, 6],
            [4, 1, 5],
            [6, 5, 2],
            [4, 5, 6],
            [0, 6, 8],
            [6, 2, 7],
            [8, 7, 3],
            [6, 7, 8],
        ]
    );
    assert!(!Arc::ptr_eq(&input, &output));
    for levels in 1..=3 {
        let n = 1usize << levels;
        let output = evaluate(&input, f64::from(levels), &|| false).unwrap();
        assert_eq!(output.vertices.len(), (n + 1) * (n + 1));
        assert_eq!(output.triangles.len(), 2 * n * n);
    }
    assert_eq!(input.as_ref(), square().as_ref());
}

#[test]
fn invalid_mesh_limits_and_cancellation_do_not_publish_a_result() {
    let input = square();
    assert_eq!(
        evaluate(&input, 4., &|| false).unwrap_err(),
        "細分化は 3 段階までです。"
    );
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    assert_eq!(
        evaluate(&input, 1., &stop).unwrap_err(),
        "計算を停止しました。"
    );
    assert!(evaluate(&input, 1., &|| false).is_ok());
    let invalid = Arc::new(Mesh {
        vertices: input.vertices.clone(),
        triangles: vec![[100, 1, 2]],
    });
    for levels in [0., 1.] {
        assert_eq!(
            evaluate(&invalid, levels, &|| false).unwrap_err(),
            "メッシュの頂点番号が無効です。"
        );
    }
    let over_budget = Arc::new(Mesh {
        vertices: input.vertices.clone(),
        triangles: vec![[0, 1, 2]; nodes::model::MAX_TRIANGLES / 4 + 1],
    });
    assert_eq!(
        evaluate(&over_budget, 1., &|| false).unwrap_err(),
        "形状が大きすぎます。分割数を減らしてください。"
    );
    assert_eq!(input.as_ref(), square().as_ref());
}
