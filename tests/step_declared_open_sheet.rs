use nodes::kernel_bridge as kb;
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind, Value},
};
use solidcraft_kernel as sk;
use std::{fs, path::PathBuf};

const SHEET: &str = include_str!("fixtures/step/open-square.step");
#[test]
fn declared_open_sheet_survives_strict_read_and_real_app_evaluation() {
    let go = || false;
    let imported = kb::step_import_document(SHEET, &go).unwrap();
    assert_eq!(imported.bodies.len(), 1);
    assert!(imported.warnings.is_empty());
    assert!(!imported.bodies[0].closed);
    assert_eq!(imported.bodies[0].file_faces, 1);
    assert_eq!(imported.bodies[0].source_item, 91);
    assert_eq!(imported.bodies[0].face_origin, [85]);
    assert_eq!(imported.bodies[0].body.face_count(), 1);
    let measured = sk::measure(&imported.bodies[0].body).unwrap();
    assert!((measured.area - 100.).abs() < 1e-7);
    use std::sync::atomic::{AtomicU64, Ordering};
    static TICKET: AtomicU64 = AtomicU64::new(0);
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = (0..64)
        .find_map(|_| {
            let ticket = TICKET.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "nodes-open-sheet-{}-{tick}-{ticket}",
                std::process::id()
            ));
            match fs::create_dir(&dir) {
                Ok(()) => Some(Scratch(dir)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(error) => panic!("{error}"),
            }
        })
        .expect("exclusive test scratch");
    let p = scratch.0.join("open-sheet.step");
    fs::write(&p, SHEET).unwrap();
    let before = fs::read(&p).unwrap();
    let mut g = Graph::default();
    let id = g.add(NodeKind::ExactStepImport, [0.; 2]).unwrap();
    g.node_mut(id).unwrap().script = p.to_str().unwrap().to_owned();
    let out = Evaluator::default().evaluate(&g, &go);
    let v = &out.outputs[&id].as_ref().unwrap().branches[&vec![0]][0];
    let Value::Brep(sheet) = v else {
        panic!("wrong output type")
    };
    assert_eq!(sheet.face_count(), 1);
    assert_eq!(sheet.edge_count(), 4);
    assert!(!sheet.native_is_closed());
    assert!(!sheet.is_closed());
    assert!(sheet.volume().is_none());
    assert_eq!(fs::read(p).unwrap(), before);
}

#[test]
fn malformed_surface_model_never_becomes_a_successful_partial_read() {
    let go = || false;
    for (old, new) in [
        ("('',(#91),$)", "('',(#91,$),$)"),
        ("('',(#91),$)", "('',(#91,#9999),$)"),
        ("('square sheet',(#90))", "('square sheet',(#90,6))"),
        ("('square sheet',(#90))", "('square sheet',(#90,#9999))"),
        ("OPEN_SHELL('',(#85))", "OPEN_SHELL('',(#85,7))"),
        ("OPEN_SHELL('',(#85))", "OPEN_SHELL('',(#85,#998))"),
        ("OPEN_SHELL('',(#85))", "OPEN_SHELL('',(#85,#85))"),
        ("ADVANCED_FACE('',(#81),", "ADVANCED_FACE('',(#81,$),"),
        (
            "EDGE_LOOP('',(#70,#71,#72,#73))",
            "EDGE_LOOP('',(#70,#71,#72,#73,$))",
        ),
        ("FACE_OUTER_BOUND('',#80,.T.)", "FACE_OUTER_BOUND('',#80,$)"),
    ] {
        let changed = SHEET.replacen(old, new, 1);
        assert_ne!(changed, SHEET);
        assert!(kb::step_import_document(&changed, &go).is_err(), "{new}");
    }
    let fake = SHEET
        .replace("OPEN_SHELL", "CLOSED_SHELL")
        .replace(
            "SHELL_BASED_SURFACE_MODEL('square sheet',(#90))",
            "MANIFOLD_SOLID_BREP('square sheet',#90)",
        )
        .replace(
            "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
            "ADVANCED_BREP_SHAPE_REPRESENTATION",
        );
    assert!(
        kb::step_import_document(&fake, &go)
            .unwrap_err()
            .contains("open body")
    );
}

const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('t','',(''),(''),'','hand','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n";

const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;\n";

fn shallow_cylinder_patch_at_radius(sense: bool, outer: bool, r: f64) -> String {
    let (angle, h) = (6.0 / r, 7.0);
    let (x, y) = (10.0 + r * (angle.cos() - 1.0), r * angle.sin());
    let origin = 10.0 - r;
    let bound = if outer {
        "FACE_OUTER_BOUND"
    } else {
        "FACE_BOUND"
    };
    let sense = if sense { "T" } else { "F" };
    format!(
        "{HEAD}
#1=CARTESIAN_POINT('',({origin},0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=DIRECTION('',(1.,0.,0.));
#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);
#5=CYLINDRICAL_SURFACE('',#4,{r});
#6=CARTESIAN_POINT('',(10.,0.,0.));
#7=CARTESIAN_POINT('',({x},{y},0.));
#8=CARTESIAN_POINT('',({x},{y},{h}));
#9=CARTESIAN_POINT('',(10.,0.,{h}));
#10=VERTEX_POINT('',#6);
#11=VERTEX_POINT('',#7);
#12=VERTEX_POINT('',#8);
#13=VERTEX_POINT('',#9);
#14=CIRCLE('',#4,{r});
#15=CARTESIAN_POINT('',({origin},0.,{h}));
#16=AXIS2_PLACEMENT_3D('',#15,#2,#3);
#17=CIRCLE('',#16,{r});
#18=VECTOR('',#2,1.);
#19=LINE('',#7,#18);
#20=LINE('',#6,#18);
#21=EDGE_CURVE('',#10,#11,#14,.T.);
#22=EDGE_CURVE('',#11,#12,#19,.T.);
#23=EDGE_CURVE('',#12,#13,#17,.F.);
#24=EDGE_CURVE('',#13,#10,#20,.F.);
#25=ORIENTED_EDGE('',*,*,#21,.T.);
#26=ORIENTED_EDGE('',*,*,#22,.T.);
#27=ORIENTED_EDGE('',*,*,#23,.T.);
#28=ORIENTED_EDGE('',*,*,#24,.T.);
#29=EDGE_LOOP('',(#25,#26,#27,#28));
#30={bound}('',#29,.T.);
#31=ADVANCED_FACE('',(#30),#5,.{sense}.);
#32=OPEN_SHELL('',(#31));
#33=SHELL_BASED_SURFACE_MODEL('Strip',(#32));
#34=SHAPE_REPRESENTATION('',(#33),$);
{TAIL}"
    )
}

#[test]
fn explicitly_trimmed_cylindrical_sheet_retains_area_and_has_no_solid_volume() {
    for radius in [3000., 188_980.] {
        let text = shallow_cylinder_patch_at_radius(true, true, radius);
        let values = kb::step_import(&text, &|| false).unwrap();
        assert_eq!(values.len(), 1);
        let v = &values[0];
        assert!(!v.native_is_closed() && !v.is_closed() && v.volume().is_none());
        assert_eq!(v.face_count(), 1);
        let m = sk::measure(v.body()).unwrap();
        assert!((m.area - 42.).abs() < 0.01, "radius {radius}: {m:?}");
    }
}

fn offset_sheet_ids(input: &str, offset: u64) -> String {
    let mut out = String::new();
    let mut s = input;
    while let Some(i) = s.find('#') {
        let (old, tail) = s.split_at(i);
        out.push_str(old);
        let o = tail
            .as_bytes()
            .iter()
            .skip(1)
            .take_while(|v| v.is_ascii_digit())
            .count();
        if o == 0 {
            out.push('#');
            s = &tail[1..];
            continue;
        }
        let id = tail[1..=o].parse::<u64>().unwrap();
        out.push('#');
        out.push_str(&(id + offset).to_string());
        s = &tail[o + 1..];
    }
    out.push_str(s);
    out
}

#[test]
fn a_valid_solid_never_masks_bad_references_in_a_sheet_sibling() {
    let go = || false;
    let cube = kb::box_solid(4., 5., 6., &go).unwrap();
    let solid = kb::step_export(&[&cube], &go).unwrap();
    fn data_section(input: &str) -> &str {
        // STEP section tokens are independent of physical line endings.
        input
            .split_once("DATA;")
            .unwrap()
            .1
            .split_once("ENDSEC;")
            .unwrap()
            .0
    }
    let data = data_section(SHEET);
    let append = |incoming: &str| {
        let (prefix, ending) = solid.rsplit_once("ENDSEC;").unwrap();
        format!(
            "{prefix}\n{}ENDSEC;{ending}",
            offset_sheet_ids(incoming, 300_000)
        )
    };
    for eol in ["\n", "\r\n"] {
        let fixture = SHEET.lines().collect::<Vec<_>>().join(eol);
        let reread = kb::step_import_document(&append(data_section(&fixture)), &go).unwrap();
        assert_eq!(reread.bodies.len(), 2);
        assert!(reread.warnings.is_empty());
    }
    let intact = append(data);
    let combined = kb::step_import_document(&intact, &go).unwrap();
    assert_eq!(combined.bodies.len(), 2);
    assert_eq!(combined.bodies.iter().filter(|x| x.closed).count(), 1);
    assert!(combined.warnings.is_empty());
    let bad = append(&data.replace("OPEN_SHELL('',(#85))", "OPEN_SHELL('',(#85,$))"));
    let loose = sk::step_import(&bad).unwrap();
    assert!(loose.bodies.iter().any(|x| x.closed));
    assert!(!loose.warnings.is_empty());
    assert!(kb::step_import_document(&bad, &go).is_err());
    for invalid in ["('',$,$)", "('',42,$)", "('',#91,$)", "('')"] {
        let broken = append(&data.replacen("('',(#91),$)", invalid, 1));
        let loose = sk::step_import(&broken).unwrap();
        assert!(loose.bodies.iter().any(|x| x.closed));
        assert!(
            loose
                .warnings
                .iter()
                .any(|w| w.contains("invalid or missing shape item list"))
        );
        assert!(kb::step_import_document(&broken, &go).is_err(), "{invalid}");
    }
    let foreign = data.replace(
        "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
        "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
    );
    let foreign_intact = kb::step_import_document(&append(&foreign), &go).unwrap();
    assert_eq!(foreign_intact.bodies.len(), 2);
    assert!(foreign_intact.warnings.is_empty());
    let foreign_malformed = append(&foreign.replace("('',(#91),$)", "('',$,$)"));
    let loose = sk::step_import(&foreign_malformed).unwrap();
    assert!(loose.bodies.iter().any(|b| b.closed));
    assert!(
        loose
            .warnings
            .iter()
            .any(|w| w.contains("invalid or missing shape item list"))
    );
    assert!(kb::step_import_document(&foreign_malformed, &go).is_err());

    let wrap = |replacement: &str| {
        append(&data.replace(
            "#91=SHELL_BASED_SURFACE_MODEL('square sheet',(#90));",
            replacement,
        ))
    };
    let positive = wrap(
        "#91=SHELL_BASED_SURFACE_MODEL('square sheet',(#95));\n#95=ORIENTED_OPEN_SHELL('',*,#90,.T.);",
    );
    let combined = kb::step_import_document(&positive, &go).unwrap();
    assert_eq!((combined.bodies.len(), combined.warnings.len()), (2, 0));
    assert_eq!(combined.bodies.iter().filter(|b| b.closed).count(), 1);
    for invalid in [
        "#91=SHELL_BASED_SURFACE_MODEL('square sheet',(#95));\n#95=ORIENTED_OPEN_SHELL('',*,#96,.T.);\n#96=ORIENTED_OPEN_SHELL('',*,#90,.T.);",
        "#91=SHELL_BASED_SURFACE_MODEL('square sheet',(#90,#95));\n#95=ORIENTED_OPEN_SHELL('',*,#90,.T.);",
        "#91=SHELL_BASED_SURFACE_MODEL('square sheet',(#90,#95));\n#95=ORIENTED_OPEN_SHELL('',*,#9999,.T.);",
    ] {
        let t = wrap(invalid);
        let loose = sk::step_import(&t).unwrap();
        assert!(loose.bodies.iter().any(|b| b.closed));
        assert!(!loose.warnings.is_empty(), "{invalid}");
        assert!(kb::step_import_document(&t, &go).is_err(), "{invalid}");
    }
}
