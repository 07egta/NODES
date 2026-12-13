use nodes::curve_geometry::{NurbsCurve, Point3};
use nodes::curve_sampling_delta::NurbsSampleCache;
use nodes::mesh_tools::incremental_normals::MeshNormalCache;
use nodes::mesh_tools::vertex_normals;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::demand::PortDemandEvaluator;
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT,
};
use nodes::persistence::Project;
use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

mod local_delta_fixture;

use local_delta_fixture::{add, grid, point_graph, port, print_quantiles};

#[test]
fn output_switch_edit_cancel_and_reload_match_full_evaluation() {
    let (mut doc, points) = point_graph(32);
    let a = port(points[0], X_PORT);
    let b = port(points[1], Y_PORT);
    let sink = add(&mut doc.project.graph, NodeKind::Add);
    doc.connect(a, sink, "a").unwrap();
    let target = PortRef::primary(sink);
    let mut demand = PortDemandEvaluator::default();
    for requested in [vec![target], vec![target, b, b], vec![b], vec![target]] {
        let full = PortEvaluator::default()
            .evaluate_safe(&doc, &requested, &|| false)
            .unwrap();
        let partial = demand.evaluate_safe(&doc, &requested, &|| false).unwrap();
        assert!(partial.outputs.len() < full.outputs.len());
        for (endpoint, tree) in &partial.outputs {
            assert_eq!(tree, &full.outputs[endpoint]);
        }
        for endpoint in requested {
            assert!(partial.outputs[&endpoint].is_ok());
        }
    }
    let warm = demand.evaluate_safe(&doc, &[target], &|| false).unwrap();
    assert_eq!(warm.computed, 0);
    assert_eq!(warm.cached, warm.outputs.len());
    doc.project
        .graph
        .node_mut(points[0])
        .unwrap()
        .params
        .insert("x".into(), 3.);
    let changed = demand.evaluate_safe(&doc, &[target], &|| false).unwrap();
    assert!(changed.computed > 0);
    assert_ne!(changed.outputs[&target], warm.outputs[&target]);
    let stopped = demand.evaluate_safe(&doc, &[target], &|| true).unwrap();
    assert!(stopped.cancelled && stopped.outputs.is_empty());
    let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();
    let cold = PortEvaluator::default()
        .evaluate_safe(&doc, &[target], &|| false)
        .unwrap();
    let recovered = demand.evaluate_safe(&doc, &[target], &|| false).unwrap();
    assert_eq!(recovered.outputs[&target], cold.outputs[&target]);
    assert!(demand.evaluate_safe(&doc, &[], &|| false).is_err());
    assert!(
        demand
            .evaluate_safe(&doc, &[port(points[0], u32::MAX)], &|| false)
            .is_err()
    );
}

#[test]
fn remote_diagnostics_fall_back_and_safe_mode_validates_unused_nodes() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let sender = add(&mut graph, NodeKind::RemoteSend);
    let receiver = add(&mut graph, NodeKind::RemoteReceive);
    graph.node_mut(sender).unwrap().script = "channel".into();
    graph.node_mut(receiver).unwrap().script = "channel".into();
    graph.connect(source, sender, "value").unwrap();
    let mut doc = PortProject::from_legacy(Project::new("remote", graph)).unwrap();
    let requested = [PortRef::primary(receiver)];
    let mut demand = PortDemandEvaluator::default();
    let full = PortEvaluator::default()
        .evaluate(&doc, &requested, &|| false)
        .unwrap();
    let partial = demand.evaluate(&doc, &requested, &|| false).unwrap();
    assert_eq!(partial.outputs, full.outputs);
    assert!(
        demand
            .evaluate_safe(&doc, &[PortRef::primary(source)], &|| false)
            .is_err()
    );
    let duplicate = add(&mut doc.project.graph, NodeKind::RemoteSend);
    doc.project.graph.node_mut(duplicate).unwrap().script = "channel".into();
    let full = PortEvaluator::default()
        .evaluate(&doc, &requested, &|| false)
        .unwrap();
    let partial = demand.evaluate(&doc, &requested, &|| false).unwrap();
    assert_eq!(partial.outputs, full.outputs);
    assert!(partial.outputs[&requested[0]].is_err());
}

#[test]
fn retained_geometry_is_shared_and_unused_geometry_is_skipped() {
    let mut graph = Graph::default();
    let ids: Vec<_> = (0..8).map(|_| add(&mut graph, NodeKind::Sphere)).collect();
    let mut doc = PortProject::from_legacy(Project::new("meshes", graph)).unwrap();
    let requested = [PortRef::primary(ids[0]), PortRef::primary(ids[1])];
    let mut demand = PortDemandEvaluator::default();
    let before = demand.evaluate_safe(&doc, &requested, &|| false).unwrap();
    assert_eq!(before.computed, 2);
    assert_eq!(before.outputs.len(), 2);
    doc.project
        .graph
        .node_mut(ids[0])
        .unwrap()
        .params
        .insert("radius".into(), 37.);
    let after = demand.evaluate_safe(&doc, &requested, &|| false).unwrap();
    assert_eq!((after.computed, after.cached), (1, 1));
    let cold = PortEvaluator::default()
        .evaluate_safe(&doc, &requested, &|| false)
        .unwrap();
    for (id, value) in &after.outputs {
        assert_eq!(value, &cold.outputs[id]);
    }
    let first = |evaluation: &nodes::multi_port::PortEvaluation, id: NodeId| {
        let tree = evaluation.outputs[&PortRef::primary(id)].as_ref().unwrap();
        match tree.branches.values().flatten().next().unwrap() {
            Value::Mesh(mesh) => mesh.clone(),
            _ => panic!("expected mesh"),
        }
    };
    assert!(Arc::ptr_eq(&first(&before, ids[1]), &first(&after, ids[1])));
    assert!(!Arc::ptr_eq(
        &first(&before, ids[0]),
        &first(&after, ids[0])
    ));
}

#[test]
fn named_dispatch_does_not_evaluate_unused_primary_or_side_input() {
    let mut graph = Graph::default();
    let list = add(&mut graph, NodeKind::Number);
    let pattern = add(&mut graph, NodeKind::Number);
    let side = add(&mut graph, NodeKind::Number);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    let tree = |numbers: &[f64]| Tree {
        branches: std::collections::BTreeMap::from([(
            vec![0],
            numbers.iter().copied().map(Value::Number).collect(),
        )]),
    };
    graph.bake_node(list, &tree(&[10., 20., 30.])).unwrap();
    graph.bake_node(pattern, &tree(&[1., 0.])).unwrap();
    graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 2.);
    let mut doc = PortProject::from_legacy(Project::new("dispatch", graph)).unwrap();
    for (id, input) in [(list, "list"), (pattern, "pattern"), (side, "side")] {
        doc.connect(PortRef::primary(id), dispatch, input).unwrap();
    }
    let a = port(dispatch, DISPATCH_A_PORT);
    let b = port(dispatch, DISPATCH_B_PORT);
    let mut demand = PortDemandEvaluator::default();
    let before = demand.evaluate_safe(&doc, &[a, b], &|| false).unwrap();
    let full = PortEvaluator::default()
        .evaluate_safe(&doc, &[a, b], &|| false)
        .unwrap();
    assert!(full.outputs[&PortRef::primary(dispatch)].is_err());
    assert!(!before.outputs.contains_key(&PortRef::primary(dispatch)));
    assert!(!before.outputs.contains_key(&PortRef::primary(side)));
    assert_eq!(before.outputs[&a], Ok(tree(&[10., 30.])));
    assert_eq!(before.outputs[&b], Ok(tree(&[20.])));
    assert_eq!(before.outputs[&a], full.outputs[&a]);
    assert_eq!(before.outputs[&b], full.outputs[&b]);
    doc.project
        .graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    let after = demand.evaluate_safe(&doc, &[b, a], &|| false).unwrap();
    assert_eq!(after.computed, 0);
    assert_eq!(after.outputs, before.outputs);
}

fn assert_normals(cache: &MeshNormalCache, mesh: &Mesh) {
    let full = vertex_normals(&mesh.vertices, &mesh.triangles);
    assert_eq!(full.len(), cache.normals().len());
    for (a, b) in full.iter().zip(cache.normals()) {
        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
    }
}

#[test]
fn local_normals_are_bit_exact_and_transactional() {
    let original = Arc::new(grid(12));
    let mut cache = MeshNormalCache::new(original.clone(), &|| false).unwrap();
    assert_normals(&cache, &original);
    let mut edited = (*original).clone();
    edited.vertices[65][2] = 2.;
    let edited = Arc::new(edited);
    let work = cache.update(edited.clone(), &|| false).unwrap();
    assert_eq!(work.faces, 6);
    assert_eq!(work.vertices, 7);
    assert_eq!(work.face_ids.len(), work.faces);
    assert_eq!(work.vertex_ids.len(), work.vertices);
    assert!(work.vertex_ids.contains(&65));
    assert!(!work.rebuilt);
    assert_normals(&cache, &edited);
    assert_eq!(cache.update(edited.clone(), &|| false).unwrap().faces, 0);
    assert!(cache.update(original.clone(), &|| true).is_err());
    assert!(Arc::ptr_eq(cache.mesh(), &edited));
    let polls = Cell::new(0);
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() >= 6
    };
    assert!(cache.update(original.clone(), &stop).is_err());
    assert!(Arc::ptr_eq(cache.mesh(), &edited));
    let mut invalid = (*edited).clone();
    invalid.triangles[0][0] = u32::MAX;
    assert!(cache.update(Arc::new(invalid), &|| false).is_err());
    assert!(Arc::ptr_eq(cache.mesh(), &edited));
    cache.update(original.clone(), &|| false).unwrap();
    assert_normals(&cache, &original);
    let mut changed_topology = (*original).clone();
    changed_topology.triangles.extend([[0, 0, 1], [0, 1, 2]]);
    let changed_topology = Arc::new(changed_topology);
    assert!(
        cache
            .update(changed_topology.clone(), &|| false)
            .unwrap()
            .rebuilt
    );
    assert_normals(&cache, &changed_topology);
}

fn curve_fixture() -> (Vec<Point3>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let controls = (0..7).map(|i| [i as f64, (i * i) as f64, 0.]).collect();
    let weights = vec![1., 2., 1., 3., 2., 1., 1.];
    let knots = vec![0., 0., 0., 0.25, 0.5, 0.5, 0.75, 1., 1., 1.];
    let parameters = (0..=400).map(|i| i as f64 / 400.).collect();
    (controls, weights, knots, parameters)
}

#[test]
fn rational_curve_samples_match_scalar_at_repeated_knots_and_after_undo() {
    let (controls, weights, knots, parameters) = curve_fixture();
    let mut cache = NurbsSampleCache::new(
        2,
        controls.clone(),
        weights.clone(),
        knots.clone(),
        parameters.clone(),
        &|| false,
    )
    .unwrap();
    let original = cache.samples().to_vec();
    let mut edited = controls.clone();
    edited[1][2] = 7.;
    let count = cache
        .update_control_points(edited.clone(), &|| false)
        .unwrap();
    assert!(count > 0 && count < parameters.len());
    let fresh = NurbsCurve::new(2, edited, weights, knots).unwrap();
    for (&parameter, sample) in parameters.iter().zip(cache.samples()) {
        assert_eq!(
            fresh.point(parameter).unwrap().map(f64::to_bits),
            sample.map(f64::to_bits)
        );
    }
    let saved = cache.samples().to_vec();
    let mut bad = controls.clone();
    bad[0][0] = f64::NAN;
    assert!(cache.update_control_points(bad, &|| false).is_err());
    assert_eq!(cache.samples(), saved);
    assert!(
        cache
            .update_control_points(controls.clone(), &|| true)
            .is_err()
    );
    assert_eq!(cache.samples(), saved);
    let polls = Cell::new(0);
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() >= 4
    };
    assert!(
        cache
            .update_control_points(controls.clone(), &stop)
            .is_err()
    );
    assert_eq!(cache.samples(), saved);
    cache.update_control_points(controls, &|| false).unwrap();
    for (a, b) in cache.samples().iter().zip(original) {
        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
    }
}

/// Informational release comparison against full evaluation in the same build.
#[test]
#[ignore = "release timing fixture; run with --ignored --nocapture --test-threads=1"]
fn delta_release_timings() {
    let (mut doc, points) = point_graph(512);
    let requested: Vec<_> = points[..64].iter().map(|&id| port(id, X_PORT)).collect();
    let mut demand = PortDemandEvaluator::default();
    let mut full = PortEvaluator::default();
    demand.evaluate_safe(&doc, &requested, &|| false).unwrap();
    full.evaluate_safe(&doc, &requested, &|| false).unwrap();
    for changed in [0, 1, 8, 64] {
        let mut local_ms = Vec::new();
        let mut full_ms = Vec::new();
        let mut cold_ms = Vec::new();
        for iteration in 0..20 {
            for &id in &points[..changed] {
                doc.project
                    .graph
                    .node_mut(id)
                    .unwrap()
                    .params
                    .insert("x".into(), iteration as f64);
            }
            let start = Instant::now();
            let a = demand.evaluate_safe(&doc, &requested, &|| false).unwrap();
            local_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let b = full.evaluate_safe(&doc, &requested, &|| false).unwrap();
            full_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let c = PortEvaluator::default()
                .evaluate_safe(&doc, &requested, &|| false)
                .unwrap();
            cold_ms.push(start.elapsed().as_secs_f64() * 1000.);
            for (endpoint, tree) in &a.outputs {
                assert_eq!(tree, &c.outputs[endpoint]);
                assert_eq!(tree, &b.outputs[endpoint]);
            }
            println!(
                "graph changed={changed} iteration={iteration} demand_computed={} demand_cached={} full_computed={} full_cached={}",
                a.computed, a.cached, b.computed, b.cached
            );
        }
        for (label, times) in [
            ("demand", local_ms),
            ("full_warm", full_ms),
            ("full_cold", cold_ms),
        ] {
            print_quantiles("graph", changed, label, times);
        }
    }
    let original = Arc::new(grid(200));
    let mut cache = MeshNormalCache::new(original.clone(), &|| false).unwrap();
    for changed in [1, 64, 4096] {
        let mut local_ms = Vec::new();
        let mut full_ms = Vec::new();
        for iteration in 0..20 {
            let mut mesh = (*original).clone();
            for vertex in mesh.vertices.iter_mut().take(changed) {
                vertex[2] = (iteration + 1) as f64;
            }
            let mesh = Arc::new(mesh);
            let start = Instant::now();
            let work = cache.update(mesh.clone(), &|| false).unwrap();
            local_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let full = vertex_normals(&mesh.vertices, &mesh.triangles);
            full_ms.push(start.elapsed().as_secs_f64() * 1000.);
            for (a, b) in full.iter().zip(cache.normals()) {
                assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
            }
            println!(
                "mesh changed={changed} iteration={iteration} faces={} vertices={}",
                work.faces, work.vertices
            );
        }
        for (label, times) in [("local", local_ms), ("full", full_ms)] {
            print_quantiles("mesh", changed, label, times);
        }
    }
    let (controls, weights, knots, parameters) = curve_fixture();
    let mut cache = NurbsSampleCache::new(
        2,
        controls.clone(),
        weights.clone(),
        knots.clone(),
        parameters.clone(),
        &|| false,
    )
    .unwrap();
    for changed in [1, 3, 7] {
        let mut local_ms = Vec::new();
        let mut full_ms = Vec::new();
        for iteration in 0..20 {
            let mut edited = controls.clone();
            for point in &mut edited[..changed] {
                point[2] = (iteration + 1) as f64;
            }
            let start = Instant::now();
            let work = cache
                .update_control_points(edited.clone(), &|| false)
                .unwrap();
            local_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let curve = NurbsCurve::new(2, edited, weights.clone(), knots.clone()).unwrap();
            let full: Vec<_> = parameters
                .iter()
                .map(|&t| curve.point(t).unwrap())
                .collect();
            full_ms.push(start.elapsed().as_secs_f64() * 1000.);
            for (a, b) in full.iter().zip(cache.samples()) {
                assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
            }
            println!("curve changed={changed} iteration={iteration} samples={work}");
        }
        for (label, times) in [("local", local_ms), ("full", full_ms)] {
            print_quantiles("curve", changed, label, times);
        }
    }
}
