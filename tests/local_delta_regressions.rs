use nodes::mesh_tools::incremental_normals::MeshNormalCache;
use nodes::mesh_tools::vertex_normals;
use nodes::model::{Graph, Mesh, NodeId, NodeKind};
use nodes::multi_port::demand::PortDemandEvaluator;
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT};
use nodes::persistence::Project;
use std::sync::Arc;
use std::time::Instant;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn point_graph(count: usize) -> (PortProject, Vec<NodeId>) {
    let mut graph = Graph::default();
    let points = (0..count).map(|_| add(&mut graph, NodeKind::Point)).collect();
    (PortProject::from_legacy(Project::new("demand", graph)).unwrap(), points)
}

fn port(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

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
        let full = PortEvaluator::default().evaluate_safe(&doc, &requested, &|| false).unwrap();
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
    doc.project.graph.node_mut(points[0]).unwrap().params.insert("x".into(), 3.);
    let changed = demand.evaluate_safe(&doc, &[target], &|| false).unwrap();
    assert!(changed.computed > 0);
    assert_ne!(changed.outputs[&target], warm.outputs[&target]);
    let stopped = demand.evaluate_safe(&doc, &[target], &|| true).unwrap();
    assert!(stopped.cancelled && stopped.outputs.is_empty());
    let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();
    let cold = PortEvaluator::default().evaluate_safe(&doc, &[target], &|| false).unwrap();
    let recovered = demand.evaluate_safe(&doc, &[target], &|| false).unwrap();
    assert_eq!(recovered.outputs[&target], cold.outputs[&target]);
    assert!(demand.evaluate_safe(&doc, &[], &|| false).is_err());
    assert!(demand.evaluate_safe(&doc, &[port(points[0], u32::MAX)], &|| false).is_err());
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
    let doc = PortProject::from_legacy(Project::new("remote", graph)).unwrap();
    let requested = [PortRef::primary(receiver)];
    let mut demand = PortDemandEvaluator::default();
    let full = PortEvaluator::default().evaluate(&doc, &requested, &|| false).unwrap();
    let partial = demand.evaluate(&doc, &requested, &|| false).unwrap();
    assert_eq!(partial.outputs, full.outputs);
    assert!(demand.evaluate_safe(&doc, &[PortRef::primary(source)], &|| false).is_err());
}

fn grid(side: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..side {
        for x in 0..side {
            mesh.vertices.push([x as f64, y as f64, 0.]);
        }
    }
    for y in 0..side - 1 {
        for x in 0..side - 1 {
            let a = (y * side + x) as u32;
            let b = a + side as u32;
            mesh.triangles.extend([[a, a + 1, b], [a + 1, b + 1, b]]);
        }
    }
    mesh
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
    assert!(!work.rebuilt);
    assert_normals(&cache, &edited);
    assert_eq!(cache.update(edited.clone(), &|| false).unwrap().faces, 0);
    assert!(cache.update(original.clone(), &|| true).is_err());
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
    assert!(cache.update(changed_topology.clone(), &|| false).unwrap().rebuilt);
    assert_normals(&cache, &changed_topology);
}

fn quantile(mut times: Vec<f64>, percentile: usize) -> f64 {
    times.sort_by(f64::total_cmp);
    times[(times.len() * percentile).div_ceil(100) - 1]
}

/// Informational release benchmark: compare cold full, warm full and demand
/// evaluation on the same document, plus local versus complete normal rebuild.
/// No wall-clock threshold is asserted on shared CI runners.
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
                doc.project.graph.node_mut(id).unwrap().params.insert("x".into(), iteration as f64);
            }
            let start = Instant::now();
            let a = demand.evaluate_safe(&doc, &requested, &|| false).unwrap();
            local_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let b = full.evaluate_safe(&doc, &requested, &|| false).unwrap();
            full_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let c = PortEvaluator::default().evaluate_safe(&doc, &requested, &|| false).unwrap();
            cold_ms.push(start.elapsed().as_secs_f64() * 1000.);
            for (endpoint, tree) in &a.outputs {
                assert_eq!(tree, &c.outputs[endpoint]);
                assert_eq!(tree, &b.outputs[endpoint]);
            }
            println!("graph changed={changed} iteration={iteration} demand_computed={} demand_cached={} full_computed={} full_cached={}", a.computed, a.cached, b.computed, b.cached);
        }
        for (label, times) in [("demand", local_ms), ("full_warm", full_ms), ("full_cold", cold_ms)] {
            println!("graph changed={changed} {label} p50_ms={} p95_ms={}", quantile(times.clone(), 50), quantile(times, 95));
        }
    }
    let original = Arc::new(grid(200));
    let mut cache = MeshNormalCache::new(original.clone(), &|| false).unwrap();
    for changed in [1, 64, 4096] {
        let mut local_ms = Vec::new();
        let mut full_ms = Vec::new();
        for iteration in 0..20 {
            let mut mesh = (*original).clone();
            for i in 0..changed {
                mesh.vertices[i][2] = (iteration + 1) as f64;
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
            println!("mesh changed={changed} iteration={iteration} faces={} vertices={}", work.faces, work.vertices);
        }
        for (label, times) in [("local", local_ms), ("full", full_ms)] {
            println!("mesh changed={changed} {label} p50_ms={} p95_ms={}", quantile(times.clone(), 50), quantile(times, 95));
        }
    }
}
