//! B-rep healing bridge: naked-edge welding (`ExactHeal`).
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::sync::Arc;

fn go() -> bool {
    false
}

#[test]
fn closed_solid_is_returned_unchanged() {
    let b = kb::box_solid(10., 20., 30., &go).unwrap();
    let healed = ko::heal_brep(&b, 1e-4, &go).unwrap();
    assert!(healed.is_closed());
    assert_eq!(healed.face_count(), b.face_count());
    assert_eq!(healed.volume(), b.volume());
}

#[test]
fn nothing_to_weld_explains_why() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let open = nurbs_nodes::run(K::ExactRemoveFace, &[&b, &Value::Number(0.)], &go).unwrap();
    let Some(Value::Brep(sheet)) = open.first() else {
        panic!("expected a B-rep sheet");
    };
    assert!(!sheet.is_closed());
    let message = ko::heal_brep(sheet, 1e-4, &go).unwrap_err();
    assert!(message.contains("溶接"), "{message}");
}

#[test]
fn bad_tolerance_and_cancel_are_errors() {
    let b = kb::box_solid(10., 20., 30., &go).unwrap();
    for bad in [f64::NAN, 0., -1., f64::INFINITY] {
        assert!(ko::heal_brep(&b, bad, &go).is_err(), "{bad}");
    }
    assert!(ko::heal_brep(&b, 1e-4, &|| true).is_err());
}

#[test]
fn node_is_registered_and_round_trips_through_serde() {
    assert!(K::all().contains(&K::ExactHeal));
    assert!(nurbs_nodes::is_kind(K::ExactHeal));
    let text = serde_json::to_string(&K::ExactHeal).unwrap();
    assert_eq!(text, "\"exact_heal\"");
    assert_eq!(serde_json::from_str::<K>(&text).unwrap(), K::ExactHeal);
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let out = nurbs_nodes::run(K::ExactHeal, &[&b, &Value::Number(1e-4)], &go).unwrap();
    assert!(matches!(out.as_slice(), [Value::Brep(r)] if r.is_closed()));
}
