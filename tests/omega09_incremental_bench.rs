//! Opt-in wall-clock benchmark. Run with:
//! cargo test --release --test omega09_incremental_bench -- --ignored --nocapture
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use std::time::Instant;

#[test]
#[ignore = "manual release-mode benchmark"]
fn independent_boxes() {
    println!("nodes,cold_ms,edit_median_ms,computed,cached,output_weight,mesh_payload_bytes");
    for count in [100, 1000, 10_000] {
        let mut graph = Graph::default();
        let ids: Vec<_> = (0..count)
            .map(|_| graph.add(NodeKind::Box, [0., 0.]).unwrap())
            .collect();
        let mut engine = Evaluator::default();
        let start = Instant::now();
        let mut previous = engine.evaluate(&graph, &|| false);
        let cold = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(previous.computed, count);
        assert!(previous.outputs.values().all(Result::is_ok));
        let mut times = Vec::new();
        for i in 0..7 {
            graph
                .node_mut(ids[0])
                .unwrap()
                .params
                .insert("width".into(), if i % 2 == 0 { 41. } else { 42. });
            let start = Instant::now();
            let next = engine.evaluate(&graph, &|| false);
            times.push(start.elapsed().as_secs_f64() * 1000.);
            assert!(!next.cancelled);
            assert_eq!((next.computed, next.cached), (1, count - 1));
            for &id in &ids[1..] {
                let a = previous.outputs[&id].as_ref().unwrap();
                let b = next.outputs[&id].as_ref().unwrap();
                let (Value::Mesh(a), Value::Mesh(b)) =
                    (&a.branches[&vec![0]][0], &b.branches[&vec![0]][0])
                else {
                    panic!("expected mesh");
                };
                assert!(std::sync::Arc::ptr_eq(a, b));
            }
            previous = next;
        }
        times.sort_by(f64::total_cmp);
        let weight: usize = previous
            .outputs
            .values()
            .map(|r| r.as_ref().unwrap().weight())
            .sum();
        // Logical payload, not process RSS or allocated capacity. Shared payload
        // is counted once per output; the benchmark uses independent meshes.
        let bytes: usize = previous
            .outputs
            .values()
            .flat_map(|r| r.as_ref().unwrap().branches.values().flatten())
            .map(|value| match value {
                Value::Mesh(mesh) => {
                    mesh.vertices.len() * std::mem::size_of::<[f64; 3]>()
                        + mesh.triangles.len() * std::mem::size_of::<[u32; 3]>()
                }
                _ => 0,
            })
            .sum();
        println!(
            "{count},{cold:.3},{:.3},{},{},{weight},{bytes}",
            times[times.len() / 2],
            previous.computed,
            previous.cached
        );
    }
}
