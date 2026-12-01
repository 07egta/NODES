use nodes::engine::Evaluator;
use nodes::kernel_bridge::{step_import, step_import_document};
use nodes::model::{Graph, NodeKind, Value};
use nodes::nurbs_nodes::write_step;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirectory(PathBuf);

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn step_graph_evaluation_leaves_legacy_destination_untouched() {
    let sequence = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = TempDirectory(
        std::env::temp_dir().join(format!("nodes-step-{}-{sequence}", std::process::id())),
    );
    fs::create_dir(&directory.0).unwrap();
    let destination = directory.0.join("box.STP");

    let mut graph = Graph::default();
    let shape = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
    let export = graph.add(NodeKind::ExactStepExport, [0., 0.]).unwrap();
    let import = graph.add(NodeKind::ExactStepImport, [0., 0.]).unwrap();
    graph.connect(shape, export, "breps").unwrap();
    graph.node_mut(export).unwrap().script = destination.to_str().unwrap().to_owned();

    let mut evaluator = Evaluator::default();
    let evaluation = evaluator.evaluate(&graph, &|| false);
    assert!(!destination.exists());
    assert!(evaluation.outputs[&import].is_err());
    let export_tree = evaluation.outputs[&export].as_ref().unwrap();
    let Value::Number(evaluated_bytes) = export_tree.branches[&vec![0]][0] else {
        panic!("expected STEP byte count");
    };
    assert!(evaluated_bytes > 0.);

    fs::write(&destination, "existing file").unwrap();
    let evaluation = evaluator.evaluate(&graph, &|| false);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "existing file");
    let bytes = write_step(&destination, graph.node(export).unwrap(), &evaluation).unwrap();
    assert_eq!(bytes as f64, evaluated_bytes);
    assert_eq!(fs::metadata(&destination).unwrap().len(), bytes as u64);

    graph.node_mut(import).unwrap().script = destination.to_str().unwrap().to_owned();
    let evaluation = evaluator.evaluate(&graph, &|| false);
    let imported = evaluation.outputs[&import].as_ref().unwrap();
    assert!(matches!(&imported.branches[&vec![0]][..], [Value::Brep(_)]));

    fs::write(&destination, "invalid STEP file").unwrap();
    let evaluation = evaluator.evaluate(&graph, &|| false);
    assert!(evaluation.outputs[&import].is_err());
    assert_eq!(
        fs::read_to_string(&destination).unwrap(),
        "invalid STEP file"
    );
}

// STEP MAPPED_ITEM placements: both placements of one solid survive.
const MAPPED_OCCURRENCES: &str = include_str!("fixtures/step/mapped-occurrences.step");

fn assert_same_mapped_geometry(text: &str) {
    let doc = step_import_document(text, &|| false).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(doc.tree.len(), 1);
    assert_eq!(doc.tree[0].bodies, [0, 1]);
    assert_eq!(doc.bodies.len(), 2);
    assert!(doc.bodies.iter().all(|b| b.closed && b.file_faces == 6));
    assert_eq!(doc.bodies[0].source_item, doc.bodies[1].source_item);

    let bodies = step_import(text, &|| false).unwrap();
    assert_eq!(bodies.len(), 2);
    for (b, want) in bodies.iter().zip([[20., 30.], [55., 65.]]) {
        let xs = b.preview().vertices.iter().map(|p| p[0]);
        let limits = xs.fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], x| {
            [lo.min(x), hi.max(x)]
        });
        assert_eq!(limits, want);
    }
}

#[test]
fn step_retains_both_placements_of_one_mapped_solid() {
    assert_same_mapped_geometry(MAPPED_OCCURRENCES);
}

#[test]
fn step_suppresses_linked_aliases_without_suppressing_mapped_occurrences() {
    const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;";
    const ALIASES: &str = "#20135=SHAPE_REPRESENTATION('Linked parent',(#132),#9);
#20136=SHAPE_REPRESENTATION_RELATIONSHIP('','',#18,#20135);
#20137=SHAPE_REPRESENTATION('Linked source',(#124),#9);
#20138=SHAPE_REPRESENTATION_RELATIONSHIP('','',#125,#20137);";
    // Windows checkouts may use CRLF; the fixture text must match LF line endings.
    let mapped = MAPPED_OCCURRENCES.replace("\r\n", "\n");
    assert!(mapped.contains(TAIL));
    assert_same_mapped_geometry(&mapped.replace(TAIL, &format!("{ALIASES}\n{TAIL}")));
}

/// Regression tests moved from step_optional_metadata.rs.
mod step_optional_metadata {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{box_solid, measure, step_export, step_import};

    fn control() -> (String, String) {
        let body = box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).unwrap();
        let doc = step_export(&[&body], "box")
            .unwrap()
            .replacen("'2;1'", "'4;1'", 1);
        let (handle, _) = doc
            .lines()
            .find_map(|l| l.split_once("=MANIFOLD_SOLID_BREP"))
            .unwrap();
        (doc.clone(), handle.into())
    }

    #[test]
    fn optional_metadata_comments_and_literals_do_not_end_the_section() {
        let (doc, handle) = control();
        for (keyword, entries) in [
        ("ANCHOR", format!("<body>={handle};\n")),
        ("ANCHOR", format!("/* This section's final ENDSEC; closes the anchor table. */\n<body>={handle};\n")),
        ("ANCHOR", format!("<body>={handle};\n<note>='An editor''s normal ENDSEC; annotation.';\n")),
        ("ANCHOR", format!("\\N\\<body>={handle};\\F\\")),
        ("REFERENCE", "/* Section documentation: ENDSEC; follows the references. */\n#99999=<notes.stp#note>;\n".into()),
    ] {
        let step = doc.replacen("\nDATA;\n", &format!("\n{keyword};\n{entries}ENDSEC;\nDATA;\n"), 1);
        assert_ne!(step, doc);
        let i = step_import(&step).unwrap_or_else(|e| panic!("{keyword}: {e}"));
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let [body] = i.bodies.as_slice() else { panic!("one geometry body expected") };
        assert!(body.closed && body.file_faces == 6);
        assert!((measure(&body.body).unwrap().volume - 6000.0).abs() < 1e-7);
    }
    }

    #[test]
    fn a_missing_optional_separator_does_not_hide_data() {
        let (doc, handle) = control();
        let step = doc.replacen(
            "\nDATA;\n",
            &format!("\nANCHOR;\n<body>={handle};\nDATA;\n"),
            1,
        );
        assert!(step_import(&step).is_err());
    }
}
