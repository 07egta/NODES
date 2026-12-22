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
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = format!(
        "{sequence}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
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

fn two_cylinders_for_preview() -> String {
    let cylinder = solidcraft_kernel::cylinder(
        solidcraft_geom::Vec3::ZERO,
        solidcraft_geom::Vec3::new(0., 0., 1.),
        10.,
        20.,
    )
    .unwrap();
    let at = |x| {
        [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [x, 0., 0., 1.],
        ]
    };
    solidcraft_kernel::step_export_products(
        &[
            solidcraft_kernel::ExportProduct {
                name: "Frame".into(),
                bodies: Vec::new(),
                children: vec![(1, at(0.), "First".into()), (1, at(40.), "Second".into())],
            },
            solidcraft_kernel::ExportProduct {
                name: "Post".into(),
                bodies: vec![solidcraft_kernel::ExportBody {
                    name: "Post".into(),
                    body: &cylinder,
                    color: None,
                }],
                children: Vec::new(),
            },
        ],
        0,
        &solidcraft_kernel::StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn repeated_step_part_reference_previews_follow_each_quality_request() {
    let source = two_cylinders_for_preview();
    let coarse = (1.0, 0.6);
    let tighter_distance = (0.02, 0.6);
    let tighter_angle = (1.0, 0.1);
    for first_quality in [coarse, tighter_angle] {
        let file = solidcraft_kernel::step_import(&source).unwrap();
        assert!(file.warnings.is_empty(), "{:?}", file.warnings);
        assert_eq!(file.bodies.len(), 2);
        let first = &file.bodies[0].body;
        let second = &file.bodies[1].body;
        let (shared, _) = first.display_share().unwrap();
        let (other, _) = second.display_share().unwrap();
        assert_eq!(
            shared.id(),
            other.id(),
            "both instances must share their preview"
        );
        let cached = first
            .reference_display_mesh_angular(first_quality.0, first_quality.1)
            .unwrap();
        let same = second
            .reference_display_mesh_angular(first_quality.0, first_quality.1)
            .unwrap();
        assert_eq!(cached.triangles, same.triangles);
        for (tolerance, angle) in [coarse, tighter_distance, tighter_angle, first_quality] {
            let independent = shared
                .original()
                .reference_display_mesh_angular(tolerance, angle)
                .unwrap();
            let copy = second
                .reference_display_mesh_angular(tolerance, angle)
                .unwrap();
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

#[test]
fn step_cartesian_operator_projects_direction_ratios_without_shear() {
    const OLD: &str = "#129=AXIS2_PLACEMENT_3D('',#128,#11,#12);";
    let mapped = MAPPED_OCCURRENCES.replace("(#13,#129,#131,#132,#133)", "(#13,#132)");
    assert!(mapped.contains(OLD));
    let mapped = mapped.replace(
        OLD,
        concat!(
            "#20128=DIRECTION('',(1.0,0.0,1.0));\n",
            "#129=CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',#20128,$,#128,1.0,$);",
        ),
    );
    let document = step_import_document(&mapped, &|| false).unwrap();
    assert!(document.warnings.is_empty(), "{:?}", document.warnings);
    assert_eq!(document.bodies.len(), 1);
    assert!(document.bodies[0].closed);
    assert_eq!(document.bodies[0].file_faces, 6);

    let bodies = step_import(&mapped, &|| false).unwrap();
    let [body] = bodies.as_slice() else {
        panic!("expected one mapped body");
    };
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for vertex in &body.preview().vertices {
        for axis in 0..3 {
            low[axis] = low[axis].min(vertex[axis]);
            high[axis] = high[axis].max(vertex[axis]);
        }
    }
    assert_eq!((low, high), ([20., -10., 0.], [30., 10., 5.]));
    let exact = solidcraft_kernel::step_import(&mapped).unwrap();
    let [body] = exact.bodies.as_slice() else {
        panic!("expected one native solid");
    };
    let volume = solidcraft_kernel::measure(&body.body).unwrap().volume;
    assert!((volume - 1000.).abs() < 1e-6, "got {volume} mm³");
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

// STEP faceted polygon loop regressions (PR 459)
mod step_faceted_loops_regressions {
    use nodes::kernel_bridge::step_import_document;
    use solidcraft_kernel::measure;

    const BOX: &str = include_str!("fixtures/step/faceted-polygon-box.step");

    #[test]
    fn planar_polygon_faces_stay_closed_with_either_bound_orientation() {
        let reversed = BOX
            .replace(
                "#23=POLY_LOOP('',(#14,#15,#16,#17));",
                "#23=POLY_LOOP('',(#17,#16,#15,#14));",
            )
            .replace(
                "#24=FACE_OUTER_BOUND('',#23,.T.);",
                "#24=FACE_OUTER_BOUND('',#23,.F.);",
            );
        assert_ne!(BOX, reversed);
        for text in [BOX, &reversed] {
            let imported = step_import_document(text, &|| false).unwrap();
            assert!(imported.warnings.is_empty());
            let [body] = imported.bodies.as_slice() else {
                panic!("expected one body");
            };
            assert!(body.closed);
            assert_eq!(body.file_faces, 6);
            assert_eq!(body.body.shell_count(), 1);
            let volume = measure(&body.body).unwrap().volume;
            assert!((volume - 30.).abs() < 1e-6, "got {volume} mm³");
        }
    }

    #[test]
    fn real_winding_error_is_not_healed_by_edge_reuse() {
        let invalid = BOX.replace(
            "#23=POLY_LOOP('',(#14,#15,#16,#17));",
            "#23=POLY_LOOP('',(#17,#16,#15,#14));",
        );
        assert_ne!(BOX, invalid);
        assert!(step_import_document(&invalid, &|| false).is_err());
    }
}

// Regression: STEP export writes supplementary Unicode names as code-point escapes.
mod step_unicode_labels {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{
        ExportBody, ExportProduct, StepHeader, box_solid, measure, step_export_products,
        step_import,
    };

    #[test]
    fn supplementary_step_names_use_standard_scalar_escapes_and_round_trip() {
        let b = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
        let name = "円'𠮷\\治具🧩";
        let parent = "組立𠮷";
        let part = "部品🧩";
        let instance = "配置𠮷🧩";
        let translation = [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [10., 20., 30., 1.],
        ];
        let products = [
            ExportProduct {
                name: parent.into(),
                bodies: vec![],
                children: vec![(1, translation, instance.into())],
            },
            ExportProduct {
                name: part.into(),
                bodies: vec![ExportBody {
                    name: name.into(),
                    body: &b,
                    color: None,
                }],
                children: vec![],
            },
        ];
        let head = StepHeader {
            file_name: "模型𠮷.step".into(),
            description: "fixture 🧩".into(),
            ..StepHeader::default()
        };
        let text = step_export_products(&products, 0, &head).unwrap();
        assert!(text.is_ascii(), "ASCII-safe compatibility encoding");
        assert!(text.contains(r"\X4\00020BB7\X0\"), "U+20BB7 must use X4");
        assert!(text.contains(r"\X4\0001F9E9\X0\"), "U+1F9E9 must use X4");
        assert!(
            text.contains(r"\X2\5186\X0\"),
            "BMP code point keeps its X2 spelling"
        );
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
}
