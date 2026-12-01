//! Repeated curved STEP parts must respect the requested CPU reference preview resolution.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{ExportBody, ExportProduct, StepHeader, cylinder, step_export_products, step_import};

fn two_cylinders() -> String {
    let cylinder = cylinder(Vec3::ZERO, Vec3::new(0., 0., 1.), 10., 20.).unwrap();
    let at = |x| [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [x, 0., 0., 1.]];
    step_export_products(
        &[
            ExportProduct {
                name: "Frame".into(),
                bodies: Vec::new(),
                children: vec![(1, at(0.), "First".into()), (1, at(40.), "Second".into())],
            },
            ExportProduct {
                name: "Post".into(),
                bodies: vec![ExportBody { name: "Post".into(), body: &cylinder, color: None }],
                children: Vec::new(),
            },
        ],
        0,
        &StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn repeated_step_part_reference_previews_follow_each_quality_request() {
    let source = two_cylinders();
    let coarse = (1.0, 0.6);
    let tighter_distance = (0.02, 0.6);
    let tighter_angle = (1.0, 0.1);
    for first_quality in [coarse, tighter_angle] {
        let file = step_import(&source).unwrap();
        assert!(file.warnings.is_empty(), "{:?}", file.warnings);
        assert_eq!(file.bodies.len(), 2);
        let first = &file.bodies[0].body;
        let second = &file.bodies[1].body;
        let (shared, _) = first.display_share().unwrap();
        let (other, _) = second.display_share().unwrap();
        assert_eq!(shared.id(), other.id(), "both instances must share their preview");
        let cached = first.reference_display_mesh_angular(first_quality.0, first_quality.1).unwrap();
        let same = second.reference_display_mesh_angular(first_quality.0, first_quality.1).unwrap();
        assert_eq!(cached.triangles, same.triangles);
        for (tolerance, angle) in [coarse, tighter_distance, tighter_angle, first_quality] {
            let independent = shared.original().reference_display_mesh_angular(tolerance, angle).unwrap();
            let copy = second.reference_display_mesh_angular(tolerance, angle).unwrap();
            assert_eq!(
                copy.triangles.len(),
                independent.triangles.len(),
                "first preview {first_quality:?}, now requested ({tolerance}, {angle})",
            );
            assert!((copy.bounds().min.x - independent.bounds().min.x - 40.0).abs() < 1e-6);
            assert!((copy.bounds().max.x - independent.bounds().max.x - 40.0).abs() < 1e-6);
        }
    }
}
