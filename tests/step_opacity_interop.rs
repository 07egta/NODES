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
