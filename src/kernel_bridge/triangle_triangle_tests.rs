//! Adversarial fixtures for the exact side decisions of `triangle_triangle`.
//!
//! Lattice fixtures use integer coordinates below 2^53 times a power of two,
//! so the stated coplanarity, shared edges and on-face corners hold exactly for
//! the represented binary64 inputs at every scale. The scales 2^-60, 2^-40 and
//! 2^-20 give features near 1e-6, 1 and 1e6.
use super::{P3, triangle_triangle};
use crate::robust_geometry::orient3d;
use std::cmp::Ordering;

const SCALES: [f64; 3] = [
    8.673_617_379_884_035e-19,
    9.094_947_017_729_282e-13,
    9.536_743_164_062_5e-7,
];
const SEEDS: u64 = 400;

struct Lcg(u64);

impl Lcg {
    fn int(&mut self, bits: u32) -> i64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let span = 1_i64 << bits;
        ((self.0 >> 11) as i64 % (2 * span + 1)) - span
    }
}

/// Origin far from zero, two long in-plane steps and one unit off-plane step.
struct Lattice {
    o: [i64; 3],
    u: [i64; 3],
    v: [i64; 3],
    w: [i64; 3],
    scale: f64,
}

impl Lattice {
    fn new(seed: u64, scale: f64) -> Self {
        let mut r = Lcg(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x51);
        let o = [r.int(51), r.int(51), r.int(51)];
        let u = [r.int(40), r.int(40), r.int(40)];
        let v = [r.int(40), r.int(40), r.int(40)];
        let w = [1, 0, 0];
        Self { o, u, v, w, scale }
    }

    /// o + i u + j v + k w, exact as an integer below 2^53, then scaled exactly.
    fn p(&self, i: i64, j: i64, k: i64) -> P3 {
        std::array::from_fn(|n| {
            (self.o[n] + i * self.u[n] + j * self.v[n] + k * self.w[n]) as f64 * self.scale
        })
    }

    /// Whether the unit step really leaves the lattice plane (exactly).
    fn tilted(&self) -> bool {
        orient3d(
            self.p(0, 0, 0),
            self.p(1, 0, 0),
            self.p(0, 1, 0),
            self.p(0, 0, 1),
        )
        .is_some_and(|s| s.sign != Ordering::Equal)
    }
}

fn lattices() -> impl Iterator<Item = Lattice> {
    SCALES
        .into_iter()
        .flat_map(|s| (0..SEEDS).map(move |seed| Lattice::new(seed, s)))
}

fn same_segment(got: Option<(P3, P3)>, a: P3, b: P3) -> bool {
    got.is_some_and(|(p, q)| (p == a && q == b) || (p == b && q == a))
}

#[test]
fn coincident_and_coplanar_overlapping_faces_never_report_a_crossing() {
    let mut spurious = 0;
    for l in lattices() {
        let t1 = [l.p(0, 0, 0), l.p(1, 0, 0), l.p(0, 1, 0)];
        let overlapping = [l.p(1, 1, 0), l.p(-1, 2, 0), l.p(2, -1, 0)];
        let same_face = [t1[1], t1[2], t1[0]];
        let reversed = [t1[0], t1[2], t1[1]];
        for t2 in [overlapping, same_face, reversed] {
            spurious += usize::from(triangle_triangle(t1, t2).is_some());
            spurious += usize::from(triangle_triangle(t2, t1).is_some());
        }
    }
    assert_eq!(spurious, 0, "coplanar pairs reported as crossings");
}

#[test]
fn faces_folded_on_a_shared_edge_return_that_exact_edge() {
    let mut wrong = 0;
    for l in lattices().filter(Lattice::tilted) {
        let (a, b) = (l.p(1, 0, 0), l.p(0, 1, 0));
        let t1 = [l.p(0, 0, 0), a, b];
        for apex in [l.p(0, 0, 1), l.p(1, 1, -1), l.p(3, -2, 1)] {
            let t2 = [a, b, apex];
            wrong += usize::from(!same_segment(triangle_triangle(t1, t2), a, b));
            wrong += usize::from(!same_segment(triangle_triangle(t2, t1), a, b));
        }
    }
    assert_eq!(wrong, 0, "shared edges not returned exactly");
}

#[test]
fn a_corner_resting_on_a_face_or_edge_is_only_a_point_contact() {
    let mut spurious = 0;
    for l in lattices().filter(Lattice::tilted) {
        let t1 = [l.p(0, 0, 0), l.p(3, 0, 0), l.p(0, 3, 0)];
        for (i, j) in [(1, 1), (2, 0), (0, 0)] {
            for k in [1, -1] {
                let t2 = [l.p(i, j, 0), l.p(i + 1, j, k), l.p(i, j + 1, k)];
                spurious += usize::from(triangle_triangle(t1, t2).is_some());
                spurious += usize::from(triangle_triangle(t2, t1).is_some());
            }
        }
    }
    assert_eq!(spurious, 0, "point contacts reported as crossing segments");
}

#[test]
fn nearly_coplanar_faces_tilted_by_one_unit_still_cross() {
    let (mut missed, mut far) = (0, 0);
    for l in lattices().filter(Lattice::tilted) {
        let t1 = [l.p(-3, -3, 0), l.p(6, -3, 0), l.p(-3, 6, 0)];
        // Heights +1, -1, -1 against t1: the planes meet on i + j = 1/2.
        let t2 = [l.p(0, 0, 1), l.p(1, 0, -1), l.p(0, 1, -1)];
        let half = |i: i64, j: i64| -> P3 {
            std::array::from_fn(|n| {
                let (p, q) = (l.p(0, 0, 1)[n], l.p(i, j, -1)[n]);
                p + (q - p) * 0.5
            })
        };
        let size = l.scale * 2_f64.powi(41);
        for (x, y) in [(t1, t2), (t2, t1)] {
            match triangle_triangle(x, y) {
                None => missed += 1,
                Some((p, q)) => {
                    let (e0, e1) = (half(1, 0), half(0, 1));
                    let d = |a: P3, b: P3| (0..3).map(|n| (a[n] - b[n]).abs()).fold(0., f64::max);
                    let err = (d(p, e0) + d(q, e1)).min(d(p, e1) + d(q, e0));
                    far += usize::from(err > size * 1e-9);
                }
            }
        }
    }
    assert_eq!(
        (missed, far),
        (0, 0),
        "(missed crossings, misplaced endpoints)"
    );
}

#[test]
fn generic_crossings_and_point_contacts_agree_at_1e_minus_6_1_and_1e6() {
    let unit: [P3; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let piercing: [P3; 3] = [[0.2, 0.2, -0.5], [0.3, 0.25, 0.5], [0.25, 0.4, 0.5]];
    let separated: [P3; 3] = [[2., 2., -0.5], [2.1, 2., 0.5], [2., 2.1, 0.5]];
    let resting: [P3; 3] = [[0.25, 0.25, 0.], [0.5, 0.25, 0.7], [0.25, 0.5, 0.7]];
    for s in [1e-6, 1., 1e6] {
        let sc = |t: [P3; 3]| t.map(|p| p.map(|x| x * s));
        let (p, q) = triangle_triangle(sc(unit), sc(piercing)).expect("piercing triangle crosses");
        let len = (0..3).map(|n| (p[n] - q[n]).powi(2)).sum::<f64>().sqrt();
        assert!(len > 0.05 * s && len < 0.3 * s, "scale {s}: length {len}");
        assert!(
            p[2].abs() <= 1e-12 * s && q[2].abs() <= 1e-12 * s,
            "scale {s}: off plane"
        );
        assert_eq!(
            triangle_triangle(sc(unit), sc(separated)),
            None,
            "scale {s}"
        );
        assert_eq!(triangle_triangle(sc(unit), sc(resting)), None, "scale {s}");
        assert_eq!(triangle_triangle(sc(resting), sc(unit)), None, "scale {s}");
    }
}

#[test]
fn non_finite_corners_are_refused() {
    let unit: [P3; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let bad: [P3; 3] = [[0.2, 0.2, f64::NAN], [0.3, 0.25, 0.5], [0.25, 0.4, 0.5]];
    let huge: [P3; 3] = [
        [0.2, 0.2, -f64::INFINITY],
        [0.3, 0.25, 0.5],
        [0.25, 0.4, 0.5],
    ];
    assert_eq!(triangle_triangle(unit, bad), None);
    assert_eq!(triangle_triangle(unit, huge), None);
}
