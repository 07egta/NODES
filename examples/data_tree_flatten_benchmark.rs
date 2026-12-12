//! Standalone owned-vs-borrowed Flatten benchmark, intentionally opt-in.
//! Run: cargo run --release --locked --example data_tree_flatten_benchmark
//! Times are reported per 100 repetitions; fixture construction is excluded.
//! "Owned" consumes a cloned fixture per iteration; the clone is prepared
//! outside the timed region so both sides start with equivalent trees.
//! Note: this measures the Flatten operation, not preparation or peak RSS.
use nodes::data_tree::{flatten, flatten_owned};
use nodes::model::{Curve, Mesh, Tree, Value};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

const REPEATS: usize = 100;

fn fixture(branches: usize, items: usize, shapes: bool) -> Tree {
    assert!(branches > 0 && branches * items <= 16_384);
    let mesh = Arc::new(Mesh {
        vertices: vec![[1.0, 2.0, 3.0]; 100],
        triangles: vec![[0, 1, 2]; 100],
    });
    let curve = Arc::new(Curve {
        points: vec![[1.0, 2.0, 3.0]; 50],
        ..Curve::default()
    });
    Tree {
        branches: (0..branches)
            .map(|b| {
                let values = (0..items)
                    .map(|i| {
                        if shapes {
                            if (b + i) % 2 == 0 {
                                Value::Mesh(mesh.clone())
                            } else {
                                Value::Curve(curve.clone())
                            }
                        } else {
                            Value::Number((b * items + i) as f64)
                        }
                    })
                    .collect::<Vec<_>>();
                (vec![b as u32, 1], values)
            })
            .collect::<BTreeMap<_, _>>(),
    }
}

#[inline(never)]
fn baseline(input: &Tree) -> Tree {
    flatten(black_box(input)).expect("borrowed")
}

#[inline(never)]
fn candidate(input: Tree) -> Tree {
    flatten_owned(black_box(input)).expect("owned")
}

fn measure(label: &str, input: &Tree) {
    assert_eq!(baseline(input), candidate(input.clone()));
    for _ in 0..10 {
        black_box(baseline(input));
        black_box(candidate(input.clone()));
    }

    let mut owned_inputs = (0..REPEATS).map(|_| input.clone()).collect::<Vec<_>>();
    let start = Instant::now();
    for tree in &owned_inputs {
        black_box(baseline(tree));
    }
    let baseline_ns = start.elapsed().as_nanos() / REPEATS as u128;

    let start = Instant::now();
    for tree in owned_inputs.drain(..) {
        black_box(candidate(tree));
    }
    let owned_ns = start.elapsed().as_nanos() / REPEATS as u128;
    println!(
        "{label},branches={},items={},borrowed_ns_per_op={},owned_ns_per_op={},ratio={:.3}",
        input.branches.len(),
        input.item_count(),
        baseline_ns,
        owned_ns,
        baseline_ns as f64 / owned_ns.max(1) as f64,
    );
}

fn main() {
    println!("fixture,branches,items,borrowed_ns_per_op,owned_ns_per_op,ratio");
    for (name, branches, items, shapes) in [
        ("single_numbers", 1, 16_384, false),
        ("single_geometry", 1, 1024, true),
        ("many_numbers", 128, 128, false),
        ("many_geometry", 128, 64, true),
        ("sparse_numbers", 1024, 8, false),
    ] {
        measure(name, &fixture(branches, items, shapes));
    }
}
