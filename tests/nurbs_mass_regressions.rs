//! B-rep surface area and centroid against closed-form values.
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::f64::consts::PI;
use std::sync::Arc;

fn go() -> bool {
    false
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

#[test]
fn cylinder_mass_matches_closed_forms() {
    let c = kb::cylinder([1., 2., 3.], [0., 0., 1.], 10., 20., &go).unwrap();
    let m = ko::mass_properties(&c, &go).unwrap();
    assert!(rel(m.volume, PI * 100. * 20.) < 1e-3, "{m:?}");
    assert!(
        rel(m.area, 2. * PI * 100. + 2. * PI * 10. * 20.) < 1e-3,
        "{m:?}"
    );
    assert!((m.centroid[0] - 1.).abs() < 1e-3, "{m:?}");
    assert!((m.centroid[1] - 2.).abs() < 1e-3, "{m:?}");
    assert!((m.centroid[2] - 13.).abs() < 1e-3, "{m:?}");
}

#[test]
fn sphere_mass_matches_closed_forms() {
    let s = kb::sphere([5., -4., 2.], 10., &go).unwrap();
    let m = ko::mass_properties(&s, &go).unwrap();
    assert!(rel(m.volume, 4. / 3. * PI * 1000.) < 1e-3, "{m:?}");
    assert!(rel(m.area, 4. * PI * 100.) < 1e-3, "{m:?}");
    for (c, want) in m.centroid.iter().zip([5., -4., 2.]) {
        assert!((c - want).abs() < 1e-2, "{m:?}");
    }
}

#[test]
fn box_area_and_nodes() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let area = nurbs_nodes::run(K::ExactArea, &[&b], &go).unwrap();
    let [Value::Number(a)] = area.as_slice() else {
        panic!("expected a number")
    };
    assert!(rel(*a, 2. * (200. + 300. + 600.)) < 1e-6, "{a}");
    let centroid = nurbs_nodes::run(K::ExactCentroid, &[&b], &go).unwrap();
    assert!(matches!(centroid.as_slice(), [Value::Point(p)] if p.iter().all(|v| v.is_finite())));
}

#[test]
fn open_sheet_has_area_but_no_centroid() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let open = nurbs_nodes::run(K::ExactRemoveFace, &[&b, &Value::Number(0.)], &go).unwrap();
    let sheet = &open[0];
    assert!(nurbs_nodes::run(K::ExactArea, &[sheet], &go).is_ok());
    assert!(nurbs_nodes::run(K::ExactCentroid, &[sheet], &go).is_err());
}

#[test]
fn nodes_are_registered_and_serialise_by_snake_case_name() {
    for (kind, name) in [
        (K::ExactArea, "exact_area"),
        (K::ExactCentroid, "exact_centroid"),
    ] {
        assert!(K::all().contains(&kind));
        assert!(nurbs_nodes::is_kind(kind));
        let text = serde_json::to_string(&kind).unwrap();
        assert_eq!(text, format!("\"{name}\""));
        assert_eq!(serde_json::from_str::<K>(&text).unwrap(), kind);
    }
    let m = ko::mass_properties(&kb::box_solid(1., 1., 1., &go).unwrap(), &|| true);
    assert!(m.is_err());
}
