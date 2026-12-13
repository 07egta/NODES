//! Registry and compatibility-catalog contracts. These are NODES tests, not
//! Grasshopper oracle comparisons. No Rhino installation is required.
use nodes::engine::Evaluator;
use nodes::model::{DataType, Graph, MAX_NODES, NodeId, NodeKind, Tree, Value};
use nodes::persistence::Project;
use serde_json::Value as Json;
use std::collections::BTreeSet;

fn node_id(kind: NodeKind) -> String {
    serde_json::to_value(kind)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn numbers(tree: &Tree) -> Vec<f64> {
    tree.branches
        .values()
        .flatten()
        .map(|v| v.number().unwrap())
        .collect()
}

#[test]
fn every_registered_kind_has_unique_id_and_complete_metadata() {
    let mut ids = BTreeSet::new();
    let mut graph = Graph::default();
    assert!(!NodeKind::all().contains(&NodeKind::Cluster));
    for kind in NodeKind::all().iter().copied().chain([NodeKind::Cluster]) {
        let id = node_id(kind);
        assert!(ids.insert(id.clone()), "duplicate serialized ID: {id}");
        let decoded: NodeKind = serde_json::from_value(Json::String(id.clone())).unwrap();
        assert_eq!(decoded, kind);
        let spec = kind.spec();
        assert!(!spec.label.trim().is_empty(), "{id}: missing label");
        assert_ne!(spec.label, "不明なノード", "{id}: fallback specification");
        assert!(!spec.category.trim().is_empty(), "{id}: missing category");
        assert!(
            !spec.description.trim().is_empty(),
            "{id}: missing description"
        );
        let mut keys = BTreeSet::new();
        for input in spec.inputs {
            assert!(
                !input.key.is_empty() && keys.insert(input.key),
                "{id}: invalid port key"
            );
            assert!(!input.label.trim().is_empty(), "{id}: missing port label");
            if let Some(default) = input.default {
                // A polymorphic port (e.g. a cluster input) can accept a numeric
                // default without having the narrow Number type itself.
                assert!(
                    input.kind.accepts(DataType::Number),
                    "{id}: incompatible numeric default"
                );
                assert!(default.is_finite() && input.min.is_finite() && input.max.is_finite());
                assert!((input.min..=input.max).contains(&default));
                assert!(input.step.is_finite() && input.step > 0.);
            }
        }
        // A cluster instance needs its definition and is not a normal picker entry.
        if kind != NodeKind::Cluster {
            add(&mut graph, kind);
        }
    }
    let original = Project::new("全登録ノード", graph);
    original.validate().unwrap();
    let decoded: Project = serde_json::from_slice(&serde_json::to_vec(&original).unwrap()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded, original);
}

#[test]
fn catalog_claims_are_conservative_and_mapped_nodes_exist() {
    let catalog: Json =
        serde_json::from_str(include_str!("../docs/compatibility/gh_catalog.json")).unwrap();
    assert_eq!(catalog["schema_version"], 1);
    let registry: BTreeSet<_> = NodeKind::all()
        .iter()
        .copied()
        .chain([NodeKind::Cluster])
        .map(node_id)
        .collect();
    let mut seen = BTreeSet::new();
    let mut guids = BTreeSet::new();
    let gh1 = catalog["components"].as_array().unwrap();
    let gh2 = catalog["gh2"]["components"].as_array().unwrap();
    assert!(!gh1.is_empty() && !gh2.is_empty());
    assert!(gh1.iter().all(|r| r["version_family"] == "GH1"));
    assert!(gh2.iter().all(|r| r["version_family"] == "GH2"));
    for row in gh1.iter().chain(gh2) {
        let name = row["name"].as_str().unwrap();
        let category = row["category"].as_str().unwrap();
        let family = row["version_family"].as_str().unwrap();
        let status = row["status"].as_str().unwrap();
        assert!(matches!(family, "GH1" | "GH2"));
        assert!(
            seen.insert((family, category, name)),
            "duplicate candidate {name}"
        );
        assert!(matches!(
            status,
            "VERIFIED"
                | "PARTIAL"
                | "APPROXIMATE"
                | "IMPLEMENTED"
                | "MISSING"
                | "BLOCKED"
                | "UNKNOWN"
        ));
        assert!(
            catalog["status_definitions"][status]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "{name}: undocumented status"
        );
        for field in [
            "exact_build",
            "component_guid",
            "classification",
            "inputs",
            "outputs",
            "defaults",
            "tree_behavior",
            "nodes_id",
            "test_status",
            "limitation",
            "reference_url",
            "official_sdk_url",
        ] {
            assert!(row.get(field).is_some(), "{name}: missing field {field}");
        }
        if let Some(guid) = row["component_guid"].as_str() {
            assert!(
                guids.insert((family, guid)),
                "duplicate component GUID {guid}"
            );
        }
        let mapped = row["nodes_id"].as_str();
        if let Some(id) = mapped {
            assert!(registry.contains(id), "{name}: unknown NODES ID {id}");
        }
        if matches!(
            status,
            "VERIFIED" | "PARTIAL" | "APPROXIMATE" | "IMPLEMENTED"
        ) {
            assert!(mapped.is_some(), "{name}: status requires a mapped node");
        }
        if status == "VERIFIED" {
            // A real build/GUID and archived oracle evidence are mandatory.
            assert!(
                row["exact_build"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty())
            );
            assert!(row["component_guid"].is_string());
            assert_eq!(row["test_status"], "GH_REFERENCE_PASSED");
            let evidence = row["oracle_evidence"]
                .as_str()
                .expect("VERIFIED requires evidence");
            let relative = std::path::Path::new(evidence);
            assert!(
                relative
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_))),
                "{name}: evidence must be a repository-relative path"
            );
            assert!(
                evidence.starts_with("docs/compatibility/oracles/")
                    || evidence.starts_with("tests/fixtures/grasshopper/"),
                "{name}: reference evidence belongs in an explicit oracle fixture directory"
            );
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
            let contents = std::fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("{name}: missing reference evidence: {e}"));
            let oracle: Json = serde_json::from_str(&contents)
                .unwrap_or_else(|e| panic!("{name}: reference evidence is not JSON: {e}"));
            assert_eq!(oracle["version_family"], row["version_family"]);
            assert_eq!(oracle["exact_build"], row["exact_build"]);
            assert_eq!(oracle["component_guid"], row["component_guid"]);
            let cases = oracle["cases"]
                .as_array()
                .filter(|cases| !cases.is_empty())
                .expect("reference evidence requires actual test cases");
            for case in cases {
                for field in ["input", "expected", "actual", "comparison"] {
                    assert!(
                        case.get(field).is_some(),
                        "{name}: oracle case missing {field}"
                    );
                }
                assert_eq!(
                    case["status"], "PASS",
                    "{name}: reference case did not pass"
                );
            }
        }
        assert!(
            row["reference_url"]
                .as_str()
                .unwrap()
                .starts_with("https://")
        );
    }
    assert!(catalog["gh2"]["components"].is_array());
}

#[test]
fn independent_number_to_list_tree_and_save_contract() {
    let mut graph = Graph::default();
    let slider = add(&mut graph, NodeKind::Number);
    let series = add(&mut graph, NodeKind::Series);
    let graft = add(&mut graph, NodeKind::Graft);
    let flatten = add(&mut graph, NodeKind::Flatten);
    let sum = add(&mut graph, NodeKind::Add);
    set(&mut graph, slider, "value", 2.);
    set(&mut graph, series, "step", 3.);
    set(&mut graph, series, "count", 4.);
    set(&mut graph, sum, "b", -2.);
    graph.connect(slider, series, "start").unwrap();
    graph.connect(series, graft, "geometry").unwrap();
    graph.connect(graft, flatten, "geometry").unwrap();
    graph.connect(flatten, sum, "a").unwrap();
    let mut eval = Evaluator::default();
    let first = eval.evaluate(&graph, &|| false);
    let expected = vec![0., 3., 6., 9.];
    assert_eq!(numbers(first.outputs[&sum].as_ref().unwrap()), expected);
    let grafted = first.outputs[&graft].as_ref().unwrap();
    assert_eq!(grafted.branches.len(), 4);
    for (i, n) in [2., 5., 8., 11.].into_iter().enumerate() {
        assert_eq!(grafted.branches[&vec![0, i as u32]], vec![Value::Number(n)]);
    }
    assert_eq!(first.outputs[&flatten].as_ref().unwrap().branches.len(), 1);
    let project = Project::new("数列と枝", graph.clone());
    let decoded: Project = serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
    assert_eq!(project, decoded);
    let fresh = Evaluator::default().evaluate(&decoded.graph, &|| false);
    assert_eq!(fresh.outputs, first.outputs);
    let warm = eval.evaluate(&graph, &|| false);
    assert_eq!(warm.cached, 5);
    assert_eq!(warm.computed, 0);
    set(&mut graph, slider, "value", 7.);
    let changed = eval.evaluate(&graph, &|| false);
    assert_eq!(
        numbers(changed.outputs[&sum].as_ref().unwrap()),
        vec![5., 8., 11., 14.]
    );
}

#[test]
fn invalid_inputs_and_cancelled_results_do_not_reuse_stale_values() {
    let mut graph = Graph::default();
    let divide = add(&mut graph, NodeKind::Divide);
    let add_id = add(&mut graph, NodeKind::Add);
    let unrelated = add(&mut graph, NodeKind::Number);
    graph.connect(divide, add_id, "a").unwrap();
    let mut eval = Evaluator::default();
    let initial = eval.evaluate(&graph, &|| false);
    assert!(initial.outputs[&add_id].is_ok());
    set(&mut graph, divide, "b", 0.);
    let broken = eval.evaluate(&graph, &|| false);
    assert!(broken.outputs[&divide].is_err());
    assert!(broken.outputs[&add_id].is_err());
    assert!(broken.outputs[&unrelated].is_ok());
    set(&mut graph, divide, "b", 2.);
    assert!(eval.evaluate(&graph, &|| true).cancelled);
    let repaired = eval.evaluate(&graph, &|| false);
    assert_eq!(
        numbers(repaired.outputs[&add_id].as_ref().unwrap()),
        vec![10.5]
    );
}

#[test]
fn node_budget_is_a_rejection_not_a_false_large_graph_success() {
    let mut graph = Graph::default();
    for _ in 0..MAX_NODES {
        add(&mut graph, NodeKind::Number);
    }
    let before = graph.clone();
    assert!(graph.add(NodeKind::Number, [0., 0.]).is_err());
    assert_eq!(graph, before);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(result.outputs.len(), MAX_NODES);
    assert!(result.outputs.values().all(Result::is_ok));
    // Hostile deserialized input that bypassed Graph::add is also rejected.
    let mut oversized = graph;
    let template = oversized.nodes[0].clone();
    while oversized.nodes.len() <= MAX_NODES {
        let mut node = template.clone();
        node.id = oversized.next_id;
        oversized.next_id += 1;
        oversized.nodes.push(node);
    }
    assert!(oversized.validate().is_err());
}

#[test]
fn reroute_dot_passes_values_through_and_new_kinds_keep_snake_case_ids() {
    let mut graph = Graph::default();
    let slider = add(&mut graph, NodeKind::Number);
    let dot = add(&mut graph, NodeKind::Reroute);
    let sum = add(&mut graph, NodeKind::Add);
    set(&mut graph, slider, "value", 5.);
    graph.connect(slider, dot, "value").unwrap();
    graph.connect(dot, sum, "a").unwrap();
    assert!(!graph.node(dot).unwrap().preview);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(numbers(result.outputs[&dot].as_ref().unwrap()), vec![5.]);
    assert_eq!(numbers(result.outputs[&sum].as_ref().unwrap()), vec![15.]);
    for (kind, id) in [
        (NodeKind::Reroute, "reroute"),
        (NodeKind::MathSquareRoot, "math_square_root"),
        (NodeKind::GateXnor, "gate_xnor"),
        (NodeKind::PointPolar, "point_polar"),
        (NodeKind::CurveAreaCentroid, "curve_area_centroid"),
        (NodeKind::RotateDirection, "rotate_direction"),
        (NodeKind::ProjectToZ, "project_to_z"),
    ] {
        assert_eq!(node_id(kind), id);
    }
}

#[test]
fn new_standard_components_evaluate_in_a_graph() {
    let mut graph = Graph::default();
    let value = add(&mut graph, NodeKind::Number);
    let root = add(&mut graph, NodeKind::MathSquareRoot);
    let polar = add(&mut graph, NodeKind::PointPolar);
    set(&mut graph, value, "value", 16.);
    graph.connect(value, root, "x").unwrap();
    graph.connect(root, polar, "radius").unwrap();
    set(&mut graph, polar, "angle", 90.);
    set(&mut graph, polar, "elevation", 0.);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(numbers(result.outputs[&root].as_ref().unwrap()), vec![4.]);
    let tree = result.outputs[&polar].as_ref().unwrap();
    match tree.branches.values().flatten().next() {
        Some(Value::Point(p)) => assert!((p[1] - 4.).abs() < 1e-9 && p[0].abs() < 1e-9),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn standard_logic_gates_validate_both_operands() {
    for kind in [NodeKind::GateNand, NodeKind::GateNor, NodeKind::GateXnor] {
        for valid in [0., 1.] {
            for invalid in [-1., 0.5, 2.] {
                let valid = Value::Number(valid);
                let invalid = Value::Number(invalid);
                assert!(nodes::gh_gaps::run_item(kind, &[&valid, &invalid], &|| false).is_err());
                assert!(nodes::gh_gaps::run_item(kind, &[&invalid, &valid], &|| false).is_err());
            }
        }
    }
}

#[test]
fn standard_polygon_area_and_centroid_survive_large_translation() {
    for offset in [0., 1e9, -1e9] {
        for reversed in [false, true] {
            let mut points = vec![
                [offset, offset, 0.],
                [offset + 4., offset, 0.],
                [offset + 4., offset + 2., 0.],
                [offset, offset + 2., 0.],
            ];
            if reversed {
                points.reverse();
            }
            let curve = Value::Curve(std::sync::Arc::new(nodes::model::Curve {
                points,
                closed: true,
                geometry: None,
            }));
            let area = nodes::gh_gaps::run_item(NodeKind::CurveArea, &[&curve], &|| false).unwrap();
            assert_eq!(area, vec![Value::Number(8.)]);
            let centroid =
                nodes::gh_gaps::run_item(NodeKind::CurveAreaCentroid, &[&curve], &|| false)
                    .unwrap();
            assert_eq!(centroid, vec![Value::Point([offset + 2., offset + 1., 0.])]);
        }
    }
}

#[test]
fn second_standard_batch_keeps_snake_case_ids_and_evaluates() {
    for (kind, id) in [
        (NodeKind::MathIntDivide, "math_int_divide"),
        (NodeKind::SetFibonacci, "set_fibonacci"),
        (NodeKind::SetSortByKeys, "set_sort_by_keys"),
        (NodeKind::PointCullDuplicates, "point_cull_duplicates"),
        (NodeKind::CurveJoin, "curve_join"),
        (NodeKind::MoveAway, "move_away"),
        (NodeKind::MeshSplitParts, "mesh_split_parts"),
        (NodeKind::DisplayBoundingBox, "display_bounding_box"),
        (NodeKind::SurfaceBoundary, "surface_boundary"),
    ] {
        assert_eq!(node_id(kind), id);
    }
    let mut graph = Graph::default();
    let fib = add(&mut graph, NodeKind::SetFibonacci);
    set(&mut graph, fib, "count", 6.);
    let tail = add(&mut graph, NodeKind::SetSplitTail);
    set(&mut graph, tail, "index", 2.);
    graph.connect(fib, tail, "list").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        numbers(result.outputs[&fib].as_ref().unwrap()),
        vec![0., 1., 1., 2., 3., 5.]
    );
    assert_eq!(
        numbers(result.outputs[&tail].as_ref().unwrap()),
        vec![1., 2., 3., 5.]
    );
}

#[test]
fn maths_batch_keeps_snake_case_ids_and_evaluates_in_a_graph() {
    for (kind, id) in [
        (NodeKind::MathGateMajority, "math_gate_majority"),
        (NodeKind::MathLargerOrEqual, "math_larger_or_equal"),
        (NodeKind::MathRightTriangle, "math_right_triangle"),
        (NodeKind::MathMassAddition, "math_mass_addition"),
        (NodeKind::MathDivideDomain2, "math_divide_domain2"),
        (NodeKind::MathBounds2d, "math_bounds2d"),
        (NodeKind::MatrixSwapRows, "matrix_swap_rows"),
    ] {
        assert_eq!(node_id(kind), id);
    }
    let mut graph = Graph::default();
    let series = add(&mut graph, NodeKind::Series);
    set(&mut graph, series, "start", 1.);
    set(&mut graph, series, "step", 1.);
    set(&mut graph, series, "count", 4.);
    let running = add(&mut graph, NodeKind::MathMassAddition);
    graph.connect(series, running, "values").unwrap();
    let differences = add(&mut graph, NodeKind::MathRelativeDifferences);
    graph.connect(running, differences, "values").unwrap();
    // Defaults: b = 3 and c = 5, so the missing side a is 4.
    let triangle = add(&mut graph, NodeKind::MathRightTriangle);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        numbers(result.outputs[&running].as_ref().unwrap()),
        vec![1., 3., 6., 10.]
    );
    assert_eq!(
        numbers(result.outputs[&differences].as_ref().unwrap()),
        vec![2., 3., 4.]
    );
    let solved = numbers(result.outputs[&triangle].as_ref().unwrap());
    assert_eq!(solved.len(), 5);
    assert!((solved[2] - 4.).abs() < 1e-9 && (solved[0] + solved[1] - 90.).abs() < 1e-9);
}

// ---- Golden values for issue #210 -----------------------------------------
// Grasshopper was not run here. Every expected value is a closed form worked
// out by hand from the component definition, so a failure means NODES disagrees
// with the maths or with the documented rule, not with a copied GH output.

fn assert_near(got: f64, want: f64, rel: f64) {
    let tol = rel * want.abs().max(1.);
    assert!((got - want).abs() <= tol, "got {got}, want {want}");
}

fn golden_nums(xs: &[f64]) -> Vec<Value> {
    xs.iter().map(|&x| Value::Number(x)).collect()
}

fn golden_as_nums(values: &[Value]) -> Vec<f64> {
    values.iter().map(|v| v.number().unwrap()).collect()
}

/// `got` is a cyclic rotation of `base` (same length, same order, any start).
fn is_rotation_of(got: &[f64], base: &[f64]) -> bool {
    got.len() == base.len()
        && (0..base.len()).any(|k| (0..base.len()).all(|i| got[i] == base[(i + k) % base.len()]))
}

#[test]
fn golden_series_range_and_divide_split_values_are_exact() {
    let mut g = Graph::default();
    let series = add(&mut g, NodeKind::Series);
    set(&mut g, series, "start", 3.);
    set(&mut g, series, "step", -0.5);
    set(&mut g, series, "count", 4.);
    // Range with 4 steps gives 5 values including both ends: -1 + 2*i/4.
    let range = add(&mut g, NodeKind::GhRange);
    set(&mut g, range, "start", -1.);
    set(&mut g, range, "end", 1.);
    set(&mut g, range, "steps", 4.);
    let divide = add(&mut g, NodeKind::Divide);
    set(&mut g, divide, "a", 7.);
    set(&mut g, divide, "b", 2.);
    let ev = Evaluator::default().evaluate(&g, &|| false);
    assert_eq!(
        numbers(ev.outputs[&series].as_ref().unwrap()),
        vec![3., 2.5, 2., 1.5]
    );
    assert_eq!(
        numbers(ev.outputs[&range].as_ref().unwrap()),
        vec![-1., -0.5, 0., 0.5, 1.]
    );
    assert_eq!(numbers(ev.outputs[&divide].as_ref().unwrap()), vec![3.5]);
}

// Public GH1 sequence semantics, with literal expectations independent of
// the implementation's interpolation and generation formulas.
fn assert_sequence_values(kind: NodeKind, settings: &[(&str, f64)], expected: &[f64]) {
    let mut graph = Graph::default();
    let id = add(&mut graph, kind);
    for &(key, value) in settings {
        set(&mut graph, id, key, value);
    }
    graph.validate().unwrap();
    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    let tree = evaluated.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), expected.len());
    assert_eq!(numbers(tree).as_slice(), expected);
}

#[test]
fn gh1_range_catalog_maps_to_steps_not_legacy_count() {
    let catalog: Json =
        serde_json::from_str(include_str!("../docs/compatibility/gh_catalog.json")).unwrap();
    let components = catalog["components"].as_array().unwrap();
    for (name, kind) in [("Range", NodeKind::GhRange), ("Series", NodeKind::Series)] {
        let row = components
            .iter()
            .find(|row| row["name"] == name && row["category"] == "Sets")
            .unwrap();
        assert_eq!(row["nodes_id"], Json::String(node_id(kind)));
    }
    assert_eq!(node_id(NodeKind::Range), "range");
    assert_ne!(node_id(NodeKind::GhRange), node_id(NodeKind::Range));
}

#[test]
fn gh_range_directed_equal_and_single_segment_domains() {
    use NodeKind::GhRange;

    assert_sequence_values(
        GhRange,
        &[("start", 8.), ("end", -4.), ("steps", 4.)],
        &[8., 5., 2., -1., -4.],
    );
    assert_sequence_values(
        GhRange,
        &[("start", -4.), ("end", 8.), ("steps", 4.)],
        &[-4., -1., 2., 5., 8.],
    );
    assert_sequence_values(
        GhRange,
        &[("start", 2.5), ("end", 2.5), ("steps", 3.)],
        &[2.5, 2.5, 2.5, 2.5],
    );
    assert_sequence_values(
        GhRange,
        &[("start", 0.1), ("end", -0.9), ("steps", 1.)],
        &[0.1, -0.9],
    );
}

#[test]
fn gh_series_positive_negative_zero_step_and_singleton() {
    use NodeKind::Series;

    assert_sequence_values(
        Series,
        &[("start", -2.), ("step", 1.25), ("count", 4.)],
        &[-2., -0.75, 0.5, 1.75],
    );
    assert_sequence_values(
        Series,
        &[("start", 1.5), ("step", -2.25), ("count", 4.)],
        &[1.5, -0.75, -3., -5.25],
    );
    assert_sequence_values(
        Series,
        &[("start", -3.), ("step", 0.), ("count", 3.)],
        &[-3., -3., -3.],
    );
    assert_sequence_values(
        Series,
        &[("start", 7.25), ("step", -9.), ("count", 1.)],
        &[7.25],
    );
}

#[test]
fn legacy_range_preserves_count_and_singleton_contract() {
    use NodeKind::Range;

    assert_sequence_values(
        Range,
        &[("start", 8.), ("end", -4.), ("count", 4.)],
        &[8., 4., 0., -4.],
    );
    assert_sequence_values(
        Range,
        &[("start", 7.25), ("end", -99.), ("count", 1.)],
        &[7.25],
    );
}

#[test]
fn golden_circle_circumference_is_two_pi_r() {
    let n = 64;
    for r in [0.5, 2., 17.5] {
        let points = (0..n)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / n as f64;
                [r * t.cos(), r * t.sin(), 0.]
            })
            .collect();
        let geometry =
            nodes::curve_geometry::CurveGeometry::circle([0.; 3], [0., 0., 1.], r).unwrap();
        let curve = Value::Curve(std::sync::Arc::new(nodes::model::Curve {
            points,
            closed: true,
            geometry: Some(geometry),
        }));
        let out =
            nodes::curve_nodes::run_item(NodeKind::CurveLength, &[&curve], &|| false).unwrap();
        assert_near(out[0].number().unwrap(), std::f64::consts::TAU * r, 1e-6);
    }
}

#[test]
fn golden_exact_sphere_volume_is_four_thirds_pi_r_cubed() {
    for r in [1., 3.] {
        let sphere =
            nodes::nurbs_nodes::run(NodeKind::ExactSphere, &[&Value::Number(r)], &|| false)
                .unwrap();
        let volume =
            nodes::nurbs_nodes::run(NodeKind::ExactVolume, &[&sphere[0]], &|| false).unwrap();
        let want = 4. / 3. * std::f64::consts::PI * r.powi(3);
        // The kernel measures volume numerically: at r = 1 it is about 7e-5 low.
        // Use the same 1e-3 band as the closed-form tests in nurbs_exactness_regressions.
        assert_near(volume[0].number().unwrap(), want, 1e-3);
    }
}

#[test]
fn golden_vector_nodes_match_hand_computed_values() {
    let run = |kind: NodeKind, args: &[Value]| -> Vec<Value> {
        let refs: Vec<&Value> = args.iter().collect();
        nodes::math_nodes::run_item(kind, &refs, &|| false).unwrap()
    };
    let p = |x: f64, y: f64, z: f64| Value::Point([x, y, z]);
    assert_eq!(
        run(NodeKind::VectorLength, &[p(3., 4., 0.)]),
        vec![Value::Number(5.)]
    );
    assert_eq!(
        run(NodeKind::DotProduct, &[p(1., 2., 3.), p(4., 5., 6.)]),
        vec![Value::Number(32.)]
    );
    assert_eq!(
        run(NodeKind::CrossProduct, &[p(1., 0., 0.), p(0., 1., 0.)]),
        vec![p(0., 0., 1.)]
    );
    // (1, 2, 2) has length 3.
    let built = run(
        NodeKind::ConstructVector,
        &[Value::Number(1.), Value::Number(2.), Value::Number(2.)],
    );
    assert_eq!(run(NodeKind::VectorLength, &built), vec![Value::Number(3.)]);
    // (0, 3, 4) / 5 = (0, 0.6, 0.8).
    let unit = run(NodeKind::Unitize, &[p(0., 3., 4.)]);
    let [ux, uy, uz] = match unit.as_slice() {
        [Value::Point(v)] => *v,
        other => panic!("unexpected unitize output {other:?}"),
    };
    assert_near(ux, 0., 1e-12);
    assert_near(uy, 0.6, 1e-12);
    assert_near(uz, 0.8, 1e-12);
}

#[test]
fn golden_shift_list_with_wrap_is_a_cyclic_rotation_modulo_length() {
    let run = |lists: &[Vec<Value>]| -> Vec<Value> {
        let refs: Vec<&[Value]> = lists.iter().map(Vec::as_slice).collect();
        nodes::gh_nodes::run_list(NodeKind::ShiftList, &refs, &|| false).unwrap()
    };
    let base = [1., 2., 3., 4.];
    // The offset is taken modulo the length, so 0, 4 and -4 change nothing.
    for offset in [0., 4., -4.] {
        let got = run(&[
            golden_nums(&base),
            golden_nums(&[offset]),
            golden_nums(&[1.]),
        ]);
        assert_eq!(got, golden_nums(&base), "offset {offset}");
    }
    // Other offsets keep every item once and only change the order.
    for offset in [1., -1., 3.] {
        let got = golden_as_nums(&run(&[
            golden_nums(&base),
            golden_nums(&[offset]),
            golden_nums(&[1.]),
        ]));
        assert!(is_rotation_of(&got, &base), "offset {offset}: {got:?}");
        assert_ne!(got, base.to_vec(), "offset {offset} must move items");
    }
}

#[test]
fn golden_cull_pattern_repeats_and_partitions_the_list() {
    let run = |lists: &[Vec<Value>]| -> Vec<f64> {
        let refs: Vec<&[Value]> = lists.iter().map(Vec::as_slice).collect();
        let out = nodes::gh_nodes::run_list(NodeKind::CullPattern, &refs, &|| false).unwrap();
        golden_as_nums(&out)
    };
    let list = golden_nums(&[1., 2., 3., 4., 5., 6.]);
    let p = run(&[list.clone(), golden_nums(&[1., 0., 0.])]);
    let q = run(&[list.clone(), golden_nums(&[0., 1., 1.])]);
    // Complementary masks keep disjoint sets that together cover the list.
    let mut all: Vec<f64> = p.iter().chain(&q).copied().collect();
    all.sort_by(|a, b| a.total_cmp(b));
    assert_eq!(all, vec![1., 2., 3., 4., 5., 6.]);
    // A 3-item mask on 6 items repeats: membership of item v equals that of v + 3.
    for v in [1., 2., 3.] {
        assert_eq!(p.contains(&v), p.contains(&(v + 3.)), "mask p, item {v}");
        assert_eq!(q.contains(&v), q.contains(&(v + 3.)), "mask q, item {v}");
    }
}

#[test]
fn golden_list_order_index_and_bounds_rules() {
    let run = |kind: NodeKind, lists: &[Vec<Value>]| -> Vec<Value> {
        let refs: Vec<&[Value]> = lists.iter().map(Vec::as_slice).collect();
        nodes::gh_nodes::run_list(kind, &refs, &|| false).unwrap()
    };
    assert_eq!(
        run(NodeKind::ReverseList, &[golden_nums(&[1., 2., 3., 4.])]),
        golden_nums(&[4., 3., 2., 1.])
    );
    assert_eq!(
        run(NodeKind::SortList, &[golden_nums(&[3., 1., 2.])]),
        golden_nums(&[1., 2., 3.])
    );
    // Zero-based index 2 of [10, 20, 30, 40] is 30.
    assert_eq!(
        run(
            NodeKind::ListItem,
            &[
                golden_nums(&[10., 20., 30., 40.]),
                golden_nums(&[2.]),
                golden_nums(&[0.])
            ]
        ),
        golden_nums(&[30.])
    );
    assert_eq!(
        run(NodeKind::Bounds, &[golden_nums(&[3., -1., 7., 2.])]),
        golden_nums(&[-1., 7.])
    );
}

#[test]
fn golden_graft_then_flatten_gives_one_path_per_item_and_restores_order() {
    let tree = Tree {
        branches: std::collections::BTreeMap::from([(vec![0], golden_nums(&[1., 2., 3.]))]),
    };
    let grafted = nodes::data_tree::graft(&tree).unwrap();
    let paths: Vec<Vec<u32>> = grafted.branches.keys().cloned().collect();
    assert_eq!(paths, vec![vec![0, 0], vec![0, 1], vec![0, 2]]);
    for (i, values) in grafted.branches.values().enumerate() {
        assert_eq!(values, &golden_nums(&[(i + 1) as f64]));
    }
    let flat = nodes::data_tree::flatten(&grafted).unwrap();
    assert_eq!(
        flat.branches,
        std::collections::BTreeMap::from([(vec![0], golden_nums(&[1., 2., 3.]))])
    );
}

#[cfg(test)]
mod remap_finite_graph {
    use nodes::{
        engine::Evaluator,
        gh_nodes::run_list,
        model::{Graph, NodeKind, Tree, Value},
        persistence::{Project, decode_project},
    };

    fn numbers(xs: &[f64]) -> Vec<Value> {
        xs.iter().copied().map(Value::Number).collect()
    }

    #[test]
    fn remap_recovers_finite_extreme_range_after_save_reload() {
        let max = f64::MAX;
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let remap = graph.add(NodeKind::Remap, [0.; 2]).unwrap();
        let numerical = Tree {
            branches: [
                (vec![2, 3], numbers(&[0., max / 2., -max / 2., -max, max])),
                (vec![4], numbers(&[6., 7., 8.])),
                (vec![6, 0], numbers(&[99.])),
                (vec![9], vec![]),
            ]
            .into(),
        };
        graph.bake_node(source, &numerical).unwrap();
        graph.connect(source, remap, "values").unwrap();
        let bytes = serde_json::to_vec(&Project::new("remap finite ranges", graph)).unwrap();
        let graph = decode_project(&bytes).unwrap().graph;
        let actual = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            actual.outputs[&remap],
            Ok(Tree {
                branches: [
                    (vec![2, 3], numbers(&[0.5, 0.75, 0.25, 0., 1.])),
                    (vec![4], numbers(&[0., 0.5, 1.])),
                    (vec![6, 0], numbers(&[0.5])),
                    (vec![9], vec![]),
                ]
                .into(),
            }),
        );
    }

    #[test]
    fn remap_extreme_midpoint_neither_collapses_nor_clears_another_range() {
        let max = f64::MAX;
        let a = numbers(&[-max, 0., max]);
        let b = numbers(&[5., 6., 7.]);
        let off = numbers(&[0.]);
        let on = numbers(&[1.]);
        let run = |values| {
            run_list(
                NodeKind::Remap,
                &[values, &off, &on, &off, &off, &on, &off],
                &|| false,
            )
        };
        assert_eq!(run(&a), Ok(numbers(&[0., 0.5, 1.])));
        assert_eq!(run(&b), Ok(numbers(&[0., 0.5, 1.])));
        assert_eq!(run(&[]), Ok(vec![]));
    }

    #[test]
    fn remap_keeps_reversed_range_and_clamping() {
        let max = f64::MAX;
        let values = numbers(&[max, max / 2., 0., -max / 2., -max]);
        let off = numbers(&[0.]);
        let on = numbers(&[1.]);
        let hi = numbers(&[max]);
        let lo = numbers(&[-max / 2.]);
        let run = |clamp: &[Value]| {
            run_list(
                NodeKind::Remap,
                &[&values, &off, &on, &on, &hi, &lo, clamp],
                &|| false,
            )
        };
        let expect = [0., 1. / 3., 2. / 3., 1., 4. / 3.];
        for (clamp, want) in [(&off, expect), (&on, [0., 1. / 3., 2. / 3., 1., 1.])] {
            let got = run(clamp).unwrap();
            assert_eq!(got.len(), want.len());
            for (g, want) in got.iter().zip(want) {
                assert!((g.number().unwrap() - want).abs() <= f64::EPSILON);
            }
        }
    }
}

// Sort By Keys signed-zero regressions (PR 473)
mod sort_keys_graph_regressions {
    use nodes::engine::Evaluator;
    use nodes::gh_gaps2::run_list;
    use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
    use nodes::persistence::{Project, decode_project};

    fn numbers(n: &[f64]) -> Vec<Value> {
        n.iter().copied().map(Value::Number).collect()
    }

    fn bake(graph: &mut Graph, values: &[f64]) -> NodeId {
        let node = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let tree = Tree {
            branches: [(vec![2, 3], numbers(values)), (vec![8], vec![])].into(),
        };
        graph.bake_node(node, &tree).unwrap();
        node
    }

    #[test]
    fn signed_zero_equal_keys_keep_their_input_order_after_native_reload() {
        let mut graph = Graph::default();
        let values = bake(&mut graph, &[11., 22., 33., 44., 55., 66.]);
        let keys = bake(&mut graph, &[1., 0., -1., -0., 0., 1.]);
        let sort = graph.add(NodeKind::SetSortByKeys, [0.; 2]).unwrap();
        graph.connect(values, sort, "values").unwrap();
        graph.connect(keys, sort, "keys").unwrap();
        let bytes = serde_json::to_vec(&Project::new("equal sort keys", graph)).unwrap();
        let loaded = decode_project(&bytes).unwrap();

        let result = Evaluator::default().evaluate(&loaded.graph, &|| false);
        let actual_keys = &result.outputs[&keys].as_ref().unwrap().branches[&vec![2, 3]];
        assert!(!actual_keys[1].number().unwrap().is_sign_negative());
        assert!(actual_keys[3].number().unwrap().is_sign_negative());
        assert_eq!(
            result.outputs[&sort].as_ref().unwrap().branches,
            [
                (vec![2, 3], numbers(&[33., 22., 44., 55., 11., 66.])),
                (vec![8], vec![])
            ]
            .into(),
        );
    }

    #[test]
    fn direct_stable_sort_keeps_numeric_order_and_validates_keys() {
        let data = numbers(&[10., 20., 30., 40.]);
        let keys = numbers(&[0., -0., -2., 0.]);
        assert_eq!(
            run_list(NodeKind::SetSortByKeys, &[&data, &keys], &|| false),
            Ok(numbers(&[30., 10., 20., 40.]))
        );
        assert!(run_list(NodeKind::SetSortByKeys, &[&data, &keys[..2]], &|| false).is_err());
        let bad = numbers(&[0., f64::NAN, -2., 0.]);
        assert!(run_list(NodeKind::SetSortByKeys, &[&data, &bad], &|| false).is_err());
    }
}

// Set Stack count regressions (PR 455)
mod set_stack_graph_regressions {
    use nodes::engine::Evaluator;
    use nodes::gh_gaps2::run_list;
    use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
    use nodes::persistence::{Project, decode_project};

    fn nums(items: &[f64]) -> Vec<Value> {
        items.iter().copied().map(Value::Number).collect()
    }

    fn baked(graph: &mut Graph, values: &[f64]) -> NodeId {
        let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let tree = Tree {
            branches: [(vec![7, 1], nums(values))].into(),
        };
        graph.bake_node(id, &tree).unwrap();
        id
    }

    #[test]
    fn saved_graph_rejects_fractional_or_negative_counts_without_rounding_them() {
        let mut graph = Graph::default();
        let values = baked(&mut graph, &[10., 20., 30.]);
        let mut targets = Vec::new();
        for counts in [&[2., 0.][..], &[1., 1.5][..], &[-0.25, 2.][..]] {
            let count_source = baked(&mut graph, counts);
            let id = graph.add(NodeKind::SetStack, [0.; 2]).unwrap();
            graph.connect(values, id, "list").unwrap();
            graph.connect(count_source, id, "counts").unwrap();
            targets.push(id);
        }
        let serialized = serde_json::to_vec(&Project::new("set stack counts", graph)).unwrap();
        let reopened = decode_project(&serialized).unwrap();
        let eval = Evaluator::default().evaluate(&reopened.graph, &|| false);
        assert_eq!(
            eval.outputs[&targets[0]].as_ref().unwrap().branches,
            [(vec![7, 1], nums(&[10., 10., 30., 30.]))].into(),
        );
        assert_eq!(
            [&eval.outputs[&targets[1]], &eval.outputs[&targets[2]]],
            [
                &Err("枝 {7;1}: 回数は 0 以上の整数にしてください。".into()),
                &Err("枝 {7;1}: 回数は 0 以上の整数にしてください。".into()),
            ],
        );
    }

    #[test]
    fn direct_stack_keeps_integer_and_output_budget_contracts() {
        let data = nums(&[7.]);
        let stop = || false;
        for count in [1.5, -0.25, MAX_ITEMS as f64 + 0.25] {
            let values = nums(&[count]);
            assert_eq!(
                run_list(NodeKind::SetStack, &[&data, &values], &stop),
                Err("回数は 0 以上の整数にしてください。".into()),
            );
        }
        assert_eq!(
            run_list(NodeKind::SetStack, &[&data, &nums(&[-0.])], &stop),
            Ok(Vec::new()),
        );
        let largest = nums(&[MAX_ITEMS as f64]);
        assert_eq!(
            run_list(NodeKind::SetStack, &[&data, &largest], &stop)
                .unwrap()
                .len(),
            MAX_ITEMS
        );
        assert!(run_list(NodeKind::SetStack, &[&nums(&[1., 2.]), &largest], &stop).is_err());
    }
}
