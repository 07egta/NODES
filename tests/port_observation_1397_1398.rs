use nodes::engine::port_eval::observation::PortObservation;
use nodes::engine::port_eval::{
    Binding, Kernel, NativePortEvaluator, NodePlan, OutputSpec, Plan, Request,
};
use nodes::model::{DataType, NodeId, Tree, Value};
use nodes::multi_port::{PortId, PortRef};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const fn port(node: NodeId, port: PortId) -> PortRef {
    PortRef { node, port }
}

fn empty_branch() -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![7, 2], vec![])]),
    }
}

fn mixed() -> Tree {
    Tree {
        branches: BTreeMap::from([
            (vec![2, 1], vec![Value::Number(11.), Value::Number(13.)]),
            (vec![9], vec![]),
        ]),
    }
}

fn output(source: Option<PortRef>) -> OutputSpec {
    OutputSpec {
        kind: DataType::Number,
        bindings: source
            .map(|source| Binding {
                input: "value".into(),
                source,
                kind: DataType::Number,
            })
            .into_iter()
            .collect(),
    }
}

fn plan() -> Plan {
    let mut source = BTreeMap::new();
    for id in [4, 8, 10, 20, 30, 40, 99] {
        source.insert(id, output(None));
    }
    BTreeMap::from([
        (
            1,
            NodePlan {
                revision: 0,
                disabled: false,
                outputs: source,
            },
        ),
        (
            2,
            NodePlan {
                revision: 0,
                disabled: false,
                outputs: BTreeMap::from([
                    (1, output(Some(port(1, 4)))),
                    (2, output(Some(port(1, 8)))),
                ]),
            },
        ),
        (
            3,
            NodePlan {
                revision: 0,
                disabled: true,
                outputs: BTreeMap::from([(0, output(None))]),
            },
        ),
    ])
}

#[derive(Default)]
struct Fixture {
    phase: AtomicUsize,
    cancel_on_source: AtomicBool,
    stopped: AtomicBool,
    calls: Mutex<Vec<(NodeId, Vec<PortId>)>>,
}

impl Fixture {
    fn take_calls(&self) -> Vec<(NodeId, Vec<PortId>)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl Kernel for Fixture {
    fn run(
        &self,
        node: NodeId,
        requests: &[&Request],
        _stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        self.calls
            .lock()
            .unwrap()
            .push((node, requests.iter().map(|r| r.port).collect()));
        let phase = self.phase.load(Ordering::Relaxed);
        let results = requests
            .iter()
            .map(|request| {
                let result = if node == 1 {
                    match request.port {
                        4 => Ok(Tree::single(Value::Number(if phase >= 3 {
                            19.
                        } else {
                            7.
                        }))),
                        8 if phase == 0 => Err("B failed".into()),
                        8 if phase == 1 => Ok(empty_branch()),
                        8 | 10 => Ok(Tree::default()),
                        20 => Ok(empty_branch()),
                        30 => Ok(mixed()),
                        40 => Ok(Tree::single(Value::Number(f64::NAN))),
                        _ => panic!("unrequested lane executed"),
                    }
                } else {
                    assert_eq!(node, 2);
                    Ok(request.inputs[0].tree.as_ref().clone())
                };
                (request.port, result)
            })
            .collect();
        if node == 1 && self.cancel_on_source.load(Ordering::Relaxed) {
            self.stopped.store(true, Ordering::Relaxed);
        }
        results
    }
}

#[test]
fn observed_states_and_stable_unchanged_payloads() {
    let mut plan = plan();
    let fixture = Fixture::default();
    let mut eval = NativePortEvaluator::default();
    eval.set_max_threads(1);
    let a = port(1, 4);
    let b = port(1, 8);
    let sink_a = port(2, 1);
    let sink_b = port(2, 2);
    let roots = BTreeSet::from([
        sink_a,
        sink_b,
        port(1, 10),
        port(1, 20),
        port(1, 30),
        port(1, 40),
        port(3, 0),
    ]);
    let mut demand: Vec<_> = roots.iter().copied().collect();
    demand.push(sink_a);
    let first = eval.evaluate(&plan, &demand, &fixture, &|| false).unwrap();
    assert_eq!((first.computed_nodes, first.computed_ports), (2, 9));
    assert_eq!(first.outputs.len(), 9);
    assert_eq!(first.cache_hits, 0);
    assert_eq!(
        fixture.take_calls(),
        vec![(1, vec![4, 8, 10, 20, 30, 40]), (2, vec![1])]
    );
    assert_eq!(
        first.observe(&plan, &roots, a),
        PortObservation::Data {
            branches: 1,
            empty_branches: 0,
            items: 1,
        }
    );
    assert_eq!(
        first.observe(&plan, &roots, b),
        PortObservation::Error("B failed")
    );
    assert!(matches!(
        first.observe(&plan, &roots, sink_b),
        PortObservation::Error(_)
    ));
    assert!(matches!(
        first.observe(&plan, &roots, port(1, 40)),
        PortObservation::Error(_)
    ));
    assert_eq!(
        first.observe(&plan, &roots, port(1, 10)),
        PortObservation::EmptyTree
    );
    assert_eq!(
        first.observe(&plan, &roots, port(1, 20)),
        PortObservation::EmptyBranches { branches: 1 }
    );
    assert_eq!(
        first.observe(&plan, &roots, port(1, 30)),
        PortObservation::Data {
            branches: 2,
            empty_branches: 1,
            items: 2,
        }
    );
    assert_eq!(
        first.observe(&plan, &roots, port(3, 0)),
        PortObservation::Disabled
    );
    assert_eq!(
        first.observe(&plan, &roots, port(1, 99)),
        PortObservation::NotDemanded
    );
    assert_eq!(
        first.observe(&plan, &roots, port(1, 100)),
        PortObservation::Undeclared
    );
    let a_before = first.outputs[&a].as_ref().unwrap();
    let sink_before = first.outputs[&sink_a].as_ref().unwrap();
    assert_eq!(a_before.as_ref(), &Tree::single(Value::Number(7.)));

    let warm = eval.evaluate(&plan, &demand, &fixture, &|| false).unwrap();
    assert_eq!((warm.computed_nodes, warm.cache_hits), (0, 9));
    assert!(fixture.take_calls().is_empty());

    for phase in [1, 2] {
        fixture.phase.store(phase, Ordering::Relaxed);
        plan.get_mut(&1).unwrap().revision = phase as u64;
        let edited = eval.evaluate(&plan, &demand, &fixture, &|| false).unwrap();
        assert_eq!((edited.computed_nodes, edited.computed_ports), (2, 7));
        assert_eq!(edited.cache_hits, 2);
        assert_eq!(
            fixture.take_calls(),
            vec![(1, vec![4, 8, 10, 20, 30, 40]), (2, vec![2])]
        );
        assert!(Arc::ptr_eq(a_before, edited.outputs[&a].as_ref().unwrap()));
        assert!(Arc::ptr_eq(
            sink_before,
            edited.outputs[&sink_a].as_ref().unwrap()
        ));
        let (expected, tree) = if phase == 1 {
            (
                PortObservation::EmptyBranches { branches: 1 },
                empty_branch(),
            )
        } else {
            (PortObservation::EmptyTree, Tree::default())
        };
        for endpoint in [b, sink_b] {
            assert_eq!(edited.observe(&plan, &roots, endpoint), expected);
            assert_eq!(edited.outputs[&endpoint].as_ref().unwrap().as_ref(), &tree);
        }
    }

    let narrow = eval
        .evaluate(&plan, &[sink_a], &fixture, &|| false)
        .unwrap();
    assert_eq!((narrow.computed_nodes, narrow.cache_hits), (0, 2));
    assert_eq!(
        narrow.observe(&plan, &BTreeSet::from([sink_a]), b),
        PortObservation::NotDemanded
    );
    assert!(!narrow.outputs.contains_key(&b));
    let wide = eval.evaluate(&plan, &demand, &fixture, &|| false).unwrap();
    assert_eq!((wide.computed_nodes, wide.cache_hits), (0, 9));
    assert!(fixture.take_calls().is_empty());

    fixture.phase.store(3, Ordering::Relaxed);
    plan.get_mut(&1).unwrap().revision = 3;
    let edited = eval.evaluate(&plan, &demand, &fixture, &|| false).unwrap();
    assert_eq!((edited.computed_nodes, edited.computed_ports), (2, 7));
    assert_eq!(
        fixture.take_calls(),
        vec![(1, vec![4, 8, 10, 20, 30, 40]), (2, vec![1])]
    );
    assert_eq!(
        edited.outputs[&sink_a].as_ref().unwrap().as_ref(),
        &Tree::single(Value::Number(19.))
    );
    assert!(Arc::ptr_eq(
        wide.outputs[&b].as_ref().unwrap(),
        edited.outputs[&b].as_ref().unwrap()
    ));
}

#[test]
fn cancelled_observation_is_not_a_previous_cache_value() {
    let mut plan = plan();
    let fixture = Fixture::default();
    let mut eval = NativePortEvaluator::default();
    let sink = port(2, 1);
    let roots = BTreeSet::from([sink]);
    let before = eval.evaluate(&plan, &[sink], &fixture, &|| false).unwrap();
    let old_weight = eval.cached_weight();
    let old_ports = eval.cached_ports();
    fixture.take_calls();
    plan.get_mut(&1).unwrap().revision = 1;
    fixture.phase.store(3, Ordering::Relaxed);
    fixture.cancel_on_source.store(true, Ordering::Relaxed);
    let cancelled = eval
        .evaluate(&plan, &[sink], &fixture, &|| {
            fixture.stopped.load(Ordering::Relaxed)
        })
        .unwrap();
    assert!(cancelled.cancelled);
    assert!(cancelled.outputs.is_empty());
    assert_eq!(eval.cached_weight(), old_weight);
    assert_eq!(eval.cached_ports(), old_ports);
    assert_eq!(
        cancelled.observe(&plan, &roots, sink),
        PortObservation::Unpublished {
            explicitly_requested: true,
        }
    );
    assert_eq!(
        cancelled.observe(&plan, &roots, port(1, 4)),
        PortObservation::Unpublished {
            explicitly_requested: false,
        }
    );
    fixture.cancel_on_source.store(false, Ordering::Relaxed);
    fixture.stopped.store(false, Ordering::Relaxed);
    let recovered = eval.evaluate(&plan, &[sink], &fixture, &|| false).unwrap();
    assert_eq!(recovered.computed_nodes, 2);
    assert_eq!(
        recovered.outputs[&sink].as_ref().unwrap().as_ref(),
        &Tree::single(Value::Number(19.))
    );
    assert_eq!(
        before.outputs[&sink].as_ref().unwrap().as_ref(),
        &Tree::single(Value::Number(7.))
    );
}
