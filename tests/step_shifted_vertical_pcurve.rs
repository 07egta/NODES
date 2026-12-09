use solidcraft_kernel::{measure, step_export, step_import};
const ORIGINAL: &str = include_str!("fixtures/step/foreign-full-cylinder.step");
const ANCHOR: &str = "#46 = CARTESIAN_POINT('',(6.28318530718,0.));";
const DIR: &str = "#48 = DIRECTION('',(0.,1.));";
fn check(input: &str) -> solidcraft_kernel::Body {
    let m = step_import(input).unwrap();
    assert!(
        m.warnings.is_empty() && m.bodies.len() == 1,
        "{:?}",
        m.warnings
    );
    let b = m.bodies.into_iter().next().unwrap();
    assert!(!b.closed);
    let a = measure(&b.body).unwrap();
    assert!((a.area - std::f64::consts::PI * 24.).abs() < 0.01);
    assert!(a.bbox.min.z.abs() < 1e-8 && (a.bbox.max.z - 4.).abs() < 1e-8);
    b.body
}
#[test]
fn moving_a_vertical_pcurve_origin_along_the_same_line_keeps_a_full_cylinder() {
    for v in [-3.5, 2., 9.] {
        assert_eq!(ORIGINAL.matches(ANCHOR).count(), 1);
        let edited = ORIGINAL.replace(
            ANCHOR,
            &format!("#46 = CARTESIAN_POINT('',(6.28318530718,{v:.3}));"),
        );
        let body = check(&edited);
        check(&step_export(&[&body], "shifted seam").unwrap());
    }
}
#[test]
fn an_anchor_that_looks_a_turn_apart_cannot_hide_aliased_physical_branches() {
    assert_eq!(ORIGINAL.matches(ANCHOR).count(), 1);
    assert_eq!(ORIGINAL.matches(DIR).count(), 1);
    let aliased = ORIGINAL
        .replace(
            ANCHOR,
            "#46 = CARTESIAN_POINT('',(6.28318530718,-6283185307.18));",
        )
        .replace(DIR, "#48 = DIRECTION('',(-1.E-9,1.));");
    assert!(!step_import(&aliased).is_ok_and(|r| !r.bodies.is_empty()));
}
