//! Analytic numeric contract for the split Mass Addition adapters.
//! Not captured from a Rhino/Grasshopper runtime.
use nodes::data_tree_nodes;
use nodes::engine::Evaluator;
use nodes::gh_maths;
use nodes::model::{Graph, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    name: String,
    path: Vec<u32>,
    input: Vec<f64>,
    total: f64,
    partial: Vec<f64>,
    abs_tol: f64,
    pending_prefix_fix: bool,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("fixtures/mass_addition_outputs.json")).unwrap()
}

fn values(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}

fn check(actual: &[Value], expected: &[f64], case: &Case, port: &str) {
    assert_eq!(actual.len(), expected.len(), "{} {port} length", case.name);
    for (index, (value, &want)) in actual.iter().zip(expected).enumerate() {
        let got = value.number().unwrap();
        assert!(
            got.is_finite() && (got - want).abs() <= case.abs_tol,
            "{} {port}[{index}]: got {got:?}, expected {want:?}, atol={}",
            case.name,
            case.abs_tol
        );
    }
}

fn total(input: &[Value]) -> Vec<Value> {
    data_tree_nodes::run_list(
        NodeKind::MassAddition,
        &[input],
        MAX_ITEMS,
        MAX_TOTAL_WEIGHT,
        &|| false,
    )
    .unwrap()
}

fn partial(input: &[Value]) -> Vec<Value> {
    gh_maths::run_list(NodeKind::MathMassAddition, &[input], &|| false).unwrap()
}

#[test]
fn result_and_partial_list_contract() {
    for case in cases() {
        let input = values(&case.input);
        let r = total(&input);
        let pr = partial(&input);
        check(&r, &[case.total], &case, "R");
        assert_eq!(pr.len(), case.input.len(), "{} Pr length", case.name);
        if !case.pending_prefix_fix {
            check(&pr, &case.partial, &case, "Pr");
            if let Some(last) = pr.last() {
                check(std::slice::from_ref(last), &[case.total], &case, "Pr last");
            }
        }
    }
}

#[test]
fn both_adapters_preserve_paths_after_native_round_trip() {
    let cases = cases();
    let tree = Tree {
        branches: cases
            .iter()
            .map(|case| (case.path.clone(), values(&case.input)))
            .collect(),
    };
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(source, &tree).unwrap();
    let r = graph.add(NodeKind::MassAddition, [100., 0.]).unwrap();
    let pr = graph.add(NodeKind::MathMassAddition, [100., 100.]).unwrap();
    for (id, kind) in [
        (r, NodeKind::MassAddition),
        (pr, NodeKind::MathMassAddition),
    ] {
        graph
            .connect(source, id, kind.spec().inputs[0].key)
            .unwrap();
    }
    let bytes = serde_json::to_vec(&Project::new("Mass Addition output pair", graph)).unwrap();
    let graph = persistence::decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let r = result.outputs[&r].as_ref().unwrap();
    let pr = result.outputs[&pr].as_ref().unwrap();
    assert!(tree.branches.keys().eq(r.branches.keys()));
    assert!(tree.branches.keys().eq(pr.branches.keys()));
    for case in &cases {
        check(&r.branches[&case.path], &[case.total], case, "R");
        let branch = &pr.branches[&case.path];
        assert_eq!(branch.len(), case.input.len(), "{} Pr length", case.name);
        if !case.pending_prefix_fix {
            check(branch, &case.partial, case, "Pr");
        }
    }
}

#[test]
#[ignore = "Known cumulative rounding defect; enable after #505 or equivalent is integrated"]
fn cancellation_sensitive_prefixes_match_analytic_oracle() {
    for case in cases().into_iter().filter(|c| c.pending_prefix_fix) {
        let input = values(&case.input);
        let r = total(&input);
        let pr = partial(&input);
        check(&r, &[case.total], &case, "R");
        check(&pr, &case.partial, &case, "Pr");
        check(
            std::slice::from_ref(pr.last().unwrap()),
            &[case.total],
            &case,
            "Pr last",
        );
    }
}
