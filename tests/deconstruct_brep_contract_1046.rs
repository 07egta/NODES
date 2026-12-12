//! Independent geometry expectations for Deconstruct Brep (#1046).
use nodes::brep_edit_nodes::deconstruct::{PORTS, solve};
use nodes::kernel_bridge as kb;
use nodes::model::{Curve, DataType, NodeKind, Tree, Value};
use nodes::surface_kernel::ClosedSolid;
use solidcraft_geom::brep::snapshot::{EdgeId, ShellId, VertexId};
use std::collections::BTreeMap;
use std::sync::Arc;

fn go() -> bool {
    false
}

fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Curve {
    Curve {
        points: vec![[x0, y0, 0.], [x1, y0, 0.], [x1, y1, 0.], [x0, y1, 0.]],
        closed: true,
        geometry: None,
    }
}

fn native(body: kb::BrepValue) -> Value {
    Value::Brep(Arc::new(body))
}

fn check_counts(value: Value, expected: [usize; 3]) -> Vec<Tree> {
    let outputs = solve(&Tree::single(value), &go).unwrap();
    assert_eq!(outputs.iter().map(|(p, _)| *p).collect::<Vec<_>>(), PORTS);
    for ((port, tree), count) in outputs.iter().zip(expected) {
        assert_eq!(tree.branches.len(), 1);
        let items = &tree.branches[&vec![0, 0]];
        assert_eq!(items.len(), count);
        assert!(items.iter().all(|v| v.kind() == port.kind));
    }
    outputs.into_iter().map(|(_, tree)| tree).collect()
}

#[test]
fn typed_order_box_and_legacy_box() {
    assert_eq!(
        PORTS.map(|p| (p.id, p.label, p.kind)),
        [
            (1, "Faces", DataType::Brep),
            (2, "Edges", DataType::Curve),
            (3, "Vertices", DataType::Point),
        ]
    );
    for input in [
        native(kb::box_solid(10., 20., 30., &go).unwrap()),
        Value::Solid(Arc::new(ClosedSolid::centered_box(10., 20., 30.).unwrap())),
    ] {
        let trees = check_counts(input, [6, 12, 8]);
        let points = &trees[2].branches[&vec![0, 0]];
        for x in [-5., 5.] {
            for y in [-10., 10.] {
                for z in [0., 30.] {
                    assert!(points.contains(&Value::Point([x, y, z])));
                }
            }
        }
        let mut lengths = Vec::new();
        for value in &trees[1].branches[&vec![0, 0]] {
            let Value::Curve(curve) = value else {
                panic!("expected exact curve");
            };
            let geometry = curve.geometry.as_ref().unwrap();
            let a = geometry.point(0.).unwrap();
            let b = geometry.point(1.).unwrap();
            assert!(points.contains(&Value::Point(a)));
            assert!(points.contains(&Value::Point(b)));
            let mid = geometry.point(0.5).unwrap();
            for ((m, x), y) in mid.into_iter().zip(a).zip(b) {
                assert!((m - (x + y) / 2.).abs() < 1e-9);
            }
            lengths.push(nodes::curve_geometry::norm(nodes::curve_geometry::sub(
                a, b,
            )));
        }
        lengths.sort_by(f64::total_cmp);
        assert_eq!(
            lengths,
            vec![10., 10., 10., 10., 20., 20., 20., 20., 30., 30., 30., 30.]
        );
        for value in &trees[0].branches[&vec![0, 0]] {
            let Value::Brep(face) = value else {
                panic!("expected native face");
            };
            assert!(!face.body().is_mesh());
            assert_eq!(face.face_count(), 1);
            assert_eq!(face.edge_count(), 4);
            assert!(!face.native_is_closed());
        }
    }
}

#[test]
fn through_hole_preserves_two_trim_loops_and_shared_edges() {
    let outer = rectangle(-10., -8., 10., 8.);
    let hole = rectangle(-3., -2., 3., 2.);
    let body = kb::extrude(&outer, &[&hole], 7., &go).unwrap();
    // Rectangular through-hole prism: 2 caps + 8 walls, 24 edges, 16 vertices.
    let trees = check_counts(native(body), [10, 24, 16]);
    let mut double_loops = 0;
    for value in &trees[0].branches[&vec![0, 0]] {
        let Value::Brep(face) = value else {
            panic!("expected native face");
        };
        let snapshot = face.body().topology_snapshot().unwrap().to_portable();
        assert_eq!(snapshot.shells.len(), 1);
        assert_eq!(snapshot.shells[0].faces.len(), 1);
        let loops = &snapshot.shells[0].faces[0].loops;
        if loops.len() == 2 {
            double_loops += 1;
            assert_eq!(loops[0].len(), 4);
            assert_eq!(loops[1].len(), 4);
        } else {
            assert_eq!(loops.len(), 1);
            assert_eq!(loops[0].len(), 4);
        }
    }
    assert_eq!(double_loops, 2);
}

#[test]
fn open_sheet_and_concave_prism() {
    let box_value = native(kb::box_solid(10., 20., 30., &go).unwrap());
    let open = nodes::brep_edit_nodes::run(
        NodeKind::ExactRemoveFace,
        &[&box_value, &Value::Number(0.)],
        &go,
    )
    .unwrap();
    check_counts(open[0].clone(), [5, 12, 8]);
    let face = nodes::brep_edit_nodes::run(
        NodeKind::ExactBrepFaces,
        &[&box_value, &Value::Number(0.)],
        &go,
    )
    .unwrap();
    check_counts(face[0].clone(), [1, 4, 4]);

    let profile = Curve {
        points: vec![
            [0., 0., 0.],
            [8., 0., 0.],
            [8., 2., 0.],
            [2., 2., 0.],
            [2., 6., 0.],
            [0., 6., 0.],
        ],
        closed: true,
        geometry: None,
    };
    let body = kb::extrude(&profile, &[], 3., &go).unwrap();
    // Six-sided concave prism: two caps and six walls.
    check_counts(native(body), [8, 18, 12]);
}

#[test]
fn cylinder_edges_stay_analytic_not_display_chords() {
    let body = kb::cylinder([0.; 3], [0., 0., 1.], 5., 12., &go).unwrap();
    let outputs = solve(&Tree::single(native(body)), &go).unwrap();
    let mut curved_edges = 0;
    for value in &outputs[1].1.branches[&vec![0, 0]] {
        let Value::Curve(curve) = value else {
            panic!("expected exact curve");
        };
        let geometry = curve.geometry.as_ref().unwrap();
        let start = geometry.point(0.).unwrap();
        let end = geometry.point(1.).unwrap();
        for t in [0., 0.17, 0.5, 0.83, 1.] {
            let p = geometry.point(t).unwrap();
            assert!((p[0].hypot(p[1]) - 5.).abs() < 1e-8);
            assert!(p[2] >= -1e-8 && p[2] <= 12. + 1e-8);
        }
        if (start[2] - end[2]).abs() < 1e-8 {
            curved_edges += 1;
            assert!(geometry.as_nurbs().unwrap().degree() >= 2);
        }
    }
    assert!(curved_edges >= 2);
}

#[test]
fn separate_item_paths_empty_and_invalid_inputs() {
    let value = native(kb::box_solid(4., 6., 8., &go).unwrap());
    let input = Tree {
        branches: BTreeMap::from([
            (vec![2], vec![value.clone(), value.clone()]),
            (vec![2, 0], vec![value]),
            (vec![9], Vec::new()),
        ]),
    };
    let outputs = solve(&input, &go).unwrap();
    for ((_, tree), count) in outputs.iter().zip([6, 12, 8]) {
        assert_eq!(
            tree.branches.keys().cloned().collect::<Vec<_>>(),
            vec![vec![2, 0], vec![2, 0, 0], vec![2, 1], vec![9, 0]]
        );
        for path in [vec![2, 0], vec![2, 0, 0], vec![2, 1]] {
            assert_eq!(tree.branches[&path].len(), count);
        }
        assert!(tree.branches[&vec![9, 0]].is_empty());
    }
    assert!(
        solve(&Tree::default(), &go)
            .unwrap()
            .iter()
            .all(|(_, tree)| tree.branches.is_empty())
    );
    assert!(solve(&Tree::single(Value::Number(1.)), &go).is_err());
    let mixed = Tree {
        branches: BTreeMap::from([(
            vec![0],
            vec![input.branches[&vec![2]][0].clone(), Value::Number(1.)],
        )]),
    };
    assert!(solve(&mixed, &go).is_err());
    assert!(solve(&input, &|| true).is_err());
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

fn check_native_references(value: Value, expected: [usize; 3], boundary: usize) {
    let Value::Brep(body) = &value else {
        panic!("expected native body");
    };
    let snapshot = body.body().topology_snapshot().unwrap();
    assert_eq!(snapshot.shell_count(), 1);
    let shell = snapshot.shell(ShellId::new(0)).unwrap();
    let native = shell.data();
    assert_eq!(
        [
            native.faces.len(),
            native.edges.len(),
            native.vertices.len()
        ],
        expected
    );
    let trees = check_counts(value.clone(), expected);
    let path = vec![0, 0];
    let faces = &trees[0].branches[&path];
    let edges = &trees[1].branches[&path];
    let vertices = &trees[2].branches[&path];

    // Vertex output preserves source order and identity. Every edge output
    // connects the two vertex IDs of its corresponding native edge.
    for (index, value) in vertices.iter().enumerate() {
        assert_eq!(
            value,
            &Value::Point(*shell.vertex(VertexId::new(index as u32)).unwrap())
        );
    }
    let mut boundary_edges = 0;
    for (index, value) in edges.iter().enumerate() {
        let id = EdgeId::new(index as u32);
        let edge = shell.edge(id).unwrap();
        let [a, b] = edge.vertices.map(|v| match &vertices[v as usize] {
            Value::Point(p) => *p,
            _ => panic!("expected vertex output"),
        });
        let Value::Curve(curve) = value else {
            panic!("expected exact edge");
        };
        let geometry = curve.geometry.as_ref().unwrap();
        let start = geometry.point(0.).unwrap();
        let end = geometry.point(1.).unwrap();
        assert!((near(start, a) && near(end, b)) || (near(start, b) && near(end, a)));
        let uses = shell.edge_uses(id).unwrap();
        match uses {
            [_] => boundary_edges += 1,
            [first, second] => assert_ne!(first.loop_id.face, second.loop_id.face),
            _ => panic!("unexpected box edge incidence"),
        }
        for v in edge.vertices {
            assert!(
                shell
                    .incident_edges(VertexId::new(v))
                    .unwrap()
                    .contains(&id)
            );
        }
    }
    assert_eq!(boundary_edges, boundary);

    // The copied face at each output index retains the native face's
    // referenced vertices, rather than a display mesh or another face.
    for (index, value) in faces.iter().enumerate() {
        let Value::Brep(face) = value else {
            panic!("expected native face");
        };
        let copied = face.body().topology_snapshot().unwrap().to_portable();
        assert_eq!(copied.shells.len(), 1);
        let copied = &copied.shells[0];
        let source = &native.faces[index];
        assert_eq!(copied.faces.len(), 1);
        assert_eq!(copied.faces[0].loops.len(), source.loops.len());
        let mut ids = std::collections::BTreeSet::new();
        for wire in &source.loops {
            for edge_use in wire {
                let edge = &native.edges[edge_use.edge as usize];
                ids.extend(edge.vertices);
            }
        }
        assert_eq!(copied.vertices.len(), ids.len());
        for id in ids {
            let p = native.vertices[id as usize];
            assert!(copied.vertices.iter().any(|&q| near(p, q)));
        }
    }
}

#[test]
fn box_and_open_shell_reference_incidence() {
    let box_value = native(kb::box_solid(10., 20., 30., &go).unwrap());
    check_native_references(box_value.clone(), [6, 12, 8], 0);
    let open = nodes::brep_edit_nodes::run(
        NodeKind::ExactRemoveFace,
        &[&box_value, &Value::Number(0.)],
        &go,
    )
    .unwrap();
    check_native_references(open[0].clone(), [5, 12, 8], 4);
    let face = nodes::brep_edit_nodes::run(
        NodeKind::ExactBrepFaces,
        &[&box_value, &Value::Number(0.)],
        &go,
    )
    .unwrap();
    check_native_references(face[0].clone(), [1, 4, 4], 4);
}
