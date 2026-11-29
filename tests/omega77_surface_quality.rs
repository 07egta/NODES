use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind as K, Value},
    surface_curvature::uv_condition,
    surface_kernel::{NurbsSurface, Surface},
};

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8 * (1. + b.abs()), "{a} != {b}");
}

#[test]
fn cylinder_principal_lines_normal_curvature_and_sphere_umbilic() {
    let cylinder = Surface::frustum(3., 3., 7.).unwrap();
    let jet = cylinder.derivatives2(0., 0.4, &|| false).unwrap();
    let [low, high] = jet.principal_directions().unwrap();
    near(low[1].abs(), 1.);
    near(high[2].abs(), 1.);
    near(jet.normal_curvature(0.).unwrap(), -1. / 3.);
    near(jet.normal_curvature(90.).unwrap(), 0.);
    near(jet.normal_curvature(45.).unwrap(), -1. / 6.);
    let sphere = Surface::sphere(2.).unwrap();
    assert!(
        sphere
            .derivatives2(0.2, 0.4, &|| false)
            .unwrap()
            .principal_directions()
            .is_err()
    );
    assert!(sphere.derivatives2(0.2, 0., &|| false).is_err());
}

#[test]
fn saddle_principal_directions_and_uv_condition() {
    let saddle = Surface::nurbs(
        NurbsSurface::bilinear([-1., -1., 1.], [-1., 1., -1.], [1., -1., -1.], [1., 1., 1.])
            .unwrap(),
    );
    let jet = saddle.derivatives2(0.5, 0.5, &|| false).unwrap();
    let [low, high] = jet.principal_directions().unwrap();
    near(low[0] * low[1], -0.5);
    near(high[0] * high[1], 0.5);
    near(jet.normal_curvature(45.).unwrap(), 1.);
    near(uv_condition(jet.first).unwrap(), 1.);
    let plane = Surface::plane(4., 2.).unwrap();
    near(uv_condition(plane.evaluate(0.5, 0.5).unwrap()).unwrap(), 2.);
}

#[test]
fn fairing_graph_reports_energy_and_preserves_boundary() {
    let mut graph = Graph::default();
    let panel = graph.add(K::NurbsBicubicPanel, [0.; 2]).unwrap();
    let fair = graph.add(K::SurfaceFair, [0.; 2]).unwrap();
    let report = graph.add(K::SurfaceFairReport, [0.; 2]).unwrap();
    for id in [fair, report] {
        graph.connect(panel, id, "surface").unwrap();
    }
    let mut evaluator = Evaluator::default();
    let e = evaluator.evaluate(&graph, &|| false);
    let values = |id| e.outputs[&id].as_ref().unwrap().branches.values().flatten();
    let surface = |id| match values(id).next().unwrap() {
        Value::Surface(s) => s.geometry(),
        _ => panic!("surface expected"),
    };
    let numbers: Vec<_> = values(report).map(|v| v.number().unwrap()).collect();
    assert_eq!(numbers.len(), 4);
    assert!(numbers[1] < numbers[0]);
    assert!(numbers[3] <= 2.);
    for i in 0..=8 {
        let t = i as f64 / 8.;
        for (u, v) in [(0., t), (1., t), (t, 0.), (t, 1.)] {
            let a = surface(panel).evaluate(u, v).unwrap().point;
            let b = surface(fair).evaluate(u, v).unwrap().point;
            for (x, y) in a.into_iter().zip(b) {
                near(x, y);
            }
        }
    }
    assert!(
        surface(panel)
            .fair_polynomial(
                &solidcraft_kernel::FairOptions::new(1., 8, true, 2.).unwrap(),
                &|| false,
            )
            .is_err()
    );
}
