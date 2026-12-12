//! Exact CAD exchange regressions exercised by the root package CI.
use nodes::kernel_bridge as kb;
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, StepHeader, box_solid, iges_export_bodies, iges_import, measure,
};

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

#[test]
fn step_document_retains_assembly_placements_and_colour() {
    use solidcraft_kernel::{ExportBody, ExportProduct, StepHeader, step_export_products};
    let body = kb::box_solid(20., 30., 40., &go).unwrap();
    let placement = |x: f64| {
        [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [x, 0., 0., 1.],
        ]
    };
    let products = [
        ExportProduct {
            name: "Assembly".into(),
            bodies: vec![],
            children: vec![
                (1, placement(10.), "First".into()),
                (1, placement(90.), "Second".into()),
            ],
        },
        ExportProduct {
            name: "Part".into(),
            bodies: vec![ExportBody {
                name: "Coloured box".into(),
                body: body.body(),
                color: Some([0.2, 0.4, 0.6]),
            }],
            children: vec![],
        },
    ];
    let text = step_export_products(&products, 0, &StepHeader::default()).unwrap();
    let doc = kb::step_import_document(&text, &go).unwrap();
    assert_eq!(doc.tree.len(), 1);
    assert_eq!(doc.tree[0].children.len(), 2);
    assert_eq!(doc.bodies.len(), 2);
    for item in &doc.bodies {
        let color = item.color.unwrap();
        assert!((color[0] - 0.2).abs() < 1e-6);
        assert!((color[1] - 0.4).abs() < 1e-6);
        assert!((color[2] - 0.6).abs() < 1e-6);
        assert_eq!(item.name, "Coloured box");
    }
    let mut centers: Vec<f64> = doc
        .bodies
        .iter()
        .map(|b| solidcraft_kernel::measure(&b.body).unwrap().centroid.x)
        .collect();
    centers.sort_by(f64::total_cmp);
    assert!((centers[0] - 10.).abs() < 1e-6);
    assert!((centers[1] - 90.).abs() < 1e-6);
}

#[test]
fn iges_body_colour_survives_export() {
    let body = kb::box_solid(20., 30., 40., &go).unwrap();
    let body =
        kb::BrepValue::new(body.body().clone().with_color(Some([0.2, 0.4, 0.6])), &go).unwrap();
    let text = kb::iges_export(&[&body], &go).unwrap();
    let doc = kb::iges_import_document(&text, &go).unwrap();
    let color = doc.bodies[0].color.unwrap();
    for (actual, expected) in color.into_iter().zip([0.2, 0.4, 0.6]) {
        assert!((actual - expected).abs() < 1e-6);
    }
}

#[test]
fn step_centimetres_are_normalized_to_millimetres() {
    // Same numeric coordinates, but a different declared length unit.
    let text = box_step();
    let converted = text.replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT(.CENTI.,.METRE.)");
    assert_ne!(text, converted);
    let doc = kb::step_import_document(&converted, &go).unwrap();
    let m = solidcraft_kernel::measure(&doc.bodies[0].body).unwrap();
    assert!((m.volume - 24_000_000.).abs() / 24_000_000. < 1e-6);
}

// Regression: an angular uncertainty in a STEP context must not change the linear geometric tolerance.
mod step_linear_uncertainty {
    use solidcraft_kernel::step_import;

    const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('t','',(''),(''),'','hand','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n";
    const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;\n";
    fn ring_edge_tube_step(r: f64, h: f64, off: f64, uncertainty: f64) -> String {
        let corner = |k: usize, radius: f64| {
            let a = std::f64::consts::TAU * (k % 5) as f64 / 5.0;
            (radius * a.cos(), radius * a.sin())
        };
        let mut t = String::from(HEAD);
        // Control net: the corners around (the first repeated to close it) x the two ends.
        let mut rows = Vec::new();
        for k in 0..=5 {
            let (x, y) = corner(k, r);
            let id = 100 + 2 * k as u64;
            t += &format!(
                "#{id}=CARTESIAN_POINT('',({x:.9},{y:.9},0.));\n#{}=CARTESIAN_POINT('',({x:.9},{y:.9},{h:.9}));\n",
                id + 1
            );
            rows.push(format!("(#{id},#{})", id + 1));
        }
        t += &format!(
            "#200=B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.T.,.F.,.F.,(2,1,1,1,1,2),(2,2),(0.,1.,2.,3.,4.,5.),(0.,1.),.UNSPECIFIED.);\n",
            rows.join(",")
        );
        // The rings, `off` mm outside the surface: each is one closed polyline edge.
        for k in 0..5u64 {
            let (x, y) = corner(k as usize, r + off);
            t += &format!(
                "#{}=CARTESIAN_POINT('',({x:.9},{y:.9},0.));\n#{}=CARTESIAN_POINT('',({x:.9},{y:.9},{h:.9}));\n",
                300 + k,
                310 + k
            );
        }
        t += "#320=VERTEX_POINT('',#300);\n#321=VERTEX_POINT('',#310);\n";
        t += "#330=POLYLINE('',(#300,#301,#302,#303,#304,#300));\n#331=POLYLINE('',(#310,#311,#312,#313,#314,#310));\n";
        t += "#340=DIRECTION('',(0.,0.,1.));\n#341=VECTOR('',#340,1.);\n#342=LINE('',#300,#341);\n";
        t += "#350=EDGE_CURVE('',#320,#320,#330,.T.);\n#351=EDGE_CURVE('',#321,#321,#331,.T.);\n#352=EDGE_CURVE('',#320,#321,#342,.T.);\n";
        // The band's loop: around the bottom ring, up the seam, back around the top, down the seam.
        t += "#360=ORIENTED_EDGE('',*,*,#350,.T.);\n#361=ORIENTED_EDGE('',*,*,#352,.T.);\n#362=ORIENTED_EDGE('',*,*,#351,.F.);\n#363=ORIENTED_EDGE('',*,*,#352,.F.);\n";
        t += "#364=EDGE_LOOP('',(#360,#361,#362,#363));\n#365=FACE_OUTER_BOUND('',#364,.T.);\n#366=ADVANCED_FACE('',(#365),#200,.T.);\n";
        // The two ends, on the planes the rings lie in.
        t += "#370=CARTESIAN_POINT('',(0.,0.,0.));\n#371=DIRECTION('',(1.,0.,0.));\n#372=AXIS2_PLACEMENT_3D('',#370,#340,#371);\n#373=PLANE('',#372);\n";
        t += "#374=ORIENTED_EDGE('',*,*,#350,.F.);\n#375=EDGE_LOOP('',(#374));\n#376=FACE_OUTER_BOUND('',#375,.T.);\n#377=ADVANCED_FACE('',(#376),#373,.F.);\n";
        t += &format!(
            "#380=CARTESIAN_POINT('',(0.,0.,{h:.9}));\n#381=AXIS2_PLACEMENT_3D('',#380,#340,#371);\n#382=PLANE('',#381);\n"
        );
        t += "#383=ORIENTED_EDGE('',*,*,#351,.T.);\n#384=EDGE_LOOP('',(#383));\n#385=FACE_OUTER_BOUND('',#384,.T.);\n#386=ADVANCED_FACE('',(#385),#382,.T.);\n";
        t += "#390=CLOSED_SHELL('',(#366,#377,#386));\n#391=MANIFOLD_SOLID_BREP('Tube',#390);\n#392=SHAPE_REPRESENTATION('',(#391),#20);\n";
        // What the file declares about its own numbers. This, and not the part's size, is how far a
        // reader may let the ring edges lie off the surface.
        t += "#20=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#21))GLOBAL_UNIT_ASSIGNED_CONTEXT((#22,#23))REPRESENTATION_CONTEXT('',''));\n";
        t += &format!(
            "#21=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({uncertainty:.9}),#22,'','');\n"
        );
        t += "#22=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#23=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n";
        t += TAIL;
        t
    }

    /// The units in a context's unordered uncertainty set must not mix angles
    /// into the distance budget used for the geometry.
    #[test]
    fn angle_uncertainty_cannot_override_linear_step_tolerance() {
        let tube = ring_edge_tube_step(10.0, 8.0, 0.003, 0.003);
        let angle = "#24=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(1.E-9),#23,'','');\n";
        for order in ["#21,#24", "#24,#21"] {
            let text = tube
                .replace(
                    "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#21))",
                    &format!("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({order}))"),
                )
                .replace(TAIL, &format!("{angle}{TAIL}"));
            let result = step_import(&text).unwrap();
            assert_eq!(result.bodies.len(), 1);
            assert!(result.warnings.is_empty(), "{order}: {:?}", result.warnings);
            let body = &result.bodies[0];
            assert!(body.closed);
            assert_eq!(body.file_faces, 3);
            assert_eq!(
                body.body.face_count(),
                4,
                "{order}: the band should split in two"
            );
            assert_eq!(body.body.unmeshed_faces(), 0);
        }
    }
}

fn globals_for_units_fixture(source: &str, flag: &str, unit: &str) -> String {
    use std::fmt::Write as _;

    let fields = [
        "1H,",
        "1H;",
        "4HNOBS",
        "8Hunit.igs",
        "4HNOBS",
        "4HNOBS",
        "32",
        "38",
        "6",
        "308",
        "15",
        "4HNOBS",
        "1.",
        flag,
        unit,
        "1",
        "1.",
        "15H20261201.000000",
        "1.E-6",
        "3.",
        "",
        "",
        "11",
        "0",
        "15H20261201.000000",
    ];
    let text = fields.join(",") + ";";
    let mut out = String::new();
    let mut records = 0;
    for line in source.lines() {
        match line.as_bytes()[72] {
            b'S' => {
                writeln!(&mut out, "{line}").unwrap();
                for (i, bytes) in text.as_bytes().chunks(72).enumerate() {
                    let line = std::str::from_utf8(bytes).unwrap();
                    records = i + 1;
                    writeln!(&mut out, "{line:<72}G{records:>7}").unwrap();
                }
            }
            b'G' => {}
            b'T' => {
                let counts = format!("{}G{records:>7}{}", &line[..8], &line[16..32]);
                writeln!(&mut out, "{counts:<72}T{:>7}", 1).unwrap();
            }
            _ => writeln!(&mut out, "{line}").unwrap(),
        }
    }
    assert!(out.lines().all(|l| l.len() == 80));
    out
}

#[test]
fn a_defaulted_unit_flag_reads_as_inches_not_millimetres() {
    let body = box_solid(Vec3::ZERO, Vec3::new(1., 2., 3.)).unwrap();
    let header = StepHeader::default();
    let source = iges_export_bodies(
        &[ExportBody {
            name: "Unit QA".into(),
            body: &body,
            color: None,
        }],
        &header,
    )
    .unwrap();
    for (flag, unit, expected) in [
        ("2", "2HMM", 6.),
        ("1", "4HINCH", 98_322.384),
        ("", "", 98_322.384),
    ] {
        let text = globals_for_units_fixture(&source, flag, unit);
        let loaded = iges_import(&text).unwrap();
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.bodies.len(), 1);
        assert!(loaded.bodies[0].closed);
        let volume = measure(&loaded.bodies[0].body).unwrap().volume;
        assert!(
            (volume - expected).abs() < 1e-6,
            "{flag:?}: {volume} != {expected}"
        );
    }
}

// Regression: an unambiguous STEP colour override survives renumbered entities.
mod step_style_override {
    use solidcraft_kernel::{measure, step_import};

    const PLAIN: &str = include_str!("fixtures/step_style_box.stp");

    fn with_override(base: u64, over: u64, membership: &str) -> String {
        let blue = format!("#{base}=STYLED_ITEM('blue',(#130),#123);");
        let red = format!("#{over}=OVER_RIDING_STYLED_ITEM('red',(#142),#123,#{base});");
        let defs = r#"#136=COLOUR_RGB('',1.,0.,0.);
#137=FILL_AREA_STYLE_COLOUR('',#136);
#138=FILL_AREA_STYLE('',(#137));
#139=SURFACE_STYLE_FILL_AREA(#138);
#140=SURFACE_SIDE_STYLE('',(#139));
#141=SURFACE_STYLE_USAGE(.BOTH.,#140);
#142=PRESENTATION_STYLE_ASSIGNMENT((#141));"#;
        PLAIN
            .replace("#131=STYLED_ITEM('color',(#130),#123);", &blue)
            .replace(
                "#135=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#131),#9);",
                membership,
            )
            .replace(
                "\nENDSEC;\nEND-ISO-10303-21;",
                &format!("\n{defs}\n{red}\nENDSEC;\nEND-ISO-10303-21;"),
            )
    }

    fn surface_color(text: &str) -> [f32; 3] {
        let import = step_import(text).unwrap();
        let [body] = import.bodies.as_slice() else {
            panic!("expected one body: {:?}", import.warnings)
        };
        assert!(body.closed && body.file_faces == 6);
        assert!((measure(&body.body).unwrap().volume - 6000.0).abs() < 1e-8);
        body.color.unwrap()
    }

    #[test]
    fn explicit_same_presentation_override_wins_in_either_entity_numbering() {
        for (base, over) in [(131, 143), (143, 131)] {
            let membership = format!(
                "#135=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#{base},#{over}),#9);"
            );
            assert_eq!(
                surface_color(&with_override(base, over, &membership)),
                [1., 0., 0.]
            );
        }
    }

    #[test]
    fn a_default_keeps_its_color_without_a_shared_override_presentation() {
        let blue = [0., 0., 1.];
        assert_eq!(surface_color(PLAIN), blue);
        let member = "#135=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#143),#9);";
        let other = "#144=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#131),#9);";
        assert_eq!(surface_color(&with_override(143, 131, member)), blue);
        assert_eq!(
            surface_color(&with_override(143, 131, &format!("{member}\n{other}"))),
            blue
        );
    }
}
