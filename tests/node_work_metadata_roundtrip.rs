//! Mixed node-work metadata and evaluation roundtrip, independent of GUI and codec changes.
//! V1 and explicitly tagged V2 are separate contracts; V2 is not the normal desktop save.
use nodes::annotations::{Group, Note};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::{self, Project};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const WIDTH: NodeId = 20;
const OFFSET: NodeId = 21;
const POINT: NodeId = 22;
const SUM: NodeId = 23;
const POINT_RELAY: NodeId = 24;
const MUTED: NodeId = 25;
const NUMBER_RELAY: NodeId = 26;
const FIXED: NodeId = 27;
const TREE_RELAY: NodeId = 28;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-work-metadata-{}-{sequence}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create isolated fixture directory: {err}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixed_tree() -> Tree {
    Tree {
        branches: [
            (vec![2, 1], vec![Value::Number(5.), Value::Number(-2.)]),
            (vec![4], vec![]),
            (vec![9, 2], vec![Value::Number(7.)]),
        ]
        .into(),
    }
}

fn fixture() -> Project {
    let mut graph = Graph {
        next_id: WIDTH,
        ..Graph::default()
    };
    for (id, kind, name, position) in [
        (WIDTH, NodeKind::Number, "幅", [-210.5, 32.25]),
        (OFFSET, NodeKind::Number, "加算量", [-210.5, 170.]),
        (POINT, NodeKind::Point, "基準点", [22.75, -15.5]),
        (SUM, NodeKind::Add, "合計", [360., 171.25]),
        (POINT_RELAY, NodeKind::Reroute, "点の中継", [360., -90.]),
        (MUTED, NodeKind::Number, "停止中", [-60., 560.]),
        (NUMBER_RELAY, NodeKind::Reroute, "数値の中継", [610., 40.]),
        (FIXED, NodeKind::Number, "固定データ", [-30., 760.]),
        (TREE_RELAY, NodeKind::Reroute, "固定値の中継", [620., 760.]),
    ] {
        assert_eq!(graph.add(kind, position).unwrap(), id);
        graph.node_mut(id).unwrap().name = name.into();
    }
    for (id, key, value) in [
        (WIDTH, "value", 12.5),
        (OFFSET, "value", 3.25),
        (POINT, "x", 91.),
        (POINT, "y", -7.5),
        (POINT, "z", 2.25),
        (SUM, "b", 4.5),
        (MUTED, "value", -0.0),
    ] {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    graph.node_mut(POINT).unwrap().preview = false;
    graph.node_mut(MUTED).unwrap().off = true;
    graph.bake_node(FIXED, &fixed_tree()).unwrap();
    for (from, to, input) in [
        (WIDTH, POINT, "x"),
        (OFFSET, SUM, "a"),
        (POINT, POINT_RELAY, "value"),
        (OFFSET, NUMBER_RELAY, "value"),
        (FIXED, TREE_RELAY, "value"),
    ] {
        graph.connect(from, to, input).unwrap();
    }
    graph.groups = vec![
        Group {
            name: "入力・形状".into(),
            color: [17, 92, 203],
            nodes: vec![POINT, WIDTH, OFFSET],
            description: String::new(),
            collapsed: false,
        },
        Group {
            name: "計算と固定値".into(),
            color: [220, 80, 41],
            nodes: vec![TREE_RELAY, FIXED, SUM],
            description: String::new(),
            collapsed: false,
        },
    ];
    graph.notes = vec![
        Note {
            text: "設計メモ\n寸法 mm・確認済み".into(),
            position: [-312.25, -44.5],
            title: String::new(),
        },
        Note {
            text: "出力 A & B：別経路".into(),
            position: [800.5, 103.25],
            title: String::new(),
        },
    ];
    let mut project = Project::new("作品・回帰テスト", graph);
    project.pan = [-92.5, 144.75];
    project.zoom = 1.375;
    project.controls = vec![OFFSET, WIDTH];
    project
}

fn presentation_edit(project: &mut Project) {
    let point = project.graph.node_mut(POINT).unwrap();
    point.name = "基準点・改訂".into();
    point.position = [-42.25, 99.5];
    point.preview = true;
    project.graph.groups.swap(0, 1);
    project.graph.notes.swap(0, 1);
    project.graph.notes[0].text = "改訂メモ\n数値は変更しない".into();
    project.controls.swap(0, 1);
    project.pan = [10.25, -60.5];
    project.zoom = 0.75;
}

fn assert_metadata(project: &Project, expected: &Project) {
    // Compare the complete persisted project, not only its evaluator-facing inputs.
    assert_eq!(project, expected);
    assert_eq!(project.graph.next_id, TREE_RELAY + 1);
    assert_eq!(project.graph.nodes.len(), 9);
    assert!(project.graph.node(MUTED).unwrap().off);
    assert_eq!(
        project.graph.node(MUTED).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    // A connected input's authored default is not its evaluated value.
    assert_eq!(project.graph.node(POINT).unwrap().params["x"], 91.);
    assert_eq!(project.graph.node(SUM).unwrap().params["b"], 4.5);
    assert!(project.graph.node(FIXED).unwrap().baked.is_some());
    assert_eq!(project.graph.groups.len(), 2);
    assert_eq!(project.graph.notes.len(), 2);
    assert_eq!(project.controls.len(), 2);
}

fn expected_primary(tagged: bool) -> [(NodeId, Tree); 9] {
    let point = Tree::single(Value::Point([12.5, -7.5, 2.25]));
    [
        (WIDTH, Tree::single(Value::Number(12.5))),
        (OFFSET, Tree::single(Value::Number(3.25))),
        (POINT, point.clone()),
        (
            SUM,
            Tree::single(Value::Number(if tagged { -4.25 } else { 7.75 })),
        ),
        (POINT_RELAY, point),
        (MUTED, Tree::default()),
        (
            NUMBER_RELAY,
            Tree::single(Value::Number(if tagged { 12.5 } else { 3.25 })),
        ),
        (FIXED, fixed_tree()),
        (TREE_RELAY, fixed_tree()),
    ]
}

fn ordinary_values(project: &Project) -> nodes::engine::Evaluation {
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    assert!(!result.cancelled);
    for (id, want) in expected_primary(false) {
        assert_eq!(result.outputs[&id], Ok(want), "node {id}");
    }
    result
}

fn point_port(port: u32) -> PortRef {
    PortRef { node: POINT, port }
}

fn wire(from: PortRef, to: NodeId, input: &str) -> Wire {
    Wire {
        from,
        to,
        input: input.into(),
    }
}

fn expected_wires() -> Vec<Wire> {
    vec![
        wire(PortRef::primary(WIDTH), POINT, "x"),
        wire(PortRef::primary(OFFSET), SUM, "a"),
        wire(PortRef::primary(POINT), POINT_RELAY, "value"),
        wire(point_port(X_PORT), NUMBER_RELAY, "value"),
        wire(PortRef::primary(FIXED), TREE_RELAY, "value"),
        wire(point_port(Y_PORT), SUM, "b"),
    ]
}

fn tagged_values(document: &PortProject) -> nodes::multi_port::PortEvaluation {
    let result = PortEvaluator::default()
        .evaluate(
            document,
            &[point_port(X_PORT), point_port(Y_PORT), point_port(Z_PORT)],
            &|| false,
        )
        .unwrap();
    assert!(!result.cancelled);
    for (id, want) in expected_primary(true) {
        assert_eq!(result.outputs[&PortRef::primary(id)], Ok(want), "node {id}");
    }
    for (port, value) in [(X_PORT, 12.5), (Y_PORT, -7.5), (Z_PORT, 2.25)] {
        assert_eq!(
            result.outputs[&point_port(port)],
            Ok(Tree::single(Value::Number(value))),
            "point port {port}"
        );
    }
    result
}

#[test]
fn ordinary_work_reopens_with_ordered_presentation_and_fixed_tree() {
    let scratch = Scratch::new();
    let first = scratch.0.join("作品 01.morph");
    let second = scratch.0.join("作品 02.morph");
    let original = fixture();
    let expected_values = ordinary_values(&original).outputs;
    persistence::save(&first, &original).unwrap();
    let first_bytes = fs::read(&first).unwrap();

    let mut reopened = persistence::load(&first).unwrap();
    assert_metadata(&reopened, &original);
    assert_eq!(ordinary_values(&reopened).outputs, expected_values);
    presentation_edit(&mut reopened);
    let mut expected = original.clone();
    presentation_edit(&mut expected);
    assert_metadata(&reopened, &expected);
    persistence::save(&second, &reopened).unwrap();

    let twice = persistence::load(&second).unwrap();
    assert_metadata(&twice, &expected);
    assert_eq!(ordinary_values(&twice).outputs, expected_values);
    assert_eq!(fs::read(&first).unwrap(), first_bytes);
    assert_ne!(fs::read(&second).unwrap(), first_bytes);
}

#[test]
fn tagged_work_reopens_with_metadata_and_distinct_named_outputs() {
    let scratch = Scratch::new();
    let first = scratch.0.join("複数ポート 01.morph");
    let second = scratch.0.join("複数ポート 02.morph");
    let mut original = PortProject::from_legacy(fixture()).unwrap();
    // Rewire a relay and add an input without changing ordinary node metadata.
    original
        .connect(point_port(X_PORT), NUMBER_RELAY, "value")
        .unwrap();
    original.connect(point_port(Y_PORT), SUM, "b").unwrap();
    assert_eq!(original.wires, expected_wires());
    let expected_values = tagged_values(&original).outputs;
    let first_bytes = original.encode().unwrap();
    persistence::save_bytes_atomic(&first, &first_bytes).unwrap();

    let mut reopened = PortProject::load_tagged(&first).unwrap();
    assert_metadata(&reopened.project, &original.project);
    assert_eq!(reopened.wires, expected_wires());
    assert_eq!(reopened.encode().unwrap(), first_bytes);
    assert_eq!(tagged_values(&reopened).outputs, expected_values);
    presentation_edit(&mut reopened.project);
    let mut expected = original.project.clone();
    presentation_edit(&mut expected);
    let edited_bytes = reopened.encode().unwrap();
    persistence::save_bytes_atomic(&second, &edited_bytes).unwrap();

    let twice = PortProject::load_tagged(&second).unwrap();
    assert_metadata(&twice.project, &expected);
    assert_eq!(twice.wires, expected_wires());
    assert_eq!(tagged_values(&twice).outputs, expected_values);
    assert_eq!(twice.encode().unwrap(), edited_bytes);
    assert_eq!(fs::read(&first).unwrap(), first_bytes);
    assert_ne!(edited_bytes, first_bytes);
    // The normal V1 reader must not silently lose secondary wires.
    assert!(persistence::load(&second).is_err());
    assert!(twice.to_legacy().is_err());
}
