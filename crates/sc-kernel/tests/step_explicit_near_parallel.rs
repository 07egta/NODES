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

fn install_reference(source: &str, ref_ratios: &str) -> String {
    let record = source
        .lines()
        .find(|l| l.contains("=ITEM_DEFINED_TRANSFORMATION("))
        .unwrap();
    let target = record
        .strip_suffix(");")
        .unwrap()
        .rsplit(',')
        .next()
        .unwrap();
    let def = source
        .lines()
        .find(|l| l.starts_with(&format!("{target}=AXIS2_PLACEMENT_3D")))
        .unwrap();
    let (fields, _) = def.strip_suffix(");").unwrap().rsplit_once(',').unwrap();
    source.replace(
        def,
        &format!("#9001=DIRECTION('',({ref_ratios}));\n{fields},#9001);"),
    )
}

#[test]
fn nonparallel_placement_reference_is_not_replaced_by_arbitrary_fallback() {
    let text = source();
    let explicit = step_import(&install_reference(&text, "0.,1.,0.")).unwrap();
    let v = measure(&explicit.bodies[0].body).unwrap();
    for reference in ["0.,1.E-12,1.", "0.,1.E-12,-1.", "0.,1.E-200,1."] {
        let doc = step_import(&install_reference(&text, reference)).unwrap();
        let [body] = doc.bodies.as_slice() else {
            panic!("{reference}: {:?}", doc.warnings)
        };
        assert!(doc.warnings.is_empty() && body.closed && body.file_faces == 6);
        let m = measure(&body.body).unwrap();
        let x = doc.tree[0].children[0].transform[0];
        assert!(
            Vec3::new(x[0], x[1], x[2]).dist(Vec3::Y) < 1e-12,
            "{reference}: {x:?}"
        );
        assert!(m.bbox.min.dist(v.bbox.min) < 1e-12 && m.bbox.max.dist(v.bbox.max) < 1e-12);
        assert!((m.volume - 30.0).abs() < 1e-9);
    }
}

#[test]
fn exactly_parallel_placement_reports_an_error_instead_of_silently_choosing_an_axis() {
    let text = source();
    let doc = step_import(&install_reference(&text, "0.,0.,1.")).unwrap();
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("parallel placement axis")),
        "{:?}",
        doc.warnings
    );
}
