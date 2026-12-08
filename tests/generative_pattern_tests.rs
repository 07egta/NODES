//! Independent finite-pattern fixtures through the real evaluator and STL codec.
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{self, Project},
};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn graph(kind: NodeKind, settings: &[(&str, f64)]) -> Graph {
    let mut graph = Graph::default();
    let id = graph.add(kind, [0., 0.]).unwrap();
    for &(key, value) in settings {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    graph
}

fn evaluate(graph: &Graph) -> Result<Tree, String> {
    Evaluator::default().evaluate(graph, &|| false).outputs[&0].clone()
}

fn positions(tree: &Tree) -> Vec<[f64; 3]> {
    tree.branches
        .values()
        .flatten()
        .map(|v| match v {
            Value::Point(p) => *p,
            other => panic!("expected point: {other:?}"),
        })
        .collect()
}

#[test]
fn conventional_cell_counts_and_nearest_neighbor_distances() {
    for (kind, count, half_open, expected) in [
        (0., 8, 1, 10.),
        (1., 9, 2, 5. * 3_f64.sqrt()),
        (2., 14, 4, 5. * 2_f64.sqrt()),
    ] {
        let mut g = graph(
            NodeKind::CrystalGrid,
            &[
                ("kind", kind),
                ("nx", 1.),
                ("ny", 1.),
                ("nz", 1.),
                ("cell", 10.),
                ("closed", 1.),
            ],
        );
        let p = positions(&evaluate(&g).unwrap());
        assert_eq!(p.len(), count);
        let mut nearest = f64::INFINITY;
        let mut seen = BTreeSet::new();
        for (i, a) in p.iter().enumerate() {
            assert!(a.iter().all(|v| (0. ..=10.).contains(v)));
            assert!(seen.insert(a.map(|v| v as i32)));
            for b in &p[..i] {
                let d = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
                nearest = nearest.min(d);
            }
        }
        assert!((nearest - expected).abs() < 1e-10);
        g.node_mut(0).unwrap().params.insert("closed".into(), 0.);
        let p = positions(&evaluate(&g).unwrap());
        assert_eq!(p.len(), half_open);
        assert!(p.iter().flatten().all(|v| (0. ..10.).contains(v)));
    }
}

#[test]
fn periodic_cell_translation_and_finite_boundary() {
    let g = graph(
        NodeKind::CrystalGrid,
        &[("nx", 3.), ("ny", 2.), ("nz", 2.), ("cell", 10.)],
    );
    let p = positions(&evaluate(&g).unwrap());
    assert_eq!(p.len(), 48);
    let set: BTreeSet<_> = p.iter().map(|p| p.map(|v| v as i32)).collect();
    assert_eq!(set.len(), p.len());
    for p in p {
        for (axis, limit) in [30., 20., 20.].into_iter().enumerate() {
            assert!((0. ..limit).contains(&p[axis]));
            if p[axis] + 10. < limit {
                let mut q = p;
                q[axis] += 10.;
                assert!(set.contains(&q.map(|v| v as i32)));
            }
        }
    }
}

type Key = [i64; 2];

fn key(p: [f64; 3]) -> Key {
    [(p[0] * 1e8).round() as i64, (p[1] * 1e8).round() as i64]
}

fn twice_area(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

#[test]
fn penrose_counts_area_unique_faces_and_conforming_edges() {
    let radius = 10.;
    for (depth, expected) in [10, 20, 50, 130, 340, 890, 2330].into_iter().enumerate() {
        let g = graph(
            NodeKind::PenroseTriangles,
            &[("radius", radius), ("depth", depth as f64), ("seed", 23.)],
        );
        let tree = evaluate(&g).unwrap();
        assert_eq!(tree.item_count(), expected);
        let mut area = 0.;
        let mut faces = BTreeSet::new();
        let mut edges = BTreeMap::<[Key; 2], usize>::new();
        for v in tree.branches.values().flatten() {
            let Value::Curve(c) = v else {
                panic!("expected triangle");
            };
            assert!(c.closed);
            let [a, b, c] = <[[f64; 3]; 3]>::try_from(c.points.as_slice()).unwrap();
            area += twice_area(a, b, c).abs() * 0.5;
            let mut face = [key(a), key(b), key(c)];
            face.sort_unstable();
            assert!(faces.insert(face), "duplicate tile");
            for (a, b) in [(a, b), (b, c), (c, a)] {
                let mut edge = [key(a), key(b)];
                edge.sort_unstable();
                assert_ne!(edge[0], edge[1]);
                *edges.entry(edge).or_default() += 1;
            }
        }
        let target = 5. * radius * radius * (PI / 5.).sin();
        assert!((area - target).abs() < 1e-8);
        let boundary: Vec<_> = (0..10)
            .map(|i| {
                let a = 23_f64.to_radians() + (2. * f64::from(i) + 1.) * PI / 10.;
                [radius * a.cos(), radius * a.sin(), 0.]
            })
            .collect();
        for (edge, uses) in edges {
            if uses == 1 {
                assert!(
                    (0..10).any(|i| {
                        edge.iter().all(|p| {
                            let p = [p[0] as f64 / 1e8, p[1] as f64 / 1e8, 0.];
                            twice_area(boundary[i], boundary[(i + 1) % 10], p).abs() < 1e-6
                        })
                    }),
                    "unmatched interior edge: {edge:?}"
                );
            } else {
                assert_eq!(uses, 2);
            }
        }
    }
}

#[test]
fn penrose_seed_and_project_roundtrip() {
    let mut g = graph(NodeKind::PenroseTriangles, &[("seed", 17.)]);
    let first = evaluate(&g).unwrap();
    assert_eq!(first, evaluate(&g).unwrap());
    let project = Project::new("非周期", g.clone());
    let loaded: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    assert_eq!(loaded, project);
    assert_eq!(first, evaluate(&loaded.graph).unwrap());
    g.node_mut(0).unwrap().params.insert("seed".into(), 18.);
    assert_ne!(first, evaluate(&g).unwrap());
}

#[test]
fn plain_weave_alternates_at_every_crossing_and_has_closed_threads() {
    let g = graph(NodeKind::TextilePlainWeave, &[("nx", 3.), ("ny", 4.)]);
    let tree = evaluate(&g).unwrap();
    let values = &tree.branches[&vec![0]];
    assert_eq!(values.len(), 7);
    let meshes: Vec<_> = values
        .iter()
        .map(|v| match v {
            Value::Mesh(m) => m,
            other => panic!("expected mesh: {other:?}"),
        })
        .collect();
    for m in &meshes {
        assert!(
            nodes::mesh_fabrication::audit(m, &|| false)
                .unwrap()
                .closed_oriented()
        );
        assert!(nodes::mesh_fabrication::signed_volume(m, &|| false).unwrap() > 0.);
    }
    // Existing Pipe emits the 16 vertices of each ring in order. Their
    // centroid reconstructs the generated centerline without private helpers.
    let center = |thread: usize, row: usize| {
        let ring = &meshes[thread].vertices[16 * row..16 * (row + 1)];
        std::array::from_fn::<_, 3, _>(|axis| {
            ring.iter().map(|p| p[axis]).sum::<f64>() / 16.
        })
    };
    for i in 0..3 {
        for j in 0..4 {
            let warp = center(i, 4 * j + 2);
            let weft = center(3 + j, 4 * i + 2);
            for p in [warp, weft] {
                assert!((p[0] - 10. * i as f64).abs() < 1e-9);
                assert!((p[1] - 10. * j as f64).abs() < 1e-9);
            }
            assert!(((warp[2] - weft[2]).abs() - 3.).abs() < 1e-9);
            assert_eq!(warp[2] > weft[2], (i + j) % 2 == 0);
        }
    }
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn plain_weave_binary_stl_roundtrip() {
    let tree = evaluate(&graph(
        NodeKind::TextilePlainWeave,
        &[("nx", 2.), ("ny", 2.)],
    ))
    .unwrap();
    let path = std::env::temp_dir().join(format!(
        "nodes-plain-weave-{}-{}.stl",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _cleanup = Cleanup(path.clone());
    let written = persistence::export_stl(&path, &[tree]).unwrap();
    assert!(written.is_closed());
    let mesh = nodes::import::parse_stl(&std::fs::read(&path).unwrap(), &|| false).unwrap();
    let read = persistence::mesh_stats(&[Tree::single(Value::Mesh(Arc::new(mesh)))]).unwrap();
    assert!(read.is_closed());
    assert_eq!(read.triangles, written.triangles);
    assert!((read.signed_volume_mm3 - written.signed_volume_mm3).abs() < 1e-3);
}

#[test]
fn invalid_dimensions_and_budget_do_not_return_partial_patterns() {
    for (kind, settings) in [
        (
            NodeKind::CrystalGrid,
            vec![("nx", 64.), ("ny", 64.), ("nz", 64.)],
        ),
        (NodeKind::CrystalGrid, vec![("kind", 0.5)]),
        (NodeKind::PenroseTriangles, vec![("depth", 2.5)]),
        (
            NodeKind::PenroseTriangles,
            vec![("radius", 1.), ("min_edge", 1.)],
        ),
        (NodeKind::TextilePlainWeave, vec![("pitch", 2.)]),
        (NodeKind::TextilePlainWeave, vec![("radius", 0.)]),
        (NodeKind::TextilePlainWeave, vec![("min_diameter", 2.)]),
    ] {
        assert!(evaluate(&graph(kind, &settings)).is_err(), "{kind:?}");
    }
}

#[test]
fn simple_cubic_grid_is_an_independent_block_position_and_numbering_oracle() {
    // This validates shared placement and numbered-file APIs, not the
    // unmerged #1173 mortise/tenon Boolean implementation.
    let p = positions(
        &evaluate(&graph(
            NodeKind::CrystalGrid,
            &[("kind", 0.), ("nx", 2.), ("ny", 2.), ("nz", 1.)],
        ))
        .unwrap(),
    );
    let mut adjacency = Vec::new();
    for (i, a) in p.iter().enumerate() {
        for (j, b) in p.iter().enumerate().skip(i + 1) {
            let distance = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
            if (distance - 10.).abs() < 1e-9 {
                adjacency.push((i + 1, j + 1));
            }
        }
        assert_eq!(
            nodes::stl_export::numbered_path(Path::new("part.stl"), i + 1, p.len()),
            PathBuf::from(format!("part_{:02}.stl", i + 1))
        );
    }
    assert_eq!(adjacency, [(1, 2), (1, 3), (2, 4), (3, 4)]);
}
