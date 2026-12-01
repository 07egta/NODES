use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, ExportProduct, StepHeader, StepImport, box_solid, measure, step_export_products,
    step_import,
};

fn load_pair(name: [&str; 2], designator: [&str; 2]) -> StepImport {
    let body = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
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
            name: "Frame".into(),
            bodies: vec![],
            children: vec![
                (1, placement(40.), "slot-001".into()),
                (1, placement(-10.), "slot-002".into()),
            ],
        },
        ExportProduct {
            name: "Shared part".into(),
            bodies: vec![ExportBody {
                name: "Part".into(),
                body: &body,
                color: None,
            }],
            children: vec![],
        },
    ];
    let step = step_export_products(&products, 0, &StepHeader::default()).unwrap();
    let mut rewritten = String::new();
    let mut seen = 0;
    for l in step.lines() {
        let changed = ["slot-001", "slot-002"]
            .into_iter()
            .enumerate()
            .find_map(|(i, id)| {
                let stem = format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE('{id}','{id}',");
                if !l.contains(&stem) {
                    return None;
                }
                let line = l.strip_suffix(",$);").unwrap().replacen(
                    &stem,
                    &format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE('{id}','{}',", name[i]),
                    1,
                );
                Some(format!("{line},{});", designator[i]))
            });
        if let Some(line) = changed {
            rewritten.push_str(&line);
            seen += 1;
        } else {
            rewritten.push_str(l);
        }
        rewritten.push('\n');
    }
    assert_eq!(seen, 2);
    let i = step_import(&rewritten).unwrap();
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    assert_eq!(i.bodies.len(), 2);
    for (b, x) in i.bodies.iter().zip([40., -10.]) {
        let m = measure(&b.body).unwrap();
        assert!(b.closed && b.file_faces == 6 && (m.volume - 30.0).abs() < 1e-9);
        assert!((m.bbox.min.x - x).abs() < 1e-9);
        assert_eq!(b.path, ["Frame", "Shared part"]);
    }
    i
}

#[test]
fn designators_distinguish_unnamed_instances_of_the_same_part() {
    let i = load_pair(["", " "], ["'Mount-East'", "'Mount-West'"]);
    assert_eq!(i.bodies[0].instance.as_deref(), Some("Mount-East"));
    assert_eq!(i.bodies[1].instance.as_deref(), Some("Mount-West"));
}

#[test]
fn designator_does_not_override_name_or_erase_id_when_absent() {
    let i = load_pair(["User-marked", ""], ["'Mount-East'", "$"]);
    assert_eq!(i.bodies[0].instance.as_deref(), Some("User-marked"));
    assert_eq!(i.bodies[1].instance.as_deref(), Some("slot-002"));
}
