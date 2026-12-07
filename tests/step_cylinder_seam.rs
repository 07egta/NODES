use nodes::kernel_bridge as kb;
const STEP: &str = include_str!("fixtures/step/foreign-full-cylinder.step");

#[test]
fn foreign_single_face_periodic_wall_is_an_open_sheet_and_reopens() {
    let go = || false;
    let d = kb::step_import_document(STEP, &go).unwrap();
    assert_eq!(
        (
            d.bodies.len(),
            d.warnings.len(),
            d.bodies[0].closed,
            d.bodies[0].file_faces
        ),
        (1, 0, false, 1)
    );
    let source = kb::step_import(STEP, &go).unwrap().pop().unwrap();
    assert!(!source.native_is_closed() && !source.is_closed() && source.volume().is_none());
    let metrics = solidcraft_kernel::measure(source.body()).unwrap();
    let expected = 24. * std::f64::consts::PI;
    assert!(
        (metrics.area - expected).abs() < 0.01,
        "area {}",
        metrics.area
    );
    assert!((metrics.bbox.min.z - 0.).abs() < 1e-8);
    assert!((metrics.bbox.max.z - 4.).abs() < 1e-8);
    let written = kb::step_export(&[&source], &go).unwrap();
    let dest = kb::step_import(&written, &go).unwrap().pop().unwrap();
    assert!(!dest.native_is_closed() && dest.volume().is_none());
    assert!((solidcraft_kernel::measure(dest.body()).unwrap().area - expected).abs() < 0.01);
}

#[test]
fn noncertified_periodic_like_authored_faces_do_not_get_the_exception() {
    let go = || false;
    let cases = [
        (
            "seam master",
            "#26 = SEAM_CURVE('',#27,(#31,#43),.PCURVE_S1.);",
            "#26 = SEAM_CURVE('',#27,(#31,#43),$);",
        ),
        (
            "rim master",
            "#68 = SURFACE_CURVE('',#69,(#74),.PCURVE_S1.);",
            "#68 = SURFACE_CURVE('',#69,(#74),.PCURVE_S2.);",
        ),
        (
            "reversed rim axis",
            "#72 = DIRECTION('',(0.,0.,1.));",
            "#72 = DIRECTION('',(0.,0.,-1.));",
        ),
        (
            "reversed rim pcurve",
            "#79 = DIRECTION('',(1.,0.));",
            "#79 = DIRECTION('',(-1.,0.));",
        ),
        (
            "missing parameter context",
            "#44 = DEFINITIONAL_REPRESENTATION('',(#45),#49);",
            "#44 = DEFINITIONAL_REPRESENTATION('',(#45),#999999);",
        ),
        (
            "wrong dimension context",
            "#44 = DEFINITIONAL_REPRESENTATION('',(#45),#49);",
            "#44 = DEFINITIONAL_REPRESENTATION('',(#45),#81);",
        ),
        (
            "duplicate orientation",
            "#20 = ORIENTED_EDGE('',*,*,#21,.F.);",
            "#20 = ORIENTED_EDGE('',*,*,#21,.T.);",
        ),
        (
            "not declared seam",
            "#26 = SEAM_CURVE",
            "#26 = SURFACE_CURVE",
        ),
        ("same pcurve twice", "(#31,#43)", "(#31,#31)"),
        (
            "different cylinder",
            "#43 = PCURVE('',#32,#44);",
            "#43 = PCURVE('',#81,#44);",
        ),
        (
            "insufficient period",
            "#46 = CARTESIAN_POINT('',(6.28318530718,0.));",
            "#46 = CARTESIAN_POINT('',(3.14159265359,0.));",
        ),
        (
            "non-axial 2D generator",
            "#48 = DIRECTION('',(0.,1.));",
            "#48 = DIRECTION('',(0.5,1.));",
        ),
        (
            "wrong top radius",
            "#69 = CIRCLE('',#70,3.);",
            "#69 = CIRCLE('',#70,3.3);",
        ),
        (
            "wrong top rim height",
            "#77 = CARTESIAN_POINT('',(0.,4.));",
            "#77 = CARTESIAN_POINT('',(0.,3.9));",
        ),
    ];
    for (reason, old, new) in cases {
        assert!(STEP.contains(old), "{reason}");
        let changed = STEP.replacen(old, new, 1);
        assert!(
            kb::step_import_document(&changed, &go).is_err(),
            "noncertified: {reason}"
        );
    }
    let meridian = STEP
        .replace(
            "#39 = CARTESIAN_POINT('',(0.,0.));",
            "#39 = CARTESIAN_POINT('',(1.,0.));",
        )
        .replace("6.28318530718,0.", "7.28318530718,0.");
    assert_ne!(meridian, STEP);
    assert!(kb::step_import_document(&meridian, &go).is_err());
}

#[test]
fn axial_pcurve_drift_is_measured_over_the_actual_cylinder_height() {
    let go = || false;
    let long = STEP
        .replace(
            "#25 = CARTESIAN_POINT('',(3.,0.,4.));",
            "#25 = CARTESIAN_POINT('',(3.,0.,100.));",
        )
        .replace(
            "#71 = CARTESIAN_POINT('',(0.,0.,4.));",
            "#71 = CARTESIAN_POINT('',(0.,0.,100.));",
        )
        .replace(
            "#77 = CARTESIAN_POINT('',(0.,4.));",
            "#77 = CARTESIAN_POINT('',(0.,100.));",
        );
    assert_ne!(long, STEP);
    assert_eq!(kb::step_import(&long, &go).unwrap().len(), 1);
    let biased = |step: &str, slope: &str| {
        step.replace(
            "#41 = DIRECTION('',(0.,1.));",
            &format!("#41 = DIRECTION('',({slope},1.));"),
        )
        .replace(
            "#48 = DIRECTION('',(0.,1.));",
            &format!("#48 = DIRECTION('',({slope},1.));"),
        )
    };
    let bad = biased(&long, "5.E-9");
    assert_ne!(bad, long);
    assert!(!solidcraft_kernel::step_import(&bad).is_ok_and(|d| !d.bodies.is_empty()));
    assert!(kb::step_import_document(&bad, &go).is_err());
    let short = biased(STEP, "1.E-9");
    assert_ne!(short, STEP);
    assert_eq!(kb::step_import(&short, &go).unwrap().len(), 1);
}

#[test]
fn periodic_certificate_rejects_repaired_placements_but_allows_omitted_axes() {
    let go = || false;
    for (old, bad) in [
        (
            "#36 = DIRECTION('',(1.,0.,-0.));",
            "#36 = DIRECTION('',(0.,0.,1.));",
        ),
        (
            "#33 = AXIS2_PLACEMENT_3D('',#34,#35,#36);",
            "#33 = AXIS2_PLACEMENT_2D('',#34,#36);",
        ),
        (
            "#73 = DIRECTION('',(1.,0.,-0.));",
            "#73 = DIRECTION('',(0.,0.,-1.));",
        ),
    ] {
        let invalid = STEP.replace(old, bad);
        assert_ne!(invalid, STEP);
        assert!(!solidcraft_kernel::step_import(&invalid).is_ok_and(|d| !d.bodies.is_empty()));
        assert!(kb::step_import_document(&invalid, &go).is_err());
    }
    let defaults = STEP.replace(
        "#33 = AXIS2_PLACEMENT_3D('',#34,#35,#36);",
        "#33 = AXIS2_PLACEMENT_3D('',#34,$,$);",
    );
    assert_ne!(defaults, STEP);
    let body = kb::step_import(&defaults, &go).unwrap().pop().unwrap();
    assert!(!body.native_is_closed() && body.volume().is_none());
}

#[test]
fn nested_oriented_face_cannot_bypass_the_periodic_seam_splitter() {
    let go = || false;
    for sense in [".T.", ".F."] {
        let wrapped = STEP.replace(
            "#16 = OPEN_SHELL('',(#17));",
            &format!("#16 = OPEN_SHELL('',(#100000));\n#100000 = ORIENTED_FACE('',*,#17,{sense});"),
        );
        assert_ne!(wrapped, STEP);
        let raw = solidcraft_kernel::step_import(&wrapped);
        assert!(
            !raw.is_ok_and(|d| !d.bodies.is_empty()),
            "{sense} retained an unsupported unsplit face"
        );
        assert!(kb::step_import_document(&wrapped, &go).is_err());
    }
}

#[test]
fn opposite_open_shell_orientation_survives_cylinder_split_and_exchange() {
    let go = || false;
    fn radial_sum(b: &kb::BrepValue) -> f64 {
        let m = b.preview();
        m.triangles
            .iter()
            .map(|[a, b, c]| {
                let [a, b, c] = [*a, *b, *c].map(|v| m.vertices[v as usize]);
                let ba = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let ca = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let nx = ba[1] * ca[2] - ba[2] * ca[1];
                let ny = ba[2] * ca[0] - ba[0] * ca[2];
                nx * (a[0] + b[0] + c[0]) + ny * (a[1] + b[1] + c[1])
            })
            .sum()
    }
    for (flag, expected) in [(".T.", 1.), (".F.", -1.)] {
        let wire=STEP.replacen("#15 = SHELL_BASED_SURFACE_MODEL('',(#16));",&format!("#15 = SHELL_BASED_SURFACE_MODEL('',(#100000));\n#100000 = ORIENTED_OPEN_SHELL('',*,#16,{flag});"),1);
        let b = kb::step_import(&wire, &go).unwrap().pop().unwrap();
        let rt = kb::step_import(&kb::step_export(&[&b], &go).unwrap(), &go)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(radial_sum(&b).signum(), expected);
        assert_eq!(radial_sum(&rt).signum(), expected);
        assert!(!rt.native_is_closed() && rt.volume().is_none());
    }
}

#[test]
fn translated_tilted_full_cylinder_keeps_radial_and_axial_coordinates_on_reopen() {
    let go = || false;
    let input = include_str!("fixtures/step/foreign-tilted-cylinder.step");
    let source = kb::step_import(input, &go).unwrap().pop().unwrap();
    let after = kb::step_import(&kb::step_export(&[&source], &go).unwrap(), &go)
        .unwrap()
        .pop()
        .unwrap();
    for b in [source, after] {
        assert!(!b.native_is_closed() && b.volume().is_none());
        let actual = solidcraft_kernel::measure(b.body()).unwrap().area;
        assert!(
            (actual - 24. * std::f64::consts::PI).abs() < 0.01,
            "{actual}"
        );
        let mut bounds = [f64::INFINITY, f64::NEG_INFINITY];
        for p in &b.preview().vertices {
            let q = [p[0] - 65536., p[1] + 16384., p[2] - 8192.];
            let axis = q[1] * 0.6 + q[2] * 0.8;
            bounds[0] = bounds[0].min(axis);
            bounds[1] = bounds[1].max(axis);
            let radial = q[0].hypot(0.8 * q[1] - 0.6 * q[2]);
            assert!((radial - 3.).abs() < 0.001, "axis {axis} radius {radial}");
        }
        assert!(
            bounds[0].abs() < 1e-7 && (bounds[1] - 4.).abs() < 1e-7,
            "{bounds:?}"
        );
    }
}

#[test]
fn tiny_taper_keeps_native_revolution_instead_of_invalid_cone() {
    use solidcraft_geom::{Plane, Seg2, Vec2};
    let go = || false;
    for (rise, expect_revolution) in [(4.0e-10, true), (1., false)] {
        let profile = vec![Seg2::Line {
            a: Vec2::new(3., 0.),
            b: Vec2::new(3. + rise, 4.),
        }];
        let body = solidcraft_kernel::revolve_sheet(
            &Plane::XY,
            &[profile],
            Vec2::new(0., 0.),
            Vec2::new(0., 1.),
            0.,
            std::f64::consts::TAU,
        )
        .unwrap();
        let source = kb::BrepValue::new(body, &go).unwrap();
        let step = kb::step_export(&[&source], &go).unwrap();
        if expect_revolution {
            assert!(step.contains("SURFACE_OF_REVOLUTION"));
            assert!(!step.contains("CONICAL_SURFACE"));
        } else {
            assert!(step.contains("CONICAL_SURFACE"));
        }
        let reopen = kb::step_import(&step, &go).unwrap().pop().unwrap();
        assert!(!reopen.native_is_closed() && reopen.volume().is_none());
        let original = solidcraft_kernel::measure(source.body()).unwrap().area;
        let restored = solidcraft_kernel::measure(reopen.body()).unwrap().area;
        assert!(
            (restored - original).abs() < 0.015,
            "{original} / {restored}"
        );
    }
}

// Numeric transformations of the original OCCT geometric fixture.
mod unit_equivalence {
    use solidcraft_kernel::{measure, step_export, step_import};
    const STEP: &str = include_str!("fixtures/step/foreign-full-cylinder.step");
    fn variant(inches: bool, degrees: bool) -> String {
        variant_from(STEP, inches, degrees)
    }

    fn variant_from(source: &str, inches: bool, degrees: bool) -> String {
        // Git may check text fixtures out with CRLF on Windows.
        let mut input = source.replace("\r\n", "\n");
        let mut replace = |a: &str, b: &str| {
            assert_eq!(input.matches(a).count(), 1, "{a}");
            input = input.replacen(a, b, 1);
        };
        if inches {
            for (a, b) in [
                (
                    "#23 = CARTESIAN_POINT('',(3.,0.,0.));",
                    "#23 = CARTESIAN_POINT('',(0.11811023622047245,0.,0.));",
                ),
                (
                    "#25 = CARTESIAN_POINT('',(3.,0.,4.));",
                    "#25 = CARTESIAN_POINT('',(0.11811023622047245,0.,0.15748031496062992));",
                ),
                (
                    "#28 = CARTESIAN_POINT('',(3.,0.,0.));",
                    "#28 = CARTESIAN_POINT('',(0.11811023622047245,0.,0.));",
                ),
                (
                    "#29 = VECTOR('',#30,1.);",
                    "#29 = VECTOR('',#30,0.03937007874015748);",
                ),
                (
                    "#32 = CYLINDRICAL_SURFACE('',#33,3.);",
                    "#32 = CYLINDRICAL_SURFACE('',#33,0.11811023622047245);",
                ),
                (
                    "#40 = VECTOR('',#41,1.);",
                    "#40 = VECTOR('',#41,0.03937007874015748);",
                ),
                (
                    "#47 = VECTOR('',#48,1.);",
                    "#47 = VECTOR('',#48,0.03937007874015748);",
                ),
                (
                    "#53 = CIRCLE('',#54,3.);",
                    "#53 = CIRCLE('',#54,0.11811023622047245);",
                ),
                (
                    "#69 = CIRCLE('',#70,3.);",
                    "#69 = CIRCLE('',#70,0.11811023622047245);",
                ),
                (
                    "#71 = CARTESIAN_POINT('',(0.,0.,4.));",
                    "#71 = CARTESIAN_POINT('',(0.,0.,0.15748031496062992));",
                ),
                (
                    "#77 = CARTESIAN_POINT('',(0.,4.));",
                    "#77 = CARTESIAN_POINT('',(0.,0.15748031496062992));",
                ),
                (
                    "#82 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );",
                    "#82 = ( CONVERSION_BASED_UNIT('INCH',#88) LENGTH_UNIT() NAMED_UNIT(#91) );",
                ),
                (
                    "LENGTH_MEASURE(1.E-07),#82",
                    "LENGTH_MEASURE(3.9370078740157481E-9),#82",
                ),
            ] {
                replace(a, b);
            }
        }
        if degrees {
            for (a, b) in [
                (
                    "#46 = CARTESIAN_POINT('',(6.28318530718,0.));",
                    "#46 = CARTESIAN_POINT('',(360.,0.));",
                ),
                (
                    "#62 = VECTOR('',#63,1.);",
                    "#62 = VECTOR('',#63,57.295779513082323);",
                ),
                (
                    "#78 = VECTOR('',#79,1.);",
                    "#78 = VECTOR('',#79,57.295779513082323);",
                ),
                (
                    "#83 = ( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) );",
                    "#83 = ( CONVERSION_BASED_UNIT('DEGREE',#90) NAMED_UNIT(#92) PLANE_ANGLE_UNIT() );",
                ),
            ] {
                replace(a, b);
            }
        }
        let end = "ENDSEC;\nEND-ISO-10303-21;";
        assert_eq!(input.matches(end).count(), 1);
        input.replace(end,concat!(
            "#87 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );\n",
            "#88 = LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#87);\n",
            "#89 = ( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) );\n",
            "#90 = PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#89);\n",
            "#91 = DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n",
            "#92 = DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);\n",
            "ENDSEC;\nEND-ISO-10303-21;"
        ))
    }
    fn check(input: &str, first: bool, label: &str) -> solidcraft_kernel::Body {
        let r = step_import(input).unwrap();
        assert_eq!(r.bodies.len(), 1, "{label}: {:?}", r.warnings);
        assert!(r.warnings.is_empty(), "{label}: {:?}", r.warnings);
        let b = r.bodies.into_iter().next().unwrap();
        assert!(!b.closed, "{label}");
        if first {
            assert_eq!(b.file_faces, 1, "{label}");
        }
        let m = measure(&b.body).unwrap();
        assert!(
            (m.area - 24. * std::f64::consts::PI).abs() < 0.01,
            "{label}: {}",
            m.area
        );
        assert!(
            (m.bbox.min.z).abs() < 1e-7 && (m.bbox.max.z - 4.).abs() < 1e-7,
            "{label}"
        );
        for axis in [m.bbox.min.x, m.bbox.max.x, m.bbox.min.y, m.bbox.max.y] {
            assert!((axis.abs() - 3.).abs() < 0.01, "{label} radius {axis}");
        }
        b.body
    }
    #[test]
    fn unit_witnesses_are_independent_of_checkout_line_endings() {
        let lf = STEP.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        for (inches, degrees) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(
                variant_from(&lf, inches, degrees),
                variant_from(&crlf, inches, degrees)
            );
        }
    }

    #[test]
    fn four_equivalent_unit_combinations_keep_open_cylinder_on_reopen() {
        for inch in [false, true] {
            for deg in [false, true] {
                let label = format!("inch={inch} deg={deg}");
                let b = check(&variant(inch, deg), true, &label);
                let written = step_export(&[&b], "NODES unit oracle").unwrap();
                check(&written, false, &label);
                println!("{label}: valid analytic open sheet on read and reopen");
            }
        }
    }
    #[test]
    fn mismatched_angle_and_axial_pcurves_are_not_certified() {
        let input = variant(true, true);
        for (a, b) in [
            (
                "#46 = CARTESIAN_POINT('',(360.,0.));",
                "#46 = CARTESIAN_POINT('',(6.28318530718,0.));",
            ),
            (
                "#77 = CARTESIAN_POINT('',(0.,0.15748031496062992));",
                "#77 = CARTESIAN_POINT('',(0.,4.));",
            ),
        ] {
            let bad = input.replace(a, b);
            assert_ne!(bad, input);
            assert!(
                !step_import(&bad).is_ok_and(|c| !c.bodies.is_empty()),
                "{b}"
            );
        }
    }

    #[test]
    fn mixed_units_reject_opposite_rim_slopes_across_a_turn() {
        let good = variant(true, true);
        let top = "#79 = DIRECTION('',(1.,0.));";
        let bottom = "#63 = DIRECTION('',(1.,0.));";
        assert_eq!(good.matches(top).count(), 1);
        assert_eq!(good.matches(bottom).count(), 1);
        let bad = good
            .replace(top, "#79 = DIRECTION('',(1.,5.E-9));")
            .replace(bottom, "#63 = DIRECTION('',(1.,-5.E-9));");
        assert!(
            !step_import(&bad).is_ok_and(|r| !r.bodies.is_empty()),
            "accepted 45.72 nm axial trim drift across the authored full turn"
        );
        check(&good, true, "unchanged inch/degree positive control");
        let bounded = good
            .replace(top, "#79 = DIRECTION('',(1.,1.E-12));")
            .replace(bottom, "#63 = DIRECTION('',(1.,-1.E-12));");
        check(&bounded, true, "sub-tolerance axial slope control");
    }
}
