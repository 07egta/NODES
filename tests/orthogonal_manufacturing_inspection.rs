use nodes::mesh_fabrication::signed_volume;
use nodes::mesh_geometry_checks::inspection::{inspect_orthogonal, inspect_orthogonal_overlap};
use nodes::mesh_geometry_checks::{OrthogonalOp, orthogonal_boolean, sampled_thickness};
use nodes::model::Mesh;
use std::cell::Cell;
use std::time::Instant;

fn no() -> bool {
    false
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let [x, y, z] = lo;
    let [a, b, c] = hi;
    Mesh {
        vertices: vec![
            [x, y, z],
            [a, y, z],
            [a, b, z],
            [x, b, z],
            [x, y, c],
            [a, y, c],
            [a, b, c],
            [x, b, c],
        ],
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

fn append(mesh: &mut Mesh, other: Mesh, reverse: bool) {
    let offset = mesh.vertices.len() as u32;
    mesh.vertices.extend(other.vertices);
    mesh.triangles.extend(other.triangles.into_iter().map(|t| {
        let mut t = t.map(|i| i + offset);
        if reverse {
            t.swap(1, 2);
        }
        t
    }));
}

fn hollow(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let mut outer = cuboid([0.; 3], [10.; 3]);
    append(&mut outer, cuboid(lo, hi), true);
    outer
}

#[test]
fn two_mm_hollow_cube_and_drain() {
    let mesh = hollow([2.; 3], [8.; 3]);
    let result = inspect_orthogonal(&mesh, 2., 3., &no).unwrap();
    close(result.minimum_normal_thickness, 2.);
    assert_eq!(result.faces.len(), mesh.triangles.len());
    for face in result.faces {
        close(face.minimum, 2.);
        assert!(!face.thin);
    }
    assert_eq!(result.cavities.len(), 1);
    let cavity = &result.cavities[0];
    close(cavity.volume, 216.);
    close(signed_volume(&mesh, &no).unwrap(), 784.);
    let drain = cavity.drain.as_ref().unwrap();
    assert_eq!(drain.diameter, 3.);
    close(drain.wall_length, 2.);
    assert_eq!(drain.cavity_surface, [2., 5., 5.]);
    assert_eq!(drain.exterior_surface, [0., 5., 5.]);
    let wide = inspect_orthogonal(&mesh, 2., 6., &no).unwrap();
    assert!(wide.cavities[0].drain.is_none());

    // Separate square through-cut fixture, not a circular drain implementation.
    let cutter = cuboid([-1., 3.5, 3.5], [3., 6.5, 6.5]);
    let opened = orthogonal_boolean(&mesh, &cutter, OrthogonalOp::Difference, &no).unwrap();
    close(signed_volume(&opened, &no).unwrap(), 766.);
    let open_report = inspect_orthogonal(&opened, 0.8, 3., &no).unwrap();
    assert!(open_report.cavities.is_empty());
}

#[test]
fn tiny_projected_thin_patch_face_order_and_translation() {
    let mesh = hollow([0.6, 2., 2.], [8., 2.5, 2.5]);
    let report = inspect_orthogonal(&mesh, 0.8, 0.2, &no).unwrap();
    close(report.minimum_normal_thickness, 0.6);
    close(report.cavities[0].volume, 1.85);
    assert_eq!(report.faces.len(), mesh.triangles.len());
    // The x = 0 outer face is split by its diagonal. Only face 10 covers the
    // (y, z) cross-section of the 0.5 x 0.5 cavity, so only it reaches the
    // 0.6 mm wall; face 11 spans the full 10 mm thickness and is not thin.
    // `thin` is documented per input triangle, not per coplanar patch.
    assert!(report.faces[10].thin);
    assert!(!report.faces[11].thin);
    assert_eq!(report.faces[10].rgba, [220, 55, 55, 255]);
    assert!(!report.faces[0].thin);
    let mut permuted = mesh.clone();
    permuted.triangles.reverse();
    for p in &mut permuted.vertices {
        p[0] += 1_000_000.;
        p[1] -= 1_000_000.;
    }
    let next = inspect_orthogonal(&permuted, 0.8, 0.2, &no).unwrap();
    close(next.minimum_normal_thickness, 0.6);
    for (a, b) in report.faces.iter().zip(next.faces.iter().rev()) {
        close(a.minimum, b.minimum);
        assert_eq!(a.thin, b.thin);
    }
}

#[test]
fn two_distinct_closed_cavities() {
    let mut mesh = hollow([1., 2., 2.], [3., 4., 4.]);
    append(&mut mesh, cuboid([6., 6., 6.], [9., 9., 9.]), true);
    let report = inspect_orthogonal(&mesh, 0.8, 0.5, &no).unwrap();
    assert_eq!(report.cavities.len(), 2);
    close(report.cavities[0].volume, 8.);
    close(report.cavities[1].volume, 27.);
    close(signed_volume(&mesh, &no).unwrap(), 965.);
}

#[test]
fn overlap_touch_containment_and_separation() {
    let a = cuboid([0.; 3], [4.; 3]);
    for (lo, hi, volume, touching) in [
        ([2.; 3], [6.; 3], 8., true),
        ([1.; 3], [3.; 3], 8., false),
        ([4., 1., 1.], [6., 3., 3.], 0., true),
        ([4., 4., 1.], [6., 6., 3.], 0., true),
        ([4.; 3], [6.; 3], 0., true),
        ([5.; 3], [6.; 3], 0., false),
    ] {
        let b = cuboid(lo, hi);
        let result = inspect_orthogonal_overlap(&a, &b, &no).unwrap();
        close(result.overlap_volume, volume);
        assert_eq!(result.boundary_contact_pairs > 0, touching);
        assert_eq!(result.overlap_point.is_some(), volume > 0.);
        if let Some(point) = result.overlap_point {
            for i in 0..3 {
                assert!(point[i] > lo[i].max(0.) && point[i] < hi[i].min(4.));
            }
        }
    }
}

#[test]
fn refuse_invalid_unsupported_and_self_contact() {
    let solid = cuboid([0.; 3], [4.; 3]);
    let mut open = solid.clone();
    let _ = open.triangles.pop();
    let mut degenerate = solid.clone();
    degenerate.triangles[0][0] = degenerate.triangles[0][1];
    let mut reversed = solid.clone();
    for t in &mut reversed.triangles {
        t.swap(0, 1);
    }
    let mut oblique = solid.clone();
    for p in &mut oblique.vertices {
        p[0] += p[2] * 0.5;
    }
    let mut self_contact = solid.clone();
    append(&mut self_contact, cuboid([2.; 3], [6.; 3]), false);
    for mesh in [open, degenerate, reversed, oblique, self_contact] {
        assert!(inspect_orthogonal(&mesh, 0.8, 3., &no).is_err());
    }
    assert!(inspect_orthogonal(&Mesh::default(), 0.8, 3., &no).is_err());
    assert!(inspect_orthogonal(&solid, f64::NAN, 3., &no).is_err());
    assert!(inspect_orthogonal(&solid, 0.8, 0., &no).is_err());
    assert!(inspect_orthogonal(&solid, 0.8, 3., &|| true).is_err());
    let polls = Cell::new(0);
    assert!(
        inspect_orthogonal(&solid, 0.8, 3., &|| {
            let n = polls.get() + 1;
            polls.set(n);
            n >= 10
        })
        .is_err()
    );
    assert!(inspect_orthogonal_overlap(&solid, &solid, &|| true).is_err());
}

#[test]
fn oversized_input_fails_without_partial_output() {
    let mesh = Mesh {
        vertices: vec![[0.; 3]],
        triangles: vec![[0; 3]; 100_000],
    };
    let start = Instant::now();
    assert!(inspect_orthogonal(&mesh, 0.8, 3., &no).is_err());
    eprintln!("100000-face input rejected in {:?}", start.elapsed());
}

fn octahedron(radius: f64) -> Mesh {
    Mesh {
        vertices: vec![
            [radius, 0., 0.],
            [0., radius, 0.],
            [-radius, 0., 0.],
            [0., -radius, 0.],
            [0., 0., radius],
            [0., 0., -radius],
        ],
        triangles: vec![
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
            [1, 0, 5],
            [2, 1, 5],
            [3, 2, 5],
            [0, 3, 5],
        ],
    }
}

#[test]
fn faceted_radial_shell_is_not_certified_by_orthogonal_method() {
    // A homothetic octahedral shell is a deliberately coarse sphere proxy,
    // not a sphere. The face-normal gap is 2/sqrt(3), not the radial gap 2.
    let mut mesh = octahedron(5.);
    append(&mut mesh, octahedron(3.), true);
    close(signed_volume(&mesh, &no).unwrap(), (125. - 27.) * 4. / 3.);
    let (sample, count) = sampled_thickness(&mesh, 16, &no).unwrap();
    close(sample, 2. / 3_f64.sqrt());
    assert_eq!(count, 16);
    assert!(inspect_orthogonal(&mesh, 0.8, 3., &no).is_err());
}

#[test]
fn part_inside_void_does_not_overlap_material() {
    let shell = hollow([2.; 3], [8.; 3]);
    let part = cuboid([3.; 3], [7.; 3]);
    let report = inspect_orthogonal_overlap(&shell, &part, &no).unwrap();
    assert_eq!(report.boundary_contact_pairs, 0);
    close(report.overlap_volume, 0.);
    assert!(report.overlap_point.is_none());
}
