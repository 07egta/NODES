//! Exact CAD exchange regressions exercised by the root package CI.
use nodes::kernel_bridge as kb;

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

/// Regression tests moved from iges_linear_paths.rs.
mod iges_linear_paths {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{iges_import, measure};

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs().max(1e-9)
    }

    #[test]
    fn linear_iges_paths_keep_model_space_bounds() {
        let read = |s: &str, unit: f64| {
            let i = iges_import(s).unwrap();
            assert!(i.warnings.is_empty(), "{:?}", i.warnings);
            let [b] = i.bodies.as_slice() else {
                panic!("expected one closed solid")
            };
            assert!(b.closed && b.file_faces == 6);
            let m = measure(&b.body).unwrap();
            assert!(
                rel(m.area, 2200. * unit * unit) < 1e-10
                    && rel(m.volume, 6000. * unit * unit * unit) < 1e-10
            );
            assert!(m.bbox.min.dist(Vec3::new(5. * unit, -2. * unit, unit)) < 1e-10);
            assert!(
                m.bbox
                    .max
                    .dist(Vec3::new(15. * unit, 18. * unit, 31. * unit))
                    < 1e-10
            );
        };
        read(include_str!("fixtures/iges_linear_paths/control.igs"), 1.0);
        read(
            include_str!("fixtures/iges_linear_paths/linear-path.igs"),
            1.0,
        );
        read(
            include_str!("fixtures/iges_linear_paths/linear-path-inch.igs"),
            25.4,
        );
    }

    #[test]
    fn linear_iges_paths_reject_truncated_point_lists() {
        let input = include_str!("fixtures/iges_linear_paths/malformed-path.igs");
        let i = iges_import(input).unwrap();
        assert!(
            i.warnings
                .iter()
                .any(|w| w.contains("truncated linear path")),
            "{:?}",
            i.warnings
        );
        assert!(i.bodies.iter().all(|b| !b.closed));
    }
}
