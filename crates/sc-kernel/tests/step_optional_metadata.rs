use solidcraft_geom::Vec3;
use solidcraft_kernel::{box_solid, measure, step_export, step_import};

fn control() -> (String, String) {
    let body = box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).unwrap();
    let doc = step_export(&[&body], "box").unwrap().replacen("'2;1'", "'4;1'", 1);
    let (handle, _) = doc.lines().find_map(|l| l.split_once("=MANIFOLD_SOLID_BREP")).unwrap();
    (doc.clone(), handle.into())
}

#[test]
fn optional_metadata_comments_and_literals_do_not_end_the_section() {
    let (doc, handle) = control();
    for (keyword, entries) in [
        ("ANCHOR", format!("<body>={handle};\n")),
        ("ANCHOR", format!("/* This section's final ENDSEC; closes the anchor table. */\n<body>={handle};\n")),
        ("ANCHOR", format!("<body>={handle};\n<note>='An editor''s normal ENDSEC; annotation.';\n")),
        ("ANCHOR", format!("\\N\\<body>={handle};\\F\\")),
        ("REFERENCE", "/* Section documentation: ENDSEC; follows the references. */\n#99999=<notes.stp#note>;\n".into()),
    ] {
        let step = doc.replacen("\nDATA;\n", &format!("\n{keyword};\n{entries}ENDSEC;\nDATA;\n"), 1);
        assert_ne!(step, doc);
        let i = step_import(&step).unwrap_or_else(|e| panic!("{keyword}: {e}"));
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let [body] = i.bodies.as_slice() else { panic!("one geometry body expected") };
        assert!(body.closed && body.file_faces == 6);
        assert!((measure(&body.body).unwrap().volume - 6000.0).abs() < 1e-7);
    }
}

#[test]
fn a_missing_optional_separator_does_not_hide_data() {
    let (doc, handle) = control();
    let step = doc.replacen("\nDATA;\n", &format!("\nANCHOR;\n<body>={handle};\nDATA;\n"), 1);
    assert!(step_import(&step).is_err());
}
