use solidcraft_geom::Vec3;
use solidcraft_kernel::{box_solid, measure, step_export, step_import};

const BASE_MM: &str = "#900005=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));";
const BASE_RAD: &str = "#900005=(PLANE_ANGLE_UNIT()NAMED_UNIT(*)SI_UNIT($,.RADIAN.));";
const INNER_MEASURE: &str = "#900004=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(10.),#900005);";
const WRONG_MEASURE: &str = "#900004=LENGTH_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(10.),#900005);";
const SI_MISMATCH: &str = "#900005=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.RADIAN.));";

fn inch_cube() -> String {
    let body = box_solid(Vec3::ZERO, Vec3::new(1., 1., 1.)).unwrap();
    let step = step_export(&[&body], "cube").unwrap();
    let original = step
        .lines()
        .find(|line| line.contains("LENGTH_UNIT()") && line.contains("SI_UNIT(.MILLI.,.METRE.)"))
        .unwrap();
    let (id, _) = original.split_once('=').unwrap();
    let unit = format!("{id}=(CONVERSION_BASED_UNIT('INCH',#900002)LENGTH_UNIT()NAMED_UNIT(*));");
    let data = std::iter::once(unit.as_str())
        .chain([
            "#900002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(2.54),#900003);",
            "#900003=(CONVERSION_BASED_UNIT('CENTIMETRE',#900004)LENGTH_UNIT()NAMED_UNIT(*));",
            INNER_MEASURE,
            BASE_MM,
        ])
        .collect::<Vec<_>>()
        .join("\n");
    step.replacen(original, &data, 1)
}

#[test]
fn nested_same_dimension_conversion_keeps_the_inch_cube_at_25_4_mm() {
    let read = step_import(&inch_cube()).unwrap();
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    assert_eq!(read.bodies.len(), 1);
    assert!(read.bodies[0].closed);
    let m = measure(&read.bodies[0].body).unwrap();
    assert!((m.volume - 25.4f64.powi(3)).abs() < 1e-6, "{}", m.volume);
    assert!((m.bbox.max.x - 25.4).abs() < 1e-9);
}

fn assert_dimension_conflict(start: &str, replacement: &str) {
    let valid = inch_cube();
    assert_eq!(valid.matches(start).count(), 1);
    let bad = valid.replacen(start, replacement, 1);
    match step_import(&bad) {
        Ok(report) => {
            assert!(
                report.bodies.is_empty(),
                "{replacement}: invalid cube still returned"
            );
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|x| x.contains("conflicting STEP length and angle units")),
                "{:?}",
                report.warnings,
            );
        }
        Err(e) => assert!(
            e.to_string()
                .contains("conflicting STEP length and angle units"),
            "{e}"
        ),
    }
}

#[test]
fn nested_length_conversion_cannot_take_an_angle_base() {
    assert_dimension_conflict(BASE_MM, BASE_RAD);
}

#[test]
fn nested_length_conversion_cannot_take_a_radian_tagged_as_length() {
    assert_dimension_conflict(BASE_MM, SI_MISMATCH);
}

#[test]
fn typed_angle_measure_cannot_scale_a_length_conversion() {
    assert_dimension_conflict(INNER_MEASURE, WRONG_MEASURE);
}

#[test]
fn a_dimension_conflict_is_not_hidden_by_a_valid_sibling_representation() {
    use solidcraft_kernel::{ExportBody, ExportProduct, StepHeader, step_export_products};
    let good = box_solid(Vec3::ZERO, Vec3::new(1., 1., 1.)).unwrap();
    let other = box_solid(Vec3::ZERO, Vec3::new(2., 2., 2.)).unwrap();
    let placement = |x: f64| {
        [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [x, 0., 0., 1.],
        ]
    };
    let body = |b| ExportBody {
        name: "Cube".into(),
        body: b,
        color: None,
    };
    let products = [
        ExportProduct {
            name: "Assembly".into(),
            bodies: vec![],
            children: vec![
                (1, placement(0.), "A".into()),
                (2, placement(5.), "B".into()),
            ],
        },
        ExportProduct {
            name: "Good".into(),
            bodies: vec![body(&good)],
            children: vec![],
        },
        ExportProduct {
            name: "Conflicting".into(),
            bodies: vec![body(&other)],
            children: vec![],
        },
    ];
    let src = step_export_products(&products, 0, &StepHeader::default()).unwrap();
    let original = step_import(&src).unwrap();
    assert!(original.warnings.is_empty());
    assert_eq!(original.bodies.len(), 2);
    let ctx = src
        .lines()
        .find_map(|l| {
            let (_, e) = l.split_once('=')?;
            e.contains("GEOMETRIC_REPRESENTATION_CONTEXT").then_some(e)
        })
        .unwrap();
    let begin = ctx.find("GLOBAL_UNIT_ASSIGNED_CONTEXT((").unwrap()
        + "GLOBAL_UNIT_ASSIGNED_CONTEXT((".len();
    let sep = ctx[begin..].find(',').unwrap() + begin;
    let conflict_ctx = format!("#900008={}#900009{}", &ctx[..begin], &ctx[sep..]);
    let rep = src
        .lines()
        .filter(|x| x.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION("))
        .nth(1)
        .unwrap();
    let context_ref = rep.rfind(",#").unwrap();
    let updated_rep = format!("{},#900008);", &rep[..context_ref]);
    let terminator = "ENDSEC;\nEND-ISO-10303-21;";
    assert!(src.contains(terminator));
    let bad = src.replacen(rep, &updated_rep, 1).replacen(
        terminator,
        &format!(
            "{conflict_ctx}\n#900009=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.RADIAN.));\n{terminator}"
        ),
        1,
    );
    let repr_id = rep.split_once('=').unwrap().0;
    let app = nodes::kernel_bridge::step_import_document(&bad, &|| false)
        .expect_err("NODES must not return the one valid body after discarding the other");
    assert!(app.starts_with("STEPの単位指定が矛盾しています。"), "{app}");
    assert!(app.contains(&format!("representation {repr_id}:")), "{app}");
    assert_eq!(
        nodes::kernel_bridge::step_import_document(&bad, &|| true).unwrap_err(),
        "計算を停止しました。"
    );
    let report = step_import(&bad).unwrap();
    assert_eq!(report.bodies.len(), 1, "{:?}", report.warnings);
    assert!((measure(&report.bodies[0].body).unwrap().volume - 1.).abs() < 1e-8);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("conflicting STEP length and angle units")),
        "{:?}",
        report.warnings
    );
}

mod mapped_unit_context {
    use solidcraft_kernel::step_import;
    const SOURCE: &str = include_str!("fixtures/step/mapped-occurrences.step");
    const LEAF: &str = "#125=ADVANCED_BREP_SHAPE_REPRESENTATION('Part',(#124,#13),#9);";
    const END: &str = "ENDSEC;\nEND-ISO-10303-21;";
    fn mixed_context(corrupt: bool) -> String {
        mixed_context_from(SOURCE, corrupt)
    }

    fn mixed_context_from(source: &str, corrupt: bool) -> String {
        let source = source.replace("\r\n", "\n");
        assert_eq!(source.matches(LEAF).count(), 1);
        let fresh = "#125=ADVANCED_BREP_SHAPE_REPRESENTATION('Part',(#124,#13),#900008);";
        let ctx = source
            .lines()
            .find(|l| l.starts_with("#9="))
            .unwrap()
            .replacen("#9=", "#900008=", 1)
            .replacen(
                "GLOBAL_UNIT_ASSIGNED_CONTEXT((#5,#6,#7))",
                "GLOBAL_UNIT_ASSIGNED_CONTEXT((#900009,#6,#7))",
                1,
            );
        let unit = if corrupt {
            "SI_UNIT($,.RADIAN.)"
        } else {
            "SI_UNIT(.MILLI.,.METRE.)"
        };
        let ep = format!("{ctx}\n#900009=(LENGTH_UNIT()NAMED_UNIT(*){unit});\n{END}");
        assert_eq!(source.matches(END).count(), 1);
        source.replace(LEAF, fresh).replace(END, &ep)
    }
    #[test]
    fn mapped_context_fixture_is_independent_of_checkout_line_endings() {
        let lf = SOURCE.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        for corrupt in [false, true] {
            assert_eq!(
                mixed_context_from(&lf, corrupt),
                mixed_context_from(&crlf, corrupt)
            );
        }
    }
    #[test]
    fn an_independent_but_compatible_representation_context_keeps_both_placements() {
        let original = step_import(SOURCE).unwrap();
        let result = step_import(&mixed_context(false)).unwrap();
        assert!(original.warnings.is_empty() && result.warnings.is_empty());
        assert_eq!((original.bodies.len(), result.bodies.len()), (2, 2));
        let measure = |r: &solidcraft_kernel::StepImport| {
            r.bodies
                .iter()
                .map(|b| solidcraft_kernel::measure(&b.body).unwrap())
                .collect::<Vec<_>>()
        };
        let a = measure(&original);
        let b = measure(&result);
        for (p, q) in a.iter().zip(b) {
            assert_eq!(p.volume, q.volume);
            assert_eq!(p.bbox.min, q.bbox.min);
            assert_eq!(p.bbox.max, q.bbox.max);
        }
    }
    #[test]
    fn invalid_units_of_a_mapped_leaf_are_not_hidden_by_the_valid_parent() {
        let src = mixed_context(true);
        let both = "#129,#131,#132,#133";
        assert_eq!(src.matches(both).count(), 1);
        // When no body is produced the kernel error prints the first warning.
        // Isolate each occurrence so both warning paths are independently observed.
        for (keep, wanted) in [("#129,#131,#132", 132), ("#129,#131,#133", 133)] {
            let text = src.replacen(both, keep, 1);
            let error = step_import(&text)
                .expect_err("invalid placement unexpectedly imported")
                .to_string();
            assert!(
                error.contains(&format!(
                    "mapped item #{wanted}: conflicting STEP length and angle units"
                )),
                "{error}"
            );
        }
    }
}
