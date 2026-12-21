use nodes::{engine::Evaluator, kernel_bridge as kb, kernel_ops as ko, model::Value, persistence};
use std::cell::Cell;

const LIMITS: [f64; 3] = [0.001, 0.5, 0.01];

#[test]
fn box_has_twelve_ordered_right_angle_failures_but_passes_position() {
    let b = kb::box_solid(40., 30., 20., &|| false).unwrap();
    assert!(
        ko::seam_failures(&b, -1., 0., 5., LIMITS, &|| false)
            .unwrap()
            .is_empty()
    );
    let all = ko::seam_failures(&b, -1., 1., 5., LIMITS, &|| false).unwrap();
    assert_eq!(all.len(), 12);
    for (i, f) in all.iter().enumerate() {
        assert_eq!(f.edge, i);
        assert_eq!(f.order, 1);
        assert!(f.maxima[0] < 1e-8);
        assert_eq!(f.maxima[1], 90.);
        assert_eq!(f.maxima[2], 0.);
        assert_eq!(f.fraction, 0.5);
        // An edge midpoint lies on exactly two of the box's planes.
        let [x, y, z] = f.at;
        assert_eq!(
            [x.abs() == 20., y.abs() == 15., z == 0. || z == 20.]
                .into_iter()
                .filter(|v| *v)
                .count(),
            2
        );
        let one = ko::seam_failures(&b, i as f64, 2., 5., LIMITS, &|| false).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].at, f.at);
    }
    assert!(
        ko::seam_failures(&b, -1., 2., 5., [0.001, 90., 0.01], &|| false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        ko::seam_report(&b, 5., LIMITS, &|| false).unwrap().len(),
        10
    );
}

#[test]
fn invalid_or_interrupted_inspection_must_not_return_an_empty_success() {
    let b = kb::box_solid(40., 30., 20., &|| false).unwrap();
    for (i, l, n) in [
        (-2., 1., 3.),
        (0.5, 1., 3.),
        (12., 1., 3.),
        (-1., 3., 3.),
        (-1., 0.5, 3.),
        (-1., 2., 2.),
        (-1., 2., 3.1),
        (-1., 2., 258.),
    ] {
        assert!(ko::seam_failures(&b, i, l, n, LIMITS, &|| false).is_err());
    }
    for limits in [[-1., 1., 1.], [1., 181., 1.], [1., 1., f64::NAN]] {
        assert!(ko::seam_failures(&b, -1., 1., 3., limits, &|| false).is_err());
    }
    let calls = Cell::new(0);
    let result = ko::seam_failures(&b, -1., 2., 33., LIMITS, &|| {
        calls.set(calls.get() + 1);
        calls.get() >= 15
    });
    assert!(result.is_err());
    assert!(calls.get() >= 15);
}

#[test]
fn roundtrip_filters_sharp_edges_and_remeasures_only_the_fillet_curvature_failures() {
    let project =
        persistence::decode_project(include_bytes!("../examples/curves/20-seam-locator.morph"))
            .unwrap();
    let mut graph = persistence::decode_project(&serde_json::to_vec(&project).unwrap())
        .unwrap()
        .graph;
    let mut evaluator = Evaluator::default();
    for radius in [4., 2., 5.] {
        graph
            .node_mut(1)
            .unwrap()
            .params
            .insert("radius".into(), radius);
        let eval = evaluator.evaluate(&graph, &|| false);
        let list = |id| &eval.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        let Value::Brep(fillet) = &list(1)[0] else {
            panic!("expected a filleted B-rep")
        };
        let all = ko::seam_failures(fillet, -1., 2., 9., LIMITS, &|| false).unwrap();
        assert_eq!(all.iter().filter(|f| f.order == 1).count(), 13);
        let tangent: Vec<_> = all.iter().filter(|f| f.order == 2).collect();
        assert_eq!(tangent.len(), 2);
        for id in [2, 3, 4] {
            assert_eq!(list(id).len(), 2);
        }
        for (i, f) in tangent.iter().enumerate() {
            assert_eq!(list(2)[i].number().unwrap(), f.edge as f64);
            let Value::Point(p) = list(3)[i] else {
                panic!("expected marker")
            };
            assert_eq!(p, f.at);
            assert!(f.maxima[1] < 0.01);
            assert!((list(4)[i].number().unwrap() - 1. / radius).abs() < 1e-6);
        }
    }
    for id in [2, 3, 4] {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("curvature".into(), 0.6);
    }
    let eval = evaluator.evaluate(&graph, &|| false);
    for id in [2, 3, 4] {
        assert_eq!(eval.outputs[&id].as_ref().unwrap().item_count(), 0);
    }
}
