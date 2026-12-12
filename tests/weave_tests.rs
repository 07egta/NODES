use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use nodes::{persistence, templates};

fn graph(form: usize, family: usize) -> Graph {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Weave, [0., 0.]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("form".into(), form as f64);
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("family".into(), family as f64);
    graph
}

#[test]
fn woven_forms_make_finite_closed_consistently_oriented_ribbons() {
    for form in 1..=3 {
        for family in 0..=1 {
            let graph = graph(form, family);
            let result = Evaluator::default().evaluate(&graph, &|| false);
            let tree = result.outputs[&0].as_ref().unwrap();
            let stats = persistence::mesh_stats(std::slice::from_ref(tree)).unwrap();
            assert!(stats.is_closed(), "form {form} family {family}: {stats:?}");
            assert!(stats.signed_volume_mm3 > 0.);
            assert!(stats.triangles > 1000);
            let bounds = stats.bounds.unwrap();
            assert!(bounds.into_iter().flatten().all(f64::is_finite));
        }
    }
}

#[test]
fn weave_controls_recompute_and_restore_deterministically() {
    let mut graph = graph(1, 0);
    let mut evaluator = Evaluator::default();
    let original = evaluator.evaluate(&graph, &|| false).outputs[&0]
        .clone()
        .unwrap();
    for (key, changed, default) in [
        ("seed", 63., 17.),
        ("twist", -116., 61.),
        ("opening", 0.65, 0.43),
        ("pairs", 4., 7.),
        ("form", 3., 1.),
    ] {
        graph
            .node_mut(0)
            .unwrap()
            .params
            .insert(key.into(), changed);
        let next = evaluator.evaluate(&graph, &|| false).outputs[&0]
            .clone()
            .unwrap();
        assert_ne!(next, original, "{key} did not change geometry");
        graph
            .node_mut(0)
            .unwrap()
            .params
            .insert(key.into(), default);
        let restored = evaluator.evaluate(&graph, &|| false).outputs[&0]
            .clone()
            .unwrap();
        assert_eq!(restored, original, "{key} did not restore geometry");
    }
    assert!(matches!(original.branches[&vec![0]][0], Value::Mesh(_)));
}

#[test]
fn new_templates_roundtrip_and_evaluate_through_the_normal_entry_point() {
    for form in 0..3 {
        let project = templates::create(20 + form);
        let weaves: Vec<_> = project
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Weave)
            .collect();
        assert_eq!(weaves.len(), 2);
        for weave in &weaves {
            assert_eq!(weave.params.get("form"), Some(&((form + 1) as f64)));
        }
        let outputs: Vec<_> = project
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Output)
            .collect();
        assert_eq!(outputs.len(), 2);
        assert!(outputs.iter().all(|output| output.preview));
        let saved = serde_json::to_vec(&project).unwrap();
        let reopened: persistence::Project = serde_json::from_slice(&saved).unwrap();
        assert_eq!(reopened, project);
        let evaluated = Evaluator::default().evaluate(&reopened.graph, &|| false);
        for value in evaluated.outputs.values() {
            assert!(value.is_ok(), "{value:?}");
        }
    }
}

#[test]
fn default_surface_positions_match_the_grasshopper_definition() {
    // Reference mid-surfaces sampled from the native Rhino NURBS definition.
    let fixtures = [
        (1, 0, [7.0452, -2.32201, -0.0], [8.95452, 3.52317, 12.57711]),
        (
            1,
            1,
            [6.85307, -3.2673, 0.40317],
            [-7.66543, 3.43948, 0.86606],
        ),
        (
            2,
            0,
            [-17.05207, -8.44697, 20.67236],
            [-19.29282, 2.19097, 16.52211],
        ),
        (
            2,
            1,
            [-18.70687, -6.99451, 19.67766],
            [-1.25022, -12.85792, 10.09046],
        ),
        (
            3,
            0,
            [20.13103, 4.59373, 20.57148],
            [11.97433, 2.08814, 19.41387],
        ),
        (
            3,
            1,
            [19.94365, 2.87494, 18.3077],
            [-12.87836, -5.83953, 21.66992],
        ),
    ];
    for (form, family, first, middle) in fixtures {
        let g = graph(form, family);
        let evaluated = Evaluator::default().evaluate(&g, &|| false);
        let Value::Mesh(mesh) = &evaluated.outputs[&0].as_ref().unwrap().branches[&vec![0]][0]
        else {
            panic!("missing ribbon")
        };
        let crosses = if form == 2 || family == 0 { 14 } else { 28 };
        let steps = 3 * crosses;
        let closed = form == 3 || (form == 1 && family == 1);
        let rows = steps + usize::from(!closed);
        let layer = rows * 3;
        for (index, expected) in [(0, first), ((steps / 2) * 3 + 1, middle)] {
            for axis in [0, 1, 2] {
                let actual =
                    (mesh.vertices[index][axis] + mesh.vertices[layer + index][axis]) * 0.5;
                assert!(
                    (actual - expected[axis]).abs() < 0.00002,
                    "form {form} family {family} axis {axis}: {actual} vs {}",
                    expected[axis]
                );
            }
        }
    }
}
