//! Independent Forms control-cage, subdivision, and persistence checks.

use nodes::engine::Evaluator;
use nodes::forms_primitives::{torus_cage, tube_cage};
use nodes::kernel_bridge as kb;
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::mem::size_of;
use std::sync::Arc;
use std::time::Instant;

fn closed_genus_one<'a>(vertices: usize, faces: impl Iterator<Item = &'a [u32]>) {
    let mut edges = BTreeMap::<(u32, u32), (usize, i32)>::new();
    let mut neighbors = vec![Vec::new(); vertices];
    let mut links = vec![Vec::new(); vertices];
    let mut face_count = 0;
    for face in faces {
        face_count += 1;
        assert!(face.len() >= 3);
        assert_eq!(face.iter().collect::<BTreeSet<_>>().len(), face.len());
        for (i, &v) in face.iter().enumerate() {
            assert!((v as usize) < vertices);
            let prev = face[(i + face.len() - 1) % face.len()];
            let next = face[(i + 1) % face.len()];
            links[v as usize].push((prev, next));
        }
        for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
            assert!((a as usize) < vertices && (b as usize) < vertices);
            let edge = edges.entry((a.min(b), a.max(b))).or_default();
            edge.0 += 1;
            edge.1 += if a < b { 1 } else { -1 };
            neighbors[a as usize].push(b as usize);
            neighbors[b as usize].push(a as usize);
        }
    }
    assert_eq!(vertices + face_count, edges.len(), "Euler characteristic");
    assert!(edges.values().all(|&e| e == (2, 0)));
    let mut seen = vec![false; vertices];
    let mut stack = vec![0];
    while let Some(v) = stack.pop() {
        if seen[v] {
            continue;
        }
        seen[v] = true;
        stack.extend(neighbors[v].iter().copied());
    }
    assert!(seen.into_iter().all(|v| v));

    // Each vertex link must be one cycle, not two closed sheets meeting at a point.
    for arcs in links {
        assert!(!arcs.is_empty());
        let mut successors = BTreeMap::new();
        for (a, b) in arcs {
            assert!(successors.insert(a, b).is_none());
        }
        let first = *successors.keys().next().unwrap();
        let mut v = first;
        let mut visited = BTreeSet::new();
        while visited.insert(v) {
            v = successors[&v];
        }
        assert_eq!(v, first);
        assert_eq!(visited.len(), successors.len());
    }
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|tri| {
            let [a, b, c] = (*tri).map(|i| mesh.vertices[i as usize]);
            (a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.
        })
        .sum()
}

fn torus_residual(point: [f64; 3], major: f64, minor: f64) -> f64 {
    ((point[0].hypot(point[1]) - major).hypot(point[2]) - minor).abs()
}

fn max_residual(mesh: &Mesh) -> f64 {
    mesh.vertices
        .iter()
        .map(|&p| torus_residual(p, 30., 8.))
        .fold(0., f64::max)
}

#[test]
fn periodic_torus_control_and_preview_are_distinct_geometries() {
    let exact_volume = 2. * PI * PI * 30. * 8. * 8.;
    let mut previous_error = f64::INFINITY;
    let cases = [(8, 4.389_981_866_818_85), (16, 1.146_611_147_120_751_2)];
    for (segments, expected_max) in cases {
        let start = Instant::now();
        let cage = torus_cage(30., 8., segments, segments, &|| false).unwrap();
        assert_eq!(cage.vertices().len(), segments * segments);
        assert_eq!(cage.faces().len(), segments * segments);
        assert!(cage.grid().is_none());
        assert!(cage.creases().is_empty());
        assert!(cage.faces().iter().all(|f| f.len() == 4));
        assert!(
            cage.vertices()
                .iter()
                .all(|&p| torus_residual(p, 30., 8.) < 1e-10)
        );
        closed_genus_one(
            cage.vertices().len(),
            cage.faces().iter().map(Vec::as_slice),
        );
        let mesh = cage.preview();
        assert_eq!(mesh.vertices.len(), segments * segments * 64);
        assert_eq!(mesh.triangles.len(), segments * segments * 128);
        closed_genus_one(
            mesh.vertices.len(),
            mesh.triangles.iter().map(|t| t.as_slice()),
        );
        let error = max_residual(mesh);
        let volume = signed_volume(mesh);
        // Independent periodic tensor-product dyadic refinement oracle.
        assert!((error - expected_max).abs() < 1e-8, "{error}");
        assert!(error > 0. && error < previous_error);
        assert!(volume > 0. && volume < exact_volume);
        previous_error = error;
        let payload = mesh.vertices.len() * size_of::<[f64; 3]>()
            + mesh.triangles.len() * size_of::<[u32; 3]>();
        eprintln!(
            "torus segments={segments} sampled_max_mm={error} volume_mm3={volume} preview_payload_bytes={payload} elapsed_ms={}",
            start.elapsed().as_millis()
        );
    }
}

#[test]
fn regular_acc_patch_midpoints_match_independent_periodic_cubic_basis() {
    let n = 8;
    let cage = torus_cage(30., 8., n, n, &|| false).unwrap();
    let patches = cage.acc_patches(&|| false).unwrap();
    assert_eq!(patches.len(), n * n);
    let weights = [1. / 48., 23. / 48., 23. / 48., 1. / 48.];
    let bernstein = [0.125, 0.375, 0.375, 0.125];
    let mut max_error: f64 = 0.;
    for (face, patch) in patches.iter().enumerate() {
        let mut expected = [0.; 3];
        let mut actual = [0.; 3];
        for (j, &wj) in weights.iter().enumerate() {
            for (i, &wi) in weights.iter().enumerate() {
                let col = (face % n + n + i - 1) % n;
                let row = (face / n + n + j - 1) % n;
                let control = cage.vertices()[row * n + col];
                for (sum, value) in expected.iter_mut().zip(control) {
                    *sum += wi * wj * value;
                }
            }
        }
        for (row, wi) in patch.iter().zip(bernstein) {
            for (point, wj) in row.iter().zip(bernstein) {
                for (sum, value) in actual.iter_mut().zip(point) {
                    *sum += wi * wj * value;
                }
            }
        }
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-10);
        }
        max_error = max_error.max(torus_residual(actual, 30., 8.));
    }
    // Exact regular-spline locus does not imply an exact analytic torus.
    assert!(max_error > 0.1);
    eprintln!("ACC sampled midpoint max radial residual mm={max_error}");
}

#[test]
fn hollow_tube_topology_creases_and_baked_roundtrip() {
    let n = 8;
    let cage = tube_cage(12., 8., 20., n, true, &|| false).unwrap();
    let smooth = tube_cage(12., 8., 20., n, false, &|| false).unwrap();
    assert_eq!(cage.vertices(), smooth.vertices());
    assert_eq!(cage.faces(), smooth.faces());
    assert_eq!(cage.vertices().len(), 4 * n);
    assert_eq!(cage.faces().len(), 4 * n);
    assert_eq!(cage.creases().len(), 4 * n);
    assert!(smooth.creases().is_empty());
    for row in 0..4 {
        for i in 0..n {
            let a = (row * n + i) as u32;
            let b = (row * n + (i + 1) % n) as u32;
            assert!(cage.creases().contains(&(a.min(b), a.max(b))));
        }
    }
    closed_genus_one(
        cage.vertices().len(),
        cage.faces().iter().map(Vec::as_slice),
    );
    let mesh = cage.preview();
    closed_genus_one(
        mesh.vertices.len(),
        mesh.triangles.iter().map(|t| t.as_slice()),
    );
    assert!(signed_volume(mesh) > 0.);
    assert!(mesh.vertices.iter().all(|p| p[0].hypot(p[1]) > 0.));
    assert!(cage.acc_patches(&|| false).is_err());
    assert!(cage.to_brep(false, &|| false).is_err());

    let free_edge = cage
        .edges()
        .iter()
        .position(|e| !cage.creases().contains(e))
        .unwrap();
    let cage = cage
        .semi_sharp_crease(&[free_edge], 2.5, &|| false)
        .unwrap();
    let refined = cage.subdivide(&|| false).unwrap();
    assert_eq!(refined.creases().len(), 8 * n);
    assert_eq!(refined.semi_sharp_edges().len(), 2);
    assert!(refined.semi_sharp_edges().values().all(|&w| w == 1.5));

    let mut graph = Graph::default();
    let id = graph.add(NodeKind::SubdBoxCage, [0., 0.]).unwrap();
    let tree = Tree::single(Value::Cage(Arc::new(cage.clone())));
    graph.bake_node(id, &tree).unwrap();
    let project = Project::new("forms tube cage fixture", graph);
    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded = decode_project(&bytes).unwrap();
    let evaluated = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let output = evaluated.outputs[&id].as_ref().unwrap();
    let values: Vec<_> = output.branches.values().flatten().collect();
    let [Value::Cage(restored)] = values.as_slice() else {
        panic!("expected one baked cage");
    };
    assert_eq!(restored.vertices(), cage.vertices());
    assert_eq!(restored.faces(), cage.faces());
    assert_eq!(restored.creases(), cage.creases());
    assert_eq!(restored.semi_sharp_edges(), cage.semi_sharp_edges());
    assert_eq!(restored.grid(), cage.grid());
}

#[test]
fn invalid_dimensions_resolution_and_cancellation_fail_closed() {
    for (major, minor) in [(8., 8.), (7., 8.), (30., 0.), (f64::NAN, 8.), (1e6, 8.)] {
        assert!(torus_cage(major, minor, 8, 8, &|| false).is_err());
    }
    for (outer, inner, height) in [(8., 8., 10.), (7., 8., 10.), (8., 0., 10.), (8., 4., 0.)] {
        assert!(tube_cage(outer, inner, height, 8, true, &|| false).is_err());
    }
    for count in [0, 3, 65, usize::MAX] {
        assert!(torus_cage(30., 8., count, 8, &|| false).is_err());
        assert!(torus_cage(30., 8., 8, count, &|| false).is_err());
        assert!(tube_cage(12., 8., 20., count, false, &|| false).is_err());
    }
    let error = torus_cage(30., 8., 8, 8, &|| true).unwrap_err();
    assert_eq!(error, kb::STOPPED);
    let error = tube_cage(12., 8., 20., 8, true, &|| true).unwrap_err();
    assert_eq!(error, kb::STOPPED);

    let calls = Cell::new(0);
    let stop = || {
        let count = calls.get() + 1;
        calls.set(count);
        count >= 3
    };
    let error = torus_cage(30., 8., 8, 12, &stop).unwrap_err();
    assert_eq!(error, kb::STOPPED);
    assert_eq!(calls.get(), 3);
}

#[test]
fn unequal_periodic_dimensions_preserve_both_seams() {
    let (u, v) = (5, 9);
    let cage = torus_cage(30., 8., u, v, &|| false).unwrap();
    assert_eq!(cage.vertices().len(), u * v);
    assert_eq!(cage.faces().len(), u * v);
    let last_u = (u - 1) as u32;
    let last_v = ((v - 1) * u) as u32;
    let u_seam = vec![last_u, 0, u as u32, 2 * u as u32 - 1];
    let v_seam = vec![last_v, last_v + 1, 1, 0];
    let both_seams = vec![last_v + last_u, last_v, 0, last_u];
    assert_eq!(cage.faces()[u - 1], u_seam);
    assert_eq!(cage.faces()[(v - 1) * u], v_seam);
    assert_eq!(cage.faces()[u * v - 1], both_seams);
    closed_genus_one(
        cage.vertices().len(),
        cage.faces().iter().map(Vec::as_slice),
    );
    let mesh = cage.preview();
    closed_genus_one(
        mesh.vertices.len(),
        mesh.triangles.iter().map(|t| t.as_slice()),
    );
    assert!(signed_volume(mesh) > 0.);
}

#[test]
#[ignore = "diagnostic: native multi-patch sewing must be verified separately"]
fn smooth_torus_brep_sewing_diagnostic() {
    let cage = torus_cage(30., 8., 4, 4, &|| false).unwrap();
    let start = Instant::now();
    let brep = cage.to_brep(false, &|| false).unwrap();
    assert!(brep.is_closed());
    let preview = brep.preview();
    assert!(kb::is_watertight(preview));
    eprintln!(
        "B-rep faces={} sampled_max_mm={} elapsed_ms={}",
        brep.face_count(),
        max_residual(preview),
        start.elapsed().as_millis()
    );
}
