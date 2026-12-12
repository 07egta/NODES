use nodes::{
    engine::Evaluator,
    kernel_bridge as kb,
    model::{Graph, NodeKind, Value},
    nurbs_nodes::write_step,
    persistence::{Project, load, save},
};
use solidcraft_kernel as sk;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        (0..64)
            .find_map(|_| {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let p = std::env::temp_dir().join(format!(
                    "nodes-step-open-roundtrip-{}-{tick}-{n}",
                    std::process::id()
                ));
                match fs::create_dir(&p) {
                    Ok(()) => Some(Self(p)),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(e) => panic!("{e}"),
                }
            })
            .unwrap()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_open_box(value: &kb::BrepValue) {
    assert!(!value.native_is_closed() && !value.is_closed() && !value.body().is_mesh());
    assert_eq!((value.face_count(), value.edge_count()), (5, 12));
    assert!(value.volume().is_none());
    let area = sk::measure(value.body()).unwrap().area;
    assert!((area - 500.).abs() < 1e-7, "Area {area}");
}

#[test]
fn app_writes_an_explicit_open_step_and_preserves_its_shape_on_reopen_and_bake() {
    let scratch = Scratch::new();
    let path = scratch.0.join("shape.step");
    fs::write(&path, b"prior data").unwrap();
    let mut g = Graph::default();
    let cube = g.add(NodeKind::ExactBox, [0.; 2]).unwrap();
    let sheet = g.add(NodeKind::ExactRemoveFace, [100., 0.]).unwrap();
    let writer = g.add(NodeKind::ExactStepExport, [200., 0.]).unwrap();
    let importer = g.add(NodeKind::ExactStepImport, [300., 0.]).unwrap();
    let n = g.node_mut(cube).unwrap();
    for s in n.kind.spec().inputs.iter().filter(|s| s.default.is_some()) {
        n.params.insert(s.key.into(), 10.);
    }
    g.connect(cube, sheet, NodeKind::ExactRemoveFace.spec().inputs[0].key)
        .unwrap();
    g.connect(sheet, writer, "breps").unwrap();
    g.node_mut(importer).unwrap().script = path.to_str().unwrap().to_owned();
    let mut eval = Evaluator::default();
    let v = eval.evaluate(&g, &|| false);
    let out = v.outputs[&sheet].as_ref().unwrap();
    let Value::Brep(body) = &out.branches[&vec![0]][0] else {
        panic!()
    };
    assert_open_box(body);
    assert!(write_step(&path, g.node(writer).unwrap(), &v).unwrap() > 0);
    let written = fs::read_to_string(&path).unwrap();
    assert!(
        written.contains("OPEN_SHELL(")
            && written.contains("SHELL_BASED_SURFACE_MODEL(")
            && written.contains("MANIFOLD_SURFACE_SHAPE_REPRESENTATION(")
    );
    assert!(!written.contains("CLOSED_SHELL(") && !written.contains("MANIFOLD_SOLID_BREP("));
    let imported = Evaluator::default().evaluate(&g, &|| false);
    let reader_tree = imported.outputs[&importer].as_ref().unwrap();
    let Value::Brep(reopened) = &reader_tree.branches[&vec![0]][0] else {
        panic!()
    };
    assert_open_box(reopened);
    g.bake_node(importer, reader_tree).unwrap();
    let project = Project::new("open sheet", g);
    let morph = scratch.0.join("after.morph");
    save(&morph, &project).unwrap();
    fs::remove_file(&path).unwrap();
    let project = load(&morph).unwrap();
    let reopened = Evaluator::default().evaluate(&project.graph, &|| false);
    let Value::Brep(frozen) = &reopened.outputs[&importer].as_ref().unwrap().branches[&vec![0]][0]
    else {
        panic!()
    };
    assert_open_box(frozen);
}

#[test]
fn open_and_closed_bodies_keep_distinct_representations_in_one_step_document() {
    let go = || false;
    let cube = kb::box_solid(10., 10., 10., &go).unwrap();
    let sheet = kb::BrepValue::new(sk::remove_faces(cube.body(), &[0]).unwrap(), &go).unwrap();
    let separated = kb::translate(&sheet, [50., 0., 0.], &go).unwrap();
    let bytes = kb::step_export(&[&cube, &separated], &go).unwrap();
    let parsed = kb::step_import_document(&bytes, &go).unwrap();
    assert!(parsed.warnings.is_empty());
    assert_eq!(parsed.bodies.len(), 2);
    assert_eq!(parsed.bodies.iter().filter(|v| v.closed).count(), 1);
    assert!(
        bytes.contains("ADVANCED_BREP_SHAPE_REPRESENTATION(")
            && bytes.contains("MANIFOLD_SURFACE_SHAPE_REPRESENTATION(")
    );
    let v = parsed.bodies.iter().find(|v| !v.closed).unwrap();
    assert!(sk::measure(&v.body).unwrap().bbox.min.x >= 39.);
    assert_open_box(&kb::BrepValue::new(v.body.clone(), &go).unwrap());
}

#[test]
fn oriented_open_sheet_preserves_face_orientation_and_refuses_malformed_wrapper() {
    let go = || false;
    let cube = kb::box_solid(10., 10., 10., &go).unwrap();
    let sheet = kb::BrepValue::new(sk::remove_faces(cube.body(), &[0]).unwrap(), &go).unwrap();
    let text = kb::step_export(&[&sheet], &go).unwrap();
    let shell = text
        .lines()
        .find_map(|l| l.split_once("=OPEN_SHELL(").map(|(id, _)| id))
        .unwrap();
    let model = text
        .lines()
        .find(|l| l.contains("=SHELL_BASED_SURFACE_MODEL("))
        .unwrap();
    let wrap = |field: &str, target: &str, flag: &str| {
        text.replacen(
            model,
            &format!(
                "{}\n#999999=ORIENTED_OPEN_SHELL('',{field},{target},{flag});",
                model.replace(shell, "#999999")
            ),
            1,
        )
    };
    let area_z = |v: &kb::BrepValue| {
        let m = v.preview();
        m.triangles
            .iter()
            .map(|&[a, b, c]| {
                let [p, q, r] = [a, b, c].map(|i| m.vertices[i as usize]);
                ((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])) * 0.5
            })
            .sum::<f64>()
    };
    for (flag, want) in [(".T.", 100.), (".F.", -100.)] {
        let vals = kb::step_import(&wrap("*", shell, flag), &go).unwrap();
        assert_eq!(vals.len(), 1);
        let v = &vals[0];
        assert!(!v.native_is_closed() && !v.is_closed() && v.volume().is_none());
        assert!((area_z(v) - want).abs() < 1e-7, "{flag}: {}", area_z(v));
        let re = kb::step_import(&kb::step_export(&[v], &go).unwrap(), &go).unwrap();
        assert!(
            (area_z(&re[0]) - want).abs() < 1e-7,
            "reopened {flag}: {}",
            area_z(&re[0])
        );
    }
    for bad in [
        wrap("*", shell, "$"),
        wrap("*", shell, ".U."),
        wrap("$", shell, ".T."),
        wrap("*", "#999999", ".T."),
        wrap("*", shell, ".T.").replace("=OPEN_SHELL(", "=CLOSED_SHELL("),
    ] {
        assert!(kb::step_import_document(&bad, &go).is_err());
    }
}
