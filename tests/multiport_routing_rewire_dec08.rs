//! Routing-only oracle for the current tagged PortProject adapter.
//! Exercise both runtime ID allocation paths without changing the evaluator.

use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;

struct Routing {
    doc: PortProject,
    sources: [NodeId; 2],
    sinks: [NodeId; 3],
}

impl Routing {
    fn new(first_id: Option<NodeId>) -> Self {
        let mut graph = Graph::default();
        if let Some(id) = first_id {
            graph.next_id = id;
        }
        let sources = [0, 1].map(|_| graph.add(NodeKind::Point, [0., 0.]).unwrap());
        for (id, values) in sources
            .into_iter()
            .zip([[11., 37., 83.], [-19., 53., -97.]])
        {
            for (key, value) in ["x", "y", "z"].into_iter().zip(values) {
                graph.node_mut(id).unwrap().params.insert(key.into(), value);
            }
        }
        let sinks = [0, 1, 2].map(|_| graph.add(NodeKind::Subtract, [0., 0.]).unwrap());
        graph
            .node_mut(sinks[1])
            .unwrap()
            .params
            .insert("b".into(), 101.);
        let mut routing = Self {
            doc: PortProject::from_legacy(Project::new("Routing oracle", graph)).unwrap(),
            sources,
            sinks,
        };
        let [px, py, _] = routing.axes(0);
        let [qx, qy, _] = routing.axes(1);
        let [s0, s1, s2] = sinks;
        for (from, to, key) in [
            (px, s0, "a"),
            (py, s0, "b"),
            (qx, s1, "a"),
            (px, s1, "b"),
            (py, s2, "a"),
            (qy, s2, "b"),
        ] {
            routing.doc.connect(from, to, key).unwrap();
        }
        routing
    }

    fn axes(&self, index: usize) -> [PortRef; 3] {
        [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef {
            node: self.sources[index],
            port,
        })
    }

    fn set_x(&mut self, index: usize, value: f64) {
        self.doc
            .project
            .graph
            .node_mut(self.sources[index])
            .unwrap()
            .params
            .insert("x".into(), value);
    }

    fn replace(&mut self, old: Option<PortRef>, new: Option<PortRef>, sink: usize, key: &str) {
        assert!(
            self.doc
                .replace_input_wire(old, new, self.sinks[sink], key)
                .unwrap()
        );
    }

    fn check(
        &self,
        engine: &mut PortEvaluator,
        requested: &[PortRef],
        axes: &[(PortRef, f64)],
        sinks: [f64; 3],
    ) {
        let warm = engine
            .evaluate_safe(&self.doc, requested, &|| false)
            .unwrap();
        let fresh = PortEvaluator::default()
            .evaluate_safe(&self.doc, requested, &|| false)
            .unwrap();
        assert!(!warm.cancelled);
        assert!(!fresh.cancelled);
        assert_eq!(warm.outputs, fresh.outputs);

        // Exact key set: both authored points, three authored sinks, and
        // only the connected or explicitly requested secondary endpoints.
        assert_eq!(warm.outputs.len(), 5 + axes.len());
        for source in self.sources {
            assert!(warm.outputs[&PortRef::primary(source)].is_ok());
        }
        for (endpoint, expected) in axes
            .iter()
            .copied()
            .chain(self.sinks.map(PortRef::primary).into_iter().zip(sinks))
        {
            assert_eq!(
                warm.outputs[&endpoint].as_ref().unwrap(),
                &Tree::single(Value::Number(expected)),
                "wrong value at endpoint {endpoint:?}"
            );
        }
    }
}

fn exercise(first_id: Option<NodeId>) {
    let mut fixture = Routing::new(first_id);
    let [px, py, pz] = fixture.axes(0);
    let [qx, qy, qz] = fixture.axes(1);
    let mut engine = PortEvaluator::default();

    // X and Y each fan out to two different input slots. Both points use
    // identical numeric port IDs, but have deliberately asymmetric values.
    fixture.check(
        &mut engine,
        &[],
        &[(px, 11.), (py, 37.), (qx, -19.), (qy, 53.)],
        [-26., -30., -16.],
    );

    // Replace two routes; P.Y now has no consumers. Keep the same evaluator
    // while the set of allocated transient adapters shrinks and grows.
    fixture.replace(Some(py), Some(qy), 0, "b");
    fixture.replace(Some(py), Some(qx), 2, "a");
    let connected = [(px, 11.), (qx, -19.), (qy, 53.)];
    fixture.check(&mut engine, &[], &connected, [-42., -30., -72.]);
    let expanded = [
        (px, 11.),
        (py, 37.),
        (pz, 83.),
        (qx, -19.),
        (qy, 53.),
        (qz, -97.),
    ];
    fixture.check(
        &mut engine,
        &[qz, py, pz, qz],
        &expanded,
        [-42., -30., -72.],
    );
    fixture.check(&mut engine, &[pz, qz, py], &expanded, [-42., -30., -72.]);
    fixture.check(&mut engine, &[], &connected, [-42., -30., -72.]);

    // Disconnect one consumer, not the other branch of P.X. The disconnected
    // input must immediately use its own authored fallback (101).
    fixture.replace(Some(px), None, 1, "b");
    fixture.check(&mut engine, &[], &connected, [-42., -120., -72.]);

    // Rewire while two distinct endpoints happen to produce equal numbers.
    // The next edit distinguishes real endpoint identity from a stale value.
    fixture.set_x(0, -19.);
    fixture.check(
        &mut engine,
        &[],
        &[(px, -19.), (qx, -19.), (qy, 53.)],
        [-72., -120., -72.],
    );
    fixture.replace(Some(px), Some(qx), 0, "a");
    fixture.check(
        &mut engine,
        &[],
        &[(qx, -19.), (qy, 53.)],
        [-72., -120., -72.],
    );
    fixture.set_x(1, -23.);
    fixture.check(
        &mut engine,
        &[],
        &[(qx, -23.), (qy, 53.)],
        [-76., -124., -76.],
    );

    // Reintroduce the previously unused endpoint in a different input.
    fixture.replace(None, Some(px), 1, "b");
    fixture.check(
        &mut engine,
        &[],
        &[(px, -19.), (qx, -23.), (qy, 53.)],
        [-76., -4., -76.],
    );
}

#[test]
fn routing_rewire_with_stable_transient_ids() {
    exercise(None);
}

#[test]
fn routing_rewire_with_sequential_transient_ids() {
    // The existing runtime falls back to sequential adapter IDs for
    // valid historical graphs whose authored IDs exceed the reserved range.
    exercise(Some((1_u64 << 63) + 1));
}
