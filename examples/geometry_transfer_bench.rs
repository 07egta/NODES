//! Same executable source is copied to the pinned baseline and candidate.
use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_extra;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn mesh(value: &Value) -> &Arc<Mesh> {
    match value {
        Value::Mesh(mesh) => mesh,
        _ => panic!("expected mesh"),
    }
}

fn summarize(meshes: &[&Arc<Mesh>]) -> (String, usize, usize, usize) {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut update = |x: u64| {
        hash = (hash ^ x).wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut unique = BTreeSet::new();
    let mut payload = 0;
    let mut vertices = 0;
    let mut triangles = 0;
    for m in meshes {
        update(m.vertices.len() as u64);
        update(m.triangles.len() as u64);
        for p in &m.vertices {
            for x in p {
                update(x.to_bits());
            }
        }
        for t in &m.triangles {
            for i in t {
                update(u64::from(*i));
            }
        }
        vertices += m.vertices.len();
        triangles += m.triangles.len();
        if unique.insert(Arc::as_ptr(m)) {
            payload += m.vertices.len() * size_of::<[f64; 3]>()
                + m.triangles.len() * size_of::<[u32; 3]>();
        }
    }
    (format!("{hash:016x}"), vertices, triangles, payload)
}

fn outputs(ev: &Evaluation) -> Vec<&Arc<Mesh>> {
    assert!(!ev.cancelled);
    ev.outputs
        .values()
        .flat_map(|tree| tree.as_ref().unwrap().branches.values().flatten())
        .map(mesh)
        .collect()
}

fn merge_graph(many: bool) -> Graph {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Sphere);
    let p = &mut graph.node_mut(source).unwrap().params;
    p.insert("segments".into(), 192.);
    p.insert("rings".into(), 96.);
    if many {
        let array = add(&mut graph, NodeKind::LinearArray);
        graph
            .node_mut(array)
            .unwrap()
            .params
            .insert("count".into(), 6.);
        graph.connect(source, array, "geometry").unwrap();
        let merge = add(&mut graph, NodeKind::Merge);
        graph.connect(array, merge, "geometry").unwrap();
    } else {
        for _ in 0..8 {
            let merge = add(&mut graph, NodeKind::Merge);
            graph.connect(source, merge, "geometry").unwrap();
        }
    }
    graph
}

fn camera_input() -> Value {
    const SIDE: u32 = 400;
    let mut vertices = Vec::with_capacity((SIDE * SIDE) as usize);
    let mut triangles = Vec::with_capacity((2 * (SIDE - 1) * (SIDE - 1)) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            vertices.push([f64::from(x), f64::from(y), 0.]);
            if x + 1 < SIDE && y + 1 < SIDE {
                let a = y * SIDE + x;
                triangles.extend([[a, a + 1, a + SIDE], [a + 1, a + SIDE + 1, a + SIDE]]);
            }
        }
    }
    Value::Mesh(Arc::new(Mesh {
        vertices,
        triangles,
    }))
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 1 {
        // cargo test --all-targets compiles this example; no default workload.
        return;
    }
    let case = args[1].as_str();
    let reps: usize = args.get(2).map_or(3, |s| s.parse().unwrap());
    assert!((1..=20).contains(&reps));
    let mut times = Vec::with_capacity(reps);
    let mut results = Vec::with_capacity(reps);
    if case == "camera" {
        let input = camera_input();
        let center = Value::Point([1., 2., 3.]);
        let factor = Value::Number(2.);
        for _ in 0..reps {
            let start = Instant::now();
            let out = gh_extra::run_item(
                NodeKind::CameraObscura,
                &[&input, &center, &factor],
                &|| false,
            )
            .unwrap();
            times.push(start.elapsed().as_secs_f64() * 1000.);
            results.push(summarize(&[mesh(&input), mesh(&out[0])]));
        }
    } else {
        assert!(matches!(case, "merge-one" | "merge-many"));
        let graph = merge_graph(case == "merge-many");
        for _ in 0..reps {
            let mut evaluator = Evaluator::default();
            evaluator.set_max_threads(1);
            let start = Instant::now();
            let ev = evaluator.evaluate(&graph, &|| false);
            times.push(start.elapsed().as_secs_f64() * 1000.);
            results.push(summarize(&outputs(&ev)));
        }
    }
    assert!(results.windows(2).all(|p| p[0] == p[1]));
    let (digest, vertices, triangles, payload) = &results[0];
    println!(
        "{}",
        serde_json::json!({
            "case": case,
            "timings_ms": times,
            "digest": digest,
            "logical_vertices": vertices,
            "logical_triangles": triangles,
            "unique_mesh_payload_bytes": payload
        })
    );
}
