use nodes::{
    hybrid_shape::{Attributes, DisplayUnit, Fidelity, Field, Geometry, Kind, Metadata, Options, Origin, Shape, ShapeRef, Tolerance},
    implicit::sphere_sdf,
    kernel_bridge,
    model::{Mesh, Value},
    subd::Cage,
};
use std::sync::Arc;

const STOP: &dyn Fn() -> bool = &|| false;

fn reference(object: u64) -> ShapeRef {
    ShapeRef { object, revision: 0 }
}

fn approximate() -> Options {
    Options { allow_approximate: true, ..Options::default() }
}

fn metadata() -> Metadata {
    let mut attrs = Attributes { name: "part".into(), layer: "manufacturing".into(), rgba: Some([1, 2, 3, 255]), ..Attributes::default() };
    attrs.user.insert("material".into(), "Al".into());
    Metadata { unit: DisplayUnit::Inch, attributes: attrs, tolerance: Tolerance::default() }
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
    assert!(shape.convert(reference(2), Kind::Mesh, Options::default(), STOP).is_err());
    let result = shape.convert(reference(2), Kind::Mesh, Options { require_closed_mesh: true, ..approximate() }, STOP).unwrap();
    assert_eq!(result.report.fidelity, Fidelity::Approximate);
    assert_eq!(result.shape.origin(), Origin::DerivedApproximate);
    assert_eq!(result.shape.derived_from(), Some(reference(1)));
    assert_eq!(result.shape.metadata(), shape.metadata());
    assert_eq!(result.report.source_native_closed, Some(true));
    assert!(result.report.certified_max_deviation_mm.is_none());
    let Value::Mesh(mesh) = result.shape.to_value().unwrap() else { panic!("mesh expected") };
    assert!(Arc::ptr_eq(&mesh, b.preview()));
    assert!((kernel_bridge::mesh_volume(&mesh).abs() - 6000.).abs() < 1e-5);
    let audit = result.report.target_mesh.unwrap();
    assert!(audit.closed_oriented());
    assert_eq!(audit.payload_bytes, audit.vertices * 24 + audit.triangles * 12);
    assert!(result.shape.convert(reference(3), Kind::Brep, approximate(), STOP).is_err());
    let identity = result.shape.convert(reference(3), Kind::Mesh, Options::default(), STOP).unwrap();
    assert_eq!(identity.report.fidelity, Fidelity::Lossless);
    assert_eq!(identity.shape.origin(), Origin::DerivedApproximate);
    let Value::Mesh(same) = identity.shape.to_value().unwrap() else { panic!("mesh expected") };
    assert!(Arc::ptr_eq(&mesh, &same));
}

#[test]
fn triangular_control_roundtrip_is_distinct_from_limit_surface() {
    let mesh = tetrahedron();
    let s = Shape::from_value(reference(1), &Value::Mesh(Arc::clone(&mesh)), metadata()).unwrap();
    let subd = s.convert(reference(2), Kind::Subd, approximate(), STOP).unwrap();
    assert_eq!(subd.report.fidelity, Fidelity::Approximate);
    let deviation = subd.report.sampled_mesh_deviation.as_ref().unwrap();
    assert_eq!(deviation.source_samples, 4);
    assert!(deviation.max_source_to_target_mm > 0.);
    assert!(deviation.max_source_to_target_mm < 10.);
    assert!(deviation.target_samples > 0 && deviation.max_target_to_source_mm.is_finite());
    assert_eq!(subd.shape.triangular_control_mesh(STOP).unwrap(), *mesh);
    assert_eq!(subd.shape.metadata(), s.metadata());
    let limit = subd.shape.convert(reference(3), Kind::Mesh, approximate(), STOP).unwrap();
    let Value::Mesh(m) = limit.shape.to_value().unwrap() else { panic!("mesh expected") };
    assert_ne!(m.as_ref(), mesh.as_ref());
    assert!(limit.report.target_mesh.unwrap().closed_oriented());
}

#[test]
fn rejects_non_manifold_and_invalid_references_or_cancelled_work() {
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., -1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
    };
    let s = Shape::new(reference(1), Geometry::Mesh(Arc::new(mesh)), Metadata::default()).unwrap();
    assert!(s.convert(reference(2), Kind::Subd, approximate(), STOP).is_err());
    assert!(s.convert(reference(1), Kind::Mesh, Options::default(), STOP).is_err());
    assert!(s.convert(reference(2), Kind::Mesh, Options::default(), &|| true).is_err());
    let invalid = Metadata { tolerance: Tolerance { absolute_mm: f64::NAN, angle_rad: 1e-9 }, ..Metadata::default() };
    assert!(Shape::new(reference(2), Geometry::Mesh(tetrahedron()), invalid).is_err());
}

#[test]
fn grid_cage_extracts_native_periodic_nurbs_without_claiming_id_equivalence() {
    let cage = Arc::new(Cage::cylinder_cage(10., 20., 8, 4, 0., STOP).unwrap());
    let s = Shape::new(reference(1), Geometry::Subd(cage), metadata()).unwrap();
    let c = s.convert(reference(2), Kind::NurbsPatches, Options::default(), STOP).unwrap();
    assert_eq!(c.report.fidelity, Fidelity::ExactGeometry);
    assert_eq!(c.shape.origin(), Origin::DerivedExact);
    let Geometry::NurbsPatches(patches) = c.shape.geometry() else { panic!("patches expected") };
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
    assert!(s.convert(reference(2), Kind::NurbsPatches, Options::default(), STOP).is_err());
    let c = s.convert(reference(2), Kind::NurbsPatches, approximate(), STOP).unwrap();
    let Geometry::NurbsPatches(patches) = c.shape.geometry() else { panic!("patches expected") };
    assert_eq!(patches.len(), 6);
    for p in patches.iter() {
        let v = p.eval(0.5, 0.5).unwrap();
        assert!(v.x.is_finite() && v.y.is_finite() && v.z.is_finite());
    }
    assert_eq!(c.report.fidelity, Fidelity::Approximate);
    let b = s.convert(reference(3), Kind::Brep, approximate(), STOP).unwrap();
    assert_eq!(b.report.fidelity, Fidelity::Approximate);
    assert!(b.shape.to_value().is_ok());
}

#[test]
fn sdf_sphere_reports_sampled_residual_not_certified_error() {
    let f = Field::new(3., |p| Ok(sphere_sdf(p, 1.1))).unwrap();
    let s = Shape::new(reference(1), Geometry::Sdf(f), metadata()).unwrap();
    let c = s.convert(reference(2), Kind::Mesh, Options { require_closed_mesh: true, ..approximate() }, STOP).unwrap();
    let r = c.report.field.unwrap();
    assert!(r.distance_units_declared);
    assert_eq!(r.cell_size_mm, 0.25);
    assert_eq!(r.vertices_near_clip_box, 0);
    assert!(r.max_abs_original_field_at_vertices < 0.07);
    let Value::Mesh(m) = c.shape.to_value().unwrap() else { panic!("mesh expected") };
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
    let c = s.convert(reference(2), Kind::Mesh, approximate(), STOP).unwrap();
    let r = c.report.field.unwrap();
    assert!(!r.distance_units_declared);
    assert_eq!(r.max_abs_original_field_at_vertices, 1.);
    assert!(r.vertices_near_clip_box > 0);
    let bad = Field::new(2., |_| Ok(f64::NAN)).unwrap();
    let bad = Shape::new(reference(3), Geometry::Implicit(bad), Metadata::default()).unwrap();
    assert!(bad.convert(reference(4), Kind::Mesh, approximate(), STOP).is_err());
    assert!(s.convert(reference(5), Kind::Mesh, Options { field_resolution: 65, ..approximate() }, STOP).is_err());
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
