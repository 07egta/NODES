//! Independent Brep Edges incidence fixtures. No sewing or preview inference.
use nodes::brep_edges::{BrepEdgeGroups, classify_body, classify_snapshot};
use nodes::kernel_bridge as kb;
use nodes::model::{NodeKind as K, Value};
use solidcraft_geom::brep::snapshot::{BrepSnapshot, ShellId};
use solidcraft_geom::brep::{Brep, Curve, Edge, EdgeUse, Face, Frame, Shell, Surface, VERSION};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

fn snapshot(shells: Vec<Shell>) -> BrepSnapshot {
    BrepSnapshot::new(Brep {
        version: VERSION,
        shells,
    })
    .unwrap()
}

// Explicit polygon cycles establish incidence independently of the production
// adjacency API. Each sorted endpoint pair denotes one topological edge.
fn polygons(vertices: Vec<[f64; 3]>, cycles: &[&[u32]]) -> Shell {
    let mut ids = BTreeMap::new();
    let mut edges = Vec::new();
    let mut faces = Vec::new();
    for cycle in cycles {
        let mut wire = Vec::new();
        for i in 0..cycle.len() {
            let a = cycle[i];
            let b = cycle[(i + 1) % cycle.len()];
            let pair = [a.min(b), a.max(b)];
            let edge = *ids.entry(pair).or_insert_with(|| {
                let id = edges.len() as u32;
                edges.push(Edge {
                    vertices: pair,
                    curve: Curve::Line {
                        start: vertices[pair[0] as usize],
                        end: vertices[pair[1] as usize],
                    },
                });
                id
            });
            wire.push(EdgeUse {
                edge,
                forward: a == pair[0],
            });
        }
        faces.push(Face {
            loops: vec![wire],
            surface: Surface::PlaneThrough {
                origin: vertices[cycle[0] as usize],
                u_point: vertices[cycle[1] as usize],
                v_point: vertices[cycle[2] as usize],
            },
            forward: true,
        });
    }
    Shell {
        vertices,
        edges,
        faces,
    }
}

fn counts(g: &BrepEdgeGroups) -> [usize; 3] {
    [g.naked.len(), g.interior.len(), g.non_manifold.len()]
}

// Check every original edge exactly once, preserving its curve and lane order.
fn partition(s: &BrepSnapshot, g: &BrepEdgeGroups) {
    let mut seen = BTreeSet::new();
    for (lane, group) in [&g.naked, &g.interior, &g.non_manifold]
        .into_iter()
        .enumerate()
    {
        let mut previous = None;
        for e in group {
            let key = (e.shell.index(), e.edge.index());
            assert!(previous.is_none_or(|p| p < key));
            previous = Some(key);
            assert!(seen.insert(key));
            let original = s.shell(e.shell).unwrap().edge(e.edge).unwrap();
            assert_eq!(e.curve, original.curve);
            assert_eq!(e.use_count.min(3), lane + 1);
        }
    }
    let total: usize = (0..s.shell_count())
        .map(|i| s.shell(ShellId::new(i as u32)).unwrap().data().edges.len())
        .sum();
    assert_eq!(seen.len(), total);
}

#[test]
fn native_box_and_removed_face() {
    let b = kb::box_solid(10., 20., 30., &|| false).unwrap();
    let closed = classify_body(b.body(), &|| false).unwrap();
    assert_eq!(counts(&closed), [0, 12, 0]);
    assert!(closed.interior.iter().all(|e| !e.same_face_seam));
    let open = solidcraft_kernel::remove_faces(b.body(), &[0]).unwrap();
    let opened = classify_body(&open, &|| false).unwrap();
    assert_eq!(counts(&opened), [4, 8, 0]);
}

#[test]
fn open_sheet_and_shared_edges() {
    let vertices = vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
    let square = snapshot(vec![polygons(vertices.clone(), &[&[0, 1, 2, 3]])]);
    let g = classify_snapshot(&square, &|| false).unwrap();
    assert_eq!(counts(&g), [4, 0, 0]);
    partition(&square, &g);

    let split = snapshot(vec![polygons(vertices, &[&[0, 1, 2], &[0, 2, 3]])]);
    let g = classify_snapshot(&split, &|| false).unwrap();
    assert_eq!(counts(&g), [4, 1, 0]);
    assert_eq!(g.interior[0].edge.index(), 2);
    assert_eq!(g.interior[0].use_count, 2);
    assert!(!g.interior[0].same_face_seam);
    partition(&split, &g);
}

#[test]
fn three_faces_share_one_edge() {
    let vertices = vec![
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0., -1., 0.],
    ];
    let s = snapshot(vec![polygons(
        vertices,
        &[&[0, 1, 2], &[1, 0, 3], &[0, 1, 4]],
    )]);
    let g = classify_snapshot(&s, &|| false).unwrap();
    assert_eq!(counts(&g), [6, 0, 1]);
    assert_eq!(g.non_manifold[0].edge.index(), 0);
    assert_eq!(g.non_manifold[0].use_count, 3);
    partition(&s, &g);
}

fn frame(z: f64) -> Frame {
    Frame {
        origin: [0., 0., z],
        x_axis: [1., 0., 0.],
        y_axis: [0., 1., 0.],
    }
}

fn circle(z: f64) -> Curve {
    Curve::CircleArc {
        frame: frame(z),
        radius: 1.,
        angle: [0., TAU],
    }
}

// One analytic cylindrical face; both rims are closed edges, while the
// vertical edge is traversed twice on the same periodic face.
fn cylinder_sheet() -> Shell {
    Shell {
        vertices: vec![[1., 0., 0.], [1., 0., 2.]],
        edges: vec![
            Edge {
                vertices: [0, 0],
                curve: circle(0.),
            },
            Edge {
                vertices: [1, 1],
                curve: circle(2.),
            },
            Edge {
                vertices: [0, 1],
                curve: Curve::Line {
                    start: [1., 0., 0.],
                    end: [1., 0., 2.],
                },
            },
        ],
        faces: vec![Face {
            loops: vec![vec![
                EdgeUse {
                    edge: 0,
                    forward: true,
                },
                EdgeUse {
                    edge: 2,
                    forward: true,
                },
                EdgeUse {
                    edge: 1,
                    forward: false,
                },
                EdgeUse {
                    edge: 2,
                    forward: false,
                },
            ]],
            surface: Surface::Cylinder {
                frame: frame(0.),
                radius: 1.,
                angle: [0., TAU],
                height: [0., 2.],
            },
            forward: true,
        }],
    }
}

#[test]
fn periodic_seam_is_interior_and_closed_rims_are_naked() {
    let s = snapshot(vec![cylinder_sheet()]);
    let g = classify_snapshot(&s, &|| false).unwrap();
    assert_eq!(counts(&g), [2, 1, 0]);
    assert_eq!(g.naked[0].curve, circle(0.));
    assert_eq!(g.naked[1].curve, circle(2.));
    assert_eq!(g.interior[0].edge.index(), 2);
    assert_eq!(g.interior[0].use_count, 2);
    assert!(g.interior[0].same_face_seam);
    assert!(!g.naked.iter().any(|e| e.same_face_seam));
    partition(&s, &g);
}

#[test]
fn separate_coincident_shells_are_not_welded() {
    let sheet = cylinder_sheet();
    let s = snapshot(vec![sheet.clone(), sheet]);
    let g = classify_snapshot(&s, &|| false).unwrap();
    assert_eq!(counts(&g), [4, 2, 0]);
    assert_eq!(g.interior[0].shell.index(), 0);
    assert_eq!(g.interior[1].shell.index(), 1);
    partition(&s, &g);
}

#[test]
fn unused_and_invalid_edges_and_cancel_are_explicit() {
    let mut sheet = cylinder_sheet();
    let orphan = sheet.edges[2].clone();
    sheet.edges.push(orphan);
    let s = snapshot(vec![sheet]);
    assert!(classify_snapshot(&s, &|| false).is_err());

    let mut invalid = cylinder_sheet();
    invalid.faces[0].loops[0][0].edge = u32::MAX;
    assert!(
        BrepSnapshot::new(Brep {
            version: VERSION,
            shells: vec![invalid],
        })
        .is_err()
    );

    let s = snapshot(vec![cylinder_sheet()]);
    assert!(classify_snapshot(&s, &|| true).is_err());
    let calls = Cell::new(0);
    assert!(
        classify_snapshot(&s, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 4
        })
        .is_err()
    );
    assert_eq!(calls.get(), 4);
}

#[test]
fn legacy_box_edge_list_remains_available() {
    let n = Value::Number(10.);
    let b = nodes::surface_nodes::run(K::BrepBox, &[&n, &n, &n], &|| false).unwrap();
    let edges = nodes::surface_nodes::run(K::BrepEdges, &[&b[0]], &|| false).unwrap();
    assert_eq!(edges.len(), 12);
    assert!(edges.iter().all(|v| matches!(v, Value::Curve(_))));
}
