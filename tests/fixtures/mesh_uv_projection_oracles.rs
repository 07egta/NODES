//! Staged integration tests for #1091; copy to tests/mesh_uv_projection_oracles.rs
//! after that API is available. See docs/development/MESH_UV_ORACLES_20261208.md.
use nodes::model::Mesh;
use nodes::uv_mapping::{Frame, PackOptions, Projection, Uv, UvError, UvLayout, project};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

fn mesh(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Arc<Mesh> {
    Arc::new(Mesh {
        vertices,
        triangles,
    })
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-10 * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

fn near_uv(actual: Uv, expected: Uv) {
    near(actual[0], expected[0]);
    near(actual[1], expected[1]);
}

fn twice_area([a, b, c]: [Uv; 3]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn assert_packed(layout: UvLayout, positive: bool) {
    let packed = layout
        .pack(
            PackOptions {
                resolution: 1024,
                padding_pixels: 4,
            },
            &|| false,
        )
        .unwrap();
    let margin = 4.0 / 1024.0;
    for &face in packed.corners() {
        for p in face {
            for coordinate in p {
                assert!(coordinate.is_finite());
                assert!((margin - 1e-12..=1.0 - margin + 1e-12).contains(&coordinate));
            }
        }
        assert_ne!(twice_area(face), 0.0);
        assert_eq!(twice_area(face) > 0.0, positive);
    }
}

#[test]
fn planar_signed_coordinates_and_reordered_winding() {
    let frame = Frame {
        origin: [10.0, -3.0, 2.0],
        x: [0.0, 1.0, 0.0],
        y: [-1.0, 0.0, 0.0],
        z: [0.0, 0.0, 1.0],
    };
    let vertices = vec![
        [11.0, -4.0, 5.0],
        [11.0, -1.0, 5.0],
        [7.0, -1.0, 5.0],
        [7.0, -4.0, 5.0],
    ];
    let expected = [[-1.0, -1.0], [2.0, -1.0], [2.0, 3.0], [-1.0, 3.0]];
    for (triangles, positive) in [
        (vec![[0, 1, 2], [0, 2, 3]], true),
        (vec![[3, 2, 0], [2, 1, 0]], false),
    ] {
        let m = mesh(vertices.clone(), triangles.clone());
        let layout = project(m.clone(), frame, Projection::Planar, &[], &|| false).unwrap();
        assert_eq!(layout.island_count(), 1);
        assert_eq!(layout.seam_counts().projection, 0);
        assert_eq!(layout.seam_counts().boundary, 4);
        assert_eq!(layout.vertex_uvs(&m, &|| false).unwrap(), expected);
        assert!(Arc::ptr_eq(layout.mesh(), &m));
        for (face, ids) in layout.corners().iter().zip(&triangles) {
            assert_eq!(*face, ids.map(|i| expected[i as usize]));
            near(twice_area(*face), if positive { 12.0 } else { -12.0 });
        }
        assert_packed(layout, positive);
    }
}

const RING: [[f64; 2]; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];

fn cylinder(split: bool) -> Arc<Mesh> {
    let ring_len = if split { 5 } else { 4 };
    let mut vertices = Vec::new();
    for z in [-2.0, 3.0] {
        for i in 0..ring_len {
            let [x, y] = RING[i % 4];
            vertices.push([x, y, z]);
        }
    }
    let n = ring_len as u32;
    let mut triangles = Vec::new();
    for i in 0..4_u32 {
        let j = (i + 1) % n;
        triangles.push([i, j, j + n]);
        triangles.push([i, j + n, i + n]);
    }
    mesh(vertices, triangles)
}

fn assert_cylinder_corners(layout: &UvLayout) {
    for sector in 0..4 {
        let lo = sector as f64 * PI;
        let hi = (sector + 1) as f64 * PI;
        let expected = [
            [[lo, -2.0], [hi, -2.0], [hi, 3.0]],
            [[lo, -2.0], [hi, 3.0], [lo, 3.0]],
        ];
        for (face, expected_face) in layout.corners()[2 * sector..2 * sector + 2]
            .iter()
            .zip(expected)
        {
            for (&actual, expected_corner) in face.iter().zip(expected_face) {
                near_uv(actual, expected_corner);
            }
            near(twice_area(*face), 5.0 * PI);
        }
    }
}

#[test]
fn welded_cylinder_one_cut_preserves_original_vertex_correspondence() {
    let m = cylinder(false);
    let layout = project(
        m.clone(),
        Frame::default(),
        Projection::Cylinder { radius: 2.0 },
        &[],
        &|| false,
    )
    .unwrap();
    assert_cylinder_corners(&layout);
    assert_eq!(layout.island_count(), 1);
    assert_eq!(layout.seam_counts().boundary, 8);
    assert_eq!(layout.seam_counts().projection, 1);
    assert!(layout.seams().contains(&[0, 4]));
    // Both corners refer to original vertex zero; only their U differs.
    assert_eq!(m.triangles[0][0], m.triangles[6][1]);
    near(layout.corners()[6][1][0] - layout.corners()[0][0][0], 2.0 * TAU);
    assert!(matches!(
        layout.vertex_uvs(&m, &|| false),
        Err(UvError::VertexSeam(0 | 4))
    ));
    assert!(Arc::ptr_eq(layout.mesh(), &m));
    assert_packed(layout, true);
}

#[test]
fn already_split_cylinder_exports_distinct_vertex_uvs_without_welding() {
    let m = cylinder(true);
    let layout = project(
        m.clone(),
        Frame::default(),
        Projection::Cylinder { radius: 2.0 },
        &[],
        &|| false,
    )
    .unwrap();
    assert_cylinder_corners(&layout);
    assert_eq!(layout.island_count(), 1);
    assert_eq!(layout.seam_counts().projection, 0);
    assert_eq!(layout.seam_counts().boundary, 10);
    let column = layout.vertex_uvs(&m, &|| false).unwrap();
    assert_eq!(column.len(), 10);
    for (i, uv) in column.iter().enumerate() {
        near_uv(
            *uv,
            [(i % 5) as f64 * PI, if i < 5 { -2.0 } else { 3.0 }],
        );
    }
    assert_eq!(m.vertices[0], m.vertices[4]);
    assert_ne!(column[0], column[4]);
    assert_packed(layout, true);
}

#[test]
fn sphere_both_poles_and_equatorial_corner_order() {
    let mut vertices: Vec<_> = RING.iter().map(|&[x, y]| [x, y, 0.0]).collect();
    vertices.extend([[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]]);
    let mut triangles = Vec::new();
    for i in 0..4_u32 {
        let j = (i + 1) % 4;
        triangles.extend([[i, j, 4], [j, i, 5]]);
    }
    let m = mesh(vertices, triangles);
    let layout = project(
        m.clone(),
        Frame::default(),
        Projection::Sphere { radius: 3.0 },
        &[],
        &|| false,
    )
    .unwrap();
    assert_eq!(layout.island_count(), 4);
    assert_eq!(layout.seam_counts().boundary, 0);
    assert_eq!(layout.seam_counts().projection, 8);
    for sector in 0..4 {
        let lo = 3.0 * sector as f64 * FRAC_PI_2;
        let hi = lo + 3.0 * FRAC_PI_2;
        let pole = (lo + hi) / 2.0;
        let expected = [
            [[lo, 0.0], [hi, 0.0], [pole, 3.0 * FRAC_PI_2]],
            [[hi, 0.0], [lo, 0.0], [pole, -3.0 * FRAC_PI_2]],
        ];
        for (face, expected_face) in layout.corners()[2 * sector..2 * sector + 2]
            .iter()
            .zip(expected)
        {
            for (&actual, expected_corner) in face.iter().zip(expected_face) {
                near_uv(actual, expected_corner);
            }
            near(twice_area(*face), (3.0 * FRAC_PI_2).powi(2));
        }
    }
    assert!(matches!(
        layout.vertex_uvs(&m, &|| false),
        Err(UvError::VertexSeam(_))
    ));
    assert_packed(layout, true);
}

// These two regressions intentionally fail on the inspected #1091 head:
// all corners have defined coordinates, but an entire edge crosses a singularity.
#[test]
fn cylinder_rejects_axis_crossing_edge() {
    let m = mesh(
        vec![[1.0, 0.0, 0.0], [-1.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
        vec![[0, 1, 2]],
    );
    assert!(matches!(
        project(
            m,
            Frame::default(),
            Projection::Cylinder { radius: 1.0 },
            &[],
            &|| false,
        ),
        Err(UvError::UndefinedProjection(0))
    ));
}

#[test]
fn sphere_rejects_center_crossing_edge() {
    let m = mesh(
        vec![[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![[0, 1, 2]],
    );
    assert!(matches!(
        project(
            m,
            Frame::default(),
            Projection::Sphere { radius: 1.0 },
            &[],
            &|| false,
        ),
        Err(UvError::UndefinedProjection(0))
    ));
}

#[test]
fn near_antipodal_cylinder_does_not_cross_axis() {
    let m = mesh(
        vec![[1.0, 0.0, 0.0], [-1.0, 1e-6, 1.0], [0.0, 1.0, 0.0]],
        vec![[0, 1, 2]],
    );
    let layout = project(
        m,
        Frame::default(),
        Projection::Cylinder { radius: 1.0 },
        &[],
        &|| false,
    )
    .unwrap();
    near_uv(layout.corners()[0][0], [0.0, 0.0]);
    near_uv(layout.corners()[0][1], [PI - 1e-6_f64.atan(), 1.0]);
    near_uv(layout.corners()[0][2], [FRAC_PI_2, 0.0]);
    assert!(twice_area(layout.corners()[0]) < 0.0);
}
