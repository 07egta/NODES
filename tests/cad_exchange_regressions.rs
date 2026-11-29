//! Exact CAD exchange regressions exercised by the root package CI.
use nodes::kernel_bridge as kb;

fn go() -> bool {
    false
}

fn box_step() -> String {
    let body = kb::box_solid(20., 30., 40., &go).unwrap();
    kb::step_export(&[&body], &go).unwrap()
}

fn append_entity(text: &str, entity: &str) -> String {
    text.replacen(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{entity}\nENDSEC;\nEND-ISO-10303-21;"),
        1,
    )
}

#[test]
fn duplicate_step_entity_is_not_silently_accepted() {
    let text = box_step();
    let line = text.lines().find(|line| line.starts_with("#1=")).unwrap();
    let bad = append_entity(&text, line);
    let loose = solidcraft_kernel::step_import(&bad).unwrap();
    assert!(!loose.warnings.is_empty());
    let error = kb::step_import(&bad, &go).err().unwrap();
    assert!(error.contains("defined twice"), "{error}");
}

#[test]
fn unsupported_shape_item_alongside_a_valid_solid_is_rejected() {
    let text = box_step();
    let line = text
        .lines()
        .find(|line| line.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION("))
        .unwrap();
    let end = line.rfind("),#").unwrap();
    let changed = format!("{},#999999999{}", &line[..end], &line[end..]);
    let mixed = text.replacen(line, &changed, 1);
    let mixed = append_entity(&mixed, "#999999999=CARTESIAN_POINT('',(1.,2.,3.));");
    let error = kb::step_import(&mixed, &go).err().unwrap();
    assert!(error.contains("CARTESIAN_POINT"), "{error}");
}

#[test]
fn repeated_step_exchange_preserves_brep_geometry() {
    let mut body = kb::cylinder([1., 2., 3.], [0., 0., 1.], 10., 20., &go).unwrap();
    let original = solidcraft_kernel::measure(body.body()).unwrap();
    for _ in 0..3 {
        let text = kb::step_export(&[&body], &go).unwrap();
        assert!(text.contains("MANIFOLD_SOLID_BREP"));
        assert!(text.contains("ADVANCED_FACE"));
        assert!(!text.contains("FACETED_BREP"));
        assert!(!text.contains("TRIANGULATED_FACE"));
        let mut imported = kb::step_import(&text, &go).unwrap();
        assert_eq!(imported.len(), 1);
        body = imported.pop().unwrap();
        assert!(body.is_closed());
        let m = solidcraft_kernel::measure(body.body()).unwrap();
        assert!((m.volume - original.volume).abs() / original.volume < 1e-3);
        assert!((m.area - original.area).abs() / original.area < 1e-3);
        assert_eq!(m.shells, original.shells);
    }
}

#[test]
fn repeated_iges_exchange_preserves_closed_solid() {
    let mut body = kb::box_solid(20., 30., 40., &go).unwrap();
    for _ in 0..3 {
        let text = kb::iges_export(&[&body], &go).unwrap();
        let mut imported = kb::iges_import(&text, &go).unwrap();
        assert_eq!(imported.len(), 1);
        body = imported.pop().unwrap();
        assert!(body.is_closed());
        let m = solidcraft_kernel::measure(body.body()).unwrap();
        assert!((m.volume - 24_000.).abs() / 24_000. < 1e-6);
    }
}
