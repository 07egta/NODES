//! Independent straight-edge planar B-rep admission and shared topology fixtures.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput};

fn square(x: f64, y: f64, size: f64) -> Vec<[f64; 2]> {
    vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]]
}

fn clockwise(mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    points.reverse();
    points
}

fn sheet(rings: &[Vec<[f64; 2]>]) -> PlanarBodyInput {
    let mut input = PlanarBodyInput {
        vertices: Vec::new(),
        edges: Vec::new(),
        faces: vec![PlanarBodyFace {
            origin: Vec3::ZERO,
            normal: Vec3::Z,
            loops: Vec::new(),
        }],
        closed: false,
    };
    for ring in rings {
        let start = input.vertices.len();
        input
            .vertices
            .extend(ring.iter().map(|&[x, y]| Vec3::new(x, y, 0.0)));
        let mut uses = Vec::new();
        for i in 0..ring.len() {
            uses.push(PlanarBodyCoedge {
                edge: input.edges.len(),
                forward: true,
            });
            input.edges.push(PlanarBodyEdge {
                start: start + i,
                end: start + (i + 1) % ring.len(),
            });
        }
        input.faces[0].loops.push(uses);
    }
    input
}

#[test]
fn hole_first_keeps_exact_area_and_all_boundary_edges() {
    for rings in [
        vec![square(0.0, 0.0, 10.0), clockwise(square(2.0, 2.0, 2.0))],
        vec![clockwise(square(2.0, 2.0, 2.0)), square(0.0, 0.0, 10.0)],
    ] {
        let body = sheet(&rings).into_body().expect("valid perforated sheet");
        assert_eq!(body.face_count(), 1);
        assert_eq!(body.edge_count(), 8);
        assert_eq!(body.vertex_count(), 8);
        let area = body
            .certified_planar_area(&|| false)
            .expect("valid boundary area");
        assert!((area - 96.0).abs() < 1e-8, "area {area}");
    }
}

#[test]
fn invalid_closed_boundaries_are_rejected() {
    let outer = square(0.0, 0.0, 10.0);
    let cases = [
        // Closed bow-tie with nonzero signed area.
        vec![vec![[0.0, 0.0], [4.0, 4.0], [0.0, 4.0], [3.0, 0.0]]],
        // Adjacent backtracking without a zero-length edge.
        vec![vec![
            [0.0, 0.0],
            [4.0, 0.0],
            [2.0, 0.0],
            [4.0, 4.0],
            [0.0, 4.0],
        ]],
        vec![outer.clone(), square(2.0, 2.0, 2.0)],
        vec![outer.clone(), clockwise(square(12.0, 2.0, 2.0))],
        vec![outer.clone(), clockwise(square(9.0, 2.0, 2.0))],
        vec![outer.clone(), clockwise(square(0.0, 2.0, 2.0))],
        vec![
            outer.clone(),
            clockwise(square(2.0, 2.0, 6.0)),
            clockwise(square(3.0, 3.0, 2.0)),
        ],
        vec![clockwise(outer)],
    ];
    for (case, rings) in cases.iter().enumerate() {
        assert!(sheet(rings).into_body().is_err(), "accepted case {case}");
    }
}

#[test]
fn open_loop_and_off_plane_vertex_are_rejected() {
    let mut input = sheet(&[square(0.0, 0.0, 10.0)]);
    input.faces[0].loops[0].pop();
    assert!(input.into_body().is_err());
    let mut input = sheet(&[square(0.0, 0.0, 10.0)]);
    input.vertices[2].z = 0.01;
    assert!(input.into_body().is_err());
}

fn adjacent_sheets() -> PlanarBodyInput {
    let mut input = sheet(&[square(0.0, 0.0, 1.0)]);
    input
        .vertices
        .extend([Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 1.0, 0.0)]);
    input.edges.extend([
        PlanarBodyEdge { start: 1, end: 4 },
        PlanarBodyEdge { start: 4, end: 5 },
        PlanarBodyEdge { start: 5, end: 2 },
    ]);
    input.faces.push(PlanarBodyFace {
        origin: Vec3::ZERO,
        normal: Vec3::Z,
        loops: vec![vec![
            PlanarBodyCoedge {
                edge: 4,
                forward: true,
            },
            PlanarBodyCoedge {
                edge: 5,
                forward: true,
            },
            PlanarBodyCoedge {
                edge: 6,
                forward: true,
            },
            PlanarBodyCoedge {
                edge: 1,
                forward: false,
            },
        ]],
    });
    input
}

#[test]
fn shared_edge_requires_opposite_directed_uses() {
    let input = adjacent_sheets();
    let body = input.clone().into_body().expect("valid adjacent sheets");
    assert_eq!(body.face_count(), 2);
    assert_eq!(body.edge_count(), 7);
    assert_eq!(body.vertex_count(), 6);

    // Reverse the entire second face: its own loop remains valid, but the shared edge
    // is now traversed in the same direction by both faces.
    let mut reversed = input;
    let face = &mut reversed.faces[1];
    face.normal = -face.normal;
    face.loops[0].reverse();
    for edge in &mut face.loops[0] {
        edge.forward = !edge.forward;
    }
    assert!(reversed.into_body().is_err());
}
