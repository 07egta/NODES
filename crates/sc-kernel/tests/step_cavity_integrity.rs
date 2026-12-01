use solidcraft_geom::Vec3;
use solidcraft_kernel::{BoolOp, ExportBody, StepHeader, boolean, box_solid, measure, step_export_bodies, step_import};

fn fixture(with_sibling: bool) -> String {
    let outer = box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
    let void = box_solid(Vec3::new(3., 3., 3.), Vec3::new(7., 7., 7.)).unwrap();
    let hollow = boolean(&outer, &void, BoolOp::Cut).unwrap().unwrap();
    let neighbor = box_solid(Vec3::new(20., 0., 0.), Vec3::new(22., 3., 5.)).unwrap();
    let mut bodies = vec![ExportBody { name: "Hollow".into(), body: &hollow, color: None }];
    if with_sibling {
        bodies.push(ExportBody { name: "Control".into(), body: &neighbor, color: None });
    }
    step_export_bodies(&bodies, &StepHeader::default()).unwrap()
}

fn defect(text: &str, whole: bool) -> String {
    let wrapper = text.lines().find(|l| l.contains("=ORIENTED_CLOSED_SHELL(")).unwrap();
    let cavity = wrapper.split_once(",*,").unwrap().1.split(',').next().unwrap();
    let shell = text.lines().find(|l| l.starts_with(&format!("{cavity}=CLOSED_SHELL("))).unwrap();
    if whole {
        text.replace(shell, "")
    } else {
        let face = shell.split_once(",(").unwrap().1.split(',').next().unwrap();
        let def = text.lines().find(|l| l.starts_with(&format!("{face}=ADVANCED_FACE("))).unwrap();
        text.replace(def, "")
    }
}

#[test]
fn missing_declared_cavity_must_not_turn_a_hollow_part_into_its_solid_outer_box() {
    let complete = fixture(false);
    let doc = step_import(&complete).unwrap();
    let [body] = doc.bodies.as_slice() else { panic!("expected one hollow part") };
    assert!(body.closed && body.file_faces == 12 && doc.warnings.is_empty());
    assert!((measure(&body.body).unwrap().volume - 936.0).abs() < 1e-9);
    for whole in [false, true] {
        let error = match step_import(&defect(&complete, whole)) {
            Ok(doc) => panic!("incomplete cavity was retained: {:?}", doc.warnings),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("void shell"), "{error}");
    }
}

#[test]
fn a_broken_cavity_skips_only_its_own_body() {
    let complete = fixture(true);
    assert_eq!(step_import(&complete).unwrap().bodies.len(), 2);
    for whole in [false, true] {
        let doc = step_import(&defect(&complete, whole)).unwrap();
        let [body] = doc.bodies.as_slice() else { panic!("unexpected retained bodies: {:?}", doc.warnings) };
        assert!(body.closed && body.file_faces == 6 && body.name == "Control");
        assert!((measure(&body.body).unwrap().volume - 30.0).abs() < 1e-9);
        assert!(doc.warnings.iter().any(|w| w.contains("Hollow") && w.contains("not imported") && w.contains("void shell")));
    }
}
