//! Independent mixed fan-in/fan-out acceptance fixture, not a native multi-port claim.
use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::graph_api::{self, Edit, Request};
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    PortEvaluation, PortEvaluator, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT,
};
use nodes::persistence::{self, Project};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const SOURCES: usize = 4;
const SEED: u64 = 0x1416_1049_0276_2026;

fn points(source: usize) -> [[f64; 3]; 4] {
    let k = source as f64 * 100.;
    [
        [k + 2., k + 13., k + 101.],
        [k - 7., k + 19., k + 3.],
        [k + 11., k - 5., k + 29.],
        [k + 23., k + 37., k - 17.],
    ]
}

fn sparse(values: [Value; 4]) -> Tree {
    let [a, b, c, d] = values;
    Tree {
        branches: [
            (vec![0], vec![a]),
            (vec![2, 3], vec![b, c]),
            (vec![5], vec![]),
            (vec![9, 1, 4], vec![d]),
        ]
        .into(),
    }
}

fn numbers(source: usize, coefficients: [f64; 3]) -> Tree {
    sparse(points(source).map(|[x, y, z]| {
        Value::Number(coefficients[0] * x + coefficients[1] * y + coefficients[2] * z)
    }))
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn fixture(count: usize) -> PortProject {
    assert!(count >= 8 && (count - SOURCES).is_multiple_of(4));
    let mut graph = Graph::default();
    for source in 0..SOURCES {
        let id = graph
            .add(NodeKind::Point, [0., source as f32 * 100.])
            .unwrap();
        assert_eq!(id, source as NodeId);
        graph
            .bake_node(id, &sparse(points(source).map(Value::Point)))
            .unwrap();
    }
    let first = graph.add(NodeKind::Add, [300., 0.]).unwrap();
    assert_eq!(first, SOURCES as NodeId);
    let template = graph.node(first).unwrap().clone();
    for index in SOURCES + 1..count {
        let mut node = template.clone();
        node.id = index as NodeId;
        graph.nodes.push(node);
    }
    graph.next_id = count as NodeId;
    let mut doc = PortProject::from_legacy(Project::new("Mixed diamond", graph)).unwrap();
    for (group, start) in (SOURCES..count).step_by(4).enumerate() {
        let a = start as NodeId;
        let source = (group % SOURCES) as NodeId;
        let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(source, port));
        // Distinct input slots converge, and Y/Z each fan out. There is no
        // claim that the current graph supports multiple sources in one slot.
        for (from, to, input) in [
            (x, a, "a"),
            (y, a, "b"),
            (y, a + 1, "a"),
            (z, a + 1, "b"),
            (PortRef::primary(a), a + 2, "a"),
            (PortRef::primary(a + 1), a + 2, "b"),
            (PortRef::primary(a + 2), a + 3, "a"),
            (z, a + 3, "b"),
        ] {
            doc.wires.push(Wire {
                from,
                to,
                input: input.into(),
            });
        }
    }
    doc.validate().unwrap();
    doc
}

fn check(result: &PortEvaluation, count: usize, dirty: bool) {
    assert!(!result.cancelled);
    assert_eq!(result.outputs.len(), count + SOURCES * 3);
    assert!(result.outputs.values().all(Result::is_ok));
    for source in 0..SOURCES {
        let id = source as NodeId;
        assert_eq!(
            result.outputs[&PortRef::primary(id)].as_ref().unwrap(),
            &sparse(points(source).map(Value::Point))
        );
        for (axis, coefficients) in [
            (X_PORT, [1., 0., 0.]),
            (Y_PORT, [0., 1., 0.]),
            (Z_PORT, [0., 0., 1.]),
        ] {
            assert_eq!(
                result.outputs[&endpoint(id, axis)].as_ref().unwrap(),
                &numbers(source, coefficients)
            );
        }
    }
    for (group, start) in (SOURCES..count).step_by(4).enumerate() {
        let last = if group == 0 && dirty {
            [2., 2., 1.]
        } else {
            [1., 2., 2.]
        };
        for (offset, coefficients) in [[1., 1., 0.], [0., 1., 1.], [1., 2., 1.], last]
            .into_iter()
            .enumerate()
        {
            let id = PortRef::primary((start + offset) as NodeId);
            assert_eq!(
                result.outputs[&id].as_ref().unwrap(),
                &numbers(group % SOURCES, coefficients),
                "group={group} endpoint={id:?}"
            );
        }
    }
}

fn evaluate(engine: &mut PortEvaluator, doc: &PortProject) -> (PortEvaluation, f64) {
    let start = Instant::now();
    let result = engine.evaluate_safe(doc, &[], &|| false).unwrap();
    (result, start.elapsed().as_secs_f64() * 1000.)
}

fn sample(count: usize) -> [f64; 5] {
    let doc = fixture(count);
    let start = Instant::now();
    let bytes = doc.encode().unwrap();
    let encode_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    let mut reopened = PortProject::decode(&bytes).unwrap();
    let decode_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(reopened, doc);
    let mut engine = PortEvaluator::default();
    let (cold, cold_ms) = evaluate(&mut engine, &reopened);
    check(&cold, count, false);
    assert_eq!((cold.computed, cold.cached), (count + 12, 0));
    drop(cold);
    let (warm, warm_ms) = evaluate(&mut engine, &reopened);
    check(&warm, count, false);
    assert_eq!((warm.computed, warm.cached), (0, count + 12));
    drop(warm);
    let target = (SOURCES + 3) as NodeId;
    assert!(
        reopened
            .replace_input_wire(
                Some(endpoint(0, Z_PORT)),
                Some(endpoint(0, X_PORT)),
                target,
                "b",
            )
            .unwrap()
    );
    let (dirty, dirty_ms) = evaluate(&mut engine, &reopened);
    check(&dirty, count, true);
    assert_eq!((dirty.computed, dirty.cached), (1, count + 11));
    let dirty_bytes = reopened.encode().unwrap();
    let dirty_reopened = PortProject::decode(&dirty_bytes).unwrap();
    let (fresh, _) = evaluate(&mut PortEvaluator::default(), &dirty_reopened);
    check(&fresh, count, true);
    assert_eq!(fresh.outputs, dirty.outputs);
    println!(
        "authored={count} adapters=12 wires={} bytes={} cold_computed={} warm_computed=0 dirty_computed=1",
        doc.wires.len(),
        bytes.len(),
        count + 12
    );
    [encode_ms, decode_ms, cold_ms, warm_ms, dirty_ms]
}

#[test]
fn mixed_diamond_sparse_roundtrip_and_dirty_rewire() {
    sample(100);
}

#[test]
fn semantic_wire_mutation_smoke_rejects_invalid_documents() {
    let original = fixture(100);
    let bytes = original.encode().unwrap();
    let mut state = SEED;
    for iteration in 0..120 {
        // Fixed deterministic xorshift, independent of the product random node.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let mut bad = original.clone();
        let index = (state % bad.wires.len() as u64) as usize;
        let wire = &mut bad.wires[index];
        match iteration % 6 {
            0 => wire.from.node = NodeId::MAX,
            1 => wire.from.port = u32::MAX,
            2 => wire.to = NodeId::MAX,
            3 => wire.input = "__unknown_input__".into(),
            4 => {
                let duplicate = wire.clone();
                bad.wires.push(duplicate);
            }
            _ => wire.from = PortRef::primary(wire.to),
        }
        // Serialize without the validating writer to reach the reader.
        let corrupted = serde_json::to_vec(&bad).unwrap();
        assert!(
            PortProject::decode(&corrupted).is_err(),
            "seed={SEED:#x} iteration={iteration} wire={index}"
        );
        assert_eq!(original.encode().unwrap(), bytes);
    }
    let mut reversed = original.clone();
    reversed.wires.reverse();
    let reversed = PortProject::decode(&reversed.encode().unwrap()).unwrap();
    let (out, _) = evaluate(&mut PortEvaluator::default(), &reversed);
    check(&out, 100, false);
    let mut candidate = original.clone();
    assert!(
        candidate
            .replace_input_wire(
                Some(endpoint(0, Z_PORT)),
                Some(endpoint(0, u32::MAX)),
                (SOURCES + 3) as NodeId,
                "b",
            )
            .is_err()
    );
    assert_eq!(candidate.encode().unwrap(), bytes);
    println!("seed={SEED:#x} invalid_cases=120 valid_reorder=1 atomic_reject=1");
}

#[test]
fn cancelled_and_independent_concurrent_requests_recover() {
    let doc = fixture(100);
    let mut engine = PortEvaluator::default();
    let (first, _) = evaluate(&mut engine, &doc);
    check(&first, 100, false);
    let calls = AtomicUsize::new(0);
    let cancelled = engine
        .evaluate_safe(&doc, &[], &|| calls.fetch_add(1, Ordering::Relaxed) == 1)
        .unwrap();
    assert!(cancelled.cancelled);
    assert!(cancelled.outputs.is_empty());
    let (recovered, _) = evaluate(&mut engine, &doc);
    check(&recovered, 100, false);
    assert_eq!(recovered.outputs, first.outputs);
    std::thread::scope(|scope| {
        let left = scope.spawn(|| evaluate(&mut PortEvaluator::default(), &doc).0);
        let right = scope.spawn(|| evaluate(&mut PortEvaluator::default(), &doc).0);
        let left = left.join().unwrap();
        let right = right.join().unwrap();
        check(&left, 100, false);
        check(&right, 100, false);
        assert_eq!(left.outputs, right.outputs);
    });
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_copy_ai_edit_cluster_and_normal_save_reopen() {
    let doc = fixture(100);
    let original = doc.encode().unwrap();
    let mut normal = doc.materialize_point_ports_for_legacy_copy().unwrap();
    let start = SOURCES as NodeId;
    let last = start + 3;
    let x_adapter = normal.graph.node(start).unwrap().inputs["a"];
    let request = Request {
        api_version: graph_api::API_VERSION,
        edits: vec![Edit::Connect {
            from: x_adapter.to_string(),
            to: last.to_string(),
            input: "b".into(),
        }],
    };
    graph_api::apply(&mut normal.graph, &request).unwrap();
    let edited = graph_api::evaluate(&normal.graph, &|| false).unwrap();
    assert_eq!(
        edited.outputs[&last].as_ref().unwrap(),
        &numbers(0, [2., 2., 1.])
    );
    let inner =
        cluster::group_nodes(&mut normal.graph, &[start, start + 1, start + 2], "Inner").unwrap();
    let outer = cluster::group_nodes(&mut normal.graph, &[inner, last], "Outer").unwrap();
    let before = normal.graph.clone();
    assert!(graph_api::apply(&mut normal.graph, &request).is_err());
    assert_eq!(normal.graph, before);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stamp = format!(
        "{stamp}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let scratch =
        Scratch(std::env::temp_dir().join(format!("nodes-quality-{}-{stamp}", std::process::id())));
    std::fs::create_dir(&scratch.0).unwrap();
    let path = scratch.0.join("normal.morph");
    persistence::save(&path, &normal).unwrap();
    let reopened = persistence::load(&path).unwrap();
    assert_eq!(normal, reopened);
    let mut serial = Evaluator::default();
    serial.set_max_threads(1);
    let mut parallel = Evaluator::default();
    parallel.set_max_threads(4);
    let serial = serial.evaluate(&reopened.graph, &|| false);
    let parallel = parallel.evaluate(&reopened.graph, &|| false);
    assert!(!serial.cancelled && !parallel.cancelled);
    assert!(serial.outputs.values().all(Result::is_ok));
    assert_eq!(serial.outputs, parallel.outputs);
    assert_eq!(
        serial.outputs[&outer].as_ref().unwrap(),
        &numbers(0, [2., 2., 1.])
    );
    for (group, start) in (SOURCES..100).step_by(4).enumerate().skip(1) {
        assert_eq!(
            serial.outputs[&((start + 3) as NodeId)].as_ref().unwrap(),
            &numbers(group % SOURCES, [1., 2., 2.])
        );
    }
    assert_eq!(doc.encode().unwrap(), original);
}

#[test]
#[ignore = "opt-in 1k/10k mixed diamond measurements; run with nocapture and one test thread"]
fn mixed_diamond_performance() {
    for count in [100, 1_000, 10_000] {
        const SAMPLES: usize = 7;
        let _ = sample(count);
        let mut samples = [[0.; SAMPLES]; 5];
        for (index, phases) in (0..SAMPLES).map(|_| sample(count)).enumerate() {
            for (phase, elapsed) in phases.into_iter().enumerate() {
                samples[phase][index] = elapsed;
            }
        }
        for (phase, values) in ["encode", "decode", "cold", "warm", "dirty"]
            .into_iter()
            .zip(&mut samples)
        {
            values.sort_by(f64::total_cmp);
            println!(
                "quality_metric authored={count} phase={phase} samples={SAMPLES} p50_ms={:.3} p95_ms={:.3} max_ms={:.3} raw_sorted_ms={values:?}",
                values[3], values[6], values[6]
            );
        }
    }
}
