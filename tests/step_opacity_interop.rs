use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, FacePaint, Paint, StepHeader, box_solid, step_export_bodies, step_import,
};

fn export_painted_face(opacity: f32) -> String {
    let body = box_solid(Vec3::ZERO, Vec3::new(3., 4., 5.))
        .unwrap()
        .with_paint(Some(Paint {
            opacity: 1.,
            faces: vec![FacePaint {
                face: 0,
                color: [0.125, 0.5, 0.75],
                opacity,
            }],
        }));
    step_export_bodies(
        &[ExportBody {
            name: "painted box".into(),
            body: &body,
            color: None,
        }],
        &StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn translucent_face_exports_opacity_as_a_rendering_property() {
    let step = export_painted_face(0.75);
    let transparent = step
        .lines()
        .find(|line| line.contains("=SURFACE_STYLE_TRANSPARENT("))
        .unwrap();
    let tr = transparent.split_once('=').unwrap().0;
    let rendering = step
        .lines()
        .find(|line| line.contains("=SURFACE_STYLE_RENDERING_WITH_PROPERTIES("))
        .unwrap();
    let render_id = rendering.split_once('=').unwrap().0;
    assert!(rendering.contains(&format!("({tr})")));
    let side = step
        .lines()
        .find(|line| line.contains("=SURFACE_SIDE_STYLE("))
        .unwrap();
    assert!(side.contains(&format!(",{render_id})")));
    assert!(!side.contains(&format!(",{tr})")));
    let r = step_import(&step).unwrap();
    assert!(r.warnings.is_empty() && r.bodies.len() == 1 && r.bodies[0].closed);
    let faces = &r.bodies[0].body.paint().unwrap().faces;
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].color, [0.125, 0.5, 0.75]);
    assert_eq!(faces[0].opacity, 0.75);
}

#[test]
fn opaque_face_retains_plain_fill_style() {
    let step = export_painted_face(1.);
    assert!(step.contains("SURFACE_STYLE_FILL_AREA("));
    assert!(!step.contains("SURFACE_STYLE_RENDERING_WITH_PROPERTIES("));
    assert!(!step.contains("SURFACE_STYLE_TRANSPARENT("));
}

#[test]
fn open_sheet_keeps_optional_single_face_appearance() {
    let input = include_str!("fixtures/step/open-square.step");
    let checked = |step: &str| {
        let r = step_import(step).unwrap();
        assert!(r.warnings.is_empty());
        assert_eq!(r.bodies.len(), 1);
        let b = r.bodies.into_iter().next().unwrap();
        assert!(!b.closed);
        assert_eq!(b.body.face_count(), 1);
        assert!((solidcraft_kernel::measure(&b.body).unwrap().area - 100.).abs() < 1e-7);
        b.body
    };
    let source = checked(input);
    for opacity in [None, Some(0.75)] {
        let body = source.clone().with_paint(opacity.map(|opacity| Paint {
            opacity: 1.,
            faces: vec![FacePaint {
                face: 0,
                color: [0.125, 0.5, 0.75],
                opacity,
            }],
        }));
        let step = step_export_bodies(
            &[ExportBody {
                name: "one open plane".into(),
                body: &body,
                color: None,
            }],
            &StepHeader::default(),
        )
        .unwrap();
        let restored = checked(&step);
        if let Some(alpha) = opacity {
            let p = restored.paint().unwrap();
            assert_eq!(p.faces.len(), 1);
            assert_eq!(p.faces[0].face, 0);
            assert_eq!(p.faces[0].color, [0.125, 0.5, 0.75]);
            assert_eq!(p.faces[0].opacity, alpha);
        } else {
            assert!(restored.paint().is_none());
            assert!(!step.contains("STYLED_ITEM("));
        }
    }
}

#[test]
fn translated_style_covers_every_piece_of_a_split_periodic_face() {
    use nodes::kernel_bridge as kb;
    use solidcraft_kernel::FaceSource;

    let go = || false;
    let input = include_str!("fixtures/step/foreign-full-cylinder.step");
    assert_eq!(input.matches("#17 = ADVANCED_FACE").count(), 1);
    assert!(!input.contains("#9001"));
    let plain = kb::step_import_document(input, &go).unwrap();
    assert_eq!(plain.bodies.len(), 1);
    assert!(plain.bodies[0].body.paint().is_none());

    // One external authored style on the original periodic STEP face, not
    // independent styles hand-attached to pieces after conversion.
    let styles = "
#9001 = COLOUR_RGB('',0.125,0.5,0.75);
#9002 = FILL_AREA_STYLE_COLOUR('',#9001);
#9003 = FILL_AREA_STYLE('',(#9002));
#9004 = SURFACE_STYLE_FILL_AREA(#9003);
#9005 = SURFACE_STYLE_TRANSPARENT(0.25);
#9006 = SURFACE_STYLE_RENDERING_WITH_PROPERTIES(.CONSTANT_SHADING.,#9001,(#9005));
#9007 = SURFACE_SIDE_STYLE('',(#9004,#9006));
#9008 = SURFACE_STYLE_USAGE(.BOTH.,#9007);
#9009 = PRESENTATION_STYLE_ASSIGNMENT((#9008));
#9010 = STYLED_ITEM('face opacity',(#9009),#17);
#9011 = MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#9010),#81);
";
    let at = input.rfind("ENDSEC;").unwrap();
    let file = format!("{}{styles}{}", &input[..at], &input[at..]);
    let check = |raw: &str, expect_one_authored_face: bool| {
        let doc = kb::step_import_document(raw, &go).unwrap();
        let [sheet] = doc.bodies.as_slice() else {
            panic!("one intentional native open sheet")
        };
        let count = sheet.body.face_count();
        assert!(!sheet.closed && !sheet.body.is_mesh() && count > 1);
        if expect_one_authored_face {
            assert_eq!(sheet.file_faces, 1);
            assert_eq!(sheet.face_origin, vec![17; count]);
            let sources = sheet.body.face_sources().unwrap();
            assert_eq!(sources.len(), count);
            assert!(
                sources
                    .iter()
                    .all(|source| matches!(source, Some(FaceSource::Imported { face: 17, .. })))
            );
        }
        let paint = sheet.body.paint().expect("retained native face paint");
        assert_eq!(paint.faces.len(), count);
        let mut indices = Vec::new();
        for styled in &paint.faces {
            indices.push(styled.face as usize);
            assert_eq!(styled.color, [0.125, 0.5, 0.75]);
            assert_eq!(styled.opacity, 0.75);
        }
        indices.sort_unstable();
        assert_eq!(indices, (0..count).collect::<Vec<_>>());
        let m = solidcraft_kernel::measure(&sheet.body).unwrap();
        assert!((m.area - 24. * std::f64::consts::PI).abs() < 0.01);
    };
    check(&file, true);
    let parts = kb::step_import(&file, &go).unwrap();
    let [sheet] = parts.as_slice() else {
        panic!("one sheet to re-export")
    };
    let again = kb::step_export(&[sheet], &go).unwrap();
    check(&again, false);
}
