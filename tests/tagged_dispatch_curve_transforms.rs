//! Contract for an ordinary tagged Dispatch graph combining named endpoints
//! and fallible curve input transformations. The native v1 editor is unchanged.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree::PORT_PREFIX;
use nodes::model::{Curve, Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;
use std::sync::Arc;

struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = format!(
            "{id}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let p = std::env::temp_dir().join(format!(
            "nodes-tagged-reparameterize-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn line(x: f64, range: [f64; 2]) -> Value {
    let points = vec![[x, 0., 0.], [x + 1., 0., 0.]];
    let [lo, hi] = range;
    let basis = NurbsCurve::new(1, points.clone(), vec![1.; 2], vec![lo, lo, hi, hi]).unwrap();
    Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(CurveGeometry::nurbs(basis)),
    }))
}

fn uncertifiable() -> Value {
    let points = vec![
        [20., 0., 0.],
        [20.25, 1., 0.],
        [20.75, 1., 0.],
        [21., 0., 0.],
    ];
    let basis = NurbsCurve::new(
        2,
        points.clone(),
        vec![1.; 4],
        vec![0., 0., 0., 0.25, 1., 1., 1.],
    )
    .unwrap();
    let geometry = CurveGeometry::nurbs_on_interval(basis, [0.125, 0.875]).unwrap();
    Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(geometry),
    }))
}

fn extract(e: &PortEvaluation, p: PortRef) -> ([f64; 2], [f64; 3]) {
    let t = e.outputs[&p].as_ref().unwrap();
    assert_eq!(t.branches.len(), 2);
    assert!(t.branches[&vec![5]].is_empty());
    assert_eq!(t.branches[&vec![2, 3]].len(), 1);
    let Value::Curve(c) = &t.branches[&vec![2, 3]][0] else {
        panic!("expected curve, not a converted scalar or mesh");
    };
    let g = c.geometry.as_ref().unwrap();
    (g.domain(), g.point(0.5).unwrap())
}

#[test]
fn tagged_reparameterize_failure_is_atomic_per_shared_input_and_reverse_keeps_geometry() {
    let scratch = Scratch::new();
    for negative in [false, true] {
        let mut graph = Graph::default();
        let list = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        let mask = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let p = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
        let r = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
        let second = if negative {
            uncertifiable()
        } else {
            line(20., [10., 20.])
        };
        let vals = Tree {
            branches: BTreeMap::from([
                (vec![2, 3], vec![line(10., [2., 6.]), second]),
                (vec![5], vec![]),
            ]),
        };
        let pattern = Tree {
            branches: BTreeMap::from([
                (vec![2, 3], vec![Value::Number(1.), Value::Number(0.)]),
                (vec![5], vec![]),
            ]),
        };
        graph.bake_node(list, &vals).unwrap();
        graph.bake_node(mask, &pattern).unwrap();
        for (node, mode) in [(p, 5.), (r, 4.)] {
            graph
                .node_mut(node)
                .unwrap()
                .params
                .insert(format!("{PORT_PREFIX}list"), mode);
        }
        let sinks: Vec<_> = (0..4)
            .map(|_| graph.add(NodeKind::Reroute, [0., 0.]).unwrap())
            .collect();
        let mut d =
            PortProject::from_legacy(Project::new("Tagged curve transform", graph)).unwrap();
        for node in [p, r] {
            d.connect(PortRef::primary(list), node, "list").unwrap();
            d.connect(PortRef::primary(mask), node, "pattern").unwrap();
        }
        let ids = [
            PortRef {
                node: p,
                port: DISPATCH_A_PORT,
            },
            PortRef {
                node: p,
                port: DISPATCH_B_PORT,
            },
            PortRef {
                node: r,
                port: DISPATCH_A_PORT,
            },
            PortRef {
                node: r,
                port: DISPATCH_B_PORT,
            },
        ];
        for (&port, &id) in ids.iter().zip(&sinks) {
            d.connect(port, id, "value").unwrap();
        }

        let path = scratch.0.join(if negative {
            "negative.morph"
        } else {
            "positive.morph"
        });
        let raw = d.encode().unwrap();
        std::fs::write(&path, &raw).unwrap();
        let reloaded = PortProject::load_tagged(&path).unwrap();
        assert_eq!(reloaded.wires, d.wires);
        assert_eq!(reloaded.encode().unwrap(), raw);

        for source in [&d, &reloaded] {
            let e = PortEvaluator::default()
                .evaluate_safe(source, &ids, &|| false)
                .unwrap();
            assert!(!e.cancelled);
            for i in 0..4 {
                let port = ids[i];
                let sink = PortRef::primary(sinks[i]);
                if negative && i < 2 {
                    let error = e.outputs[&port].as_ref().unwrap_err();
                    assert!(
                        error.contains("{2;3}") && error.contains("項目 2"),
                        "{error}"
                    );
                    assert!(e.outputs[&sink].is_err());
                } else {
                    let expected = match i {
                        0 => ([0., 1.], [10.5, 0., 0.]),
                        1 => ([0., 1.], [20.5, 0., 0.]),
                        2 if negative => {
                            let Value::Curve(c) = uncertifiable() else {
                                unreachable!()
                            };
                            let g = c.geometry.as_ref().unwrap();
                            (g.domain(), g.point(0.5).unwrap())
                        }
                        2 => ([10., 20.], [20.5, 0., 0.]),
                        _ => ([2., 6.], [10.5, 0., 0.]),
                    };
                    assert_eq!(extract(&e, port), expected);
                    assert_eq!(extract(&e, sink), expected);
                }
            }
        }
        assert_eq!(std::fs::read(path).unwrap(), raw);
    }
}
