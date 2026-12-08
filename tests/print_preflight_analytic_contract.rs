//! Analytic contracts for the existing read-only print screening APIs.
//! These are not a slicer, repair operation or global thickness certificate.
use nodes::gh_nodes::overhang;
use nodes::mesh_fabrication::{audit, run_item, signed_volume};
use nodes::mesh_geometry_checks::sampled_thickness;
use nodes::model::{Mesh, NodeKind, Value};
use std::sync::Arc;
use std::time::Instant;

fn no() -> bool {
    false
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9,
        "actual {actual}, expected {expected}"
    );
}

fn block([x, y, z]: [f64; 3], origin: [f64; 3]) -> Mesh {
    let vertices = [
        [0., 0., 0.],
        [x, 0., 0.],
        [x, y, 0.],
        [0., y, 0.],
        [0., 0., z],
        [x, 0., z],
        [x, y, z],
        [0., y, z],
    ]
    .map(|p| std::array::from_fn(|i| p[i] + origin[i]));
    Mesh {
        vertices: vertices.to_vec(),
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }
}

fn append(mesh: &mut Mesh, other: &Mesh) {
    let offset = u32::try_from(mesh.vertices.len()).unwrap();
    mesh.vertices.extend_from_slice(&other.vertices);
    mesh.triangles
        .extend(other.triangles.iter().map(|t| t.map(|i| i + offset)));
}

// A single connected 6 mm deep prism: 8 mm of length at height 2,
// followed by 4 mm at height 0.5. The first sampled face is deliberately
// on the thick horizontal top. Triangles are explicitly outward wound.
fn stepped_prism() -> Mesh {
    let profile = [
        [0., 0.],
        [8., 0.],
        [12., 0.],
        [12., 0.5],
        [8., 0.5],
        [8., 2.],
        [0., 2.],
    ];
    let mut mesh = Mesh::default();
    for y in [0., 6.] {
        mesh.vertices
            .extend(profile.iter().map(|p| [p[0], y, p[1]]));
    }
    let n = 7;
    // Thick top first, then the remaining polygon side faces.
    for i in [5, 0, 1, 2, 3, 4, 6] {
        let j = (i + 1) % n;
        mesh.triangles.extend([[i, i + n, j], [j, i + n, j + n]]);
    }
    for [a, b, c] in [[0, 1, 4], [0, 4, 6], [4, 5, 6], [1, 2, 3], [1, 3, 4]] {
        mesh.triangles.extend([[a, b, c], [a + n, c + n, b + n]]);
    }
    mesh
}

#[test]
fn connected_local_thin_region_is_not_certified_by_sparse_samples() {
    let mesh = stepped_prism();
    assert!(audit(&mesh, &no).unwrap().closed_oriented());
    near(signed_volume(&mesh, &no).unwrap(), 108.);
    let (sparse, count) = sampled_thickness(&mesh, 1, &no).unwrap();
    assert_eq!(count, 1);
    // Characterize the existing face-index sampler, not a desired guarantee.
    near(sparse, 2.);
    assert!(sparse > 0.8);
    let (full, count) = sampled_thickness(&mesh, 512, &no).unwrap();
    assert_eq!(count, 24);
    near(full, 0.5);
    assert!(full < 0.8);
    // A permutation changes the sparse result, without changing the shape.
    let mut permuted = mesh.clone();
    permuted.triangles.rotate_left(8);
    let (sparse, _) = sampled_thickness(&permuted, 1, &no).unwrap();
    near(sparse, 0.5);
    let (full, _) = sampled_thickness(&permuted, 512, &no).unwrap();
    near(full, 0.5);
}

fn dimensions_and_fit(mesh: &Mesh, bed: [f64; 3]) -> (Vec<Value>, Vec<Value>) {
    let mesh = Value::Mesh(Arc::new(mesh.clone()));
    let dimensions = run_item(NodeKind::MeshDimensions, &[&mesh], &no).unwrap();
    let [x, y, z] = bed.map(Value::Number);
    let fit = run_item(
        NodeKind::MeshBedFit,
        &[&mesh, &Value::Number(0.), &x, &y, &z],
        &no,
    )
    .unwrap();
    (dimensions, fit)
}

#[test]
fn build_direction_changes_overhang_and_asymmetric_bed_fit() {
    // Two disjoint, positively wound blocks. Total area = 52 + 28 = 80.
    // The first is on the bed; the second is floating above it.
    let mut mesh = block([2., 3., 4.], [0.; 3]);
    append(&mut mesh, &block([4., 2., 1.], [8., 0., 6.]));
    assert!(audit(&mesh, &no).unwrap().closed_oriented());
    let bed = [12., 3., 7.];
    let (dimensions, fit) = dimensions_and_fit(&mesh, bed);
    assert_eq!(dimensions, [Value::Point([12., 3., 7.])]);
    assert_eq!(fit, [0., 0., 0., 1.].map(Value::Number));
    let [ratio, faces, angle] = overhang(&mesh, 45., &no).unwrap();
    near(ratio, 10.); // 8 mm² / 80 mm²
    near(faces, 2.);
    near(angle, 90.);

    for p in &mut mesh.vertices {
        // Proper 90-degree Y rotation; not a reflection. New plate is at
        // original x = 12. The other block's +X face (12 mm²) is now down.
        *p = [p[2], p[1], -p[0]];
    }
    let (dimensions, fit) = dimensions_and_fit(&mesh, bed);
    assert_eq!(dimensions, [Value::Point([7., 3., 12.])]);
    assert_eq!(fit, [0., 0., 5., 0.].map(Value::Number));
    let [ratio, faces, angle] = overhang(&mesh, 45., &no).unwrap();
    near(ratio, 15.);
    near(faces, 2.);
    near(angle, 90.);

    for p in &mut mesh.vertices {
        p[0] += 64.;
        p[1] -= 32.;
        p[2] += 128.;
    }
    assert_eq!(dimensions_and_fit(&mesh, bed), (dimensions, fit));
    let [ratio, faces, angle] = overhang(&mesh, 45., &no).unwrap();
    near(ratio, 15.);
    near(faces, 2.);
    near(angle, 90.);
}

#[test]
fn topology_closure_does_not_imply_positive_material_volume() {
    let mesh = block([3., 4., 2.], [0.; 3]);
    assert!(audit(&mesh, &no).unwrap().closed_oriented());
    near(signed_volume(&mesh, &no).unwrap(), 24.);

    let mut open = mesh.clone();
    open.triangles.pop();
    let report = audit(&open, &no).unwrap();
    assert_eq!(report.boundary_edges, 3);
    assert!(!report.closed_oriented());
    assert!(sampled_thickness(&open, 12, &no).is_err());

    let mut reversed = mesh.clone();
    for t in &mut reversed.triangles {
        t.swap(1, 2);
    }
    assert!(audit(&reversed, &no).unwrap().closed_oriented());
    near(signed_volume(&reversed, &no).unwrap(), -24.);
    assert!(sampled_thickness(&reversed, 12, &no).is_err());

    let mut flipped = mesh.clone();
    flipped.triangles[0].swap(1, 2);
    let report = audit(&flipped, &no).unwrap();
    assert_eq!(report.orientation_conflicts, 3);
    assert!(!report.closed_oriented());
    assert!(sampled_thickness(&flipped, 12, &no).is_err());
    assert!(sampled_thickness(&Mesh::default(), 12, &no).is_err());
}

fn many_blocks(count: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for i in 0..count {
        append(&mut mesh, &block([2.; 3], [4. * i as f64, 0., 0.]));
    }
    mesh
}

#[test]
fn sampling_budget_and_cancellation_fail_without_partial_result() {
    let mesh = many_blocks(700);
    // 8,400 triangles * 512 exceeds the existing 4,000,000 ray-test cap.
    assert!(sampled_thickness(&mesh, 512, &no).is_err());
    for samples in [0, 513] {
        assert!(sampled_thickness(&mesh, samples, &no).is_err());
    }
    assert!(sampled_thickness(&mesh, 16, &|| true).is_err());
    assert!(audit(&mesh, &|| true).is_err());
    assert!(overhang(&mesh, 45., &|| true).is_err());

    let (minimum, count) = sampled_thickness(&mesh, 16, &no).unwrap();
    near(minimum, 2.);
    assert_eq!(count, 16);
}

#[test]
#[ignore = "optional timing; run in release mode with one test thread"]
fn report_large_mesh_screening_timings() {
    // 98,304 triangles; 32 * 98,304 = 3,145,728 bounded ray tests.
    let mesh = many_blocks(8192);
    let mut elapsed = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        assert!(audit(&mesh, &no).unwrap().closed_oriented());
        let topology = start.elapsed();
        let start = Instant::now();
        let (minimum, count) = sampled_thickness(&mesh, 32, &no).unwrap();
        let thickness = start.elapsed();
        near(minimum, 2.);
        assert_eq!(count, 32);
        let start = Instant::now();
        let [ratio, faces, angle] = overhang(&mesh, 45., &no).unwrap();
        let overhang_time = start.elapsed();
        near(ratio, 0.);
        near(faces, 0.);
        near(angle, 0.);
        elapsed.push([topology, thickness, overhang_time]);
    }
    for (index, name) in ["topology", "thickness incl. topology", "overhang"]
        .into_iter()
        .enumerate()
    {
        let mut times = [elapsed[0][index], elapsed[1][index], elapsed[2][index]];
        times.sort_unstable();
        eprintln!("{name}: median {:?}, samples {times:?}", times[1]);
    }
}
