//! Regression candidates for native B-rep closure versus faceted display closure.
use nodes::kernel_bridge::{self as kb, Bool, BrepValue};
use solidcraft_geom::Vec3;
use solidcraft_kernel as sk;

#[test]
fn native_box_and_cylinder_are_closed() {
    let go = || false;
    let box_body = kb::box_solid(10., 20., 30., &go).unwrap();
    let cylinder = kb::cylinder([0., 0., 0.], [0., 0., 1.], 5., 10., &go).unwrap();
    for value in [box_body, cylinder] {
        assert!(value.native_is_closed());
        assert!(value.is_closed());
        assert!(value.volume().unwrap() > 0.);
    }
}

#[test]
fn watertight_mesh_is_not_a_native_solid_and_cannot_enter_exact_boolean() {
    let go = || false;
    let original = kb::box_solid(10., 10., 10., &go).unwrap();
    let points: Vec<Vec3> = original
        .preview()
        .vertices
        .iter()
        .copied()
        .map(kb::v3)
        .collect();
    let body = sk::mesh_body(&points, &original.preview().triangles).unwrap();
    let faceted = BrepValue::new(body, &go).unwrap();
    assert!(faceted.mesh_is_watertight());
    assert!(faceted.is_closed());
    assert!(!faceted.native_is_closed());
    assert!(kb::boolean(&original, &faceted, Bool::Union, &go).is_err());
    assert!(kb::boolean(&faceted, &original, Bool::Difference, &go).is_err());
    assert!(kb::shell(&faceted, 1., Some(0), &go).is_err());
    assert!(original.native_is_closed());
    assert!((original.volume().unwrap() - 1000.).abs() < 1e-3);
}

#[test]
fn open_native_shell_is_not_a_closed_solid() {
    let go = || false;
    let original = kb::box_solid(10., 10., 10., &go).unwrap();
    let open = sk::remove_faces(original.body(), &[0]).unwrap();
    let open = BrepValue::new(open, &go).unwrap();
    assert!(!open.native_is_closed());
    assert!(!open.is_closed());
    assert!(open.volume().is_none());
    assert!(kb::boolean(&original, &open, Bool::Intersection, &go).is_err());
    assert!(kb::shell(&open, 1., Some(0), &go).is_err());
    assert!(original.native_is_closed());
}

#[test]
fn failed_and_cancelled_solid_edits_leave_the_operand_intact() {
    let go = || false;
    let original = kb::box_solid(10., 10., 10., &go).unwrap();
    let preview = original.preview().clone();
    assert!(kb::shell(&original, f64::NAN, Some(0), &go).is_err());
    assert_eq!(
        kb::boolean(&original, &original, Bool::Union, &|| true).unwrap_err(),
        kb::STOPPED
    );
    assert!(original.native_is_closed());
    assert!(std::sync::Arc::ptr_eq(original.preview(), &preview));
    assert!((original.volume().unwrap() - 1000.).abs() < 1e-3);
}

#[test]
fn hollow_box_has_native_closed_shells_and_less_material() {
    let go = || false;
    let original = kb::box_solid(10., 10., 10., &go).unwrap();
    let result = kb::shell(&original, 1., Some(usize::MAX), &go).unwrap();
    assert!(result.native_is_closed());
    let volume = result.volume().unwrap();
    assert!((volume - 424.).abs() < 0.5, "material volume {volume}");
    assert!((original.volume().unwrap() - 1000.).abs() < 1e-3);
}
