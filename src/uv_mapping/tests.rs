use super::*;

fn mesh(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Arc<Mesh> {
    Arc::new(Mesh {
        vertices,
        triangles,
    })
}

fn square() -> Arc<Mesh> {
    mesh(
        vec![[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]],
        vec![[0, 1, 2], [0, 2, 3]],
    )
}

fn options() -> PackOptions {
    PackOptions {
        resolution: 1024,
        padding_pixels: 4,
    }
}

fn near(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 1e-10 * a.abs().max(b.abs()).max(1.0),
        "{a} != {b}"
    );
}

#[test]
fn planar_projection_uses_frame_and_never_mutates_source() {
    let m = square();
    let before = (*m).clone();
    let frame = Frame {
        origin: [2., 0., 0.],
        x: [0., 1., 0.],
        y: [-1., 0., 0.],
        z: [0., 0., 1.],
    };
    let uv = project(m.clone(), frame, Projection::Planar, &[], &|| false).unwrap();
    assert_eq!(uv.corners()[0], [[0., 2.], [0., 0.], [1., 0.]]);
    assert_eq!(uv.islands(), &[0, 0]);
    assert_eq!(uv.seam_counts().boundary, 4);
    assert!(Arc::ptr_eq(uv.mesh(), &m));
    assert_eq!(*m, before);
    let vertices = uv.vertex_uvs(&m, &|| false).unwrap();
    assert_eq!(vertices, [[0., 2.], [0., 0.], [1., 0.], [1., 2.]]);
    assert_eq!(
        uv.vertex_uvs(&Arc::new(before), &|| false),
        Err(UvError::DifferentMesh)
    );
}

#[test]
fn explicit_cut_splits_islands_and_never_averages_seam_uv() {
    let m = square();
    let uv = project(
        m.clone(),
        Frame::default(),
        Projection::Planar,
        &[[2, 0], [0, 2]],
        &|| false,
    )
    .unwrap();
    assert_eq!(uv.island_count(), 2);
    assert_eq!(uv.seam_counts().explicit, 1);
    assert!(uv.seams().contains(&[0, 2]));
    let packed = uv.pack(options(), &|| false).unwrap();
    assert_eq!(
        packed.vertex_uvs(&m, &|| false),
        Err(UvError::VertexSeam(0))
    );
    let bounds = |face: usize| {
        packed.corners()[face].iter().fold(
            ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
            |(mut lo, mut hi), p| {
                for i in 0..2 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
                (lo, hi)
            },
        )
    };
    let (lo0, hi0) = bounds(0);
    let (lo1, hi1) = bounds(1);
    let gap = 8.0 / 1024.0;
    assert!((0..2).any(|i| { lo1[i] - hi0[i] >= gap - 1e-12 || lo0[i] - hi1[i] >= gap - 1e-12 }));
    assert!(Arc::ptr_eq(packed.mesh(), &m));
    let report = packed.overlaps(1e-12, 100, &|| false).unwrap();
    assert!(report.complete);
    assert_eq!(report.overlapping_pairs, 0);
}

#[test]
fn cylindrical_wrap_has_local_continuity_and_preserves_the_cut() {
    // Two adjacent strips meet at +X, on opposite sides of the longitude cut.
    let m = mesh(
        vec![
            [1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [1., 0., 1.],
            [0., 1., 1.],
            [0., -1., 1.],
        ],
        vec![[0, 1, 4], [0, 4, 3], [2, 0, 3], [2, 3, 5]],
    );
    let uv = project(
        m.clone(),
        Frame::default(),
        Projection::Cylinder { radius: 2.0 },
        &[],
        &|| false,
    )
    .unwrap();
    near(uv.corners()[0][1][0], PI);
    near(uv.corners()[2][1][0], 2.0 * TAU);
    near(uv.corners()[2][2][1], 1.0);
    assert_eq!(uv.island_count(), 2);
    assert_eq!(uv.seam_counts().projection, 1);
    assert!(uv.seams().contains(&[0, 3]));
    assert_eq!(uv.vertex_uvs(&m, &|| false), Err(UvError::VertexSeam(0)));
    for face in uv.corners() {
        let lo = face.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let hi = face.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        near(hi - lo, PI);
    }
}

#[test]
fn sphere_pole_is_a_corner_not_an_arbitrary_global_longitude() {
    let m = mesh(
        vec![[1., 0., 0.], [0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]],
        vec![[0, 1, 3], [1, 2, 3]],
    );
    let uv = project(
        m.clone(),
        Frame::default(),
        Projection::Sphere { radius: 1.0 },
        &[],
        &|| false,
    )
    .unwrap();
    near(uv.corners()[0][2][0], PI / 4.0);
    near(uv.corners()[1][2][0], 3.0 * PI / 4.0);
    near(uv.corners()[0][2][1], PI / 2.0);
    assert_eq!(uv.island_count(), 2);
    assert_eq!(uv.vertex_uvs(&m, &|| false), Err(UvError::VertexSeam(3)));
}

#[test]
fn box_uses_face_direction_and_has_six_nonoverlapping_charts() {
    let m = mesh(
        vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ],
        vec![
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
    );
    let packed = project(m.clone(), Frame::default(), Projection::Box, &[], &|| false)
        .unwrap()
        .pack(options(), &|| false)
        .unwrap();
    assert_eq!(packed.island_count(), 6);
    assert_eq!(packed.seam_counts().projection, 12);
    assert_eq!(packed.seam_counts().boundary, 0);
    let report = packed.overlaps(1e-12, 1000, &|| false).unwrap();
    assert!(report.complete);
    assert_eq!(report.overlapping_pairs, 0);
    let distortion = packed.distortion(&|| false).unwrap();
    near(distortion.total_area_3d, 6.0);
    assert_eq!(distortion.negative_uv_faces, 0);
    for face in distortion.faces {
        near(face.relative_area_scale.unwrap(), 1.0);
    }
    assert!(Arc::ptr_eq(packed.mesh(), &m));
}

#[test]
fn area_and_texture_density_have_independent_analytic_expectations() {
    let packed = project(square(), Frame::default(), Projection::Planar, &[], &|| {
        false
    })
    .unwrap()
    .pack(options(), &|| false)
    .unwrap();
    let d = packed.distortion(&|| false).unwrap();
    let scale = (1.0 - 8.0 / 1024.0) / 2.0;
    near(d.total_area_3d, 2.0);
    near(d.total_area_uv, 2.0 * scale * scale);
    near(d.mean_texels_per_unit.unwrap(), 508.0);
    for face in d.faces {
        near(face.area_3d, 1.0);
        near(face.relative_area_scale.unwrap(), 1.0);
        near(face.texels_per_unit, 508.0);
    }
    let report = packed.overlaps(1e-12, 100, &|| false).unwrap();
    assert!(report.complete);
    assert_eq!(report.overlapping_pairs, 0);
}

#[test]
fn tilted_and_edge_on_faces_report_area_distortion() {
    let m = mesh(
        vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 1., 3.],
            [0., 0., 1.],
        ],
        vec![[0, 1, 2], [0, 1, 3], [0, 1, 4]],
    );
    let uv = project(m, Frame::default(), Projection::Planar, &[], &|| false)
        .unwrap()
        .pack(options(), &|| false)
        .unwrap();
    let d = uv.distortion(&|| false).unwrap();
    assert_eq!(d.degenerate_uv_faces, 1);
    near(d.faces[0].area_3d, 0.5);
    near(d.faces[1].area_3d, 10.0_f64.sqrt() / 2.0);
    near(
        d.faces[0].texels_per_unit / d.faces[1].texels_per_unit,
        10.0_f64.powf(0.25),
    );
    assert_eq!(d.faces[2].texels_per_unit, 0.0);
    assert_eq!(uv.seam_counts().non_manifold, 1);
}

#[test]
fn folded_chart_overlap_is_not_hidden_by_packing_or_budget() {
    // Duplicate triangles with opposite winding and shared edges: same chart.
    let m = mesh(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        vec![[0, 1, 2], [0, 2, 1]],
    );
    let uv = project(m, Frame::default(), Projection::Planar, &[], &|| false)
        .unwrap()
        .pack(options(), &|| false)
        .unwrap();
    assert_eq!(uv.island_count(), 1);
    let report = uv.overlaps(1e-12, 100, &|| false).unwrap();
    assert!(report.complete);
    assert_eq!(report.overlapping_pairs, 1);
    assert_eq!(report.examples, [[0, 1]]);
    assert_eq!(uv.distortion(&|| false).unwrap().negative_uv_faces, 1);
    let incomplete = uv.overlaps(1e-12, 0, &|| false).unwrap();
    assert!(!incomplete.complete);
    assert_eq!(incomplete.pairs_checked, 0);
}

#[test]
fn invalid_input_and_cancellation_are_explicit() {
    let frame = Frame {
        z: [0., 0., -1.],
        ..Frame::default()
    };
    assert!(matches!(
        project(square(), frame, Projection::Planar, &[], &|| false),
        Err(UvError::InvalidFrame)
    ));
    assert!(matches!(
        project(
            square(),
            Frame::default(),
            Projection::Planar,
            &[[1, 3]],
            &|| false
        ),
        Err(UvError::InvalidSeam([1, 3]))
    ));
    assert!(matches!(
        project(
            square(),
            Frame::default(),
            Projection::Cylinder { radius: 0.0 },
            &[],
            &|| false
        ),
        Err(UvError::InvalidRadius)
    ));
    assert!(matches!(
        project(
            square(),
            Frame::default(),
            Projection::Cylinder { radius: 1.0 },
            &[],
            &|| false
        ),
        Err(UvError::UndefinedProjection(0))
    ));
    assert!(matches!(
        project(square(), Frame::default(), Projection::Planar, &[], &|| {
            true
        }),
        Err(UvError::Cancelled)
    ));
    let raw = project(square(), Frame::default(), Projection::Planar, &[], &|| {
        false
    })
    .unwrap();
    assert!(matches!(
        raw.pack(options(), &|| true),
        Err(UvError::Cancelled)
    ));
    let raw = project(square(), Frame::default(), Projection::Planar, &[], &|| {
        false
    })
    .unwrap();
    assert!(matches!(
        raw.pack(
            PackOptions {
                resolution: 8,
                padding_pixels: 4
            },
            &|| false
        ),
        Err(UvError::InvalidPacking)
    ));
}

#[test]
fn empty_and_unreferenced_vertices_are_not_fabricated() {
    let m = mesh(vec![[0., 0., 0.]], vec![]);
    let uv = project(
        m.clone(),
        Frame::default(),
        Projection::Planar,
        &[],
        &|| false,
    )
    .unwrap()
    .pack(options(), &|| false)
    .unwrap();
    assert_eq!(uv.island_count(), 0);
    assert_eq!(uv.vertex_uvs(&m, &|| false), Err(UvError::UnusedVertex(0)));
    assert!(uv.overlaps(0.0, 0, &|| false).unwrap().complete);
    assert_eq!(uv.distortion(&|| false).unwrap().mean_texels_per_unit, None);
}
