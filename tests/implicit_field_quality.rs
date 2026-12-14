//! Analytic CPU mesh fixtures for #165. Exercise the production mesher and
//! topology audit, not a separate mesh extractor or GPU performance claim.
use nodes::{
    engine::Evaluator,
    implicit::{box_sdf, mesh_field, sphere_sdf},
    mesh_fabrication::audit,
    model::{Graph, Mesh, NodeKind, Value},
};
use std::f64::consts::{PI, TAU};

fn volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum::<f64>()
        / 6.0
}

fn check_topology(mesh: &Mesh) {
    assert!(!mesh.triangles.is_empty());
    let report = audit(mesh, &|| false).unwrap();
    assert!(report.closed_oriented(), "{report:?}");
    assert_eq!(report.isolated_vertices, 0);
    assert!(volume(mesh).is_finite());
}

#[test]
fn sphere_resolution_against_analytic_radius_and_volume() {
    let radius = 1.17_f64;
    let extent = 2.3;
    let exact_volume = 4.0 * PI * radius.powi(3) / 3.0;
    for (res, volume_tolerance) in [(16, 0.15), (32, 0.05), (48, 0.025)] {
        let mesh = mesh_field(extent, res, |p| Ok(sphere_sdf(p, radius)), &|| false).unwrap();
        check_topology(&mesh);
        let error = mesh
            .vertices
            .iter()
            .map(|&p| sphere_sdf(p, radius).abs())
            .fold(0.0_f64, f64::max);
        let pitch = 2.0 * extent / res as f64;
        let relative_volume = (volume(&mesh).abs() - exact_volume).abs() / exact_volume;
        println!(
            "sphere res={res} max_vertex_error={error} relative_volume_error={relative_volume}"
        );
        assert!(error <= 3.0 * pitch * pitch / radius);
        assert!(relative_volume <= volume_tolerance);
    }
}

#[test]
fn clipped_gyroid_band_is_audited_at_two_resolutions() {
    let field = |p: [f64; 3]| {
        let [x, y, z] = p.map(|v| TAU * v / 1.13);
        let g = (x.sin() * y.cos() + y.sin() * z.cos() + z.sin() * x.cos()) / 1.5;
        // Sphere strictly inside the mesher's bounding box; no forced clipping
        // at the outer grid face. Gyroid level is dimensionless, not distance.
        (g.abs() - 0.343).max(sphere_sdf(p, 1.317))
    };
    for res in [24, 40] {
        let mesh = mesh_field(2.0, res, |p| Ok(field(p)), &|| false).unwrap();
        check_topology(&mesh);
        let error = mesh
            .vertices
            .iter()
            .map(|&p| field(p).abs())
            .fold(0.0_f64, f64::max);
        println!(
            "gyroid res={res} max_level_residual={error} faces={}",
            mesh.triangles.len()
        );
        // Conservative continuity-based bound on sampled residual, not a
        // Hausdorff bound or a wall-thickness/printability certificate.
        let pitch = 4.0 / res as f64;
        let lipschitz = (3.0_f64).sqrt() * 2.0 * TAU / (1.13 * 1.5);
        assert!(error <= lipschitz * pitch * (3.0_f64).sqrt());
    }
}

#[path = "../tools/gpu-compute/examples/field_mesh_handoff/cube.rs"]
mod handoff;

#[test]
fn sampled_grid_handoff() {
    let extent = 2.3;
    let resolution = 32;
    let radius = 1.17;
    let side = handoff::side(extent, resolution).unwrap();
    let pitch = 2.0 * extent / resolution as f64;
    let point = |i: usize| {
        [i % side, (i / side) % side, i / (side * side)]
            .map(|index| -extent + (index as f64 - 0.5) * pitch)
    };
    let values: Vec<_> = (0..side.pow(3))
        .map(|i| sphere_sdf(point(i), radius))
        .collect();
    let cpu = handoff::Cube::new(extent, resolution, values).unwrap();
    let mut bytes = Vec::new();
    cpu.write(&mut bytes).unwrap();
    let decoded = handoff::Cube::read(bytes.as_slice()).unwrap();
    assert_eq!(decoded.at(point(0)).unwrap(), cpu.at(point(0)).unwrap());
    assert!(decoded.at([0.0; 3]).is_err());
    assert!(handoff::Cube::read(&bytes[..bytes.len() - 1]).is_err());
    bytes.push(0);
    assert!(handoff::Cube::read(bytes.as_slice()).is_err());

    // CI can supply the file emitted by the standalone sampler, and a hardware
    // run can supply a fully validated GPU export. The file is not itself a
    // proof of backend; verify the sampler's separate receipt.
    let external = std::env::var_os("NODES_FIELD_GRID");
    let grid = match &external {
        Some(path) => {
            handoff::Cube::read(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
                .unwrap()
        }
        None => decoded,
    };
    assert_eq!(grid.extent, extent);
    assert_eq!(grid.resolution, resolution);
    let mut max_sample_error = 0.0_f64;
    for i in 0..side.pow(3) {
        let p = point(i);
        let expected = sphere_sdf(p, radius);
        let actual = grid.at(p).unwrap();
        assert_eq!(actual < 0.0, expected < 0.0);
        max_sample_error = max_sample_error.max((actual - expected).abs());
        assert!((actual - expected).abs() <= 2e-4 + 1e-5 * expected.abs());
    }
    let start = std::time::Instant::now();
    let mesh = mesh_field(extent, resolution, |p| grid.at(p), &|| false).unwrap();
    let elapsed = start.elapsed();
    check_topology(&mesh);
    let max_vertex_error = mesh
        .vertices
        .iter()
        .map(|&p| sphere_sdf(p, radius).abs())
        .fold(0.0_f64, f64::max);
    let relative_volume_error = (volume(&mesh).abs() - 4.0 * PI * radius.powi(3) / 3.0).abs()
        / (4.0 * PI * radius.powi(3) / 3.0);
    assert!(max_vertex_error <= 3.0 * pitch * pitch / radius);
    assert!(relative_volume_error <= 0.05);
    assert!(mesh_field(extent, resolution, |p| grid.at(p), &|| true).is_err());
    println!(
        "external={} samples={} max_sample_error={max_sample_error:e} max_vertex_error={max_vertex_error:e} volume_error={relative_volume_error:e} mesh_ms={:.3}",
        external.is_some(),
        side.pow(3),
        elapsed.as_secs_f64() * 1000.0
    );
}

fn smallest_doubled_area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
            let (u, v) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// A field that is exactly zero on lattice points (a box whose faces lie on
/// sample planes) used to put the crossings of every edge at such a point a
/// nanometre from it, so the mesh held zero-area triangles and the node failed.
#[test]
fn grid_aligned_zero_samples_do_not_make_zero_area_faces() {
    // Extent 2 and resolution 16 sample at -2.125 + 0.25 i, so faces at
    // +-1.125 are sampled exactly.
    let half = [1.125; 3];
    let mesh = mesh_field(2.0, 16, |p| Ok(box_sdf(p, half)), &|| false).unwrap();
    check_topology(&mesh);
    assert!(smallest_doubled_area(&mesh) > 1e-12);
    // Marching tetrahedra cuts each of the 12 box edges by at most half a
    // cell squared (0.25^2 / 2) along its length of 2.25.
    let exact = 2.25_f64.powi(3);
    let chamfer = 12. * 2.25 * 0.25 * 0.25 / 2.;
    let measured = volume(&mesh).abs();
    assert!(
        measured <= exact + 1e-9 && measured >= exact - chamfer,
        "{measured}"
    );
    for p in &mesh.vertices {
        // Within half a cell; linear interpolation is inexact at the corners.
        assert!(box_sdf(*p, half).abs() < 0.125, "{p:?}");
    }
}

#[test]
fn hollow_box_node_meshes_at_grid_aligned_resolutions() {
    for resolution in [32., 64.] {
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::ImplicitHollowBox, [0., 0.]).unwrap();
        graph
            .node_mut(node)
            .unwrap()
            .params
            .insert("resolution".into(), resolution);
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let tree = result.outputs[&node]
            .as_ref()
            .unwrap_or_else(|e| panic!("resolution {resolution}: {e}"));
        let Some(Value::Mesh(mesh)) = tree.branches.values().flatten().next() else {
            panic!("resolution {resolution}: no mesh");
        };
        check_topology(mesh);
        assert!(smallest_doubled_area(mesh) > 1e-12);
    }
}
