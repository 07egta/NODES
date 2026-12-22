//! #1049 supplemental E2E: sparse point data, rotated plane analysis and list lanes.
//! Tagged endpoints and an explicitly authored v1 comparison are distinct formats.
//! A v1 selector pair is not proof of a native multi-output Split List or Plane.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT,
    Y_PORT, Z_PORT,
};
use nodes::persistence::{self, Project};
use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn param(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn sparse(values: [&[f64]; 2]) -> Tree {
    Tree {
        branches: [
            (
                vec![2, 3],
                values[0].iter().copied().map(Value::Number).collect(),
            ),
            (vec![5], vec![]),
            (
                vec![9, 1],
                values[1].iter().copied().map(Value::Number).collect(),
            ),
        ]
        .into(),
    }
}

fn points() -> Tree {
    let branch = |values: &[[f64; 3]]| values.iter().copied().map(Value::Point).collect();
    Tree {
        branches: [
            (
                vec![2, 3],
                branch(&[
                    [11., 5., 31.],
                    [12., 1., 32.],
                    [13., -1., 33.],
                    [14., 7., 34.],
                    [15., -6., 35.],
                ]),
            ),
            (vec![5], vec![]),
            (
                vec![9, 1],
                branch(&[[21., 0., 41.], [22., 6., 42.], [23., -5., 43.]]),
            ),
        ]
        .into(),
    }
}

fn point(graph: &mut Graph, coordinates: [f64; 3]) -> NodeId {
    let id = add(graph, NodeKind::Point);
    graph
        .bake_node(id, &Tree::single(Value::Point(coordinates)))
        .unwrap();
    id
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

struct Ids {
    points: NodeId,
    origin: NodeId,
    normal: NodeId,
    distance: NodeId,
    mask: NodeId,
    dispatch: NodeId,
    head: NodeId,
    tail: NodeId,
    quotient: NodeId,
    x_sink: NodeId,
    zero: NodeId,
}

fn common() -> (Graph, Ids) {
    let mut graph = Graph::default();
    let points_id = add(&mut graph, NodeKind::Point);
    graph.bake_node(points_id, &points()).unwrap();
    let o = point(&mut graph, [2., 3., 4.]);
    let x = point(&mut graph, [0., 0., 2.]);
    let y = point(&mut graph, [-3., 0., 0.]);
    let origin = add(&mut graph, NodeKind::PlaneDeconstruct);
    let normal = add(&mut graph, NodeKind::PlaneDeconstruct);
    for (node, part) in [(origin, 0.), (normal, 3.)] {
        param(&mut graph, node, "part", part);
        for (source, key) in [(o, "origin"), (x, "axis_x"), (y, "axis_y")] {
            graph.connect(source, node, key).unwrap();
        }
    }
    let distance = add(&mut graph, NodeKind::PlaneSignedDistance);
    for (source, key) in [(points_id, "point"), (origin, "origin"), (normal, "normal")] {
        graph.connect(source, distance, key).unwrap();
    }
    let mask = add(&mut graph, NodeKind::Number);
    graph
        .bake_node(
            mask,
            &Tree {
                branches: [(vec![0], vec![Value::Number(1.), Value::Number(0.)])].into(),
            },
        )
        .unwrap();
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    param(&mut graph, dispatch, "side", 0.);
    graph.connect(distance, dispatch, "list").unwrap();
    graph.connect(mask, dispatch, "pattern").unwrap();
    let head = add(&mut graph, NodeKind::SetSplitHead);
    let tail = add(&mut graph, NodeKind::SetSplitTail);
    for node in [head, tail] {
        param(&mut graph, node, "index", 1.);
    }
    let quotient = add(&mut graph, NodeKind::Divide);
    param(&mut graph, quotient, "a", 12.);
    let x_sink = add(&mut graph, NodeKind::Reroute);
    let zero = add(&mut graph, NodeKind::Number);
    param(&mut graph, zero, "value", 0.);
    (
        graph,
        Ids {
            points: points_id,
            origin,
            normal,
            distance,
            mask,
            dispatch,
            head,
            tail,
            quotient,
            x_sink,
            zero,
        },
    )
}

// Independent oracle: the plane's unit normal is (0,-1,0), so d = 3-y.
// Alternating mask starts true in every branch; head/tail split A at index 1.
fn expected(ids: &Ids) -> [(NodeId, Tree); 8] {
    [
        (ids.origin, Tree::single(Value::Point([2., 3., 4.]))),
        (ids.normal, Tree::single(Value::Point([0., -1., 0.]))),
        (
            ids.distance,
            sparse([&[-2., 2., 4., -4., 9.], &[3., -3., 8.]]),
        ),
        (ids.dispatch, sparse([&[-2., 4., 9.], &[3., 8.]])),
        (ids.head, sparse([&[-2.], &[3.]])),
        (ids.tail, sparse([&[4., 9.], &[8.]])),
        (ids.quotient, sparse([&[6., -3.], &[-4.]])),
        (
            ids.x_sink,
            sparse([&[11., 12., 13., 14., 15.], &[21., 22., 23.]]),
        ),
    ]
}

fn assert_tagged(result: &PortEvaluation, ids: &Ids, broken: bool) {
    assert!(!result.cancelled);
    for (id, tree) in expected(ids) {
        let actual = &result.outputs[&PortRef::primary(id)];
        if broken && id == ids.quotient {
            assert!(actual.is_err(), "{actual:?}");
        } else {
            assert_eq!(actual.as_ref().unwrap(), &tree, "node {id}");
        }
    }
    for (port, tree) in [
        (
            endpoint(ids.dispatch, DISPATCH_A_PORT),
            sparse([&[-2., 4., 9.], &[3., 8.]]),
        ),
        (
            endpoint(ids.dispatch, DISPATCH_B_PORT),
            sparse([&[2., -4.], &[-3.]]),
        ),
        (
            endpoint(ids.points, X_PORT),
            sparse([&[11., 12., 13., 14., 15.], &[21., 22., 23.]]),
        ),
    ] {
        assert_eq!(result.outputs[&port].as_ref().unwrap(), &tree, "{port:?}");
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path =
            std::env::temp_dir().join(format!("nodes-1049-plane-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn evaluate_cli(path: &Path) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("evaluate")
        .arg(path)
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{report}; stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["ok"], true);
    report
}

fn assert_cli_tree(report: &Json, id: NodeId, tree: &Tree) {
    let data = &report["result"]["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap()["data"];
    assert_eq!(data["branch_count"], tree.branches.len());
    assert_eq!(
        data["empty_branches"],
        tree.branches
            .values()
            .filter(|items| items.is_empty())
            .count()
    );
    assert_eq!(data["item_count"], tree.item_count());
    assert_eq!(data["preview_truncated"], false);
    let preview: Vec<_> = tree
        .branches
        .values()
        .flatten()
        .map(|value| match value {
            Value::Number(n) => json!({"kind": "number", "value": n}),
            Value::Point(p) => json!({"kind": "point", "value": p}),
            _ => panic!("unexpected oracle value"),
        })
        .collect();
    assert_eq!(data["preview"], json!(preview));
}

#[test]
fn sparse_plane_dispatch_split_across_tagged_reopen_and_ordinary_cli() {
    let scratch = Scratch::new();
    let tagged_path = scratch.path("tagged.morph");
    let legacy_path = scratch.path("ordinary.morph");
    let (common, ids) = common();
    let mut legacy = common.clone();
    let mut doc = PortProject::from_legacy(Project::new("plane split", common)).unwrap();
    let a = endpoint(ids.dispatch, DISPATCH_A_PORT);
    let b = endpoint(ids.dispatch, DISPATCH_B_PORT);
    let x = endpoint(ids.points, X_PORT);
    let y = endpoint(ids.points, Y_PORT);
    let z = endpoint(ids.points, Z_PORT);
    for (source, target, input) in [
        (a, ids.head, "list"),
        (a, ids.tail, "list"),
        (b, ids.quotient, "b"),
        (x, ids.x_sink, "value"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let bytes = doc.encode().unwrap();
    fs::write(&tagged_path, &bytes).unwrap();
    let mut reopened = PortProject::load_tagged(&tagged_path).unwrap();
    assert_eq!(reopened.wires, doc.wires);
    assert_eq!(reopened.encode().unwrap(), bytes);

    let mut evaluator = PortEvaluator::default();
    let connected = evaluator.evaluate_safe(&reopened, &[], &|| false).unwrap();
    assert_tagged(&connected, &ids, false);
    assert!(!connected.outputs.contains_key(&y));
    assert!(!connected.outputs.contains_key(&z));
    let explicit = evaluator
        .evaluate_safe(&reopened, &[z, y, x, y], &|| false)
        .unwrap();
    assert_tagged(&explicit, &ids, false);
    assert_eq!(
        explicit.outputs[&y].as_ref().unwrap(),
        &sparse([&[5., 1., -1., 7., -6.], &[0., 6., -5.]])
    );
    assert_eq!(
        explicit.outputs[&z].as_ref().unwrap(),
        &sparse([&[31., 32., 33., 34., 35.], &[41., 42., 43.]])
    );

    // Consumer-side failure only, not a native producer-port error.
    assert!(
        reopened
            .replace_input_wire(Some(b), Some(PortRef::primary(ids.zero)), ids.quotient, "b",)
            .unwrap()
    );
    // B is no longer connected: explicitly request it, not a false pass for an absent lane.
    let broken = evaluator.evaluate_safe(&reopened, &[b], &|| false).unwrap();
    assert_tagged(&broken, &ids, true);
    assert!(
        reopened
            .replace_input_wire(Some(PortRef::primary(ids.zero)), Some(b), ids.quotient, "b",)
            .unwrap()
    );
    assert_eq!(reopened.encode().unwrap(), bytes);
    assert_tagged(
        &evaluator.evaluate_safe(&reopened, &[], &|| false).unwrap(),
        &ids,
        false,
    );

    // Deliberately author v1 selectors; no silent conversion of a named B wire.
    let legacy_b = add(&mut legacy, NodeKind::SetDispatch);
    param(&mut legacy, legacy_b, "side", 1.);
    legacy.connect(ids.distance, legacy_b, "list").unwrap();
    legacy.connect(ids.mask, legacy_b, "pattern").unwrap();
    let legacy_x = add(&mut legacy, NodeKind::PointComponent);
    param(&mut legacy, legacy_x, "axis", 0.);
    legacy.connect(ids.points, legacy_x, "point").unwrap();
    for (source, target, key) in [
        (ids.dispatch, ids.head, "list"),
        (ids.dispatch, ids.tail, "list"),
        (legacy_b, ids.quotient, "b"),
        (legacy_x, ids.x_sink, "value"),
    ] {
        legacy.connect(source, target, key).unwrap();
    }
    persistence::save(&legacy_path, &Project::new("ordinary selectors", legacy)).unwrap();
    let legacy_bytes = fs::read(&legacy_path).unwrap();
    let saved = persistence::load(&legacy_path).unwrap();
    let evaluated = Evaluator::default().evaluate(&saved.graph, &|| false);
    let cli = evaluate_cli(&legacy_path);
    for (id, tree) in expected(&ids)
        .into_iter()
        .chain([(legacy_b, sparse([&[2., -4.], &[-3.]]))])
    {
        assert_eq!(evaluated.outputs[&id].as_ref().unwrap(), &tree);
        // CLI v1 exposes only summary counts and bounded preview, not paths.
        assert_cli_tree(&cli, id, &tree);
    }
    assert_eq!(fs::read(&legacy_path).unwrap(), legacy_bytes);
    assert_eq!(fs::read(&tagged_path).unwrap(), bytes);
}
