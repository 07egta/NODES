use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, ExportProduct, StepHeader, box_solid, measure, step_export_products, step_import,
};

fn source() -> String {
    let solid = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    let transform = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [40., -3., 1., 1.],
    ];
    step_export_products(
        &[
            ExportProduct {
                name: "Parent".into(),
                bodies: vec![],
                children: vec![(1, transform, "placed".into())],
            },
            ExportProduct {
                name: "Part".into(),
                bodies: vec![ExportBody {
                    name: "Test".into(),
                    body: &solid,
                    color: None,
                }],
                children: vec![],
            },
        ],
        0,
        &StepHeader::default(),
    )
    .unwrap()
}

fn placement(source: &str, axis: &str, hint: &str) -> String {
    let (_, transform) = source
        .lines()
        .find(|l| l.contains("=ITEM_DEFINED_TRANSFORMATION("))
        .unwrap()
        .split_once('(')
        .unwrap();
    let target = transform
        .strip_suffix(");")
        .unwrap()
        .rsplit(',')
        .next()
        .unwrap();
    let def = source
        .lines()
        .find(|l| l.starts_with(&format!("{target}=AXIS2_PLACEMENT_3D")))
        .unwrap();
    let location = def.split(',').nth(1).unwrap();
    let definitions = format!(
        "#9001=DIRECTION('',({axis}));\n#9002=DIRECTION('',(1.,0.,0.));\n#9003=DIRECTION('',(0.,1.,0.));\n{target}=AXIS2_PLACEMENT_3D('',{location},#9001,{hint});"
    );
    source.replace(def, &definitions)
}

#[test]
fn omitted_placement_reference_matches_the_standard_world_axis_projection() {
    let text = source();
    for (axis, reference, expected_x) in [
        (
            "10.,1.,2.",
            "#9002",
            Vec3::new(5., -10., -20.) / 525.0_f64.sqrt(),
        ),
        ("1.,0.,0.", "#9003", Vec3::Y),
        ("-1.,0.,0.", "#9003", Vec3::Y),
        ("0.,0.,1.", "#9002", Vec3::X),
    ] {
        let explicit = step_import(&placement(&text, axis, reference)).unwrap();
        let omitted = step_import(&placement(&text, axis, "$")).unwrap();
        for doc in [&explicit, &omitted] {
            let [b] = doc.bodies.as_slice() else {
                panic!("{:?}", doc.warnings)
            };
            assert!(doc.warnings.is_empty() && b.closed && b.file_faces == 6);
            assert!((measure(&b.body).unwrap().volume - 30.0).abs() < 1e-9);
            let x = doc.tree[0].children[0].transform[0];
            assert!(
                Vec3::new(x[0], x[1], x[2]).dist(expected_x) < 1e-14,
                "{axis}: {x:?}"
            );
        }
        let a = measure(&explicit.bodies[0].body).unwrap().bbox;
        let b = measure(&omitted.bodies[0].body).unwrap().bbox;
        assert!(a.min.dist(b.min) < 1e-12 && a.max.dist(b.max) < 1e-12);
    }
}
