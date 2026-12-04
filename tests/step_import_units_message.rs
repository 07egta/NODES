use nodes::kernel_bridge::step_import_document;

const SHEET: &str = include_str!("fixtures/step/uncertainty-open-cylinder.step");
const CONFLICT: &str = "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.3),#5,'angle_accuracy_value','invalid angle');";
const LEGITIMATE: &str = "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.3),#6,'angle_accuracy_value','valid angle');";

fn defined(extra: &str) -> String {
    SHEET
        .replace("\r\n", "\n")
        .replace(
            "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#8))",
            "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#8,#900000))",
        )
        .replace("ENDSEC;\nEND-ISO", &format!("{extra}\nENDSEC;\nEND-ISO"))
}

#[test]
fn step_unit_conflict_points_to_original_cad_and_keeps_the_representation_id() {
    let Err(msg) = step_import_document(&defined(CONFLICT), &|| false) else {
        panic!("the contradictory declaration must not produce a document");
    };
    assert!(msg.starts_with("STEPの単位指定が矛盾しています。"), "{msg}");
    assert!(msg.contains("STEPを書き出し直してください"), "{msg}");
    assert!(msg.contains("representation #109"), "{msg}");
    assert!(
        msg.contains("conflicting STEP length and angle units in geometry uncertainty"),
        "{msg}"
    );
    assert_eq!(
        step_import_document(&defined(CONFLICT), &|| true).unwrap_err(),
        "計算を停止しました。"
    );

    let valid = step_import_document(&defined(LEGITIMATE), &|| false).unwrap();
    assert_eq!(valid.bodies.len(), 1);
    assert!(valid.warnings.is_empty());
}

#[test]
fn step_guidance_covers_length_in_angular_units_and_assigned_si_conflict() {
    let swapped = defined(
        "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.3),#6,'distance_accuracy_value','invalid length');",
    );
    let old_unit = "#5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));";
    assert_eq!(SHEET.matches(old_unit).count(), 1);
    let wrong_unit = "#5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.RADIAN.));";
    let assigned = SHEET.replace(old_unit, wrong_unit);
    for doc in [&swapped, &assigned] {
        let Err(msg) = step_import_document(doc, &|| false) else {
            panic!("conflicting STEP dimensions must not create a document");
        };
        assert!(msg.starts_with("STEPの単位指定が矛盾しています。"), "{msg}");
        assert!(msg.contains("STEPを書き出し直してください"), "{msg}");
        assert!(
            msg.contains("conflicting STEP length and angle units"),
            "{msg}"
        );
    }
}

#[test]
fn a_shape_name_that_quotes_the_conflict_text_does_not_get_unit_guidance() {
    let body = "#108=SHELL_BASED_SURFACE_MODEL('Body1',(#107));";
    assert_eq!(SHEET.matches(body).count(), 1);
    let doc = SHEET.replace(
        body,
        "#108=SHELL_BASED_SURFACE_MODEL('conflicting STEP length and angle units',(#900000));",
    );
    let msg = step_import_document(&doc, &|| false).unwrap_err();
    assert!(!msg.starts_with("STEPの単位指定"), "{msg}");
    assert!(
        msg.contains("solid 'conflicting STEP length and angle units': not imported:"),
        "{msg}"
    );
}
