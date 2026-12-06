use nodes::kernel_bridge::BrepValue;
use nodes::model::{NodeKind, Value};
use nodes::nurbs_nodes;
use solidcraft_geom::{Plane, Seg2, Vec2, Vec3};
use solidcraft_kernel as sk;
use std::f64::consts::PI;
use std::sync::Arc;

fn check(body: sk::Body, expected: f64) {
    let brep = BrepValue::new(body, &|| false).unwrap();
    let value = Value::Brep(Arc::new(brep));
    let out = nurbs_nodes::run(NodeKind::ExactArea, &[&value], &|| false).unwrap();
    let [Value::Number(area)] = out.as_slice() else {
        panic!("expected an area")
    };
    let error = area - expected;
    assert!(
        error.abs() < 1e-9,
        "area={area}, expected={expected}, error={error}"
    );
}

fn cylinder() -> sk::Body {
    sk::cylinder(Vec3::ZERO, Vec3::Z, 10., 30.).unwrap()
}

#[test]
fn closed_cylinder() {
    check(cylinder(), 800. * PI);
}

#[test]
fn half_cylinder_sheet() {
    let body = cylinder();
    let keep = (0..body.face_count())
        .find(|&i| {
            matches!(
                sk::face_surface(&body, i),
                Some(sk::FaceSurface::Cylinder { .. })
            )
        })
        .unwrap();
    let remove: Vec<_> = (0..body.face_count()).filter(|&i| i != keep).collect();
    check(sk::remove_faces(&body, &remove).unwrap(), 300. * PI);
}

#[test]
fn axial_slice_with_planar_cut_face() {
    let body = sk::cylinder(Vec3::ZERO, Vec3::Z, 10., 32.).unwrap();
    let parts = sk::split_by_plane(&body, &Plane::XZ).unwrap();
    assert_eq!(parts.len(), 2);
    for part in parts {
        check(part, 420. * PI + 640.);
    }
}

#[test]
fn bowed_quarter_circle_keeps_measured_area() {
    let section = Seg2::Conic {
        a: Vec2::new(10., 0.),
        apex: Vec2::new(10., 10. + 1e-7),
        b: Vec2::new(0., 10.),
        w: std::f64::consts::FRAC_1_SQRT_2,
    };
    let body = sk::extrude_sheet(&Plane::XY, &[vec![section]], 0., 32.).unwrap();
    let brep = BrepValue::new(body, &|| false).unwrap();
    let measured = nodes::kernel_ops::mass_properties(&brep, &|| false)
        .unwrap()
        .area;
    let value = Value::Brep(Arc::new(brep));
    let out = nurbs_nodes::run(NodeKind::ExactArea, &[&value], &|| false).unwrap();
    assert!(matches!(&out[..], [Value::Number(area)] if *area == measured));
}
