//! Registry and graph checks for the nodes reworked from closed PRs #50, #7 and #9.
use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_extra::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence;
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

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

fn check_error(output: &Evaluation) {
    let error = output.outputs[&4].as_ref().unwrap_err();
    assert!(error.contains("枝 {0;0}"), "{error}");
    assert!(error.contains("数値と点のみ"), "{error}");
}

fn check_value(output: &Evaluation, value: f64) {
    let tree = output.outputs[&4].as_ref().unwrap();
    let expected = vec![Value::Number(value)];
    assert_eq!(tree.branches.len(), 2);
    assert_eq!(tree.branches[&vec![0, 0]], expected);
    assert_eq!(tree.branches[&vec![0, 1]], expected);
}

#[test]
fn saved_disjoint_set_checks_both_branches_even_after_an_overlap() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/disjoint-type-order.morph")).unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };

    check_error(&run(&project));

    let set = project.graph.node_mut(4).unwrap();
    set.inputs.insert("a".into(), 3);
    set.inputs.insert("b".into(), 1);
    check_error(&run(&project));

    let concat = project.graph.node_mut(3).unwrap();
    concat.inputs.insert("a".into(), 2);
    concat.inputs.insert("b".into(), 1);
    check_error(&run(&project));

    let set = project.graph.node_mut(4).unwrap();
    set.inputs.insert("a".into(), 1);
    set.inputs.insert("b".into(), 1);
    check_value(&run(&project), 0.);

    let other = project.graph.node_mut(2).unwrap();
    other.kind = K::Number;
    other.params.clear();
    other.params.insert("value".into(), 10.);
    project
        .graph
        .node_mut(4)
        .unwrap()
        .inputs
        .insert("b".into(), 2);
    check_value(&run(&project), 1.);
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
#[cfg(test)]
mod mesh_list_edits {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
    use nodes::persistence::{Project, decode_project};
    use std::sync::Arc;

    fn grid(offset: f64) -> Value {
        Value::Mesh(Arc::new(Mesh {
            vertices: [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]]
                .map(|[x, y, z]| [x + offset, y, z])
                .to_vec(),
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }))
    }

    fn after_edit(offset: f64) -> Value {
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![[offset, 0., 0.], [offset + 1., 1., 0.], [offset, 1., 0.]],
            triangles: vec![[0, 1, 2]],
        }))
    }

    fn baked(graph: &mut Graph, kind: NodeKind, value: Tree) -> NodeId {
        let id = graph.add(kind, [0.; 2]).unwrap();
        graph.bake_node(id, &value).unwrap();
        id
    }
    fn ones(items: &[f64]) -> Tree {
        Tree {
            branches: [(vec![0], items.iter().copied().map(Value::Number).collect())].into(),
        }
    }
    fn reopen(graph: Graph) -> Graph {
        let bytes = serde_json::to_vec(&Project::new("mesh editing lists", graph)).unwrap();
        decode_project(&bytes).unwrap().graph
    }

    #[test]
    fn saved_mesh_edits_keep_every_mesh_and_branch_order() {
        let mut graph = Graph::default();
        let list = baked(
            &mut graph,
            NodeKind::Box,
            Tree {
                branches: [
                    (vec![2, 3], vec![grid(0.), grid(10.)]),
                    (vec![8], vec![grid(20.)]),
                ]
                .into(),
            },
        );
        let mut nodes = Vec::new();
        for (kind, key, data) in [
            (NodeKind::MeshDeleteFaces, "indices", &[0.][..]),
            (NodeKind::MeshDeleteVertices, "indices", &[1.][..]),
            (NodeKind::MeshCullFaces, "pattern", &[1., 0.][..]),
            (NodeKind::MeshCullVertices, "pattern", &[0., 1., 0., 0.][..]),
        ] {
            let selection = baked(&mut graph, NodeKind::Number, ones(data));
            let edit = graph.add(kind, [0.; 2]).unwrap();
            graph.connect(list, edit, "mesh").unwrap();
            graph.connect(selection, edit, key).unwrap();
            nodes.push((kind, edit));
        }
        let result = Evaluator::default().evaluate(&reopen(graph), &|| false);
        let expected = Tree {
            branches: [
                (vec![2, 3], vec![after_edit(0.), after_edit(10.)]),
                (vec![8], vec![after_edit(20.)]),
            ]
            .into(),
        };
        for (kind, edit) in nodes {
            assert_eq!(result.outputs[&edit], Ok(expected.clone()), "{kind:?}");
        }
    }

    #[test]
    fn linked_empty_mesh_branch_is_preserved_but_missing_mesh_wire_is_an_error() {
        let mut graph = Graph::default();
        let list = baked(
            &mut graph,
            NodeKind::Box,
            Tree {
                branches: [(vec![1], vec![grid(10.)]), (vec![9, 2], vec![])].into(),
            },
        );
        let index = baked(&mut graph, NodeKind::Number, ones(&[0.]));
        let present = graph.add(NodeKind::MeshDeleteFaces, [0.; 2]).unwrap();
        let missing = graph.add(NodeKind::MeshDeleteFaces, [0.; 2]).unwrap();
        for id in [present, missing] {
            graph.connect(index, id, "indices").unwrap();
        }
        graph.connect(list, present, "mesh").unwrap();
        let result = Evaluator::default().evaluate(&reopen(graph), &|| false);
        assert_eq!(
            result.outputs[&present],
            Ok(Tree {
                branches: [(vec![1], vec![after_edit(10.)]), (vec![9, 2], vec![])].into(),
            })
        );
        assert!(
            result.outputs[&missing]
                .as_ref()
                .unwrap_err()
                .contains("接続してください")
        );
    }

    #[test]
    fn later_mesh_selection_and_repeated_selection_work_are_bounded() {
        use nodes::gh_extra::run_list;

        let pair = [grid(0.), after_edit(10.)];
        let too_big_for_second = [Value::Number(1.)];
        let result = run_list(
            NodeKind::MeshDeleteFaces,
            &[&pair, &too_big_for_second],
            &|| false,
        );
        assert!(result.unwrap_err().contains("範囲外"));

        let many = vec![grid(0.); 4_000];
        let repeated_selection = vec![Value::Number(0.); 1_000];
        let result = run_list(
            NodeKind::MeshDeleteFaces,
            &[&many, &repeated_selection],
            &|| false,
        );
        assert!(result.unwrap_err().contains("組み合わせ"));
    }
}

// Regression: Sift rejects fractional branch labels in a saved graph without changing integer branches.
mod sift_integer_branches {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, NodeKind, Value};
    use nodes::persistence::{self, Project};

    #[test]
    fn saved_sift_rejects_fractional_labels_without_changing_integer_branches() {
        let mut graph = Graph::default();
        let items = graph.add(NodeKind::Series, [0., 0.]).unwrap();
        let labels = graph.add(NodeKind::Series, [0., 100.]).unwrap();
        let data = graph.add(NodeKind::Graft, [180., 0.]).unwrap();
        let pattern = graph.add(NodeKind::Graft, [180., 100.]).unwrap();
        let sift = graph.add(NodeKind::SetSift, [360., 0.]).unwrap();
        for (id, start, step) in [(items, 10., 10.), (labels, 0.25, 1.)] {
            graph.node_mut(id).unwrap().params.extend([
                ("start".into(), start),
                ("step".into(), step),
                ("count".into(), 2.),
            ]);
        }
        graph.connect(items, data, "geometry").unwrap();
        graph.connect(labels, pattern, "geometry").unwrap();
        graph.connect(data, sift, "list").unwrap();
        graph.connect(pattern, sift, "pattern").unwrap();

        let folder = std::env::temp_dir().join(format!("nodes-sift-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("枝の仕分け.morph");
        let check = |g| {
            persistence::save(&path, &Project::new("枝の仕分け", g)).unwrap();
            Evaluator::default().evaluate(&persistence::load(&path).unwrap().graph, &|| false)
        };

        let bad = check(graph.clone());
        graph
            .node_mut(labels)
            .unwrap()
            .params
            .insert("start".into(), 0.);
        let good = check(graph);
        std::fs::remove_dir_all(folder).unwrap();

        let valid = good.outputs[&sift].as_ref().unwrap();
        assert_eq!(valid.branches.len(), 2);
        assert_eq!(valid.branches[&vec![0, 0]], vec![Value::Number(10.)]);
        assert!(valid.branches[&vec![0, 1]].is_empty());
        let invalid = bad.outputs[&sift].as_ref().unwrap_err();
        assert!(invalid.contains("整数"), "{invalid}");
    }
}

#[cfg(test)]
mod centroid_tree_graph {
    use nodes::engine::Evaluator;
    use nodes::gh_gaps2::run_list;
    use nodes::model::{Graph, NodeKind, Tree, Value};
    use nodes::persistence::{Project, decode_project};

    fn challenge() -> [Value; 3] {
        [
            Value::Point([1e9, 1e9, 0.]),
            Value::Point([-1e9, -1e9, 2.]),
            Value::Point([1e-8, -2e-8, 4.]),
        ]
    }
    fn want() -> Vec<Value> {
        vec![Value::Point([1e-8 / 3., -2e-8 / 3., 2.])]
    }

    #[test]
    fn centroid_preserves_small_coordinates_after_native_save_reload() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::PointCentroid, [0.; 2]).unwrap();
        let points = challenge();
        graph
            .bake_node(
                source,
                &Tree {
                    branches: [
                        (vec![2, 3], points.to_vec()),
                        (vec![4], points.into_iter().rev().collect()),
                        (
                            vec![8],
                            vec![
                                Value::Point([999_999_990., 0., 1.]),
                                Value::Point([999_999_992., 0., 3.]),
                            ],
                        ),
                        (vec![9, 1], vec![]),
                    ]
                    .into(),
                },
            )
            .unwrap();
        graph.connect(source, target, "points").unwrap();
        let bytes = serde_json::to_vec(&Project::new("centroid typed paths", graph)).unwrap();
        let project = decode_project(&bytes).unwrap();
        let result = Evaluator::default().evaluate(&project.graph, &|| false);
        assert_eq!(
            result.outputs[&target],
            Ok(Tree {
                branches: [
                    (vec![2, 3], want()),
                    (vec![4], want()),
                    (vec![8], vec![Value::Point([999_999_991., 0., 2.])]),
                    (vec![9, 1], vec![]),
                ]
                .into(),
            }),
        );
    }

    #[test]
    fn direct_centroid_is_order_independent_and_cancels() {
        use std::cell::Cell;

        let mut p = challenge();
        for _ in 0..p.len() {
            assert_eq!(
                run_list(NodeKind::PointCentroid, &[&p], &|| false),
                Ok(want())
            );
            p.rotate_left(1);
        }
        let polls = Cell::new(0);
        assert!(
            run_list(NodeKind::PointCentroid, &[&p], &|| {
                polls.set(polls.get() + 1);
                polls.get() == 4
            })
            .is_err()
        );
    }
}
fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

#[test]
fn saved_square_keeps_xy_orientation_after_translation_and_reverse() {
    let mut g = Graph::default();
    let mut combined = None;
    for [x, y] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
        let id = node(&mut g, K::Point);
        let p = &mut g.node_mut(id).unwrap().params;
        p.insert("x".into(), x);
        p.insert("y".into(), y);
        combined = Some(if let Some(old) = combined {
            let join = node(&mut g, K::MergeTree);
            g.connect(old, join, "a").unwrap();
            g.connect(id, join, "b").unwrap();
            join
        } else {
            id
        });
    }
    let original = node(&mut g, K::CurvePolyline);
    g.connect(combined.unwrap(), original, "points").unwrap();
    g.node_mut(original)
        .unwrap()
        .params
        .insert("closed".into(), 1.);
    let mut moved = original;
    for _ in 0..20 {
        let step = node(&mut g, K::Move);
        let params = &mut g.node_mut(step).unwrap().params;
        params.insert("x".into(), 100000.);
        params.insert("y".into(), 100000.);
        g.connect(moved, step, "geometry").unwrap();
        moved = step;
    }
    let reversed = node(&mut g, K::CurveReverse);
    g.connect(moved, reversed, "curve").unwrap();
    let expected = [(original, 1.), (moved, 1.), (reversed, -1.)].map(|(curve, sign)| {
        let test = node(&mut g, K::CurveOrientationXy);
        g.connect(curve, test, "curve").unwrap();
        (test, sign)
    });
    let saved = serde_json::to_vec(&Project::new("Translated XY orientation", g)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (id, sign) in expected {
        let branch = &result.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(branch, &[Value::Number(sign)]);
    }
}

fn orientation(points: Vec<[f64; 3]>) -> f64 {
    let value = Value::Curve(Arc::new(Curve {
        points,
        closed: true,
        geometry: None,
    }));
    run_item(K::CurveOrientationXy, &[&value], &|| false).unwrap()[0]
        .number()
        .unwrap()
}

#[test]
fn cyclic_start_does_not_matter_and_true_degeneracy_stays_zero() {
    let mut polygon = vec![
        [0., 0., 0.],
        [3., 0., 0.],
        [3., 2., 0.],
        [1., 1., 0.],
        [0., 2., 0.],
    ];
    for p in &mut polygon {
        p[0] += 2_000_000.;
        p[1] -= 2_000_000.;
    }
    for _ in 0..polygon.len() {
        assert_eq!(orientation(polygon.clone()), 1.);
        polygon.rotate_left(1);
    }
    assert_eq!(
        orientation(vec![
            [2_000_000., 2_000_000., 0.],
            [2_000_001., 2_000_001., 0.],
            [2_000_003., 2_000_003., 0.]
        ]),
        0.
    );
}
