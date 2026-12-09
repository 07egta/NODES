use nodes::{
    hybrid_shape::{
        Attributes, DisplayUnit, ErrorGate, Fidelity, Field, Geometry, Kind, Metadata, Options,
        Origin, PointCloud, Shape, ShapeRef, Tolerance, Voxel, VoxelBackend,
    },
    implicit::sphere_sdf,
    kernel_bridge,
    model::{Mesh, Value},
    subd::Cage,
};
use solidcraft_geom::{Vec3, bspline::NurbsSurface};
use std::sync::Arc;

const STOP: &dyn Fn() -> bool = &|| false;

fn reference(object: u64) -> ShapeRef {
    ShapeRef {
        object,
        revision: 0,
    }
}

fn approximate() -> Options {
    Options {
        allow_approximate: true,
        ..Options::default()
    }
}

fn metadata() -> Metadata {
    let mut attrs = Attributes {
        name: "part".into(),
        layer: "manufacturing".into(),
        rgba: Some([1, 2, 3, 255]),
        ..Attributes::default()
    };
    attrs.user.insert("material".into(), "Al".into());
    Metadata {
        unit: DisplayUnit::Inch,
        attributes: attrs,
        tolerance: Tolerance::default(),
    }
}

fn tetrahedron() -> Arc<Mesh> {
    Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.], [0., 0., 10.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    })
}

#[test]
fn brep_box_mesh_is_shared_and_has_independent_volume_oracle() {
    let b = Arc::new(kernel_bridge::box_solid(10., 20., 30., STOP).unwrap());
    let shape = Shape::from_value(reference(1), &Value::Brep(Arc::clone(&b)), metadata()).unwrap();
    assert!(
        shape
            .convert(reference(2), Kind::Mesh, Options::default(), STOP)
            .is_err()
    );
    let result = shape
        .convert(
            reference(2),
            Kind::Mesh,
            Options {
                require_closed_mesh: true,
                ..approximate()
            },
            STOP,
        )
        .unwrap();
    assert_eq!(result.report.fidelity, Fidelity::Approximate);
    assert_eq!(result.shape.origin(), Origin::DerivedApproximate);
    assert_eq!(result.shape.derived_from(), Some(reference(1)));
    assert_eq!(result.shape.metadata(), shape.metadata());
    assert_eq!(result.report.source_native_closed, Some(true));
    assert!(result.report.certified_max_deviation_mm.is_none());
    let Value::Mesh(mesh) = result.shape.to_value().unwrap() else {
        panic!("mesh expected");
    };
    assert!(Arc::ptr_eq(&mesh, b.preview()));
    assert!((kernel_bridge::mesh_volume(&mesh).abs() - 6000.).abs() < 1e-5);
    let audit = result.report.target_mesh.unwrap();
    assert!(audit.closed_oriented());
    assert_eq!(
        audit.payload_bytes,
        audit.vertices * 24 + audit.triangles * 12
    );
    assert!(
        result
            .shape
            .convert(reference(3), Kind::Brep, approximate(), STOP)
            .is_err()
    );
    let identity = result
        .shape
        .convert(reference(3), Kind::Mesh, Options::default(), STOP)
        .unwrap();
    assert_eq!(identity.report.fidelity, Fidelity::Lossless);
    assert_eq!(identity.shape.origin(), Origin::DerivedApproximate);
    let Value::Mesh(same) = identity.shape.to_value().unwrap() else {
        panic!("mesh expected");
    };
    assert!(Arc::ptr_eq(&mesh, &same));
}

#[test]
fn triangular_control_roundtrip_is_distinct_from_limit_surface() {
    let mesh = tetrahedron();
    let s = Shape::from_value(reference(1), &Value::Mesh(Arc::clone(&mesh)), metadata()).unwrap();
    let subd = s
        .convert(reference(2), Kind::Subd, approximate(), STOP)
        .unwrap();
    assert_eq!(subd.report.fidelity, Fidelity::Approximate);
    let deviation = subd.report.sampled_mesh_deviation.as_ref().unwrap();
    assert_eq!(deviation.source_samples, 4);
    assert!(deviation.max_source_to_target_mm > 0.);
    assert!(deviation.max_source_to_target_mm < 10.);
    assert!(deviation.target_samples > 0 && deviation.max_target_to_source_mm.is_finite());
    assert_eq!(subd.shape.triangular_control_mesh(STOP).unwrap(), *mesh);
    assert_eq!(subd.shape.metadata(), s.metadata());
    let limit = subd
        .shape
        .convert(reference(3), Kind::Mesh, approximate(), STOP)
        .unwrap();
    let Value::Mesh(m) = limit.shape.to_value().unwrap() else {
        panic!("mesh expected");
    };
    assert_ne!(m.as_ref(), mesh.as_ref());
    assert!(limit.report.target_mesh.unwrap().closed_oriented());
}

#[test]
fn rejects_non_manifold_and_invalid_references_or_cancelled_work() {
    let mesh = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
        ],
        triangles: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
    };
    let s = Shape::new(
        reference(1),
        Geometry::Mesh(Arc::new(mesh)),
        Metadata::default(),
    )
    .unwrap();
    assert!(
        s.convert(reference(2), Kind::Subd, approximate(), STOP)
            .is_err()
    );
    assert!(
        s.convert(reference(1), Kind::Mesh, Options::default(), STOP)
            .is_err()
    );
    assert!(
        s.convert(reference(2), Kind::Mesh, Options::default(), &|| true)
            .is_err()
    );
    let invalid = Metadata {
        tolerance: Tolerance {
            absolute_mm: f64::NAN,
            angle_rad: 1e-9,
        },
        ..Metadata::default()
    };
    assert!(Shape::new(reference(2), Geometry::Mesh(tetrahedron()), invalid).is_err());
}

#[test]
fn grid_cage_extracts_native_periodic_nurbs_without_claiming_id_equivalence() {
    let cage = Arc::new(Cage::cylinder_cage(10., 20., 8, 4, 0., STOP).unwrap());
    let s = Shape::new(reference(1), Geometry::Subd(cage), metadata()).unwrap();
    let c = s
        .convert(reference(2), Kind::NurbsPatches, Options::default(), STOP)
        .unwrap();
    assert_eq!(c.report.fidelity, Fidelity::ExactGeometry);
    assert_eq!(c.shape.origin(), Origin::DerivedExact);
    let Geometry::NurbsPatches(patches) = c.shape.geometry() else {
        panic!("patches expected");
    };
    assert_eq!(patches.len(), 1);
    let p = &patches[0];
    let [[u0, u1], [v0, v1]] = p.domain();
    let a = p.eval(u0, v0).unwrap();
    let b = p.eval(u1, v0).unwrap();
    let top = p.eval(u0, v1).unwrap();
    assert!((a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9);
    assert!(a.z.abs() < 1e-9 && (top.z - 20.).abs() < 1e-9);
    assert!(c.shape.to_value().is_err());
    assert_eq!(c.shape.metadata(), s.metadata());
}

#[test]
fn acc_cube_is_approximate_and_retains_six_finite_patches() {
    let cage = Arc::new(Cage::box_cage(10., 10., 10., STOP).unwrap());
    let s = Shape::new(reference(1), Geometry::Subd(cage), Metadata::default()).unwrap();
    assert!(
        s.convert(reference(2), Kind::NurbsPatches, Options::default(), STOP)
            .is_err()
    );
    let c = s
        .convert(reference(2), Kind::NurbsPatches, approximate(), STOP)
        .unwrap();
    let Geometry::NurbsPatches(patches) = c.shape.geometry() else {
        panic!("patches expected");
    };
    assert_eq!(patches.len(), 6);
    for p in patches.iter() {
        let v = p.eval(0.5, 0.5).unwrap();
        assert!(v.x.is_finite() && v.y.is_finite() && v.z.is_finite());
    }
    assert_eq!(c.report.fidelity, Fidelity::Approximate);
    let b = s
        .convert(reference(3), Kind::Brep, approximate(), STOP)
        .unwrap();
    assert_eq!(b.report.fidelity, Fidelity::Approximate);
    assert!(b.shape.to_value().is_ok());
}

#[test]
fn sdf_sphere_reports_sampled_residual_not_certified_error() {
    let f = Field::new(3., |p| Ok(sphere_sdf(p, 1.1))).unwrap();
    let s = Shape::new(reference(1), Geometry::Sdf(f), metadata()).unwrap();
    let c = s
        .convert(
            reference(2),
            Kind::Mesh,
            Options {
                require_closed_mesh: true,
                ..approximate()
            },
            STOP,
        )
        .unwrap();
    let r = c.report.field.unwrap();
    assert!(r.distance_units_declared);
    assert_eq!(r.cell_size_mm, 0.25);
    assert_eq!(r.vertices_near_clip_box, 0);
    assert!(r.max_abs_original_field_at_vertices < 0.07);
    let Value::Mesh(m) = c.shape.to_value().unwrap() else {
        panic!("mesh expected");
    };
    for p in &m.vertices {
        let radius = p[0].hypot(p[1]).hypot(p[2]);
        assert!((radius - 1.1).abs() < 0.07);
    }
    assert!(c.report.certified_max_deviation_mm.is_none());
    assert!(c.report.target_mesh.unwrap().closed_oriented());
    assert_eq!(c.shape.metadata(), s.metadata());
}

#[test]
fn implicit_fields_do_not_claim_distance_or_unclipped_surface() {
    let f = Field::new(2., |_| Ok(-1.)).unwrap();
    let s = Shape::new(reference(1), Geometry::Implicit(f), Metadata::default()).unwrap();
    let c = s
        .convert(reference(2), Kind::Mesh, approximate(), STOP)
        .unwrap();
    let r = c.report.field.unwrap();
    assert!(!r.distance_units_declared);
    assert_eq!(r.max_abs_original_field_at_vertices, 1.);
    assert!(r.vertices_near_clip_box > 0);
    let bad = Field::new(2., |_| Ok(f64::NAN)).unwrap();
    let bad = Shape::new(reference(3), Geometry::Implicit(bad), Metadata::default()).unwrap();
    assert!(
        bad.convert(reference(4), Kind::Mesh, approximate(), STOP)
            .is_err()
    );
    assert!(
        s.convert(
            reference(5),
            Kind::Mesh,
            Options {
                field_resolution: 65,
                ..approximate()
            },
            STOP,
        )
        .is_err()
    );
}

#[test]
fn planar_tspline_extracts_exact_nurbs_patches() {
    let cage = Arc::new(Cage::tspline_patch(10., 12., 4, 4, 0., STOP).unwrap());
    let shape = Shape::new(reference(1), Geometry::Subd(cage), metadata()).unwrap();
    let result = shape
        .convert(reference(2), Kind::NurbsPatches, Options::default(), STOP)
        .unwrap();
    assert_eq!(result.report.fidelity, Fidelity::ExactGeometry);
    let Geometry::NurbsPatches(patches) = result.shape.geometry() else {
        panic!("patches expected");
    };
    assert_eq!(patches.len(), 1);
    let p = &patches[0];
    let [[u0, u1], [v0, v1]] = p.domain();
    let a = p.eval(u0, v0).unwrap();
    let b = p.eval(u1, v1).unwrap();
    let center = p.eval((u0 + u1) / 2., (v0 + v1) / 2.).unwrap();
    assert!((a.x + 5.).abs() < 1e-9 && (a.y + 6.).abs() < 1e-9);
    assert!((b.x - 5.).abs() < 1e-9 && (b.y - 6.).abs() < 1e-9);
    assert!(center.x.abs() < 1e-9 && center.y.abs() < 1e-9 && center.z.abs() < 1e-9);
    assert!(
        shape
            .convert(
                reference(3),
                Kind::Brep,
                Options {
                    cap: true,
                    ..approximate()
                },
                STOP
            )
            .is_err()
    );
}

#[test]
fn mesh_vertex_sampling_and_cloud_identity_preserve_explicit_metadata() {
    let original = tetrahedron();
    let s = Shape::from_value(
        reference(1),
        &Value::Mesh(Arc::clone(&original)),
        metadata(),
    )
    .unwrap();
    assert!(
        s.convert(reference(2), Kind::PointCloud, Options::default(), STOP)
            .is_err()
    );
    let cloud = s
        .convert(reference(2), Kind::PointCloud, approximate(), STOP)
        .unwrap();
    assert_eq!(cloud.report.fidelity, Fidelity::Approximate);
    assert_eq!(cloud.report.target_points.unwrap().points, 4);
    assert_eq!(cloud.report.target_points.unwrap().payload_bytes, 96);
    assert!(cloud.report.target_mesh.is_none());
    assert_eq!(cloud.shape.metadata(), s.metadata());
    let Geometry::PointCloud(points) = cloud.shape.geometry() else {
        panic!("point cloud expected");
    };
    assert_eq!(points.points(), original.vertices.as_slice());
    assert!(cloud.shape.to_value().is_err());
    assert!(
        cloud
            .shape
            .convert(reference(3), Kind::Voxel, approximate(), STOP)
            .is_err()
    );
    let identity = cloud
        .shape
        .convert_checked(
            reference(3),
            Kind::PointCloud,
            Options::default(),
            ErrorGate::Certified,
            STOP,
        )
        .unwrap();
    assert_eq!(identity.shape.origin(), Origin::DerivedApproximate);
    let Geometry::PointCloud(same) = identity.shape.geometry() else {
        panic!("point cloud expected");
    };
    assert!(std::ptr::eq(points.points(), same.points()));
    assert!(PointCloud::new(Arc::from([]), STOP).is_err());
    assert!(PointCloud::new(Arc::from([[f64::NAN, 0., 0.]]), STOP).is_err());
    assert!(PointCloud::new(Arc::from([[0.; 3]]), &|| true).is_err());
}

// Independent one-cell adapter fixture, not the unmerged sparse voxel engine.
struct CellFixture {
    pitch: f64,
}

impl VoxelBackend for CellFixture {
    fn pitch_mm(&self) -> f64 {
        self.pitch
    }

    fn occupied_cell_count(&self) -> usize {
        1
    }

    fn boundary_mesh(&self, stop: kernel_bridge::Stop<'_>) -> Result<Mesh, String> {
        let b = kernel_bridge::box_solid(self.pitch, self.pitch, self.pitch, stop)?;
        Ok(b.preview().as_ref().clone())
    }
}

#[test]
fn voxel_boundary_is_explicit_and_backend_identity_is_shared() {
    assert!(Voxel::new(Arc::new(CellFixture { pitch: 0. })).is_err());
    let voxel = Voxel::new(Arc::new(CellFixture { pitch: 2. })).unwrap();
    let s = Shape::new(reference(1), Geometry::Voxel(voxel), metadata()).unwrap();
    let identity = s
        .convert(reference(2), Kind::Voxel, Options::default(), STOP)
        .unwrap();
    let (Geometry::Voxel(a), Geometry::Voxel(b)) = (s.geometry(), identity.shape.geometry()) else {
        panic!("voxel expected");
    };
    assert!(Arc::ptr_eq(a.backend(), b.backend()));
    assert!(
        s.convert(reference(3), Kind::Mesh, Options::default(), STOP)
            .is_err()
    );
    let m = s
        .convert(
            reference(3),
            Kind::Mesh,
            Options {
                require_closed_mesh: true,
                ..approximate()
            },
            STOP,
        )
        .unwrap();
    let report = m.report.source_voxel.unwrap();
    assert_eq!(report.occupied_cells, 1);
    assert_eq!(report.pitch_mm, 2.);
    assert_eq!(m.shape.metadata(), s.metadata());
    assert!(m.report.target_mesh.unwrap().closed_oriented());
    assert!(m.report.certified_max_deviation_mm.is_none());
    let Geometry::Mesh(mesh) = m.shape.geometry() else {
        panic!("mesh expected");
    };
    assert!((kernel_bridge::mesh_volume(mesh).abs() - 8.).abs() < 1e-8);
}

#[test]
fn error_gates_fail_closed_and_do_not_promote_sampled_evidence() {
    let strict = Shape::new(reference(1), Geometry::Mesh(tetrahedron()), metadata()).unwrap();
    assert!(
        strict
            .convert_checked(
                reference(2),
                Kind::Subd,
                approximate(),
                ErrorGate::SampledBidirectional,
                STOP,
            )
            .is_err()
    );
    let mut permissive_metadata = metadata();
    permissive_metadata.tolerance.absolute_mm = 10.;
    let permissive = Shape::new(
        reference(1),
        Geometry::Mesh(tetrahedron()),
        permissive_metadata,
    )
    .unwrap();
    let c = permissive
        .convert_checked(
            reference(2),
            Kind::Subd,
            approximate(),
            ErrorGate::SampledBidirectional,
            STOP,
        )
        .unwrap();
    assert_eq!(c.shape.origin(), Origin::DerivedApproximate);
    assert!(
        c.report
            .check_error_gate(10., ErrorGate::Certified)
            .is_err()
    );
    assert!(
        c.report
            .check_error_gate(10., ErrorGate::DeclaredSdfResidual)
            .is_err()
    );
    assert!(
        c.report
            .check_error_gate(f64::NAN, ErrorGate::SampledBidirectional)
            .is_err()
    );
}

#[test]
fn sdf_residual_gate_is_one_way_and_rejects_implicit_or_clipped_fields() {
    let mut m = metadata();
    m.tolerance.absolute_mm = 0.07;
    let sphere = Field::new(3., |p| Ok(sphere_sdf(p, 1.1))).unwrap();
    let s = Shape::new(reference(1), Geometry::Sdf(sphere.clone()), m.clone()).unwrap();
    let c = s
        .convert_checked(
            reference(2),
            Kind::Mesh,
            approximate(),
            ErrorGate::DeclaredSdfResidual,
            STOP,
        )
        .unwrap();
    assert!(c.report.certified_max_deviation_mm.is_none());
    assert!(
        c.report
            .check_error_gate(0.07, ErrorGate::SampledBidirectional)
            .is_err()
    );
    let implicit = Shape::new(reference(3), Geometry::Implicit(sphere), m.clone()).unwrap();
    assert!(
        implicit
            .convert_checked(
                reference(4),
                Kind::Mesh,
                approximate(),
                ErrorGate::DeclaredSdfResidual,
                STOP,
            )
            .is_err()
    );
    let clipped = Field::new(2., |_| Ok(-1.)).unwrap();
    let clipped = Shape::new(reference(5), Geometry::Sdf(clipped), m).unwrap();
    assert!(
        clipped
            .convert_checked(
                reference(6),
                Kind::Mesh,
                approximate(),
                ErrorGate::DeclaredSdfResidual,
                STOP,
            )
            .is_err()
    );
}

#[test]
fn rational_tensor_cage_roundtrip_has_independent_bernstein_oracle() {
    let knots = vec![0., 0., 0., 0., 1., 1., 1., 1.];
    let mut points = Vec::new();
    let mut weights = Vec::new();
    for j in 0..4 {
        for i in 0..4 {
            let raised = i == 1 && j == 2;
            points.push(Vec3::new(i as f64, j as f64, if raised { 4. } else { 0. }));
            weights.push(if raised { 2. } else { 1. });
        }
    }
    let patch = NurbsSurface::new([3, 3], [knots.clone(), knots], &points, &weights).unwrap();
    let source = Shape::new(
        reference(1),
        Geometry::NurbsPatches(Arc::new(vec![patch.clone()])),
        metadata(),
    )
    .unwrap();
    let cage = source
        .convert(reference(2), Kind::Subd, Options::default(), STOP)
        .unwrap();
    assert_eq!(cage.report.fidelity, Fidelity::ExactGeometry);
    let Geometry::Subd(native) = cage.shape.geometry() else {
        panic!("T-spline cage expected");
    };
    let ts = native.tspline().unwrap();
    let center = ts.eval(0.5, 0.5).unwrap();
    // At the midpoint, the raised control has Bernstein weight 9/64.
    // Doubling its rational weight gives denominator 73/64.
    assert!((center.x - 105. / 73.).abs() < 1e-10);
    assert!((center.y - 114. / 73.).abs() < 1e-10);
    assert!((center.z - 72. / 73.).abs() < 1e-10);
    let roundtrip = cage
        .shape
        .convert(reference(3), Kind::NurbsPatches, Options::default(), STOP)
        .unwrap();
    assert_eq!(roundtrip.report.fidelity, Fidelity::ExactGeometry);
    assert_eq!(roundtrip.shape.metadata(), source.metadata());
    let Geometry::NurbsPatches(patches) = roundtrip.shape.geometry() else {
        panic!("NURBS expected");
    };
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].homogeneous(), patch.homogeneous());
    for (u, v) in [(0., 0.), (0.17, 0.83), (0.5, 0.5), (1., 1.)] {
        let a = patch.eval(u, v).unwrap();
        let b = patches[0].eval(u, v).unwrap();
        assert!((a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z) < 1e-10);
    }
    let multiple = Shape::new(
        reference(4),
        Geometry::NurbsPatches(Arc::new(vec![patch.clone(), patch])),
        metadata(),
    )
    .unwrap();
    assert!(
        multiple
            .convert(reference(5), Kind::Subd, approximate(), STOP)
            .is_err()
    );
}
