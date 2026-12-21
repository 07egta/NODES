use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind, Value},
    persistence,
};
use std::path::PathBuf;

#[test]
fn generative_examples_load_evaluate_and_react_to_changes() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/generative");
    let mut count = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("morph") {
            continue;
        }
        let project = persistence::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let mut evaluator = Evaluator::default();
        let result = evaluator.evaluate(&project.graph, &|| false);
        for (id, output) in &result.outputs {
            assert!(output.is_ok(), "{path:?} {id}: {output:?}");
        }
        let id = project
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Output)
            .unwrap()
            .id;
        let tree = result.outputs[&id].as_ref().unwrap();
        assert!(tree.item_count() > 0, "{path:?} empty output");
        assert!(
            tree.branches
                .values()
                .flatten()
                .all(|v| !matches!(v, Value::Number(_)))
        );
        count += 1;
    }
    assert_eq!(count, 11);

    let mut graph = Graph::default();
    let grid = graph.add(NodeKind::RectGrid, [0., 0.]).unwrap();
    let mut eval = Evaluator::default();
    let before = eval.evaluate(&graph, &|| false).outputs[&grid]
        .clone()
        .unwrap();
    graph.node_mut(grid).unwrap().params.insert("nx".into(), 3.);
    let after = eval.evaluate(&graph, &|| false).outputs[&grid]
        .clone()
        .unwrap();
    assert_ne!(before, after);
    assert_eq!(after.item_count(), 18);
}

#[test]
fn shape_morph_example_interpolates_unequal_curve_samples_and_preserves_endpoints() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/generative/11-curve-shape-morph.morph");
    let mut project = persistence::load(&path).unwrap();
    let mut evaluator = Evaluator::default();
    let evaluated = evaluator.evaluate(&project.graph, &|| false);
    let curve = |result: &nodes::engine::Evaluation, id| {
        let tree = result.outputs[&id].as_ref().unwrap();
        match &tree.branches.values().next().unwrap()[0] {
            Value::Curve(curve) => curve.clone(),
            other => panic!("expected a curve, got {other:?}"),
        }
    };
    let line = curve(&evaluated, 2);
    let arc = curve(&evaluated, 4);
    let blended = curve(&evaluated, 6);
    assert_ne!(line.points.len(), arc.points.len());
    assert_eq!(blended.points.len(), arc.points.len());
    assert!(blended.geometry.is_none());
    assert!(!blended.closed);
    for (got, want) in [
        (blended.points[0], [20., 0., 20.]),
        (blended.points[blended.points.len() / 2], [0., 10., 20.]),
        (*blended.points.last().unwrap(), [-20., 0., 20.]),
    ] {
        for (actual, expected) in got.into_iter().zip(want) {
            assert!((actual - expected).abs() < 1e-9, "{got:?} != {want:?}");
        }
    }

    for (t, source) in [(0., line), (1., arc)] {
        project
            .graph
            .node_mut(5)
            .unwrap()
            .params
            .insert("t".into(), t);
        let evaluated = evaluator.evaluate(&project.graph, &|| false);
        assert_eq!(curve(&evaluated, 6), source);
    }
}

#[test]
fn generative_list_nodes_keep_grafted_branch_paths() {
    let mut graph = Graph::default();
    let grid = graph.add(NodeKind::RectGrid, [0., 0.]).unwrap();
    let node = graph.node_mut(grid).unwrap();
    node.params.insert("nx".into(), 2.);
    node.params.insert("ny".into(), 2.);
    let graft = graph.add(NodeKind::Graft, [200., 0.]).unwrap();
    graph.connect(grid, graft, "geometry").unwrap();
    let origin = graph.add(NodeKind::Point, [0., 300.]).unwrap();
    let attr = graph.add(NodeKind::MultiAttractor, [400., 0.]).unwrap();
    graph.connect(graft, attr, "points").unwrap();
    graph.connect(origin, attr, "targets").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let out = result.outputs[&attr].as_ref().unwrap();
    assert_eq!(out.branches.len(), 4);
    for k in 0..4 {
        assert_eq!(out.branches[&vec![0, k]].len(), 1);
    }
    assert_eq!(out.branches[&vec![0, 0]], vec![Value::Number(0.)]);
}

#[test]
fn new_nodes_have_registered_search_and_unique_input_keys() {
    for kind in NodeKind::all() {
        let spec = kind.spec();
        assert!(!spec.label.is_empty());
        let keys = spec
            .inputs
            .iter()
            .map(|i| i.key)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys.len(), spec.inputs.len(), "{kind:?}");
    }
}

#[test]
fn generative_kinds_have_stable_serialized_names_and_registry_entries() {
    let pairs = [
        (NodeKind::RectGrid, "rect_grid"),
        (NodeKind::TriangularGrid, "triangular_grid"),
        (NodeKind::HexGrid, "hex_grid"),
        (NodeKind::RadialGrid, "radial_grid"),
        (NodeKind::HexPanels, "hex_panels"),
        (NodeKind::TriPanels, "tri_panels"),
        (NodeKind::Voronoi2d, "voronoi2d"),
        (NodeKind::ConvexHull2d, "convex_hull2d"),
        (NodeKind::ClosestPoint, "closest_point"),
        (NodeKind::MultiAttractor, "multi_attractor"),
        (NodeKind::CurveAttractor, "curve_attractor"),
        (NodeKind::GridArray, "grid_array"),
        (NodeKind::PointArray, "point_array"),
        (NodeKind::Rotate3d, "rotate3d"),
        (NodeKind::Shear, "shear"),
        (NodeKind::Taper, "taper"),
        (NodeKind::FractalTree, "fractal_tree"),
        (NodeKind::CylinderWrap, "cylinder_wrap"),
        (NodeKind::Delaunay2d, "delaunay2d"),
        (NodeKind::PopulateMesh, "populate_mesh"),
        (NodeKind::CurveArray, "curve_array"),
        (NodeKind::NoiseField, "noise_field"),
        (NodeKind::LifeGrid, "life_grid"),
    ];
    for (kind, name) in pairs {
        assert!(NodeKind::all().contains(&kind));
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(json, format!("\"{name}\""));
        assert_eq!(serde_json::from_str::<NodeKind>(&json).unwrap(), kind);
    }
}

#[test]
fn thin_planar_cells_survive_graph_roundtrip_and_share_boundaries() {
    let mut graph = Graph::default();
    let grid = graph.add(NodeKind::RectGrid, [0., 0.]).unwrap();
    let params = &mut graph.node_mut(grid).unwrap().params;
    params.insert("nx".into(), 3.);
    params.insert("ny".into(), 1.);
    params.insert("dx".into(), 0.01);
    let voronoi = graph.add(NodeKind::Voronoi2d, [200., 0.]).unwrap();
    let power = graph.add(NodeKind::PowerDiagram2d, [200., 200.]).unwrap();
    for id in [voronoi, power] {
        let params = &mut graph.node_mut(id).unwrap().params;
        params.insert("width".into(), 100000.);
        params.insert("height".into(), 0.01);
        graph.connect(grid, id, "points").unwrap();
    }

    let saved = serde_json::to_string(&graph).unwrap();
    let restored: Graph = serde_json::from_str(&saved).unwrap();
    let result = Evaluator::default().evaluate(&restored, &|| false);
    let ordinary = result.outputs[&voronoi].as_ref().unwrap();
    let weighted = result.outputs[&power].as_ref().unwrap();
    // Unweighted Power Diagram and Voronoi must describe the same cells. They are
    // separate clipping implementations (the ordinary node uses exact distance
    // signs and canonical crossing endpoints, the power node keeps its shared
    // midpoint clipping), so identical cells can differ by the last bits of an
    // interpolation. Compare geometry at the same 1e-9 tolerance the absolute
    // cell bounds below use; do not require bit-identical f64 results.
    assert_eq!(
        ordinary.branches.keys().collect::<Vec<_>>(),
        weighted.branches.keys().collect::<Vec<_>>()
    );
    for (path, ordinary_cell) in &ordinary.branches {
        let weighted_cell = &weighted.branches[path];
        assert_eq!(ordinary_cell.len(), weighted_cell.len(), "{path:?}");
        for (ordinary_value, weighted_value) in ordinary_cell.iter().zip(weighted_cell) {
            let (Value::Curve(ordinary_curve), Value::Curve(weighted_curve)) =
                (ordinary_value, weighted_value)
            else {
                panic!("expected Voronoi cells at {path:?}");
            };
            assert_eq!(ordinary_curve.closed, weighted_curve.closed, "{path:?}");
            assert_eq!(
                ordinary_curve.points.len(),
                weighted_curve.points.len(),
                "{path:?}"
            );
            for (ordinary_point, weighted_point) in
                ordinary_curve.points.iter().zip(&weighted_curve.points)
            {
                for (ordinary_coordinate, weighted_coordinate) in
                    ordinary_point.iter().zip(weighted_point)
                {
                    assert!(
                        (ordinary_coordinate - weighted_coordinate).abs() < 1e-9,
                        "{path:?}: {ordinary_point:?} != {weighted_point:?}"
                    );
                }
            }
        }
    }
    let values: Vec<_> = ordinary.branches.values().flatten().collect();
    assert_eq!(values.len(), 3);

    let expected = [(-50000., 0.005), (0.005, 0.015), (0.015, 50000.)];
    let mut total = 0.;
    for (value, (left, right)) in values.into_iter().zip(expected) {
        let Value::Curve(curve) = value else {
            panic!("expected a Voronoi cell");
        };
        assert!(curve.closed);
        assert_eq!(curve.points.len(), 4);
        let min_x = curve
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min);
        let max_x = curve
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((min_x - left).abs() < 1e-9);
        assert!((max_x - right).abs() < 1e-9);
        assert!(
            curve
                .points
                .iter()
                .all(|p| (p[1].abs() - 0.005).abs() < 1e-12)
        );
        total += (max_x - min_x) * 0.01;
    }
    assert!((total - 1000.).abs() < 1e-8);
}

mod spatial_noise_contracts {
    use nodes::{
        engine::Evaluator,
        gh_nodes,
        model::{Graph, NodeId, NodeKind, Value},
    };
    use std::f64::consts::PI;

    const H: f64 = 0.001;

    fn set_params(graph: &mut Graph, id: NodeId, values: &[(&str, f64)]) {
        for (key, value) in values {
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert((*key).into(), *value);
        }
    }

    fn one_value(graph: &Graph, id: NodeId) -> Value {
        let result = Evaluator::default().evaluate(graph, &|| false);
        assert!(!result.cancelled);
        let tree = result.outputs.get(&id).unwrap().as_ref().unwrap();
        assert_eq!(tree.item_count(), 1);
        tree.branches.values().next().unwrap()[0].clone()
    }

    fn point_node(graph: &mut Graph, point: [f64; 3]) -> NodeId {
        let id = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        set_params(
            graph,
            id,
            &[("x", point[0]), ("y", point[1]), ("z", point[2])],
        );
        id
    }

    fn number(value: Value) -> f64 {
        match value {
            Value::Number(value) => value,
            other => panic!("expected number, got {other:?}"),
        }
    }

    fn point_value(value: Value) -> [f64; 3] {
        match value {
            Value::Point(value) => value,
            other => panic!("expected point/vector, got {other:?}"),
        }
    }

    fn close(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual:.16e} != {expected:.16e} (tol {tolerance:.2e})"
        );
    }

    fn evaluate_noise(point: [f64; 3], size: f64, amplitude: f64, seed: u64) -> f64 {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Noise, [0., 0.]).unwrap();
        set_params(
            &mut graph,
            id,
            &[
                ("x", point[0]),
                ("y", point[1]),
                ("z", point[2]),
                ("size", size),
                ("amp", amplitude),
                ("seed", seed as f64),
            ],
        );
        number(one_value(&graph, id))
    }

    fn evaluate_field(
        kind: NodeKind,
        point: [f64; 3],
        scale: f64,
        amplitude: f64,
        seed: u64,
    ) -> [f64; 3] {
        let mut graph = Graph::default();
        let source = point_node(&mut graph, point);
        let field = graph.add(kind, [200., 0.]).unwrap();
        set_params(
            &mut graph,
            field,
            &[
                ("scale", scale),
                ("amplitude", amplitude),
                ("seed", seed as f64),
            ],
        );
        graph.connect(source, field, "point").unwrap();
        point_value(one_value(&graph, field))
    }

    #[test]
    fn perlin_matches_versioned_seeded_samples_including_negative_and_large_coordinates() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/spatial_noise_v1.json")).unwrap();
        for sample in fixture["samples"].as_array().unwrap() {
            let seed = sample["seed"].as_u64().unwrap();
            let p: [f64; 3] = serde_json::from_value(sample["point"].clone()).unwrap();
            let expected = sample["value"].as_f64().unwrap();
            let actual = gh_nodes::perlin(p, seed).unwrap();
            close(actual, expected, 1e-12);
            assert_eq!(
                actual.to_bits(),
                gh_nodes::perlin(p, seed).unwrap().to_bits()
            );
        }

        let p = [0.125, 0.25, 0.5];
        assert_ne!(
            gh_nodes::perlin(p, 42).unwrap().to_bits(),
            gh_nodes::perlin(p, 43).unwrap().to_bits()
        );
    }

    #[test]
    fn perlin_distribution_matches_the_fixed_three_dimensional_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/spatial_noise_v1.json")).unwrap();
        let distribution = &fixture["distribution"];
        let seed = distribution["seed"].as_u64().unwrap();
        let count = distribution["count_per_axis"].as_u64().unwrap() as usize;
        let origin = distribution["origin"].as_f64().unwrap();
        let divisor = distribution["divisor"].as_f64().unwrap();
        let offset: [f64; 3] = serde_json::from_value(distribution["offset"].clone()).unwrap();
        let mut values = Vec::with_capacity(count.pow(3));

        for x in 0..count {
            for y in 0..count {
                for z in 0..count {
                    let p = [
                        origin + (x as f64 + offset[0]) / divisor,
                        origin + (y as f64 + offset[1]) / divisor,
                        origin + (z as f64 + offset[2]) / divisor,
                    ];
                    values.push(gh_nodes::perlin(p, seed).unwrap());
                }
            }
        }

        assert_eq!(
            values.len(),
            distribution["sample_count"].as_u64().unwrap() as usize
        );
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let variance = values
            .iter()
            .map(|value| (value - mean) * (value - mean))
            .sum::<f64>()
            / values.len() as f64;
        let stddev = variance.sqrt();
        let rms =
            (values.iter().map(|value| value * value).sum::<f64>() / values.len() as f64).sqrt();
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);

        close(min, distribution["min"].as_f64().unwrap(), 1e-10);
        close(max, distribution["max"].as_f64().unwrap(), 1e-10);
        close(mean, distribution["mean"].as_f64().unwrap(), 1e-10);
        close(stddev, distribution["stddev"].as_f64().unwrap(), 1e-10);
        close(rms, distribution["rms"].as_f64().unwrap(), 1e-10);
        assert!(mean.abs() < 0.02);
        assert!((0.2..0.35).contains(&stddev));
        assert!(min > -1. && max < 1.);
    }

    #[test]
    fn perlin_first_derivative_is_continuous_across_negative_lattice_planes() {
        for axis in 0..3 {
            let mut p = [-3.0, 0.42, 1.61];
            p[axis] = -3.0;
            let mut left = p;
            let mut right = p;
            left[axis] -= H;
            right[axis] += H;

            let at = gh_nodes::perlin(p, 42).unwrap();
            let before = gh_nodes::perlin(left, 42).unwrap();
            let after = gh_nodes::perlin(right, 42).unwrap();
            let left_slope = (at - before) / H;
            let right_slope = (after - at) / H;
            assert!(
                (left_slope - right_slope).abs() < 2e-5,
                "axis {axis}: {left_slope} != {right_slope}"
            );
        }
    }

    #[test]
    fn perlin_rejects_nonfinite_and_out_of_range_coordinates() {
        assert!(gh_nodes::perlin([f64::NAN, 0., 0.], 1).is_err());
        assert!(gh_nodes::perlin([0., f64::INFINITY, 0.], 1).is_err());
        assert!(gh_nodes::perlin([1e12 + 1., 0., 0.], 1).is_err());
        assert!(
            gh_nodes::perlin([1e12 - 0.5, -1e9, 1e6], 1)
                .unwrap()
                .is_finite()
        );
    }

    #[test]
    fn noise_node_applies_inverse_size_frequency_and_signed_amplitude() {
        let p = [12.25, -8.5, 3.75];
        let size = 4.0;
        let amplitude = -2.5;
        let seed = 17;
        let expected = amplitude * gh_nodes::perlin(p.map(|value| value / size), seed).unwrap();
        let actual = evaluate_noise(p, size, amplitude, seed);
        close(actual, expected, 1e-12);
        close(
            evaluate_noise(p, size, amplitude * 2.0, seed),
            actual * 2.0,
            1e-12,
        );
    }

    #[test]
    fn increasing_noise_size_reduces_spatial_variation() {
        let total_variation = |size: f64| {
            let mut previous = gh_nodes::perlin([0.0, 0.37 / size, -0.91 / size], 42).unwrap();
            let mut total = 0.0;
            for index in 1..=160 {
                let x = index as f64 * 0.25;
                let current = gh_nodes::perlin([x / size, 0.37 / size, -0.91 / size], 42).unwrap();
                total += (current - previous).abs();
                previous = current;
            }
            total
        };

        let high_frequency = total_variation(2.0);
        let low_frequency = total_variation(20.0);
        assert!(
            high_frequency > low_frequency * 5.0,
            "{high_frequency} <= 5 * {low_frequency}"
        );
    }

    #[test]
    fn noise_field_and_deform_nodes_share_the_seeded_perlin_contract() {
        let p = [12.25, -8.5, 3.75];
        let size = 4.0;
        let seed = 17;
        let scalar = gh_nodes::perlin(p.map(|value| value / size), seed).unwrap();

        let mut field_graph = Graph::default();
        let source = point_node(&mut field_graph, p);
        let field = field_graph.add(NodeKind::NoiseField, [200., 0.]).unwrap();
        set_params(
            &mut field_graph,
            field,
            &[("size", size), ("length", 6.0), ("seed", seed as f64)],
        );
        field_graph.connect(source, field, "point").unwrap();
        let Value::Curve(curve) = one_value(&field_graph, field) else {
            panic!("expected a noise direction curve");
        };
        assert_eq!(curve.points.len(), 2);
        assert_eq!(curve.points[0], p);
        let angle = PI * scalar;
        let expected_end = [p[0] + 6.0 * angle.cos(), p[1] + 6.0 * angle.sin(), p[2]];
        for (actual, want) in curve.points[1].iter().zip(expected_end) {
            close(*actual, want, 1e-10);
        }

        let amplitude = 2.5;
        let mut deform_graph = Graph::default();
        let source = point_node(&mut deform_graph, p);
        let deform = deform_graph.add(NodeKind::NoiseDeform, [200., 0.]).unwrap();
        set_params(
            &mut deform_graph,
            deform,
            &[
                ("amp", amplitude),
                ("size", size),
                ("seed", seed as f64),
                ("mode", 2.0),
            ],
        );
        deform_graph.connect(source, deform, "geometry").unwrap();
        let moved = point_value(one_value(&deform_graph, deform));
        close(moved[0], p[0], 1e-12);
        close(moved[1], p[1], 1e-12);
        close(moved[2], p[2] + amplitude * scalar, 1e-12);
    }

    #[test]
    fn noise_gradient_uses_dimensionless_scaled_coordinates() {
        let p = [12.25, -8.5, 3.75];
        let scale = 4.0;
        let amplitude = 2.0;
        let seed = 17;
        let actual = evaluate_field(NodeKind::FieldNoiseGradient, p, scale, amplitude, seed);
        let normalized = p.map(|value| value / scale);
        for axis in 0..3 {
            let mut before = normalized;
            let mut after = normalized;
            before[axis] -= H;
            after[axis] += H;
            let expected = amplitude
                * (gh_nodes::perlin(after, seed).unwrap()
                    - gh_nodes::perlin(before, seed).unwrap())
                / (2.0 * H);
            close(actual[axis], expected, 1e-12);
        }
    }

    #[test]
    fn curl_noise_nodes_are_seeded_and_the_two_dimensional_field_is_planar() {
        let p = [0.37, -0.51, 0.83];
        let planar = evaluate_field(NodeKind::FieldCurlNoise2d, p, 3.0, 1.5, 42);
        assert_eq!(planar[2], 0.0);
        assert_eq!(
            planar,
            evaluate_field(NodeKind::FieldCurlNoise2d, p, 3.0, 1.5, 42)
        );
        assert_ne!(
            planar,
            evaluate_field(NodeKind::FieldCurlNoise2d, p, 3.0, 1.5, 43)
        );

        let spatial = evaluate_field(NodeKind::FieldCurlNoise3d, p, 3.0, 1.5, 42);
        assert!(spatial.iter().all(|value| value.is_finite()));
        assert_eq!(
            spatial,
            evaluate_field(NodeKind::FieldCurlNoise3d, p, 3.0, 1.5, 42)
        );
        assert_ne!(
            spatial,
            evaluate_field(NodeKind::FieldCurlNoise3d, p, 3.0, 1.5, 43)
        );
    }
}

#[test]
fn voronoi2d_graph_fixture_conserves_area_and_preserves_neighbor_edges() {
    let mut graph = Graph::default();
    let grid = graph.add(NodeKind::RectGrid, [0., 0.]).unwrap();
    {
        let params = &mut graph.node_mut(grid).unwrap().params;
        params.insert("nx".into(), 2.);
        params.insert("ny".into(), 2.);
        params.insert("dx".into(), 2.);
        params.insert("dy".into(), 2.);
    }
    let voronoi = graph.add(NodeKind::Voronoi2d, [200., 0.]).unwrap();
    {
        let params = &mut graph.node_mut(voronoi).unwrap().params;
        params.insert("width".into(), 10.);
        params.insert("height".into(), 10.);
    }
    graph.connect(grid, voronoi, "points").unwrap();

    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    let output = evaluated.outputs[&voronoi].as_ref().unwrap();
    let cells: Vec<_> = output.branches.values().flatten().collect();
    assert_eq!(cells.len(), 4);

    let signed_area = |value: &Value| {
        let Value::Curve(curve) = value else {
            panic!("Voronoi curve expected");
        };
        let origin = curve.points[0];
        curve.points[1..]
            .windows(2)
            .map(|edge| {
                let a = [edge[0][0] - origin[0], edge[0][1] - origin[1]];
                let b = [edge[1][0] - origin[0], edge[1][1] - origin[1]];
                a[0] * b[1] - a[1] * b[0]
            })
            .sum::<f64>()
            * 0.5
    };
    let bounds = |value: &Value| {
        let Value::Curve(curve) = value else {
            panic!("Voronoi curve expected");
        };
        let min_x = curve
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min);
        let max_x = curve
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let min_y = curve
            .points
            .iter()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min);
        let max_y = curve
            .points
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        (min_x, max_x, min_y, max_y)
    };
    let close_point =
        |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).abs() <= 1e-12 && (a[1] - b[1]).abs() <= 1e-12;
    let shares_edge = |left: &Value, right: &Value| {
        let (Value::Curve(left), Value::Curve(right)) = (left, right) else {
            return false;
        };
        (0..left.points.len()).any(|i| {
            let a = left.points[i];
            let b = left.points[(i + 1) % left.points.len()];
            (0..right.points.len()).any(|j| {
                let c = right.points[j];
                let d = right.points[(j + 1) % right.points.len()];
                close_point(a, d) && close_point(b, c) && (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-10
            })
        })
    };

    let expected_bounds = [
        (-5., 1., -5., 1.),
        (1., 5., -5., 1.),
        (-5., 1., 1., 5.),
        (1., 5., 1., 5.),
    ];
    for (cell, expected) in cells.iter().zip(expected_bounds) {
        let Value::Curve(curve) = cell else {
            panic!("Voronoi curve expected");
        };
        assert!(curve.closed);
        assert!(signed_area(cell) > 0.);
        let actual = bounds(cell);
        for (got, want) in [
            (actual.0, expected.0),
            (actual.1, expected.1),
            (actual.2, expected.2),
            (actual.3, expected.3),
        ] {
            assert!((got - want).abs() < 1e-12, "{actual:?} != {expected:?}");
        }
    }
    let total_area = cells.iter().map(|cell| signed_area(cell)).sum::<f64>();
    assert!((total_area - 100.).abs() < 1e-10);
    for (a, b) in [(0, 1), (0, 2), (1, 3), (2, 3)] {
        assert!(shares_edge(cells[a], cells[b]), "cells {a} and {b}");
    }
    for (a, b) in [(0, 3), (1, 2)] {
        assert!(!shares_edge(cells[a], cells[b]), "cells {a} and {b}");
    }

    let repeated = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(output, repeated.outputs[&voronoi].as_ref().unwrap());
}
