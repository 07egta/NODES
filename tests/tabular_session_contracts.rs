//! Interchange and session contracts, independent of pending display/Dam PRs.
use nodes::data_session::{MAX_RECORDS, Recorder, ReleaseClock, ReleaseMode};
use nodes::engine::{Evaluation, Evaluator, Outputs};
use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
use nodes::persistence::Project;
use nodes::tabular::{self, Cell, Format, MAX_CELL_BYTES, MAX_TABLE_BYTES, Sheet, Workbook};
use std::collections::BTreeMap;

fn text(s: &str) -> Cell {
    Cell::Text(s.into())
}

fn num(s: &str) -> Cell {
    Cell::Number(s.into())
}

#[test]
fn japanese_csv_tsv_and_typed_json_preserve_missing_and_quoted_text() {
    let csv = "\u{feff}名前,数量,,\"\"\r\n\"佐賀,東京\",-0,\"001\",\"二行\n目\"\r\n";
    let book = Format::Csv.decode(csv.as_bytes()).unwrap();
    assert_eq!(
        book.sheets[0].rows,
        [
            vec![text("名前"), text("数量"), Cell::Missing, text("")],
            vec![text("佐賀,東京"), num("-0"), text("001"), text("二行\n目")],
        ]
    );
    for format in [Format::Csv, Format::Tsv, Format::Json, Format::Xlsx] {
        let bytes = format.encode(&book).unwrap();
        assert_eq!(format.decode(&bytes).unwrap(), book, "{format:?}");
        assert_eq!(format.encode(&book).unwrap(), bytes);
    }
    assert!(book.project_numbers(false).is_err());
    let projected = book.project_numbers(true).unwrap();
    assert_eq!(projected.missing, 1);
    assert_eq!(projected.skipped.len(), 6);
    assert!(projected.tree.branches[&vec![0, 0, 2]].is_empty());
    assert_eq!(
        projected.tree.branches[&vec![0, 1, 1]][0]
            .number()
            .unwrap()
            .to_bits(),
        (-0.0f64).to_bits()
    );
    assert!(projected.tree.branches[&vec![0, 1, 2]].is_empty());
}

#[test]
fn malformed_and_large_delimited_input_is_rejected() {
    for input in [b"\"abc".as_slice(), b"x\"y", b"\"x\"oops", &[0xff], b"a\0b"] {
        assert!(Format::Csv.decode(input).is_err());
    }
    assert!(Format::Csv.decode(&vec![b'a'; MAX_CELL_BYTES + 1]).is_err());
    assert!(Format::Csv.decode(&vec![b','; MAX_ITEMS]).is_err());
    assert!(
        Format::Json
            .decode(&vec![b' '; MAX_TABLE_BYTES + 1])
            .is_err()
    );
    let huge = Format::Csv.decode(b"9007199254740993\n").unwrap();
    assert_eq!(huge.sheets[0].rows[0][0], num("9007199254740993"));
    assert!(huge.project_numbers(true).is_err());
    let underflow = Format::Csv.decode(b"1e-999\n").unwrap();
    assert!(underflow.project_numbers(false).is_err());
    let formula = Format::Csv.decode(b"\"=1+1\"\n").unwrap();
    assert!(Format::Csv.encode(&formula).is_err());
    assert_eq!(
        Format::Json
            .decode(&Format::Json.encode(&formula).unwrap())
            .unwrap(),
        formula
    );
    assert_eq!(
        Format::Xlsx
            .decode(&Format::Xlsx.encode(&formula).unwrap())
            .unwrap(),
        formula
    );
}

#[test]
fn multiple_sheets_and_sparse_cells_roundtrip_xlsx() {
    let book = Workbook {
        version: 1,
        sheets: vec![
            Sheet {
                name: "設計".into(),
                rows: vec![
                    vec![
                        num("3.141592653589793"),
                        Cell::Missing,
                        text("東京 & <佐賀>"),
                    ],
                    vec![],
                    vec![Cell::Boolean(true), Cell::Error("#DIV/0!".into()), text("")],
                ],
            },
            Sheet {
                name: "寸法".into(),
                rows: vec![vec![num("0.125"), Cell::Missing]],
            },
        ],
    };
    let bytes = Format::Xlsx.encode(&book).unwrap();
    assert_eq!(Format::Xlsx.decode(&bytes).unwrap(), book);
    assert!(Format::Csv.encode(&book).is_err());
    assert_eq!(
        Format::Json
            .decode(&Format::Json.encode(&book).unwrap())
            .unwrap(),
        book
    );
}

const SS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn workbook_fixture(target: &str, sheet_data: &str, extra_rel: &str) -> Vec<u8> {
    let book = format!(
        "<workbook xmlns=\"{SS}\" xmlns:r=\"{REL}\"><sheets><sheet name=\"測定\" sheetId=\"1\" r:id=\"sheet\"/></sheets></workbook>"
    );
    let rels = format!(
        "<Relationships xmlns=\"{PKG}\"><Relationship Id=\"sheet\" Type=\"{REL}/worksheet\" Target=\"{target}\"/><Relationship Id=\"strings\" Type=\"{REL}/sharedStrings\" Target=\"sharedStrings.xml\"/>{extra_rel}</Relationships>"
    );
    let strings = format!("<sst xmlns=\"{SS}\"><si><t>日本語</t></si></sst>");
    let sheet =
        format!("<worksheet xmlns=\"{SS}\"><sheetData>{sheet_data}</sheetData></worksheet>");
    nodes::stl_export::zip_stored(&[
        ("xl/workbook.xml", book.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/sharedStrings.xml", strings.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ])
    .unwrap()
}

#[test]
fn xlsx_formula_and_cache_are_inert_and_distinct() {
    let fixture = workbook_fixture(
        "worksheets/sheet1.xml",
        r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1"><f>1+2</f><v>3</v></c><c r="D1" t="e"><f>1/0</f><v>#DIV/0!</v></c><c r="E1"><f>1+1</f><v/></c></row>"#,
        "",
    );
    let book = Format::Xlsx.decode(&fixture).unwrap();
    assert_eq!(
        book.sheets[0].rows[0],
        [
            text("日本語"),
            Cell::Missing,
            Cell::Formula {
                expression: "1+2".into(),
                cached: Some(Box::new(num("3"))),
            },
            Cell::Formula {
                expression: "1/0".into(),
                cached: Some(Box::new(Cell::Error("#DIV/0!".into()))),
            },
            Cell::Formula {
                expression: "1+1".into(),
                cached: None,
            },
        ]
    );
    assert!(Format::Xlsx.encode(&book).is_err());
    assert!(Format::Csv.encode(&book).is_err());
    assert!(book.project_numbers(false).is_err());
    let projected = book.project_numbers(true).unwrap();
    assert_eq!(projected.skipped.len(), 4);
    assert_eq!(
        Format::Json
            .decode(&Format::Json.encode(&book).unwrap())
            .unwrap(),
        book
    );
}

#[test]
fn xlsx_rejects_traversal_external_links_sparse_bombs_and_broken_zip() {
    assert!(
        Format::Xlsx
            .decode(&workbook_fixture("../sheet.xml", "", ""))
            .is_err()
    );
    let external = format!(
        "<Relationship Id=\"external\" Type=\"{REL}/worksheet\" Target=\"https://invalid.example/sheet\" TargetMode=\"External\"/>"
    );
    assert!(
        Format::Xlsx
            .decode(&workbook_fixture("worksheets/sheet1.xml", "", &external))
            .is_err()
    );
    let sparse = r#"<row r="16384"><c r="A16384"><v>1</v></c></row>"#;
    assert!(
        Format::Xlsx
            .decode(&workbook_fixture("worksheets/sheet1.xml", sparse, ""))
            .is_err()
    );
    assert!(Format::Xlsx.decode(b"not a ZIP").is_err());
}

#[test]
fn fixed_import_reuses_native_graph_codec_and_numeric_tree_json() {
    let book = Format::Csv.decode(b"2,,4\n-0,5\n").unwrap();
    let mut graph = Graph::default();
    let (id, projected) = book.import_fixed(&mut graph, [0., 0.], false).unwrap();
    let encoded = serde_json::to_vec(&Project::new("table", graph)).unwrap();
    let loaded: Project = serde_json::from_slice(&encoded).unwrap();
    loaded.validate().unwrap();
    let evaluated = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let tree = evaluated.outputs[&id].as_ref().unwrap();
    assert_eq!(tree, &projected.tree);
    assert_eq!(
        tree.branches[&vec![0, 1, 0]][0].number().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );

    let exact = Tree {
        branches: BTreeMap::from([
            (
                vec![0, 9],
                vec![
                    Value::Number(-0.),
                    Value::Number(f64::MAX),
                    Value::Number(f64::from_bits(1)),
                ],
            ),
            (vec![7], vec![]),
        ]),
    };
    let bytes = tabular::encode_tree_json(&exact).unwrap();
    let restored = tabular::decode_tree_json(&bytes).unwrap();
    assert_eq!(tabular::encode_tree_json(&restored).unwrap(), bytes);
    assert_eq!(
        restored.branches[&vec![0, 9]][0]
            .number()
            .unwrap()
            .to_bits(),
        (-0.0f64).to_bits()
    );
    assert!(
        tabular::decode_tree_json(
            br#"{"version":1,"branches":[{"path":[0],"numbers":[]},{"path":[0],"numbers":[]}]}"#
        )
        .is_err()
    );
    assert!(tabular::encode_tree_json(&Tree::single(Value::Point([0.; 3]))).is_err());
    let bad = Format::Csv.decode("日本語\n".as_bytes()).unwrap();
    let mut graph = loaded.graph;
    let before = graph.clone();
    assert!(bad.import_fixed(&mut graph, [0., 0.], false).is_err());
    assert_eq!(graph, before);
}

fn output(id: NodeId, tree: Tree) -> Evaluation {
    Evaluation {
        outputs: Outputs::from([(id, Ok(tree))]),
        ..Evaluation::default()
    }
}

#[test]
fn adopted_recorder_change_only_eviction_reset_and_topology() {
    let mut recorder = Recorder::new(2).unwrap();
    let first = Tree {
        branches: BTreeMap::from([(vec![0, 2], vec![Value::Number(0.)]), (vec![9], vec![])]),
    };
    let mut second = first.clone();
    second.branches.get_mut(&vec![0, 2]).unwrap()[0] = Value::Number(-0.);
    assert!(recorder.observe(1, &output(7, first.clone()), 7).unwrap());
    assert!(!recorder.observe(2, &output(7, first), 7).unwrap());
    assert!(recorder.observe(3, &output(7, second.clone()), 7).unwrap());
    assert!(!recorder.observe(2, &output(7, second.clone()), 7).unwrap());
    let mut cancelled = output(7, Tree::single(Value::Number(99.)));
    cancelled.cancelled = true;
    assert!(!recorder.observe(4, &cancelled, 7).unwrap());
    assert!(recorder.observe(4, &output(7, Tree::default()), 7).unwrap());
    let snapshot = recorder.snapshot().unwrap();
    assert_eq!(
        snapshot.branches[&vec![0, 0, 2]][0]
            .number()
            .unwrap()
            .to_bits(),
        (-0.0f64).to_bits()
    );
    assert!(snapshot.branches[&vec![0, 9]].is_empty());
    assert!(snapshot.branches[&vec![1]].is_empty());
    let mut graph = Graph::default();
    let fixed = recorder.publish_fixed(&mut graph, [0., 0.]).unwrap();
    assert_eq!(
        Evaluator::default().evaluate(&graph, &|| false).outputs[&fixed]
            .as_ref()
            .unwrap(),
        &snapshot
    );
    recorder.reset();
    assert!(recorder.is_empty());
    assert!(Recorder::new(MAX_RECORDS + 1).is_err());
}

#[test]
fn record_capacity_counts_all_items_and_rejects_deep_paths() {
    let mut recorder = Recorder::new(MAX_RECORDS).unwrap();
    for serial in 1..=2 {
        let tree = Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Number(serial as f64); MAX_ITEMS])]),
        };
        assert!(recorder.observe(serial, &output(0, tree), 0).unwrap());
    }
    assert_eq!(recorder.len(), 1);
    let before = recorder.snapshot().unwrap();
    let deep = Tree {
        branches: BTreeMap::from([(vec![0; 32], vec![Value::Number(1.)])]),
    };
    assert!(recorder.observe(3, &output(0, deep), 0).is_err());
    assert_eq!(recorder.snapshot().unwrap(), before);
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn recorded(evaluation: &Evaluation, id: NodeId) -> Vec<f64> {
    evaluation.outputs[&id]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .map(|value| value.number().unwrap())
        .collect()
}

#[test]
fn graph_recorder_records_changes_not_cache_hits_and_rolls_back_abandoned_evaluations() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let recorder = graph.add(NodeKind::DataRecorder, [0., 0.]).unwrap();
    graph.connect(source, recorder, "data").unwrap();
    set(&mut graph, recorder, "capacity", 2.);
    set(&mut graph, source, "value", 1.);
    let mut evaluator = Evaluator::default();
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [1.]
    );
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [1.]
    );
    set(&mut graph, source, "value", 2.);
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [1., 2.]
    );
    let checkpoint = evaluator.recorder_checkpoint();
    set(&mut graph, source, "value", 3.);
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [2., 3.]
    );
    evaluator.restore_recorders(checkpoint);
    set(&mut graph, source, "value", 4.);
    assert!(evaluator.evaluate(&graph, &|| true).cancelled);
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [2., 4.]
    );
    set(&mut graph, recorder, "reset", 1.);
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [4.]
    );
    set(&mut graph, source, "value", 5.);
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [4., 5.]
    );
    evaluator.reset_recorders();
    assert_eq!(
        recorded(&evaluator.evaluate(&graph, &|| false), recorder),
        [5.]
    );
}

#[test]
fn manual_automatic_release_clock_has_exact_boundaries_and_no_wall_clock() {
    let manual = ReleaseMode::Manual;
    let auto = ReleaseMode::Automatic { interval_ms: 100 };
    let initial = ReleaseClock::default();
    let (state, release) = initial.plan(manual, 0, 0).unwrap();
    assert!(!release);
    let (state, release) = state.plan(manual, 50, 1).unwrap();
    assert!(release);
    let (state, release) = state.plan(manual, 1000, 1).unwrap();
    assert!(!release);
    let (state, release) = state.plan(auto, 1000, 1).unwrap();
    assert!(release);
    let (waiting, release) = state.plan(auto, 1099, 1).unwrap();
    assert!(!release);
    let due = waiting.plan(auto, 1100, 1).unwrap();
    assert!(due.1);
    // A cancelled release leaves the old state unchanged.
    assert_eq!(waiting.plan(auto, 1100, 1).unwrap(), due);
    let (state, release) = due.0.plan(auto, 1101, 1).unwrap();
    assert!(!release);
    assert!(state.plan(auto, 1102, 2).unwrap().1);
    assert!(state.plan(auto, 1000, 1).is_err());
    assert!(
        state
            .plan(ReleaseMode::Automatic { interval_ms: 0 }, 1102, 1)
            .is_err()
    );
}

#[test]
fn color_reference_uses_existing_linear_light_and_oklab_utilities() {
    let black = [0.; 3];
    let white = [1.; 3];
    let midpoint = nodes::visual_color::mix_linear(black, white, 0.5);
    for channel in midpoint {
        assert!((channel - 0.735_356_983).abs() < 1e-8);
        assert_eq!((channel * 255.).round() as u8, 188);
    }
    let midpoint = nodes::visual_color::mix_oklab(black, white, 0.5);
    assert!(midpoint.iter().all(|v| (0.38..0.40).contains(v)));
}
