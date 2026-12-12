//! Analytic fixtures for GH2 Surface Domains, not captured Rhino executions.
use nodes::model::{DataType, Graph, NodeKind as K, Tree, Value};
use nodes::multi_port::{
    PRIMARY_PORT, PortEvaluator, PortProject, PortRef, SURFACE_DOMAIN_V_PORT, declared_outputs,
};
use nodes::persistence::Project;
use nodes::surface_kernel::{NurbsSurface, Surface, SurfaceValue};
use nodes::surface_nodes::run;
use std::collections::BTreeMap;
use std::sync::Arc;

fn patch(u: [f64; 2], v: [f64; 2]) -> Surface {
    Surface::nurbs(
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![u[0], u[0], u[1], u[1]],
            vec![v[0], v[0], v[1], v[1]],
            vec![[0., 0., 0.], [0., 8., 0.], [12., 0., 0.], [12., 8., 6.]],
            vec![1.; 4],
        )
        .unwrap(),
    )
}

fn surface(s: Surface) -> Value {
    Value::Surface(Arc::new(SurfaceValue::new(s, &|| false).unwrap()))
}

fn numbers(values: &[Value]) -> Vec<f64> {
    values.iter().map(|v| v.number().unwrap()).collect()
}

fn assert_domains(s: Surface, u: [f64; 2], v: [f64; 2]) {
    // The public evaluation contract remains normalized.
    assert_eq!(s.domain(), [[0., 1.], [0., 1.]]);
    let s = surface(s);
    assert_eq!(
        numbers(&run(K::SurfaceDomain, &[&s], &|| false).unwrap()),
        u
    );
    assert_eq!(
        numbers(&run(K::SurfaceDomainV, &[&s], &|| false).unwrap()),
        v
    );
}

#[test]
fn asymmetric_domains_and_transpose_keep_axis_identity() {
    let s = patch([-7., -2.], [11., 43.]);
    assert_domains(s.clone(), [-7., -2.], [11., 43.]);
    assert_domains(s.transposed().unwrap(), [11., 43.], [-7., -2.]);
}

#[test]
fn reparameterized_same_patch_reports_new_intervals() {
    let original = patch([-7., -2.], [11., 43.]);
    let normalized = patch([0., 1.], [0., 1.]);
    for (u, v) in [(0., 0.), (0.25, 0.75), (1., 1.)] {
        let a = original.evaluate(u, v).unwrap().point;
        let b = normalized.evaluate(u, v).unwrap().point;
        for (x, y) in a.into_iter().zip(b) {
            assert!((x - y).abs() < 1e-12);
        }
    }
    assert_domains(original, [-7., -2.], [11., 43.]);
    assert_domains(normalized, [0., 1.], [0., 1.]);
}

#[test]
fn analytic_periodic_and_closed_nurbs_keep_full_intervals() {
    for s in [
        Surface::plane(12., 8.).unwrap(),
        Surface::frustum(3., 3., 8.).unwrap(),
        Surface::sphere(3.).unwrap(),
        Surface::torus(6., 2.).unwrap(),
        Surface::nurbs(NurbsSurface::vase(3., 4., 2., 8.).unwrap()),
    ] {
        assert_domains(s, [0., 1.], [0., 1.]);
    }
}

#[test]
fn missing_wrong_and_cancelled_input_never_fabricates_a_domain() {
    for k in [K::SurfaceDomain, K::SurfaceDomainV] {
        assert!(run(k, &[], &|| false).is_err());
        assert!(run(k, &[&Value::Number(42.)], &|| false).is_err());
        let s = surface(patch([2., 5.], [-9., -1.]));
        assert!(run(k, &[&s], &|| true).is_err());
    }
}

#[test]
fn tagged_ports_route_separate_intervals_and_preserve_branch_paths() {
    assert_eq!(
        serde_json::to_string(&K::SurfaceDomain).unwrap(),
        "\"surface_domain\""
    );
    let spec = K::SurfaceDomain.spec();
    assert_eq!(spec.inputs.len(), 1);
    assert_eq!(spec.inputs[0].key, "surface");
    assert_eq!(spec.inputs[0].kind, DataType::Surface);
    let ports = declared_outputs(K::SurfaceDomain);
    assert_eq!(ports.len(), 2);
    assert_eq!(
        (ports[0].id, ports[0].label, ports[0].kind),
        (PRIMARY_PORT, "U Domain", DataType::Number)
    );
    assert_eq!(
        (ports[1].id, ports[1].label, ports[1].kind),
        (SURFACE_DOMAIN_V_PORT, "V Domain", DataType::Number)
    );

    let mut graph = Graph::default();
    let source = graph.add(K::NurbsPanel, [0., 0.]).unwrap();
    let node = graph.add(K::SurfaceDomain, [300., 0.]).unwrap();
    let u_consumer = graph.add(K::Add, [600., 0.]).unwrap();
    let v_consumer = graph.add(K::Add, [600., 200.]).unwrap();
    graph
        .bake_node(
            source,
            &Tree {
                branches: BTreeMap::from([
                    (vec![2, 1], vec![surface(patch([-7., -2.], [11., 43.]))]),
                    (vec![5, 4], vec![surface(patch([2., 5.], [-9., -1.]))]),
                ]),
            },
        )
        .unwrap();
    graph.connect(source, node, "surface").unwrap();
    graph.connect(node, u_consumer, "a").unwrap();
    graph
        .node_mut(u_consumer)
        .unwrap()
        .params
        .insert("b".into(), 10.);
    graph
        .node_mut(v_consumer)
        .unwrap()
        .params
        .insert("b".into(), 20.);
    let u = PortRef::primary(node);
    let v = PortRef {
        node,
        port: SURFACE_DOMAIN_V_PORT,
    };
    let mut project = PortProject::from_legacy(Project::new("Surface domains", graph)).unwrap();
    project.connect(v, v_consumer, "a").unwrap();
    let bytes = project.encode().unwrap();
    let project = PortProject::decode(&bytes).unwrap();
    let result = PortEvaluator::default()
        .evaluate(&project, &[u, v], &|| false)
        .unwrap();
    for (port, first, second) in [
        (u, [-7., -2.], [2., 5.]),
        (v, [11., 43.], [-9., -1.]),
        (PortRef::primary(u_consumer), [3., 8.], [12., 15.]),
        (PortRef::primary(v_consumer), [31., 63.], [11., 19.]),
    ] {
        let tree = result.outputs[&port].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 2);
        assert_eq!(numbers(&tree.branches[&vec![2, 1]]), first);
        assert_eq!(numbers(&tree.branches[&vec![5, 4]]), second);
    }
    assert_eq!(project.encode().unwrap(), bytes);
}
