//! Actual tagged graph baseline for the native endpoint migration (#1043).
//! Keep this fixture independent of the unmerged native graph/evaluator PRs.
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluation, PortEvaluator, PortProject, PortRef, Wire, X_PORT, Z_PORT};
use nodes::persistence::Project;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const GROUPS: usize = 2_000;
const AUTHORED: usize = GROUPS * 5;
const LOWERED: usize = GROUPS * 7;

struct Fixture {
    document: PortProject,
    checks: Vec<(PortRef, f64)>,
    changed: PortRef,
    affected: Vec<PortRef>,
}

fn fixture(groups: usize) -> Fixture {
    assert!(groups > 0);
    let mut graph = Graph::default();
    let mut wires = Vec::with_capacity(groups * 4);
    let mut checks = Vec::with_capacity(groups * 6);
    let mut changed = None;
    let mut affected = Vec::new();
    for group in 0..groups {
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let x_value = group as f64;
        let z_value = 10_000. + group as f64;
        let node = graph.nodes.last_mut().unwrap();
        node.params.insert("x".into(), x_value);
        node.params.insert("z".into(), z_value);
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        checks.extend([(x, x_value), (z, z_value)]);
        if group == 0 {
            changed = Some(x);
            affected.push(x);
        }
        for lane in 0..4 {
            let consumer = graph.add(NodeKind::Add, [0.; 2]).unwrap();
            graph
                .nodes
                .last_mut()
                .unwrap()
                .params
                .insert("b".into(), f64::from(lane));
            let (from, expected) = if lane < 2 {
                (x, x_value)
            } else {
                (z, z_value)
            };
            wires.push(Wire {
                from,
                to: consumer,
                input: "a".into(),
            });
            let output = PortRef::primary(consumer);
            checks.push((output, expected + f64::from(lane)));
            if group == 0 && lane < 2 {
                affected.push(output);
            }
        }
    }
    let mut document = PortProject::from_legacy(Project::new("port-reference", graph)).unwrap();
    // Assign the authored endpoint wires in one batch. This is a fixture,
    // not a new graph format or an alternate model API.
    document.wires = wires;
    let document = PortProject::decode(&document.encode().unwrap()).unwrap();
    Fixture {
        document,
        checks,
        changed: changed.unwrap(),
        affected,
    }
}

fn verify(result: &PortEvaluation, fixture: &Fixture, delta: f64) {
    assert!(!result.cancelled);
    for &(endpoint, expected) in &fixture.checks {
        let expected = if fixture.affected.contains(&endpoint) {
            expected + delta
        } else {
            expected
        };
        let actual = result.outputs[&endpoint].as_ref().unwrap();
        assert_eq!(
            actual,
            &Tree::single(Value::Number(expected)),
            "endpoint {endpoint:?}"
        );
    }
}

fn measure(
    evaluator: &mut PortEvaluator,
    document: &PortProject,
) -> (PortEvaluation, Duration) {
    let start = Instant::now();
    let result = evaluator.evaluate(document, &[], &|| false).unwrap();
    (result, start.elapsed())
}

#[test]
fn ten_thousand_authored_nodes_reference_cold_warm_dirty_and_cancel() {
    let fixture = fixture(GROUPS);
    assert_eq!(fixture.document.project.graph.nodes.len(), AUTHORED);
    assert_eq!(fixture.document.wires.len(), GROUPS * 4);
    let mut changed = fixture.document.clone();
    changed
        .project
        .graph
        .node_mut(fixture.changed.node)
        .unwrap()
        .params
        .insert("x".into(), 100.);
    let mut serial = None;
    for cap in [1, 4] {
        let mut evaluator = PortEvaluator::default();
        evaluator.set_max_threads(cap);
        let (cold, cold_time) = measure(&mut evaluator, &fixture.document);
        verify(&cold, &fixture, 0.);
        assert_eq!(cold.outputs.len(), LOWERED);
        assert_eq!((cold.computed, cold.cached), (LOWERED, 0));
        if let Some(expected) = &serial {
            assert_eq!(&cold.outputs, expected);
        } else {
            serial = Some(cold.outputs.clone());
        }

        let (warm, warm_time) = measure(&mut evaluator, &fixture.document);
        verify(&warm, &fixture, 0.);
        assert_eq!((warm.computed, warm.cached), (0, LOWERED));
        assert_eq!(warm.outputs, cold.outputs);

        // The one-shot cancellation occurs during validation/lowering:
        // no partially lowered graph or result is exposed to the caller.
        let polls = AtomicUsize::new(0);
        let cancelled = evaluator
            .evaluate(&changed, &[], &|| {
                polls.fetch_add(1, Ordering::Relaxed) + 1 == 50
            })
            .unwrap();
        assert!(cancelled.cancelled);
        assert!(cancelled.outputs.is_empty() && cancelled.timings.is_empty());
        assert_eq!(polls.load(Ordering::Relaxed), 50);
        let (recovered, _) = measure(&mut evaluator, &fixture.document);
        assert_eq!(recovered.outputs, warm.outputs);
        assert_eq!((recovered.computed, recovered.cached), (0, LOWERED));

        let (dirty, dirty_time) = measure(&mut evaluator, &changed);
        verify(&dirty, &fixture, 100.);
        // Legacy: one point, two projections and two changed-X consumers.
        // The unchanged-Z projection preserves its output revision.
        assert_eq!((dirty.computed, dirty.cached), (5, LOWERED - 5));
        assert!(!dirty.timings[&fixture.changed].cached);
        let z = PortRef {
            node: fixture.changed.node,
            port: Z_PORT,
        };
        assert!(!dirty.timings[&z].cached);
        for (endpoint, _) in fixture
            .checks
            .iter()
            .filter(|(endpoint, _)| endpoint.port == 0)
        {
            assert_eq!(
                dirty.timings[endpoint].cached,
                !fixture.affected.contains(endpoint)
            );
        }
        eprintln!(
            "port_reference authored={AUTHORED} lowered={LOWERED} worker_cap={cap} \
             cold_ms={:.3} warm_ms={:.3} dirty_ms={:.3} computed={}/{}/{}",
            cold_time.as_secs_f64() * 1_000.,
            warm_time.as_secs_f64() * 1_000.,
            dirty_time.as_secs_f64() * 1_000.,
            cold.computed,
            warm.computed,
            dirty.computed
        );
    }
}

#[test]
fn explicit_cache_clear_restores_cold_evaluation() {
    let fixture = fixture(2);
    let mut evaluator = PortEvaluator::default();
    evaluator.set_max_threads(1);
    let (cold, _) = measure(&mut evaluator, &fixture.document);
    let (warm, _) = measure(&mut evaluator, &fixture.document);
    assert_eq!((cold.computed, warm.cached), (14, 14));
    evaluator.clear_cache();
    let (reset, _) = measure(&mut evaluator, &fixture.document);
    verify(&reset, &fixture, 0.);
    assert_eq!((reset.computed, reset.cached), (14, 0));
    assert_eq!(reset.outputs, cold.outputs);
}
