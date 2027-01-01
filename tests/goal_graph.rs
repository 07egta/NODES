use nodes::engine::Evaluator;
use nodes::graph_api;
use nodes::model::{Graph, NodeKind as K, Value};
use nodes::persistence::{self, Project};
use std::path::Path;

#[test]
fn registration_warning_cache_and_project_roundtrip() {
    let catalog = graph_api::catalog();
    for k in [
        K::GoalAnchor,
        K::GoalLength,
        K::GoalAngle,
        K::GoalHinge,
        K::GoalCoplanar,
        K::GoalCocircular,
        K::GoalEqualLength,
        K::GoalOnCurve,
        K::GoalOnPlane,
        K::GoalOnMesh,
        K::GoalLoad,
        K::GoalPressure,
        K::GoalSmooth,
        K::GoalSpheres,
        K::GoalFloor,
        K::GoalBox,
        K::GoalPlanarQuad,
        K::GoalDevelopable,
        K::GoalCombine,
        K::GoalSolver,
        K::SolverPoints,
        K::SolverCurves,
        K::SolverMeshes,
        K::SolverResiduals,
        K::SolverIterations,
        K::SolverConverged,
        K::SolverReport,
    ] {
        assert!(K::library().contains(&k));
        assert!(catalog.nodes.iter().any(|n| n.kind == k));
        assert!(nodes::physics_nodes::is_list_kind(k));
        assert!(!k.spec().keywords.is_empty());
    }
    let mut graph = Graph::default();
    let mut node = |k| graph.add(k, [0., 0.]).unwrap();
    let p = node(K::Point);
    let a = node(K::GoalAnchor);
    let b = node(K::GoalAnchor);
    let both = node(K::GoalCombine);
    let solver = node(K::GoalSolver);
    let status = node(K::SolverConverged);
    let residuals = node(K::SolverResiduals);
    for (from, to, input) in [
        (p, a, "shape"),
        (p, b, "shape"),
        (a, both, "a"),
        (b, both, "b"),
        (both, solver, "goals"),
        (solver, status, "result"),
        (solver, residuals, "result"),
    ] {
        graph.connect(from, to, input).unwrap();
    }
    graph.node_mut(b).unwrap().params.insert("dx".into(), 3.);
    let bytes = persistence::encode_normal_copy(&Project::new("固定点の矛盾", graph)).unwrap();
    let mut graph = persistence::decode_project(&bytes).unwrap().graph;
    graph_api::validate_safe(&graph).unwrap();
    let mut evaluator = Evaluator::default();
    for is_cached in [false, true] {
        let evaluation = evaluator.evaluate(&graph, &|| false);
        assert_eq!(evaluation.node_timings[&solver].cached, is_cached);
        assert!(evaluation.warnings[&solver].contains("2番 固定点"));
        let values = |id| {
            &evaluation
                .outputs
                .get(&id)
                .unwrap()
                .as_ref()
                .unwrap()
                .branches[&vec![0]]
        };
        assert_eq!(values(status), &[Value::Number(0.)]);
        assert_eq!(values(residuals), &[Value::Number(0.), Value::Number(3.)]);
    }
    graph.node_mut(b).unwrap().params.insert("dx".into(), 0.);
    let eval = evaluator.evaluate(&graph, &|| false);
    assert!(eval.warnings.is_empty());
    assert_eq!(
        eval.outputs
            .get(&status)
            .unwrap()
            .as_ref()
            .unwrap()
            .branches[&vec![0]],
        [Value::Number(1.)]
    );
}

#[test]
fn malformed_or_incomplete_goals_are_not_accepted() {
    use nodes::physics_nodes::run_list;
    let settings = [Value::Number(1.)];
    for bad in [
        vec![Value::Number(2.)],
        vec![
            Value::Text("NODES.goal/1 [\"GoalLength\",1]".into()),
            Value::Point([0.; 3]),
        ],
        vec![Value::Text(
            "NODES.goal/1 [\"GoalSolver\",18446744073709551615]".into(),
        )],
    ] {
        assert!(
            run_list(
                K::GoalSolver,
                &[&bad, &settings, &settings, &settings],
                &|| false
            )
            .is_err()
        );
    }
}

#[test]
fn shipped_examples_evaluate_with_diagnostics_and_preview() {
    for (file, expected) in [
        ("gridshell", 1),
        ("facade", 15),
        ("sphere-packing", 12),
        ("folded-plate", 1),
        ("tensile-shade", 1),
    ] {
        let path = Path::new("examples/goals").join(format!("{file}.morph"));
        let project = persistence::load(&path).unwrap();
        let evaluation = graph_api::evaluate(&project.graph, &|| false).unwrap();
        assert!(
            evaluation.warnings.is_empty(),
            "{file} {:?}",
            evaluation.warnings
        );
        let mut count = 0;
        let mut converged = false;
        for node in &project.graph.nodes {
            let tree = evaluation.outputs.get(&node.id).unwrap().as_ref().unwrap();
            if node.preview {
                count += tree.item_count();
            }
            if node.kind == K::SolverConverged {
                converged = tree.branches.values().flatten().eq([&Value::Number(1.)]);
            }
        }
        assert!(converged, "{file}");
        assert_eq!(count, expected, "{file}");
    }
}
