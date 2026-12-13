//! Root-package STEP regressions: reuse the independently generated CC0 fixtures
//! already tracked by #2076 (see tests/STEP_FIXTURES.md). The ordinary Check
//! workflow runs this integration target without selecting the kernel package.
use nodes::kernel_bridge as kb;
use solidcraft_geom::{Aabb3, Vec3};
use solidcraft_kernel as sk;

fn go() -> bool {
    false
}

fn near(value: f64, expected: f64, relative: f64, context: &str) {
    assert!(
        value.is_finite() && (value - expected).abs() <= expected.abs() * relative,
        "{context}: {value} != {expected} (relative tolerance {relative})"
    );
}

fn check_solid_exchange(source: &str, count: usize, volume: f64, min: Vec3, max: Vec3) {
    // Same geometric tolerances as the conformance import test; a round trip
    // may split a periodic face differently, but not open or lose a shell.
    let scale = min.dist(max);
    let length_tol = scale * 1e-3;
    let original = kb::step_import(source, &go).expect("strict source import");
    assert_eq!(original.len(), count);
    let measure_all = |parts: &[kb::BrepValue]| {
        let mut measures: Vec<_> = parts
            .iter()
            .map(|part| {
                assert!(part.native_is_closed() && !part.body().is_mesh());
                let m = sk::measure(part.body()).unwrap();
                assert_eq!(m.shells, 1, "expected one closed shell per solid");
                assert!(m.faces > 0 && m.volume > 0.0 && m.area > 0.0);
                assert!(m.volume.is_finite() && m.area.is_finite());
                m
            })
            .collect();
        measures.sort_by(|a, b| a.bbox.min.x.total_cmp(&b.bbox.min.x));
        measures
    };
    let baseline = measure_all(&original);
    let mut parts = original;
    for phase in 0..=2 {
        let measures = measure_all(&parts);
        assert_eq!(measures.len(), count);
        let bbox = measures
            .iter()
            .fold(Aabb3::EMPTY, |bounds, m| bounds.union(&m.bbox));
        near(
            measures.iter().map(|m| m.volume).sum(),
            volume,
            1e-3,
            "analytic volume",
        );
        assert!(bbox.min.dist(min) <= length_tol, "phase {phase}: {bbox:?}");
        assert!(bbox.max.dist(max) <= length_tol, "phase {phase}: {bbox:?}");
        for (current, first) in measures.iter().zip(&baseline) {
            near(current.volume, first.volume, 1e-3, "per-solid volume");
            near(current.area, first.area, 1e-3, "per-solid area");
            assert!(current.bbox.min.dist(first.bbox.min) <= length_tol);
            assert!(current.bbox.max.dist(first.bbox.max) <= length_tol);
        }
        if phase < 2 {
            let refs: Vec<_> = parts.iter().collect();
            let written = kb::step_export(&refs, &go).expect("STEP export");
            assert!(written.contains("MANIFOLD_SOLID_BREP("));
            assert!(!written.contains("FACETED_BREP("));
            parts = kb::step_import(&written, &go).expect("strict STEP reimport");
        }
    }
}

#[test]
fn washer_hole_survives_two_strict_round_trips() {
    check_solid_exchange(
        include_str!("step-conformance/washer.step"),
        1,
        1125.0 * std::f64::consts::PI,
        Vec3::new(-20., -20., 0.),
        Vec3::new(20., 20., 3.),
    );
}

#[test]
fn rational_cylinder_survives_two_strict_round_trips() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_nurbs.step"),
        1,
        3000.0 * std::f64::consts::PI,
        Vec3::new(-10., -10., 0.),
        Vec3::new(10., 10., 30.),
    );
}

#[test]
fn repeated_occurrences_keep_both_solids_after_export() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_twice.step"),
        2,
        6000.0 * std::f64::consts::PI,
        Vec3::new(-10., -10., 0.),
        Vec3::new(90., 10., 30.),
    );
}

#[test]
fn rotated_placed_cylinder_keeps_world_bounds() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_placed.step"),
        1,
        3000.0 * std::f64::consts::PI,
        Vec3::new(31.835, -33.165, 1.835),
        Vec3::new(65.485, 0.485, 35.485),
    );
}

#[test]
fn inch_cylinder_keeps_physical_dimensions() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_inch.step"),
        1,
        3000.0 * std::f64::consts::PI,
        Vec3::new(-10., -10., 0.),
        Vec3::new(10., 10., 30.),
    );
}

#[test]
fn retracing_bore_rim_remains_importable_under_root_ci() {
    // #2076 restored this original SolidCraft regression. It is explicitly
    // approximate: the importer may shave a little off the crossing rim.
    // Do not claim strict/lossless export support for this malformed contour.
    let doc = sk::step_import(include_str!("step-regressions/rod_doubled_edge.step")).unwrap();
    assert_eq!(doc.bodies.len(), 1, "{:?}", doc.warnings);
    let m = sk::measure(&doc.bodies[0].body).unwrap();
    near(m.volume, 74_898.5, 2e-3, "retracing rim");
    assert_eq!(m.merged.faces, 5);
}

fn hollow_fixture() -> String {
    // Same analytic construction as the existing missing-cavity kernel tests:
    // 1000 - 64 = 936 mm^3, plus an independent 30 mm^3 control solid.
    let outer = sk::box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
    let void = sk::box_solid(Vec3::new(3., 3., 3.), Vec3::new(7., 7., 7.)).unwrap();
    let hollow = sk::boolean(&outer, &void, sk::BoolOp::Cut)
        .unwrap()
        .unwrap();
    let control = sk::box_solid(Vec3::new(20., 0., 0.), Vec3::new(22., 3., 5.)).unwrap();
    sk::step_export_bodies(
        &[
            sk::ExportBody {
                name: "Hollow".into(),
                body: &hollow,
                color: None,
            },
            sk::ExportBody {
                name: "Control".into(),
                body: &control,
                color: None,
            },
        ],
        &sk::StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn duplicate_or_aliased_void_shell_cannot_change_material_volume() {
    let text = hollow_fixture();
    let valid = kb::step_import_document(&text, &go).unwrap();
    assert_eq!(valid.bodies.len(), 2);
    assert!(valid.warnings.is_empty());
    let hollow = valid.bodies.iter().find(|b| b.name == "Hollow").unwrap();
    assert!(hollow.closed);
    let m = sk::measure(&hollow.body).unwrap();
    near(m.volume, 936.0, 1e-9, "valid hollow volume");
    assert_eq!(m.shells, 2);

    let brep = text
        .lines()
        .find(|l| l.contains("=BREP_WITH_VOIDS("))
        .unwrap();
    let wrapper = text
        .lines()
        .find(|l| l.contains("=ORIENTED_CLOSED_SHELL("))
        .unwrap();
    let wrapper_id = wrapper.split_once('=').unwrap().0.trim();
    let outer = brep.split(',').nth(1).unwrap().trim();
    let cavity = wrapper.split(',').nth(2).unwrap().trim();
    // Changing the declared void orientation must not add its volume.
    let flipped = text.replacen(
        wrapper,
        &format!("{wrapper_id}=ORIENTED_CLOSED_SHELL('',*,{cavity},.F.);"),
        1,
    );
    assert_ne!(flipped, text);
    for input in [&text, &flipped] {
        let mut parts = kb::step_import(input, &go).unwrap();
        for phase in 0..=2 {
            assert_eq!(parts.len(), 2);
            let mut volumes: Vec<_> = parts
                .iter()
                .map(|p| {
                    assert!(p.native_is_closed() && !p.body().is_mesh());
                    let measured = sk::measure(p.body()).unwrap();
                    (measured.volume, measured.shells)
                })
                .collect();
            volumes.sort_by(|a, b| a.0.total_cmp(&b.0));
            near(volumes[0].0, 30.0, 1e-9, "control round trip");
            near(volumes[1].0, 936.0, 1e-9, "cavity round trip");
            assert_eq!((volumes[0].1, volumes[1].1), (1, 2));
            if phase < 2 {
                let refs: Vec<_> = parts.iter().collect();
                let out = kb::step_export(&refs, &go).unwrap();
                assert!(out.contains("BREP_WITH_VOIDS("));
                parts = kb::step_import(&out, &go).unwrap();
            }
        }
    }

    let list = format!("({wrapper_id})");
    assert!(brep.contains(&list));
    assert!(!text.contains("#999999"));
    let with_list = |replacement: &str| {
        let changed = brep.replacen(&list, replacement, 1);
        text.replacen(brep, &changed, 1)
    };
    let alias = format!("#999999=ORIENTED_CLOSED_SHELL('',*,{cavity},.F.);");
    let outer_alias = format!("{wrapper_id}=ORIENTED_CLOSED_SHELL('',*,{outer},.T.);");

    for broken in [
        with_list(&format!("({wrapper_id},{wrapper_id})")),
        with_list(&format!("({wrapper_id},{cavity})")),
        with_list(&format!("({wrapper_id},#999999)")).replacen(
            wrapper,
            &format!("{wrapper}\n{alias}"),
            1,
        ),
        text.replacen(wrapper, &outer_alias, 1),
    ] {
        assert_ne!(broken, text);
        // Diagnostic importer retains only the valid sibling and reports loss.
        let loose = sk::step_import(&broken).unwrap();
        let [control] = loose.bodies.as_slice() else {
            panic!("unexpected retained bodies: {:?}", loose.warnings);
        };
        assert_eq!(control.name, "Control");
        assert!(control.closed);
        near(
            sk::measure(&control.body).unwrap().volume,
            30.0,
            1e-9,
            "control",
        );
        assert!(loose.warnings.iter().any(|w| w.contains("void shell")));
        // Application import must not silently return the partial document.
        let error = kb::step_import_document(&broken, &go).unwrap_err();
        assert!(error.contains("void shell"), "{error}");
    }

    // A failed read must not poison a subsequent good import.
    assert_eq!(kb::step_import(&text, &go).unwrap().len(), 2);
}

#[test]
fn incomplete_step_exchange_returns_error_without_poisoning_next_read() {
    let source = include_str!("step-conformance/washer.step");
    let end = source.rfind("END-ISO-10303-21;").unwrap();
    for broken in [
        &source[..end],
        "ISO-10303-21;DATA;#1=CARTESIAN_POINT('',(1E999,0.,0.));ENDSEC;END-ISO-10303-21;",
        "ISO-10303-21;DATA;#1=ADVANCED_FACE(",
    ] {
        assert!(kb::step_import(broken, &go).is_err());
    }
    let parts = kb::step_import(source, &go).unwrap();
    assert_eq!(parts.len(), 1);
    assert!(parts[0].native_is_closed());
}
