use super::{step_import, step_validate};
use crate::measure;

#[test]
fn explicit_hyperbola_trim_checks_branch_range_and_composed_sense() {
    let forward = include_str!("fixtures/hyperbolic-edge-trim-sheet.step");
    let conflicting =
        forward.replace("#12=TRIMMED_CURVE('',#5,(#10),(#11),.T.,.CARTESIAN.);", "#12=TRIMMED_CURVE('',#5,(#11),(#10),.F.,.CARTESIAN.);");
    let reversed = conflicting.replace("#16=EDGE_CURVE('',#8,#9,#12,.T.);", "#16=EDGE_CURVE('',#8,#9,#12,.F.);");
    let traversed = forward
        .replace("#16=EDGE_CURVE('',#8,#9,#12,.T.);", "#16=EDGE_CURVE('',#9,#8,#12,.F.);")
        .replace("#18=ORIENTED_EDGE('',*,*,#16,.T.);", "#18=ORIENTED_EDGE('',*,*,#16,.F.);");
    let narrow = forward
        .replace("#10=CARTESIAN_POINT('',(5.,-3.,0.));", "#10=CARTESIAN_POINT('',(4.333333333333333,-1.666666666666667,0.));")
        .replace("#11=CARTESIAN_POINT('',(5.,3.,0.));", "#11=CARTESIAN_POINT('',(4.333333333333333,1.666666666666667,0.));");
    let opposite = forward.replace("#10=CARTESIAN_POINT('',(5.,-3.,0.));", "#10=CARTESIAN_POINT('',(-5.,-3.,0.));");
    let slight = |y: f64| {
        let x = (16.0 + y * y).sqrt();
        forward.replace("#6=CARTESIAN_POINT('',(5.,-3.,0.));", &format!("#6=CARTESIAN_POINT('',({x},{y},0.));"))
    };
    assert_ne!(forward, conflicting);
    assert_ne!(conflicting, reversed);
    assert_ne!(forward, traversed);
    assert_ne!(forward, narrow);
    assert_ne!(forward, opposite);
    let area = [forward, reversed.as_str(), traversed.as_str()].map(|src| {
        assert_eq!(step_validate(src).unwrap(), 38);
        let imported = step_import(src).unwrap();
        let [sheet] = imported.bodies.as_slice() else { panic!("expected one open sheet") };
        assert!(imported.warnings.is_empty() && !sheet.closed);
        assert_eq!((sheet.body.face_count(), sheet.body.edge_count(), sheet.body.vertex_count()), (1, 2, 2));
        let area = measure::measure(&sheet.body).unwrap().area;
        // ∫[-3,3](5−sqrt(16 + y²))dy = 15−16 ln 2.
        assert!((area - (15.0 - 16.0 * std::f64::consts::LN_2)).abs() < 1.5e-3);
        area
    });
    assert!((area[0] - area[1]).abs() < 1e-9 && (area[0] - area[2]).abs() < 1e-9);
    let slightly_outside = slight(-3.0005);
    assert_eq!(step_validate(&slightly_outside).unwrap(), 38);
    assert_eq!(step_import(&slightly_outside).unwrap().bodies.len(), 1);
    for (src, expected) in [
        (conflicting, "edge sense disagrees"),
        (narrow, "outside its declared trim interval"),
        (opposite, "trim selector is off its basis"),
        (slight(-3.01), "outside its declared trim interval"),
    ] {
        assert_eq!(step_validate(&src).unwrap(), 38);
        let err = step_import(&src).unwrap_err().to_string();
        assert!(err.contains(expected), "{err}");
    }
}

#[test]
fn cartesian_hyperbola_edge_trim_checks_all_composed_senses_with_or_without_secondary_parameters() {
    let source = include_str!("fixtures/hyperbolic-edge-trim-sheet.step");
    let mut matched = 0;
    let mut refused = 0;
    let flag = |yes| if yes { ".T." } else { ".F." };
    for trim_rev in [false, true] {
        for edge_rev in [false, true] {
            for same_sense in [false, true] {
                for dual in [false, true] {
                    let (first, last) = if trim_rev { (11, 10) } else { (10, 11) };
                    let (a, b) = if edge_rev { (9, 8) } else { (8, 9) };
                    // Deliberately encode the secondary selectors in opposite SET orders.
                    let selectors = if dual {
                        format!("(PARAMETER_VALUE(-0.6931471805599453),#{first}),(#{last},PARAMETER_VALUE(0.6931471805599453))")
                    } else {
                        format!("(#{first}),(#{last})")
                    };
                    let case = source
                        .replace(
                            "#12=TRIMMED_CURVE('',#5,(#10),(#11),.T.,.CARTESIAN.);",
                            &format!("#12=TRIMMED_CURVE('',#5,{selectors},{},.CARTESIAN.);", flag(!trim_rev)),
                        )
                        .replace("#16=EDGE_CURVE('',#8,#9,#12,.T.);", &format!("#16=EDGE_CURVE('',#{a},#{b},#12,{});", flag(same_sense)))
                        .replace("#18=ORIENTED_EDGE('',*,*,#16,.T.);", &format!("#18=ORIENTED_EDGE('',*,*,#16,{});", flag(!edge_rev)));
                    assert_eq!(step_validate(&case).unwrap(), 38);
                    let imported = step_import(&case);
                    if same_sense == (trim_rev == edge_rev) {
                        let imported = imported.unwrap();
                        let [sheet] = imported.bodies.as_slice() else { panic!("expected one open sheet") };
                        assert!(imported.warnings.is_empty() && !sheet.closed);
                        assert_eq!((sheet.body.face_count(), sheet.body.edge_count(), sheet.body.vertex_count()), (1, 2, 2));
                        let area = measure::measure(&sheet.body).unwrap().area;
                        assert!((area - (15.0 - 16.0 * std::f64::consts::LN_2)).abs() < 1.5e-3);
                        matched += 1;
                    } else {
                        assert!(imported.unwrap_err().to_string().contains("edge sense disagrees"));
                        refused += 1;
                    }
                }
            }
        }
    }
    assert_eq!((matched, refused), (8, 8));
}

#[test]
fn hyperbola_trim_behind_single_3d_surface_curve_keeps_its_range_and_sense() {
    let direct = include_str!("fixtures/hyperbolic-edge-trim-sheet.step");
    let wrapped =
        direct.replace("#16=EDGE_CURVE('',#8,#9,#12,.T.);", "#39=SURFACE_CURVE('',#12,(#23),.CURVE_3D.);\n#16=EDGE_CURVE('',#8,#9,#39,.T.);");
    let narrowed = wrapped
        .replace("#10=CARTESIAN_POINT('',(5.,-3.,0.));", "#10=CARTESIAN_POINT('',(4.333333333333333,-1.666666666666667,0.));")
        .replace("#11=CARTESIAN_POINT('',(5.,3.,0.));", "#11=CARTESIAN_POINT('',(4.333333333333333,1.666666666666667,0.));")
        .replace(
            "#12=TRIMMED_CURVE('',#5,(#10),(#11),.T.,.CARTESIAN.);",
            "#12=TRIMMED_CURVE('',#5,(PARAMETER_VALUE(-0.4),#10),(#11,PARAMETER_VALUE(0.4)),.T.,.CARTESIAN.);",
        );
    let wrong_sense = wrapped.replace("#16=EDGE_CURVE('',#8,#9,#39,.T.);", "#16=EDGE_CURVE('',#8,#9,#39,.F.);");
    assert_ne!(direct, wrapped);
    assert_ne!(wrapped, narrowed);
    assert_ne!(wrapped, wrong_sense);
    for source in [&wrapped, &narrowed, &wrong_sense] {
        assert_eq!(step_validate(source).unwrap(), 39);
    }
    let signature = |src| {
        let result = step_import(src).unwrap();
        let [sheet] = result.bodies.as_slice() else { panic!("expected one open sheet") };
        assert!(result.warnings.is_empty() && !sheet.closed);
        (sheet.body.face_count(), sheet.body.edge_count(), sheet.body.vertex_count(), measure::measure(&sheet.body).unwrap().area)
    };
    let (faces, edges, vertices, area) = signature(&wrapped);
    assert_eq!((faces, edges, vertices), (1, 2, 2));
    assert!((area - (15.0 - 16.0 * std::f64::consts::LN_2)).abs() < 1.5e-3);
    assert_eq!((faces, edges, vertices, area), signature(direct));
    for (source, message) in [(narrowed, "outside its declared trim interval"), (wrong_sense, "edge sense disagrees")] {
        match step_import(&source) {
            Ok(result) => panic!("3D wrapper accepted a conflicting trim: {message}; bodies={}", result.bodies.len()),
            Err(error) => assert!(error.to_string().contains(message), "{error}"),
        }
    }
}
