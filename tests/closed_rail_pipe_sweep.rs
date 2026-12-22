//! Graph-level closed-rail boundaries for the mesh Pipe and Sweep nodes.
//!
//! These are intentionally separate from the SmoothCurve boundary tests in
//! `shape_tests.rs` (PR #2256): this file checks the Pipe/Sweep rail contract.

use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Value};

fn point(g: &mut Graph, p: [f64; 3]) -> NodeId {
    let id = g.add(NodeKind::Point, [0., 0.]).unwrap();
    for (key, value) in [("x", p[0]), ("y", p[1]), ("z", p[2])] {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn concat(g: &mut Graph, a: NodeId, b: NodeId) -> NodeId {
    let id = g.add(NodeKind::ConcatList, [0., 0.]).unwrap();
    g.connect(a, id, "a").unwrap();
    g.connect(b, id, "b").unwrap();
    id
}

fn polyline(g: &mut Graph, points: &[[f64; 3]], closed: bool) -> NodeId {
    let mut list = point(g, points[0]);
    for &p in &points[1..] {
        let next = point(g, p);
        list = concat(g, list, next);
    }
    let id = g.add(NodeKind::Polyline, [0., 0.]).unwrap();
    g.connect(list, id, "points").unwrap();
    g.node_mut(id)
        .unwrap()
        .params
        .insert("closed".into(), if closed { 1. } else { 0. });
    id
}

fn pipe_and_sweep(g: &mut Graph, path: NodeId) -> (NodeId, NodeId) {
    let pipe = g.add(NodeKind::Pipe, [0., 0.]).unwrap();
    g.connect(path, pipe, "curve").unwrap();

    let profile = g.add(NodeKind::Circle, [0., 0.]).unwrap();
    for (key, value) in [("radius", 2.), ("segments", 8.)] {
        g.node_mut(profile)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let sweep = g.add(NodeKind::Sweep, [0., 0.]).unwrap();
    g.connect(profile, sweep, "profile").unwrap();
    g.connect(path, sweep, "path").unwrap();
    (pipe, sweep)
}

fn assert_mesh(ev: &nodes::engine::Evaluation, id: NodeId, label: &str) {
    let tree = ev.outputs[&id]
        .as_ref()
        .unwrap_or_else(|e| panic!("{label}: {e}"));
    let mesh = tree
        .branches
        .values()
        .flatten()
        .find_map(|value| match value {
            Value::Mesh(mesh) => Some(mesh),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label}: expected a mesh"));
    assert!(
        !mesh.vertices.is_empty() && !mesh.triangles.is_empty(),
        "{label}: empty mesh"
    );
}

#[test]
fn graph_closed_consecutive_duplicate_rail_is_rejected_by_pipe_and_sweep() {
    let mut g = Graph::default();
    // Three raw points pass Polyline's closed-input check; clean_path collapses
    // the consecutive duplicate to [A, B] before Pipe and Sweep validate it.
    let path = polyline(&mut g, &[[0., 0., 0.], [0., 0., 0.], [10., 0., 0.]], true);
    let (pipe, sweep) = pipe_and_sweep(&mut g, path);
    let ev = Evaluator::default().evaluate(&g, &|| false);

    assert!(
        ev.outputs[&path].is_ok(),
        "the closed [A,A,B] Polyline must reach the consumers"
    );
    for (id, label) in [(pipe, "pipe"), (sweep, "sweep")] {
        let err = ev.outputs[&id]
            .as_ref()
            .expect_err("closed rail collapsed to two points must be rejected");
        assert!(err.contains("閉じた"), "{label}: {err}");
        assert!(err.contains("3 点以上"), "{label}: {err}");
    }
}

#[test]
fn graph_open_rail_collapsed_by_duplicate_is_rejected_by_pipe_and_sweep() {
    let mut g = Graph::default();
    // Two raw points are a valid open Polyline; clean_path collapses them to one.
    let path = polyline(&mut g, &[[0., 0., 0.], [0., 0., 0.]], false);
    let (pipe, sweep) = pipe_and_sweep(&mut g, path);
    let ev = Evaluator::default().evaluate(&g, &|| false);

    assert!(
        ev.outputs[&path].is_ok(),
        "the open [A,A] Polyline must reach the consumers"
    );
    for (id, label) in [(pipe, "pipe"), (sweep, "sweep")] {
        let err = ev.outputs[&id]
            .as_ref()
            .expect_err("open rail collapsed to one point must be rejected");
        assert!(err.contains("パス"), "{label}: {err}");
        assert!(err.contains("2 点以上"), "{label}: {err}");
    }
}

#[test]
fn graph_closed_aba_rail_is_rejected_by_pipe_and_sweep() {
    let mut g = Graph::default();
    let path = polyline(&mut g, &[[0., 0., 0.], [10., 0., 0.], [0., 0., 0.]], true);
    let (pipe, sweep) = pipe_and_sweep(&mut g, path);
    let ev = Evaluator::default().evaluate(&g, &|| false);

    assert!(
        ev.outputs[&path].is_ok(),
        "the closed [A,B,A] Polyline must reach the consumers"
    );
    for (id, label) in [(pipe, "pipe"), (sweep, "sweep")] {
        let err = ev.outputs[&id]
            .as_ref()
            .expect_err("closed two-point rail must be rejected");
        assert!(err.contains("閉じた"), "{label}: {err}");
        assert!(err.contains("3 点以上"), "{label}: {err}");
    }
}

#[test]
fn graph_open_two_point_and_closed_three_point_rails_still_generate() {
    let mut open = Graph::default();
    let open_path = polyline(&mut open, &[[0., 0., 0.], [10., 0., 0.]], false);
    let (open_pipe, open_sweep) = pipe_and_sweep(&mut open, open_path);
    let open_ev = Evaluator::default().evaluate(&open, &|| false);
    assert!(open_ev.outputs[&open_path].is_ok());
    assert_mesh(&open_ev, open_pipe, "open two-point pipe");
    assert_mesh(&open_ev, open_sweep, "open two-point sweep");

    let mut closed = Graph::default();
    let closed_path = polyline(
        &mut closed,
        &[[0., 0., 0.], [10., 0., 0.], [0., 10., 0.], [0., 0., 0.]],
        true,
    );
    let (closed_pipe, closed_sweep) = pipe_and_sweep(&mut closed, closed_path);
    let closed_ev = Evaluator::default().evaluate(&closed, &|| false);
    assert!(closed_ev.outputs[&closed_path].is_ok());
    assert_mesh(&closed_ev, closed_pipe, "closed three-point pipe");
    assert_mesh(&closed_ev, closed_sweep, "closed three-point sweep");
}
