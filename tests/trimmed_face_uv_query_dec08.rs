//! Independent UV trim-query contract for planar, straight-edged faces.
//! The four-way adapter below is test-only: main exposes topology, ring
//! containment and segment projection, not a public four-way face query.
//! No trim construction, Boolean classifier, surface evaluator or mesh is
//! used for the authored portable fixture. A separate native patch exercises
//! the actual Body-to-snapshot adapter.

use solidcraft_geom::brep::snapshot::{BrepSnapshot, EdgeId, FaceId, LoopId, ShellId, VertexId};
use solidcraft_geom::brep::{Brep, Curve, Edge, EdgeUse, Face, Shell, Surface, VERSION};
use solidcraft_geom::{Loop2, Plane, Region2, Ring, Seg2, Vec2, Vec3};

const EPS: f64 = 1e-8;
const OUTER: [[f64; 2]; 6] = [
    [0., 0.],
    [10., 0.],
    [10., 4.],
    [6., 4.],
    [6., 10.],
    [0., 10.],
];
const HOLE_A: [[f64; 2]; 4] = [[2., 2.], [2., 4.], [4., 4.], [4., 2.]];
const HOLE_B: [[f64; 2]; 4] = [[7., 1.], [7., 2.], [9., 2.], [9., 1.]];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    Material,
    Exterior,
    Hole,
    Boundary,
}

#[derive(Clone, Copy)]
struct Chart {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
}

impl Chart {
    fn from_surface(surface: &Surface) -> Self {
        match surface {
            Surface::Plane {
                origin,
                u_axis,
                v_axis,
            } => Self {
                origin: (*origin).into(),
                u: (*u_axis).into(),
                v: (*v_axis).into(),
            },
            Surface::PlaneThrough {
                origin,
                u_point,
                v_point,
            } => Self {
                origin: (*origin).into(),
                u: Vec3::from(*u_point) - Vec3::from(*origin),
                v: Vec3::from(*v_point) - Vec3::from(*origin),
            },
            _ => panic!("fixture needs a planar carrier"),
        }
    }

    fn world(self, uv: Vec2) -> Vec3 {
        self.origin + self.u * uv.x + self.v * uv.y
    }

    fn uv(self, world: Vec3) -> Vec2 {
        // Dual basis for a possibly skewed, non-unit chart.
        let d = world - self.origin;
        let n = self.u.cross(self.v);
        let norm_sq = n.len2();
        assert!(norm_sq.is_finite() && norm_sq > 0.);
        let uv = Vec2::new(
            d.cross(self.v).dot(n) / norm_sq,
            self.u.cross(d).dot(n) / norm_sq,
        );
        assert!(self.world(uv).dist(world) <= EPS, "off carrier: {world:?}");
        uv
    }
}

struct QueryFixture {
    chart: Chart,
    rings: Vec<Ring<Vec2>>,
    outer: usize,
}

impl QueryFixture {
    fn from_snapshot(snapshot: &BrepSnapshot) -> Self {
        assert_eq!(snapshot.shell_count(), 1);
        let shell = snapshot.shell(ShellId::new(0)).unwrap();
        assert_eq!(shell.data().faces.len(), 1);
        let face_id = FaceId::new(0);
        let face = shell.face(face_id).unwrap();
        let chart = Chart::from_surface(&face.surface);
        assert_eq!(face.loops.len(), 3);
        let rings: Vec<Ring<Vec2>> = (0..face.loops.len())
            .map(|i| {
                let uses = shell
                    .trim_loop(LoopId {
                        face: face_id,
                        index: i as u32,
                    })
                    .unwrap();
                let mut points = Vec::new();
                for edge_use in uses {
                    let edge = shell.edge(EdgeId::new(edge_use.edge)).unwrap();
                    let Curve::Line { start, end } = &edge.curve else {
                        panic!("fixture only supports straight trim edges");
                    };
                    let a = Vec3::from(*shell.vertex(VertexId::new(edge.vertices[0])).unwrap());
                    let b = Vec3::from(*shell.vertex(VertexId::new(edge.vertices[1])).unwrap());
                    assert!(a.dist(Vec3::from(*start)) <= EPS);
                    assert!(b.dist(Vec3::from(*end)) <= EPS);
                    let (first, last) = if edge_use.forward { (a, b) } else { (b, a) };
                    let first = chart.uv(first);
                    let last = chart.uv(last);
                    if let Some(previous) = points.last() {
                        assert_eq!(*previous, first, "disconnected oriented coedges");
                    } else {
                        points.push(first);
                    }
                    points.push(last);
                }
                assert_eq!(points.first(), points.last(), "open trim loop");
                points.pop();
                Ring::new(points)
            })
            .collect();
        // For these simple disjoint-hole fixtures the outer loop encloses the
        // largest area. Loop order and winding are not classification inputs.
        let outer = (0..rings.len())
            .max_by(|&a, &b| {
                rings[a]
                    .signed_area()
                    .abs()
                    .total_cmp(&rings[b].signed_area().abs())
            })
            .unwrap();
        Self {
            chart,
            rings,
            outer,
        }
    }

    fn locate(&self, uv: Vec2) -> Location {
        // Explicit UV-distance band, not a model-space tolerance. The public
        // Ring::contains API alone has no distinct boundary state.
        for ring in &self.rings {
            for (&a, &b) in ring.edges() {
                let line = Seg2::Line { a, b };
                if line.point_at(line.closest_param(uv)).dist(uv) <= EPS {
                    return Location::Boundary;
                }
            }
        }
        if !self.rings[self.outer].contains(uv) {
            return Location::Exterior;
        }
        if self
            .rings
            .iter()
            .enumerate()
            .any(|(i, ring)| i != self.outer && ring.contains(uv))
        {
            return Location::Hole;
        }
        Location::Material
    }
}

fn authored(reverse: bool, holes_first: bool) -> Brep {
    let chart = Chart {
        origin: Vec3::new(100., -20., 30.),
        u: Vec3::new(2., 0., 0.),
        v: Vec3::new(1., 0., 3.),
    };
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut loops = Vec::new();
    for ring in [&OUTER[..], &HOLE_A[..], &HOLE_B[..]] {
        let base = vertices.len() as u32;
        vertices.extend(
            ring.iter()
                .map(|&p| <[f64; 3]>::from(chart.world(p.into()))),
        );
        let mut uses = Vec::new();
        for i in 0..ring.len() {
            let a = base + i as u32;
            let b = base + ((i + 1) % ring.len()) as u32;
            // Alternate canonical edge directions independently of wire winding.
            let forward = i % 2 == 0;
            let (a, b) = if forward { (a, b) } else { (b, a) };
            uses.push(EdgeUse {
                edge: edges.len() as u32,
                forward,
            });
            edges.push(Edge {
                vertices: [a, b],
                curve: Curve::Line {
                    start: vertices[a as usize],
                    end: vertices[b as usize],
                },
            });
        }
        if reverse {
            uses.reverse();
            for edge_use in &mut uses {
                edge_use.forward = !edge_use.forward;
            }
        }
        loops.push(uses);
    }
    if holes_first {
        loops.rotate_left(1);
    }
    let surface = if reverse {
        Surface::PlaneThrough {
            origin: chart.origin.into(),
            u_point: (chart.origin + chart.u).into(),
            v_point: (chart.origin + chart.v).into(),
        }
    } else {
        Surface::Plane {
            origin: chart.origin.into(),
            u_axis: chart.u.into(),
            v_axis: chart.v.into(),
        }
    };
    Brep {
        version: VERSION,
        shells: vec![Shell {
            vertices,
            edges,
            faces: vec![Face {
                loops,
                surface,
                forward: !reverse,
            }],
        }],
    }
}

fn cases() -> [([f64; 2], Location); 20] {
    use Location::{Boundary, Exterior, Hole, Material};
    [
        ([1., 1.], Material),
        ([8., 3.], Material),
        ([5., 8.], Material),
        ([8., 7.], Exterior),
        ([-1., 1.], Exterior),
        ([10.25, 2.], Exterior),
        ([3., 3.], Hole),
        ([8., 1.5], Hole),
        ([0., 5.], Boundary),
        ([6., 4.], Boundary),
        ([0., 0.], Boundary),
        ([3., 2.], Boundary),
        ([4., 4.], Boundary),
        ([9., 1.5], Boundary),
        ([7., 1.], Boundary),
        ([0.0001, 5.], Material),
        ([-0.0001, 5.], Exterior),
        ([1.9999, 3.], Material),
        ([2.0001, 3.], Hole),
        ([6.0001, 4.0001], Exterior),
    ]
}

#[test]
fn authored_uv_regions_ignore_wire_order_and_orientation() {
    for reverse in [false, true] {
        for holes_first in [false, true] {
            let record = authored(reverse, holes_first);
            let snapshot = BrepSnapshot::new(record.clone()).unwrap();
            let query = QueryFixture::from_snapshot(&snapshot);
            assert_eq!(query.rings[query.outer].signed_area().abs(), 76.);
            for (p, expected) in cases() {
                assert_eq!(query.locate(p.into()), expected, "{p:?}");
            }
            // A separate rectangular-cell oracle; no ray crossing or segment
            // projection in the expected values. Half-integer samples avoid
            // all exact trim boundaries.
            for x in -1..11 {
                for y in -1..11 {
                    let u = f64::from(x) + 0.5;
                    let v = f64::from(y) + 0.5;
                    let outer =
                        (0.0..10.0).contains(&u) && (0.0..10.0).contains(&v) && (u < 6. || v < 4.);
                    let hole = ((2.0..4.0).contains(&u) && (2.0..4.0).contains(&v))
                        || ((7.0..9.0).contains(&u) && (1.0..2.0).contains(&v));
                    let expected = if !outer {
                        Location::Exterior
                    } else if hole {
                        Location::Hole
                    } else {
                        Location::Material
                    };
                    assert_eq!(query.locate(Vec2::new(u, v)), expected, "{u}, {v}");
                }
            }
            assert_eq!(snapshot.to_portable(), record, "query mutated topology");
        }
    }
}

#[test]
fn authored_uv_boundary_band_precedes_parity_on_both_sides() {
    let snapshot = BrepSnapshot::new(authored(false, true)).unwrap();
    let query = QueryFixture::from_snapshot(&snapshot);
    for sign in [-1., 1.] {
        assert_eq!(
            query.locate(Vec2::new(sign * EPS * 0.25, 5.)),
            Location::Boundary
        );
        assert_eq!(
            query.locate(Vec2::new(2. + sign * EPS * 0.25, 3.)),
            Location::Boundary
        );
    }
    assert_eq!(query.locate(Vec2::new(-4. * EPS, 5.)), Location::Exterior);
    assert_eq!(query.locate(Vec2::new(4. * EPS, 5.)), Location::Material);
    assert_eq!(query.locate(Vec2::new(2. + 4. * EPS, 3.)), Location::Hole);
}

#[test]
fn native_patch_snapshot_preserves_trimmed_regions_without_mesh() {
    let polygon = |points: &[[f64; 2]]| {
        Loop2::polygon(&points.iter().copied().map(Vec2::from).collect::<Vec<_>>())
    };
    let region = Region2 {
        outer: polygon(&OUTER),
        holes: vec![polygon(&HOLE_A), polygon(&HOLE_B)],
    };
    // Deliberately not a world XY plane; the native chart may differ from
    // the sketch chart. Query coordinates come from the stored carrier.
    let plane = Plane::new(Vec3::new(100., -20., 30.), Vec3::Z, Vec3::X).unwrap();
    let body = solidcraft_kernel::patch_region(&plane, &region).unwrap();
    assert!(body.is_surface());
    let snapshot = body.topology_snapshot().unwrap();
    let before = snapshot.to_portable();
    let query = QueryFixture::from_snapshot(&snapshot);
    for (p, expected) in cases() {
        let native_uv = query.chart.uv(plane.to_world(p.into()));
        assert_eq!(query.locate(native_uv), expected, "{p:?}");
    }
    assert_eq!(body.topology_snapshot().unwrap().to_portable(), before);
}
