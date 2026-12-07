//! Fixed public-API workloads for the product campaign.
//! Run as a separate release example; setup and correctness checks are untimed.
use nodes::data_tree;
use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use nodes::model::{Tree, Value};
use serde_json::{Value as Json, json};
use std::hint::black_box;
use std::time::Instant;

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let result = black_box(f());
    (result, start.elapsed().as_secs_f64() * 1000.0)
}

fn tree_case(branches: u32, out: &mut Vec<Json>) {
    let tree = Tree {
        branches: (0..branches)
            .map(|i| (vec![7, i], vec![Value::Number(f64::from(i))]))
            .collect(),
    };
    let (flat, ms) = timed(|| data_tree::flatten(&tree).unwrap());
    assert_eq!(flat.branches.len(), 1);
    let values = &flat.branches[&vec![0]];
    assert_eq!(values.len(), branches as usize);
    for (i, value) in values.iter().enumerate() {
        assert_eq!(*value, Value::Number(i as f64));
    }
    out.push(json!({"name": format!("tree.flatten.{branches}"), "ms": ms}));
    let (grafted, ms) = timed(|| data_tree::graft(&tree).unwrap());
    assert_eq!(grafted.branches.len(), branches as usize);
    for i in 0..branches {
        assert_eq!(grafted.branches[&vec![7, i, 0]], [Value::Number(f64::from(i))]);
    }
    out.push(json!({"name": format!("tree.graft.{branches}"), "ms": ms}));
}

fn geometry_case(count: usize, out: &mut Vec<Json>) {
    let go = &|| false;
    let a = kb::box_solid(10., 10., 10., go).unwrap();
    let pairs: Vec<_> = (0..count)
        .map(|i| {
            // Non-coplanar overlap, alternating offsets; analytic volume.
            let x = 2. + (i % 3) as f64;
            let b = kb::translate(&a, [x, 3., 4.], go).unwrap();
            let far = kb::translate(&a, [30. + x, 0., 0.], go).unwrap();
            (b, far, (10. - x) * 7. * 6.)
        })
        .collect();
    let (solids, ms) = timed(|| {
        pairs
            .iter()
            .map(|(b, _, _)| kb::boolean(&a, b, kb::Bool::Intersection, go).unwrap())
            .collect::<Vec<_>>()
    });
    for (solid, (_, _, expected)) in solids.iter().zip(&pairs) {
        let volume = solid.volume().expect("closed intersection volume");
        assert!((volume - expected).abs() <= 1e-6 * expected);
    }
    out.push(json!({"name": format!("boolean.overlap.{count}"), "ms": ms}));
    let (solids, ms) = timed(|| {
        pairs
            .iter()
            .map(|(_, far, _)| kb::boolean(&a, far, kb::Bool::Difference, go).unwrap())
            .collect::<Vec<_>>()
    });
    for solid in &solids {
        assert!((solid.volume().expect("closed difference") - 1000.).abs() <= 1e-3);
    }
    out.push(json!({"name": format!("boolean.disjoint.{count}"), "ms": ms}));
    let (curves, ms) = timed(|| {
        pairs
            .iter()
            .map(|(b, _, _)| kernel_ops::exact_intersection(&a, b, go).unwrap())
            .collect::<Vec<_>>()
    });
    for group in &curves {
        assert!(!group.is_empty(), "overlapping non-coplanar boxes must meet");
        for curve in group {
            assert!(curve.points.len() >= 2);
            assert!(curve.points.iter().flatten().all(|x| x.is_finite()));
        }
    }
    out.push(json!({"name": format!("intersection.overlap.{count}"), "ms": ms}));
    let (curves, ms) = timed(|| {
        pairs
            .iter()
            .map(|(_, far, _)| kernel_ops::exact_intersection(&a, far, go).unwrap())
            .collect::<Vec<_>>()
    });
    assert!(curves.iter().all(Vec::is_empty));
    out.push(json!({"name": format!("intersection.disjoint.{count}"), "ms": ms}));
}

fn main() {
    let mut results = Vec::new();
    for branches in [128, 2048, 12_288] {
        tree_case(branches, &mut results);
    }
    for count in [1, 4, 16] {
        geometry_case(count, &mut results);
    }
    println!(
        "{}",
        json!({"schema_version": 1, "status": "MEASURED", "results": results})
    );
}
