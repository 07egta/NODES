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
        .replace("#135=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#131),#9);", membership)
        .replace("\nENDSEC;\nEND-ISO-10303-21;", &format!("\n{defs}\n{red}\nENDSEC;\nEND-ISO-10303-21;"))
}

fn surface_color(text: &str) -> [f32; 3] {
    let import = step_import(text).unwrap();
    let [body] = import.bodies.as_slice() else { panic!("expected one body: {:?}", import.warnings) };
    assert!(body.closed && body.file_faces == 6);
    assert!((measure(&body.body).unwrap().volume - 6000.0).abs() < 1e-8);
    body.color.unwrap()
}

#[test]
fn explicit_same_presentation_override_wins_in_either_entity_numbering() {
    for (base, over) in [(131, 143), (143, 131)] {
        let membership = format!("#135=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#{base},#{over}),#9);");
        assert_eq!(surface_color(&with_override(base, over, &membership)), [1., 0., 0.]);
    }
}

#[test]
fn a_default_keeps_its_color_without_a_shared_override_presentation() {
    let blue = [0., 0., 1.];
    assert_eq!(surface_color(PLAIN), blue);
    let member = "#135=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#143),#9);";
    let other = "#144=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#131),#9);";
    assert_eq!(surface_color(&with_override(143, 131, member)), blue);
    assert_eq!(surface_color(&with_override(143, 131, &format!("{member}\n{other}"))), blue);
}
