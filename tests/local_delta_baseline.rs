//! Runs against both the pinned base and candidate with no new API dependency.
mod local_delta_fixture;

use local_delta_fixture::{grid, point_graph, port, print_quantiles};
use nodes::mesh_tools::vertex_normals;
use nodes::multi_port::{PortEvaluator, X_PORT};
use std::hint::black_box;
use std::time::Instant;

#[test]
#[ignore = "paired release baseline fixture"]
fn full_release_timings() {
    let (mut doc, points) = point_graph(512);
    let requested: Vec<_> = points[..64].iter().map(|&id| port(id, X_PORT)).collect();
    let mut full = PortEvaluator::default();
    full.evaluate_safe(&doc, &requested, &|| false).unwrap();
    for changed in [0, 1, 8, 64] {
        let mut warm_ms = Vec::new();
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
            let a = full.evaluate_safe(&doc, &requested, &|| false).unwrap();
            warm_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let b = PortEvaluator::default()
                .evaluate_safe(&doc, &requested, &|| false)
                .unwrap();
            cold_ms.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!(a.outputs, b.outputs);
            assert!(a.outputs.values().all(Result::is_ok));
            println!(
                "graph changed={changed} iteration={iteration} computed={} cached={}",
                a.computed, a.cached
            );
        }
        print_quantiles("graph", changed, "full_warm", warm_ms);
        print_quantiles("graph", changed, "full_cold", cold_ms);
    }
    let original = grid(200);
    for changed in [1, 64, 4096] {
        let mut times = Vec::new();
        for iteration in 0..20 {
            let mut mesh = original.clone();
            for vertex in mesh.vertices.iter_mut().take(changed) {
                vertex[2] = (iteration + 1) as f64;
            }
            let start = Instant::now();
            let normals = black_box(vertex_normals(&mesh.vertices, &mesh.triangles));
            times.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!(normals.len(), mesh.vertices.len());
        }
        print_quantiles("mesh", changed, "full", times);
    }
}
