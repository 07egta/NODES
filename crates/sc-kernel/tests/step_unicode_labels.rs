//! Part 21's X2 encodes one UCS code point per group, not UTF-16 surrogate pairs.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{ExportBody, ExportProduct, StepHeader, box_solid, measure, step_export_products, step_import};

#[test]
fn supplementary_step_names_use_standard_scalar_escapes_and_round_trip() {
    let b = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    let name = "円'𠮷\\治具🧩";
    let parent = "組立𠮷";
    let part = "部品🧩";
    let instance = "配置𠮷🧩";
    let translation = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [10., 20., 30., 1.]];
    let products = [
        ExportProduct { name: parent.into(), bodies: vec![], children: vec![(1, translation, instance.into())] },
        ExportProduct { name: part.into(), bodies: vec![ExportBody { name: name.into(), body: &b, color: None }], children: vec![] },
    ];
    let head = StepHeader { file_name: "模型𠮷.step".into(), description: "fixture 🧩".into(), ..StepHeader::default() };
    let text = step_export_products(&products, 0, &head).unwrap();
    assert!(text.is_ascii(), "ASCII-safe compatibility encoding");
    assert!(text.contains(r"\X4\00020BB7\X0\"), "U+20BB7 must use X4");
    assert!(text.contains(r"\X4\0001F9E9\X0\"), "U+1F9E9 must use X4");
    assert!(text.contains(r"\X2\5186\X0\"), "BMP code point keeps its X2 spelling");
    assert!(!text.contains(r"\X2\D842DFB7\X0\"));
    assert!(!text.contains(r"\X2\D83EDDE9\X0\"));
    let parsed = step_import(&text).unwrap();
    assert_eq!(parsed.bodies.len(), 1);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let imported = &parsed.bodies[0];
    assert_eq!(imported.name, name);
    assert_eq!(imported.path, [parent, part]);
    assert_eq!(imported.instance.as_deref(), Some(instance));
    let m = measure(&imported.body).unwrap();
    assert!(imported.closed);
    assert_eq!(imported.file_faces, 6);
    assert!((m.volume - 30.).abs() < 1e-9);
    assert!(m.bbox.min.dist(Vec3::new(10., 20., 30.)) < 1e-9);
    assert!(m.bbox.max.dist(Vec3::new(12., 23., 35.)) < 1e-9);
}
