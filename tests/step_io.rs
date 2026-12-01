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

/// Regression tests moved from step_occurrence_designators.rs.
mod step_occurrence_designators {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{
        ExportBody, ExportProduct, StepHeader, StepImport, box_solid, measure,
        step_export_products, step_import,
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
}
