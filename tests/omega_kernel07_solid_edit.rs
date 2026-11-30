//! Advanced solid editing node contracts (KERNEL EVOLUTION omega 07).
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::node_access::{InputAccess, for_input};
use nodes::nurbs_nodes;
use std::sync::Arc;

#[test]
fn offset_box_expands_and_contracts() {
    let stop = &|| false;
    let b = kb::box_solid(10., 20., 30., stop).unwrap();
    for (distance, expected) in [(1., 8448.), (-1., 4032.)] {
        let edited = ko::offset_solid_edit(&b, None, distance, stop).unwrap();
        assert!(edited.is_closed());
        assert_eq!(edited.face_count(), 6);
        assert!((edited.volume().unwrap() - expected).abs() < 0.01);
    }
    let moved = ko::offset_solid_edit(&b, Some(0.), 1., stop).unwrap();
    assert!(moved.is_closed());
    assert!(moved.volume().unwrap() > b.volume().unwrap());
    assert_eq!(b.face_count(), 6);
    assert!((b.volume().unwrap() - 6000.).abs() < 0.01);
    assert!(ko::offset_solid_edit(&b, None, -100., stop).is_err());
}

#[test]
fn invalid_selection_size_and_cancel_are_errors() {
    let stop = &|| false;
    let b = kb::box_solid(10., 20., 30., stop).unwrap();
    assert!(ko::offset_solid_edit(&b, Some(0.5), 1., stop).is_err());
    assert!(ko::offset_solid_edit(&b, Some(99.), 1., stop).is_err());
    assert!(ko::offset_solid_edit(&b, None, f64::NAN, stop).is_err());
    assert!(ko::offset_solid_edit(&b, None, 1., &|| true).is_err());
    assert!(ko::advanced_chamfer(&b, 1., 180., 0., 0., true, stop).is_err());
    assert!(ko::advanced_fillet(&b, -1., 0., true, stop).is_err());
    assert!(ko::fillet_each_edit(&b, &[0., 0.], &[1., 2.], stop).is_err());
    assert!(ko::fillet_each_edit(&b, &[0., 1.], &[1.], stop).is_err());
    assert!(ko::delete_face_healed(&b, -1., stop).is_err());
    assert!(ko::extend_surface_edit(&b, 0., 1., 0., stop).is_err());
    assert!(ko::stitch_surfaces(&b, &b, 0.0001, stop).is_err());
}

#[test]
fn new_nodes_are_registered_and_list_contract_is_explicit() {
    for kind in [
        K::ExactFilletG2,
        K::ExactFilletChord,
        K::ExactFilletEach,
        K::ExactChamferAngle,
        K::ExactChamferUnequal,
        K::ExactOffsetSolid,
        K::ExactMoveFaceNormal,
        K::ExactDeleteFace,
        K::ExactExtendSurface,
        K::ExactStitch,
        K::ExactOffsetSelectedSurface,
    ] {
        assert!(K::all().contains(&kind));
        assert!(nurbs_nodes::is_kind(kind));
        assert_ne!(kind.spec().label, "不明なノード");
    }
    assert_eq!(
        for_input(K::ExactFilletEach, 0),
        Some(InputAccess::SingleItem)
    );
    assert_eq!(for_input(K::ExactFilletEach, 1), Some(InputAccess::List));
    assert_eq!(for_input(K::ExactFilletEach, 2), Some(InputAccess::List));
    let body = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &|| false).unwrap()));
    let output =
        nurbs_nodes::run(K::ExactOffsetSolid, &[&body, &Value::Number(1.)], &|| false).unwrap();
    assert!(matches!(output.as_slice(), [Value::Brep(b)] if b.is_closed()));
    let bodies = [body.clone(), body];
    let edges = [Value::Number(0.)];
    let radii = [Value::Number(1.)];
    assert!(
        nurbs_nodes::run_list(K::ExactFilletEach, &[&bodies, &edges, &radii], &|| false).is_err()
    );
}

#[test]
fn legacy_heal_face_shares_the_delete_face_core() {
    let stop: &(dyn Fn() -> bool + Sync) = &|| false;
    let b = kb::box_solid(10., 20., 30., stop).unwrap();
    let value = Value::Brep(Arc::new(b.clone()));
    for face in 0..b.face_count() {
        let index = Value::Number(face as f64);
        let old = nodes::brep_edit_nodes::run(K::ExactHealFace, &[&value, &index], stop);
        let new = ko::delete_face_healed(&b, face as f64, stop);
        assert_eq!(old.is_ok(), new.is_ok(), "face {face}");
        if let (Ok(old), Ok(new)) = (old, new) {
            let [Value::Brep(old)] = old.as_slice() else {
                panic!("expected one B-rep")
            };
            assert_eq!(old.face_count(), new.face_count());
            assert_eq!(old.volume(), new.volume());
        }
    }
    // Invalid indices stay errors through the alias.
    for bad in [-1., 0.5, f64::NAN, 1e9] {
        let index = Value::Number(bad);
        assert!(nodes::brep_edit_nodes::run(K::ExactHealFace, &[&value, &index], stop).is_err());
    }
}
