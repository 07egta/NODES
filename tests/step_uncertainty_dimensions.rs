use solidcraft_kernel::{measure, step_import};

const SHEET: &str = include_str!("fixtures/step/uncertainty-open-cylinder.step");

const ANGLE_WITH_RAD: &str = "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.3),#6,'angle_accuracy_value','valid angle');";
const ANGLE_WITH_MM: &str = "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.3),#5,'angle_accuracy_value','invalid angle');";
const LENGTH_WITH_MM: &str = "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.3),#5,'distance_accuracy_value','coarse');";
const LENGTH_WITH_NESTED_ANGLE: &str =
    "#900000=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.3),#900001,'distance_accuracy_value','invalid length');
#900001=(CONVERSION_BASED_UNIT('WRONG DISTANCE CONVERSION',#900002)LENGTH_UNIT()NAMED_UNIT(*));
#900002=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(1.0),#6);";

fn exchange(gap: bool, extra: Option<&str>, first: bool) -> String {
    let src = if gap {
        SHEET.replace("\r\n", "\n").replace(
            "#38=CARTESIAN_POINT('',(3.0,0.0,3.9999999999999996));",
            "#38=CARTESIAN_POINT('',(3.1,0.0,3.9999999999999996));",
        )
    } else {
        SHEET.replace("\r\n", "\n")
    };
    let Some(extra) = extra else { return src };
    let ids = if first { "#900000,#8" } else { "#8,#900000" };
    src.replace(
        "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#8))",
        &format!("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({ids}))"),
    )
    .replace("ENDSEC;\nEND-ISO", &format!("{extra}\nENDSEC;\nEND-ISO"))
}

#[test]
fn contradictory_uncertainty_is_refused_before_repair_in_both_orders() {
    for uncertain in [ANGLE_WITH_MM, LENGTH_WITH_NESTED_ANGLE] {
        for first in [false, true] {
            for gap in [false, true] {
                let exchange = exchange(gap, Some(uncertain), first).replace('\n', "\r\n");
                let Err(err) = step_import(&exchange) else {
                    panic!("a conflicting uncertainty declaration must not be applied");
                };
                let error = err.to_string();
                assert!(error.contains("representation #109"), "{error}");
                assert!(
                    error.contains(
                        "conflicting STEP length and angle units in geometry uncertainty"
                    ),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn valid_independent_angle_uncertainty_is_not_a_repair_distance() {
    let baseline = step_import(SHEET).unwrap();
    let reference_area = measure(&baseline.bodies[0].body).unwrap().area;
    assert!(
        (reference_area - 24.0 * std::f64::consts::PI).abs() < 0.05,
        "{reference_area}"
    );

    for (extra, first) in [
        (None, false),
        (Some(ANGLE_WITH_RAD), false),
        (Some(ANGLE_WITH_RAD), true),
    ] {
        let intact = step_import(&exchange(false, extra, first)).unwrap();
        assert!(intact.warnings.is_empty(), "{:?}", intact.warnings);
        assert_eq!(intact.bodies.len(), 1);
        let sheet = &intact.bodies[0];
        assert!(!sheet.closed);
        assert_eq!(
            measure(&sheet.body).unwrap().area.to_bits(),
            reference_area.to_bits()
        );
        let shifted = step_import(&exchange(true, extra, first)).unwrap();
        assert_eq!(shifted.bodies.len(), 1);
        assert_eq!(shifted.bodies[0].file_faces, 2);
        assert!(
            shifted
                .warnings
                .iter()
                .any(|w| w.contains("off their curve")),
            "{:?}",
            shifted.warnings
        );
    }
}

#[test]
fn legitimate_coarse_length_uncertainty_can_still_repair_a_small_gap() {
    let result = step_import(&exchange(true, Some(LENGTH_WITH_MM), false)).unwrap();
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    assert_eq!(result.bodies.len(), 1);
    let sheet = &result.bodies[0];
    assert!(!sheet.closed);
    assert_eq!(sheet.file_faces, 3);
    assert!((measure(&sheet.body).unwrap().area - 24.0 * std::f64::consts::PI).abs() < 0.05);
}
