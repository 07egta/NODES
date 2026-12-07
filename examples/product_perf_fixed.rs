//! Fixed public-API workloads for the product campaign.
//! Run as a separate release example; setup and correctness checks are untimed.
use nodes::data_tree;
use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use nodes::model::{Mesh, Tree, Value};
use nodes::{import, persistence};
use serde_json::{Value as Json, json};
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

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
        assert_eq!(
            grafted.branches[&vec![7, i, 0]],
            [Value::Number(f64::from(i))]
        );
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
    for (index, group) in curves.iter().enumerate() {
        let x = 2. + (index % 3) as f64;
        assert!(!group.is_empty(), "overlapping non-coplanar boxes must meet");
        for curve in group {
            assert!(curve.points.len() >= 2);
            for point in &curve.points {
                assert!(on_box(point, [-5., -5., 0.], [5., 5., 10.]));
                assert!(on_box(point, [x - 5., -2., 4.], [x + 5., 8., 14.]));
            }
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

fn on_box(p: &[f64; 3], low: [f64; 3], high: [f64; 3]) -> bool {
    const EPS: f64 = 1e-4;
    (0..3).all(|i| p[i].is_finite() && p[i] >= low[i] - EPS && p[i] <= high[i] + EPS)
        && (0..3).any(|i| (p[i] - low[i]).abs() <= EPS || (p[i] - high[i]).abs() <= EPS)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-product-perf-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for file in ["grid.stl", "grid.obj"] {
            let _ = std::fs::remove_file(self.0.join(file));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn grid_io(cells: u32, out: &mut Vec<Json>) {
    let mut mesh = Mesh::default();
    let side = cells + 1;
    for y in 0..side {
        for x in 0..side {
            mesh.vertices.push([f64::from(x), f64::from(y), 0.]);
        }
    }
    for y in 0..cells {
        for x in 0..cells {
            let a = y * side + x;
            mesh.triangles
                .extend([[a, a + 1, a + side + 1], [a, a + side + 1, a + side]]);
        }
    }
    let triangles = mesh.triangles.len();
    let trees = [Tree {
        branches: [(vec![0], vec![Value::Mesh(Arc::new(mesh))])]
            .into_iter()
            .collect(),
    }];
    let scratch = Scratch::new();
    for kind in ["stl", "obj"] {
        let path = scratch.0.join(format!("grid.{kind}"));
        let (_, ms) = timed(|| {
            if kind == "stl" {
                persistence::export_stl(&path, &trees).unwrap()
            } else {
                persistence::export_obj(&path, &trees).unwrap()
            }
        });
        out.push(json!({"name": format!("io.{kind}.export.{triangles}"), "ms": ms}));
        let (loaded, ms) = timed(|| {
            let bytes = std::fs::read(&path).unwrap();
            if kind == "stl" {
                import::parse_stl(&bytes, &|| false).unwrap()
            } else {
                import::parse_obj(&bytes, &|| false).unwrap()
            }
        });
        assert_eq!(loaded.triangles.len(), triangles);
        let area = loaded
            .triangles
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|i| loaded.vertices[i as usize]);
                assert!(a[2] == 0. && b[2] == 0. && c[2] == 0.);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
                    .abs()
                    * 0.5
            })
            .sum::<f64>();
        assert_eq!(area, f64::from(cells) * f64::from(cells));
        assert!(loaded.vertices.iter().all(|p| {
            p[0] >= 0.
                && p[0] <= f64::from(cells)
                && p[1] >= 0.
                && p[1] <= f64::from(cells)
                && p[2] == 0.
        }));
        out.push(json!({"name": format!("io.{kind}.import.{triangles}"), "ms": ms}));
    }
}

fn main() {
    let mut results = Vec::new();
    for branches in [128, 2048, 12_288] {
        tree_case(branches, &mut results);
    }
    for count in [1, 4, 16] {
        geometry_case(count, &mut results);
    }
    for cells in [8, 32, 128] {
        grid_io(cells, &mut results);
    }
    println!(
        "{}",
        json!({"schema_version": 1, "status": "MEASURED", "results": results})
    );
}
