//! Registry and graph checks for the nodes reworked from closed PRs #50, #7 and #9.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn values(tree: &Tree) -> Vec<Value> {
    tree.branches.values().flatten().cloned().collect()
}

#[test]
fn ids_are_snake_case_and_registered() {
    for (kind, id) in [
        (K::PointBarycentric, "point_barycentric"),
        (K::BoxArray, "box_array"),
        (K::CurveCircleCircleXy, "curve_circle_circle_xy"),
        (K::MeshDeleteFaces, "mesh_delete_faces"),
        (K::MeshQuad, "mesh_quad"),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(K::all().contains(&kind));
        assert!(!kind.spec().description.is_empty());
    }
}

#[test]
fn quad_mesh_then_vertex_normals_in_a_graph() {
    let mut graph = Graph::default();
    let corners: Vec<NodeId> = (0..4).map(|_| add(&mut graph, K::Point)).collect();
    let quad = add(&mut graph, K::MeshQuad);
    for (k, (id, xy)) in corners
        .iter()
        .zip([[0., 0.], [4., 0.], [4., 4.], [0., 4.]])
        .enumerate()
    {
        set(&mut graph, *id, "x", xy[0]);
        set(&mut graph, *id, "y", xy[1]);
        set(&mut graph, *id, "z", 0.);
        graph.connect(*id, quad, ["a", "b", "c", "d"][k]).unwrap();
    }
    let normals = add(&mut graph, K::MeshVertexNormals);
    graph.connect(quad, normals, "mesh").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let out = values(result.outputs[&normals].as_ref().unwrap());
    assert_eq!(out.len(), 4);
    assert!(out.iter().all(|v| *v == Value::Point([0., 0., 1.])));
}

fn text_panel(graph: &mut Graph, text: &str) -> NodeId {
    let id = add(graph, K::TextPanel);
    graph.node_mut(id).unwrap().script = text.into();
    id
}

fn texts(tree: &Tree) -> Vec<String> {
    values(tree)
        .into_iter()
        .map(|v| match v {
            Value::Text(t) => t.to_string(),
            other => panic!("text expected, got {other:?}"),
        })
        .collect()
}

#[test]
fn text_join_and_length_pass_text_values_through_a_graph() {
    let mut graph = Graph::default();
    let front = text_panel(&mut graph, "ab");
    let back = text_panel(&mut graph, "cd日");
    let join = add(&mut graph, K::TextJoin);
    graph.connect(front, join, "a").unwrap();
    graph.connect(back, join, "b").unwrap();
    let length = add(&mut graph, K::TextLength);
    graph.connect(join, length, "text").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        texts(result.outputs[&join].as_ref().unwrap()),
        vec!["abcd日"]
    );
    assert_eq!(
        values(result.outputs[&length].as_ref().unwrap()),
        vec![Value::Number(5.)]
    );
}

#[test]
fn text_split_makes_one_item_per_piece() {
    let mut graph = Graph::default();
    let text = text_panel(&mut graph, "a,b,,c");
    let separator = text_panel(&mut graph, ",");
    let split = add(&mut graph, K::TextSplit);
    graph.connect(text, split, "text").unwrap();
    graph.connect(separator, split, "separator").unwrap();
    let chars = text_panel(&mut graph, "");
    let split_chars = add(&mut graph, K::TextSplit);
    let word = text_panel(&mut graph, "xy");
    graph.connect(word, split_chars, "text").unwrap();
    graph.connect(chars, split_chars, "separator").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        texts(result.outputs[&split].as_ref().unwrap()),
        vec!["a", "b", "", "c"]
    );
    assert_eq!(
        texts(result.outputs[&split_chars].as_ref().unwrap()),
        vec!["x", "y"]
    );
}

#[test]
fn text_case_replace_and_format_follow_their_settings() {
    let mut graph = Graph::default();
    let word = text_panel(&mut graph, "Hello wOrld");
    let case = add(&mut graph, K::TextCase);
    graph.connect(word, case, "text").unwrap();
    set(&mut graph, case, "mode", 1.);
    let lower = add(&mut graph, K::TextCase);
    graph.connect(word, lower, "text").unwrap();
    set(&mut graph, lower, "mode", 2.);
    let dash = text_panel(&mut graph, "a-b-c");
    let minus = text_panel(&mut graph, "-");
    let plus = text_panel(&mut graph, "+");
    let replace = add(&mut graph, K::TextReplace);
    graph.connect(dash, replace, "text").unwrap();
    graph.connect(minus, replace, "from").unwrap();
    graph.connect(plus, replace, "to").unwrap();
    let template = text_panel(&mut graph, "値 {} mm");
    let shown = add(&mut graph, K::TextFormat);
    graph.connect(template, shown, "template").unwrap();
    set(&mut graph, shown, "value", 12.345);
    set(&mut graph, shown, "decimals", 1.);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        texts(result.outputs[&case].as_ref().unwrap()),
        vec!["hello world"]
    );
    assert_eq!(
        texts(result.outputs[&lower].as_ref().unwrap()),
        vec!["Hello wOrld"]
    );
    assert_eq!(
        texts(result.outputs[&replace].as_ref().unwrap()),
        vec!["a+b+c"]
    );
    assert_eq!(
        texts(result.outputs[&shown].as_ref().unwrap()),
        vec!["値 12.3 mm"]
    );
}

#[test]
fn text_replace_refuses_an_empty_search_and_long_panels_fail() {
    let mut graph = Graph::default();
    let word = text_panel(&mut graph, "abc");
    let empty = text_panel(&mut graph, "");
    let replace = add(&mut graph, K::TextReplace);
    graph.connect(word, replace, "text").unwrap();
    graph.connect(empty, replace, "from").unwrap();
    graph.connect(empty, replace, "to").unwrap();
    let long = text_panel(&mut graph, &"a".repeat(20_001));
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(result.outputs[&replace].is_err());
    assert!(result.outputs[&long].is_err());
}

#[test]
fn text_panel_text_and_fixed_text_survive_save_and_reload() {
    let mut graph = Graph::default();
    let panel = text_panel(&mut graph, "保存\n改行");
    let join = add(&mut graph, K::TextJoin);
    graph
        .bake_node(join, &Tree::single(Value::Text("固定".into())))
        .unwrap();
    let json = serde_json::to_string(&graph).unwrap();
    let loaded: Graph = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded.node(panel).unwrap().script, "保存\n改行");
    let result = Evaluator::default().evaluate(&loaded, &|| false);
    assert_eq!(
        texts(result.outputs[&panel].as_ref().unwrap()),
        vec!["保存\n改行"]
    );
    assert_eq!(texts(result.outputs[&join].as_ref().unwrap()), vec!["固定"]);
}
