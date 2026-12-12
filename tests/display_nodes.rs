//! Public-spec-derived expectations and NODES graph contracts.
//! These are not results captured from a Rhino/Grasshopper installation.
use nodes::engine::Evaluator;
use nodes::gh_display::{decode_argb, encode_argb, run_item, run_list};
use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind as K, Tree, Value};
use nodes::node_access::{InputAccess, for_input};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn number(kind: K, input: &[f64]) -> Result<f64, String> {
    let values: Vec<_> = input.iter().copied().map(Value::Number).collect();
    let refs: Vec<_> = values.iter().collect();
    let result = run_item(kind, &refs, &|| false)?;
    assert_eq!(result.len(), 1);
    result[0].number()
}

fn color(kind: K, input: &[f64]) -> [u8; 4] {
    decode_argb(number(kind, input).unwrap()).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

#[test]
fn exact_argb_interchange_and_transparent_rgb() {
    for a in [0, 1, 127, 254, 255] {
        for r in [0, 1, 63, 128, 255] {
            let bytes = [a, r, 93, 241];
            let encoded = encode_argb(bytes);
            assert_eq!(decode_argb(encoded).unwrap(), bytes);
            assert_eq!(color(K::DisplayColorSwatch, &[encoded]), bytes);
            for (i, expected) in bytes.into_iter().enumerate() {
                assert_eq!(
                    number(K::DisplayColorChannel, &[encoded, i as f64]).unwrap(),
                    f64::from(expected)
                );
            }
        }
    }
    assert_eq!(
        color(K::DisplayColorRgb, &[0., 255., 127., 1.]),
        [0, 255, 127, 1]
    );
    assert_eq!(decode_argb(4_294_967_295.).unwrap(), [255; 4]);
}

#[test]
fn public_rgb_and_hsv_channel_conventions() {
    assert_eq!(
        color(K::DisplayColorRgb, &[255., 12., 34., 56.]),
        [255, 12, 34, 56]
    );
    for (hue, expected) in [
        (0., [255, 255, 0, 0]),
        (1. / 3., [255, 0, 255, 0]),
        (2. / 3., [255, 0, 0, 255]),
        (1., [255, 255, 0, 0]),
    ] {
        assert_eq!(color(K::DisplayColorHsv, &[1., hue, 1., 1.]), expected);
    }
    assert_eq!(
        color(K::DisplayColorHsv, &[0.5, 0.4, 0., 0.5]),
        [128, 128, 128, 128]
    );
}

#[test]
<<<<<<< HEAD
fn public_hsl_channel_conventions_and_alpha() {
    for (hue, expected) in [
        (0.0, [64, 255, 0, 0]),
        (1.0 / 3.0, [64, 0, 255, 0]),
        (2.0 / 3.0, [64, 0, 0, 255]),
        (1.0, [64, 255, 0, 0]),
    ] {
        assert_eq!(color(K::DisplayColorHsl, &[0.25, hue, 1.0, 0.5]), expected);
    }
    assert_eq!(
        color(K::DisplayColorHsl, &[0.0, 0.75, 0.0, 0.5]),
        [0, 128, 128, 128]
    );
    assert_eq!(
        color(K::DisplayColorHsl, &[1.0, 0.0, 1.0, 0.0]),
        [255, 0, 0, 0]
    );
    assert_eq!(
        color(K::DisplayColorHsl, &[1.0, 0.0, 1.0, 1.0]),
        [255, 255, 255, 255]
    );
    assert!(number(K::DisplayColorHsl, &[1.0, -0.1, 1.0, 0.5]).is_err());
    assert!(number(K::DisplayColorHsl, &[1.0, 0.0, 1.0, f64::NAN]).is_err());
}

#[test]
fn hue_interpolation_wraps_shortest_path_and_keeps_alpha_independent() {
    // 350 degrees and 10 degrees should pass through red, not around 180 degrees.
    let a = encode_argb([0, 255, 0, 43]);
    let b = encode_argb([255, 255, 43, 0]);
    let red = encode_argb([255, 255, 0, 0]);
    let cyan = encode_argb([255, 0, 255, 255]);
    for space in [3.0, 4.0] {
        // An exact half-turn tie uses the documented negative hue direction.
        assert_eq!(
            color(K::DisplayColorMix, &[red, cyan, 0.5, space]),
            [255, 128, 0, 255]
        );
        assert_eq!(
            color(K::DisplayColorMix, &[a, b, 0.5, space]),
            [128, 255, 0, 0]
        );
        assert_eq!(number(K::DisplayColorMix, &[a, b, 0.0, space]).unwrap(), a);
        assert_eq!(number(K::DisplayColorMix, &[a, b, 1.0, space]).unwrap(), b);
        assert_eq!(
            color(K::DisplayColorGradient, &[0.0, 1.0, 0.25, a, b, b, space]),
            [128, 255, 0, 0]
        );

        let gray = encode_argb([255, 128, 128, 128]);
        let red = encode_argb([255, 255, 0, 0]);
        let achromatic_mix = color(K::DisplayColorMix, &[gray, red, 0.5, space]);
        assert!(
            achromatic_mix[1] > achromatic_mix[2] && achromatic_mix[1] > achromatic_mix[3],
            "achromatic endpoints must borrow the chromatic hue: {achromatic_mix:?}"
        );
    }
    assert!(number(K::DisplayColorMix, &[a, b, 0.5, 5.0]).is_err());
    assert!(number(K::DisplayColorGradient, &[0.0, 1.0, 0.5, a, b, b, 5.0]).is_err());
}

#[test]
fn hue_interpolation_modes_are_selectable_in_node_specs() {
    for kind in [K::DisplayColorMix, K::DisplayColorGradient] {
        let space = kind
            .spec()
            .inputs
            .iter()
            .find(|port| port.key == "space")
            .expect("color interpolation space port");
        assert_eq!(space.min, 0.0);
        assert_eq!(space.max, 4.0);
        assert!(space.integer);
    }
}

#[test]
=======
>>>>>>> pr/2157
fn three_color_spaces_and_straight_alpha_are_distinct() {
    let a = encode_argb([0, 0, 0, 0]);
    let b = encode_argb([255, 255, 255, 255]);
    for (space, expected) in [(0., 128), (1., 188), (2., 99)] {
        assert_eq!(
            color(K::DisplayColorMix, &[a, b, 0.5, space]),
            [128, expected, expected, expected]
        );
        assert_eq!(number(K::DisplayColorMix, &[a, b, 0., space]).unwrap(), a);
        assert_eq!(number(K::DisplayColorMix, &[a, b, 1., space]).unwrap(), b);
    }
}

#[test]
fn gradient_range_midpoint_reversal_and_extreme_normalization() {
    let a = encode_argb([0, 0, 0, 0]);
    let b = encode_argb([255, 255, 0, 0]);
    let c = encode_argb([64, 0, 255, 0]);
    let at = |lo, hi, t| color(K::DisplayColorGradient, &[lo, hi, t, a, b, c, 0.]);
    assert_eq!(at(-10., 10., -11.), [0, 0, 0, 0]);
    assert_eq!(at(-10., 10., 0.), [255, 255, 0, 0]);
    assert_eq!(at(-10., 10., 11.), [64, 0, 255, 0]);
    assert_eq!(at(10., -10., 5.), [128, 128, 0, 0]);
    assert_eq!(at(-f64::MAX, f64::MAX, 0.), [255, 255, 0, 0]);
    assert_eq!(at(f64::MAX, -f64::MAX, 0.), [255, 255, 0, 0]);
    assert!(number(K::DisplayColorGradient, &[1., 1., 1., a, b, c, 0.]).is_err());
}

#[test]
fn malformed_color_data_is_not_silently_accepted() {
    for bad in [-1., 0.5, 4_294_967_296., f64::NAN, f64::INFINITY] {
        assert!(decode_argb(bad).is_err());
        assert!(number(K::DisplayColorSwatch, &[bad]).is_err());
    }
    assert!(number(K::DisplayColorRgb, &[255., 256., 0., 0.]).is_err());
    assert!(number(K::DisplayColorRgb, &[255., 0.5, 0., 0.]).is_err());
    assert!(number(K::DisplayColorHsv, &[1., -0.1, 1., 1.]).is_err());
<<<<<<< HEAD
    assert!(number(K::DisplayColorHsl, &[1., 0.2, 1., 1.1]).is_err());
    assert!(number(K::DisplayColorHsv, &[1., 0., 1., f64::NAN]).is_err());
    assert!(number(K::DisplayColorMix, &[0., 0., 0.5, 5.]).is_err());
=======
    assert!(number(K::DisplayColorHsv, &[1., 0., 1., f64::NAN]).is_err());
    assert!(number(K::DisplayColorMix, &[0., 0., 0.5, 3.]).is_err());
>>>>>>> pr/2157
    assert!(number(K::DisplayColorMix, &[0., 0., -0.1, 0.]).is_err());
    assert!(number(K::DisplayColorChannel, &[0., 4.]).is_err());
    assert!(number(K::DisplayColorRgb, &[255., 0., 0.]).is_err());
}

#[test]
fn numeric_tags_have_bounded_world_geometry() {
    let p = Value::Point([3., 4., 5.]);
    let value = Value::Number(-12.5);
    let size = Value::Number(2.);
    let decimals = Value::Number(1.);
    let result = run_item(
        K::DisplayNumericTag,
        &[&p, &value, &size, &decimals],
        &|| false,
    )
    .unwrap();
    assert_eq!(result.len(), 14);
    for value in result {
        let Value::Curve(curve) = value else {
            panic!("numeric tag must return curves");
        };
        assert_eq!(curve.points.len(), 2);
        assert_ne!(curve.points[0], curve.points[1]);
        assert!(
            curve
                .points
                .iter()
                .all(|p| p[2] == 5. && p[1] >= 4. && p[1] <= 6.)
        );
    }
    let invalid = Value::Point([1e9, 1e9, 0.]);
    assert!(
        run_item(
            K::DisplayNumericTag,
            &[&invalid, &value, &size, &decimals],
            &|| false
        )
        .is_err()
    );
}

#[test]
fn point_list_honors_order_empty_and_resource_limit() {
    let points = [Value::Point([0., 0., 0.]), Value::Point([10., 0., 0.])];
    let size = [Value::Number(2.)];
    let result = run_list(K::DisplayPointIndices, &[&points, &size], &|| false).unwrap();
    // Index zero has six segments; index one has two.
    assert_eq!(result.len(), 8);
    let Value::Curve(second) = &result[6] else {
        panic!("point list must return curves");
    };
    assert!(second.points.iter().all(|p| p[0] >= 10.));
    assert!(
        run_list(K::DisplayPointIndices, &[&[], &size], &|| false)
            .unwrap()
            .is_empty()
    );
    let huge = vec![Value::Point([0.; 3]); MAX_ITEMS / 2];
    assert!(run_list(K::DisplayPointIndices, &[&huge, &size], &|| false).is_err());
    assert!(run_list(K::DisplayPointIndices, &[&points, &size], &|| true).is_err());
    assert!(run_item(K::DisplayColorSwatch, &[&Value::Number(0.)], &|| true).is_err());
    assert_eq!(
        for_input(K::DisplayPointIndices, 0),
        Some(InputAccess::List)
    );
    assert_eq!(
        for_input(K::DisplayPointIndices, 1),
        Some(InputAccess::FirstItem)
    );
}

#[test]
fn evaluator_preserves_branches_and_rejects_invalid_ports() {
    let mut graph = Graph::default();
    let series = add(&mut graph, K::Series);
    set(&mut graph, series, "start", -1.);
    set(&mut graph, series, "step", 1.);
    set(&mut graph, series, "count", 3.);
    let graft = add(&mut graph, K::Graft);
    let gradient = add(&mut graph, K::DisplayColorGradient);
    let channel = add(&mut graph, K::DisplayColorChannel);
    set(&mut graph, gradient, "lower", -1.);
    set(&mut graph, gradient, "upper", 1.);
    set(&mut graph, gradient, "start", encode_argb([3, 0, 0, 255]));
    set(
        &mut graph,
        gradient,
        "middle",
        encode_argb([127, 255, 255, 255]),
    );
    set(&mut graph, gradient, "end", encode_argb([253, 255, 0, 0]));
    graph.connect(series, graft, "geometry").unwrap();
    graph.connect(graft, gradient, "parameter").unwrap();
    graph.connect(gradient, channel, "argb").unwrap();
    let invalid = add(&mut graph, K::DisplayColorRgb);
    set(&mut graph, invalid, "red", 256.);
    let missing = add(&mut graph, K::DisplayNumericTag);
    let first = Evaluator::default().evaluate(&graph, &|| false);
    assert!(first.outputs[&invalid].is_err());
    assert!(first.outputs[&missing].is_err());
    let channels = first.outputs[&channel].as_ref().unwrap();
    for (index, expected) in [3., 127., 253.].into_iter().enumerate() {
        assert_eq!(
            channels.branches[&vec![0, index as u32]],
            vec![Value::Number(expected)]
        );
    }
    let project = Project::new("色の保存", graph);
    let decoded: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(project, decoded);
    let fresh = Evaluator::default().evaluate(&decoded.graph, &|| false);
    assert_eq!(fresh.outputs, first.outputs);
}

#[test]
fn point_indices_reset_per_branch_and_preserve_empty_branches() {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Point);
    let labels = add(&mut graph, K::DisplayPointIndices);
    let tree = Tree {
        branches: BTreeMap::from([
            (
                vec![2],
                vec![Value::Point([0.; 3]), Value::Point([10., 0., 0.])],
            ),
            (vec![5], vec![Value::Point([20., 0., 0.])]),
            (vec![7], vec![]),
        ]),
    };
    graph.bake_node(source, &tree).unwrap();
    graph.connect(source, labels, "points").unwrap();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let result = evaluation.outputs[&labels].as_ref().unwrap();
    assert_eq!(result.branches[&vec![2]].len(), 8);
    assert_eq!(result.branches[&vec![5]].len(), 6);
    assert!(result.branches[&vec![7]].is_empty());
}

#[test]
fn editable_display_examples_evaluate_and_keep_color_paths() {
    let curvature: Project = serde_json::from_str(include_str!(
        "../examples/display/01-curvature-colors.morph"
    ))
    .unwrap();
    curvature.validate().unwrap();
    let evaluation = Evaluator::default().evaluate(&curvature.graph, &|| false);
    for (id, result) in &evaluation.outputs {
        assert!(result.is_ok(), "node {id}: {result:?}");
    }
    let values = evaluation.outputs[&4].as_ref().unwrap();
    let colors = evaluation.outputs[&5].as_ref().unwrap();
    assert_eq!(
        values.branches.keys().collect::<Vec<_>>(),
        colors.branches.keys().collect::<Vec<_>>()
    );
    assert_eq!(colors.item_count(), 9);
    for value in colors.branches.values().flatten() {
        assert_eq!(decode_argb(value.number().unwrap()).unwrap()[0], 255);
    }
    let indices: Project =
        serde_json::from_str(include_str!("../examples/display/02-point-indices.morph")).unwrap();
    indices.validate().unwrap();
    let evaluation = Evaluator::default().evaluate(&indices.graph, &|| false);
    assert_eq!(evaluation.outputs[&2].as_ref().unwrap().item_count(), 13);
}
