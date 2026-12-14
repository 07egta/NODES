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

/// The crossing as computed before the early rejections: every side from the
/// public [`orient3d`] (binary64 bound, interval filter, exact integers), the
/// same double-double placement and the same rounded overlap. The fast path
/// may only drop results of this oracle for pairs that are exactly disjoint.
fn reference(t1: [P3; 3], t2: [P3; 3]) -> Option<(P3, P3)> {
    use crate::robust_geometry::PlaneEstimate;
    use Ordering::{Equal, Greater, Less};
    let sides = |p: [P3; 3], t: [P3; 3]| -> Option<[Ordering; 3]> {
        let s = |d: P3| orient3d(p[0], p[1], p[2], d).map(|o| o.sign);
        Some([s(t[0])?, s(t[1])?, s(t[2])?])
    };
    let separated =
        |s: [Ordering; 3]| s.iter().all(|&x| x == Greater) || s.iter().all(|&x| x == Less);
    let crossing = |t: [P3; 3], s: [Ordering; 3], other: [P3; 3]| -> Option<(P3, P3)> {
        let plane = PlaneEstimate::new(other[0], other[1], other[2]);
        let mut pts = Vec::new();
        for k in 0..3 {
            let (a, b) = (k, (k + 1) % 3);
            if s[a] == Equal {
                pts.push(t[a]);
            } else if s[b] != Equal && s[a] != s[b] {
                let (da, db) = (plane.value(t[a]), plane.value(t[b]));
                let u = da / (da - db);
                let u = if u.is_finite() { u.clamp(0., 1.) } else { 0.5 };
                pts.push(std::array::from_fn(|n| t[a][n] + (t[b][n] - t[a][n]) * u));
            }
        }
        (pts.len() == 2).then(|| (pts[0], pts[1]))
    };
    let s1 = sides(t2, t1)?;
    if separated(s1) {
        return None;
    }
    let s2 = sides(t1, t2)?;
    if separated(s2) || s1.iter().all(|&x| x == Equal) || s2.iter().all(|&x| x == Equal) {
        return None;
    }
    let (a0, a1) = crossing(t1, s1, t2)?;
    let (b0, b1) = crossing(t2, s2, t1)?;
    let sub = |p: P3, q: P3| -> P3 { std::array::from_fn(|n| p[n] - q[n]) };
    let dot = |p: P3, q: P3| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let (da, db) = (sub(a1, a0), sub(b1, b0));
    let dir = if dot(da, da) >= dot(db, db) { da } else { db };
    let len2 = dot(dir, dir);
    if len2.is_nan() || len2 <= 0. {
        return None;
    }
    let (ta0, ta1, tb0, tb1) = (dot(a0, dir), dot(a1, dir), dot(b0, dir), dot(b1, dir));
    let (alo, ahi, pa_lo, pa_hi) = if ta0 <= ta1 {
        (ta0, ta1, a0, a1)
    } else {
        (ta1, ta0, a1, a0)
    };
    let (blo, bhi, pb_lo, pb_hi) = if tb0 <= tb1 {
        (tb0, tb1, b0, b1)
    } else {
        (tb1, tb0, b1, b0)
    };
    let lo = if alo >= blo { pa_lo } else { pb_lo };
    let hi = if ahi <= bhi { pa_hi } else { pb_hi };
    (alo.max(blo) < ahi.min(bhi)).then_some((lo, hi))
}

fn bits(s: Option<(P3, P3)>) -> Option<([u64; 3], [u64; 3])> {
    s.map(|(p, q)| (p.map(f64::to_bits), q.map(f64::to_bits)))
}

type I3 = [i64; 3];

/// Exact orientation of small integer points (differences below 2^40).
fn orient_int(a: I3, b: I3, c: I3, d: I3) -> Ordering {
    let r = |p: I3| -> [i128; 3] { std::array::from_fn(|n| i128::from(p[n] - a[n])) };
    let (u, v, w) = (r(b), r(c), r(d));
    let det = w[0] * (u[1] * v[2] - u[2] * v[1])
        + w[1] * (u[2] * v[0] - u[0] * v[2])
        + w[2] * (u[0] * v[1] - u[1] * v[0]);
    det.cmp(&0)
}

/// Whether two closed integer triangles meet, for pairs where neither lies in
/// the other's plane: some edge, not lying in the other plane, reaches the
/// other plane on the closed triangle. An edge lying in the other plane is
/// covered by the edges of its neighbours or of the other triangle.
fn closed_triangles_meet(t1: [I3; 3], t2: [I3; 3]) -> bool {
    let edge_hits = |p: I3, q: I3, [a, b, c]: [I3; 3]| {
        let (sp, sq) = (orient_int(a, b, c, p), orient_int(a, b, c, q));
        if (sp == sq && sp != Ordering::Equal) || (sp == Ordering::Equal && sq == sp) {
            return false;
        }
        let o = [
            orient_int(p, q, a, b),
            orient_int(p, q, b, c),
            orient_int(p, q, c, a),
        ];
        !(o.contains(&Ordering::Greater) && o.contains(&Ordering::Less))
    };
    (0..3).any(|k| edge_hits(t1[k], t1[(k + 1) % 3], t2))
        || (0..3).any(|k| edge_hits(t2[k], t2[(k + 1) % 3], t1))
}

/// Small integer triangles (many shared corners, corners on the other plane,
/// coplanar and collinear cases), mapped exactly to binary64 at three scales
/// far from the origin. Returns (pairs checked, old spurious segments).
fn integer_pairs_agree(span: i64, count: u64, seed: u64) -> (usize, usize) {
    let mut r = Lcg(seed);
    let (mut checked, mut spurious) = (0, 0);
    for n in 0..count {
        let mut int = |_| r.int(10) % (span + 1);
        let mut t1: [I3; 3] = std::array::from_fn(|_| std::array::from_fn(&mut int));
        let t2_raw: [I3; 3] = std::array::from_fn(|_| std::array::from_fn(&mut int));
        let mut t2 = t2_raw;
        match n % 4 {
            1 => t2[0] = t1[0],
            2 => (t2[0], t2[1]) = (t1[1], t1[0]),
            3 => t1[2] = t2[2],
            _ => {}
        }
        let offset: I3 = [1 << 40, -(3 << 38), 5 << 36];
        let scale = SCALES[(n % 3) as usize];
        let f = |t: [I3; 3]| t.map(|p| std::array::from_fn(|k| (p[k] + offset[k]) as f64 * scale));
        let plane_free = |a: [I3; 3], b: [I3; 3]| {
            b.iter()
                .any(|&d| orient_int(a[0], a[1], a[2], d) != Ordering::Equal)
        };
        for (x, y) in [(t1, t2), (t2, t1)] {
            let (fast, old) = (triangle_triangle(f(x), f(y)), reference(f(x), f(y)));
            if !plane_free(x, y) || !plane_free(y, x) {
                // Coplanar or degenerate: never a crossing.
                assert_eq!((fast, old), (None, None), "{x:?} {y:?}");
            } else if closed_triangles_meet(x, y) {
                assert_eq!(bits(fast), bits(old), "{x:?} {y:?}");
            } else {
                assert_eq!(fast, None, "disjoint {x:?} {y:?}");
                spurious += usize::from(old.is_some());
            }
            checked += 1;
        }
    }
    (checked, spurious)
}

#[test]
fn early_rejections_agree_with_the_exact_path_on_integer_triangles() {
    for (span, seed) in [(2, 1), (4, 2), (9, 3), (1000, 4)] {
        let (checked, _) = integer_pairs_agree(span, 6000, seed);
        assert_eq!(checked, 12000);
    }
}

#[test]
fn early_rejections_only_drop_results_on_nearly_coplanar_float_triangles() {
    // Corners moved off a lattice by a few units in the last place: sides are
    // decided by the exact stages, and the fast path may only drop a result.
    let (mut same, mut dropped) = (0, 0);
    for l in lattices().filter(Lattice::tilted).take(600) {
        let mut r = Lcg(l.o[0] as u64);
        let mut jiggle = |p: P3| -> P3 {
            p.map(|x| match r.int(1) {
                -2 => x.next_down(),
                2 => x.next_up(),
                _ => x,
            })
        };
        let t1 = [l.p(0, 0, 0), l.p(2, 0, 0), l.p(0, 2, 0)].map(&mut jiggle);
        for t2 in [
            [l.p(1, 0, 0), l.p(0, 1, 0), l.p(1, 1, 1)],
            [l.p(0, 0, 0), l.p(-1, 1, 1), l.p(1, -1, -1)],
            [l.p(1, 1, 0), l.p(-1, 2, 0), l.p(2, -1, 0)],
            [l.p(0, 0, 1), l.p(1, 0, -1), l.p(0, 1, -1)],
        ] {
            let t2 = t2.map(&mut jiggle);
            for (x, y) in [(t1, t2), (t2, t1)] {
                let (fast, old) = (triangle_triangle(x, y), reference(x, y));
                if bits(fast) == bits(old) {
                    same += 1;
                } else {
                    assert!(fast.is_none() && old.is_some(), "{x:?} {y:?}");
                    dropped += 1;
                }
            }
        }
    }
    assert!(same > 4000, "same {same}, dropped {dropped}");
}

#[test]
fn disjoint_pairs_the_rounded_overlap_reported_are_rejected_exactly() {
    // A corner one unit in the last place from a corner of the other
    // triangle. Exact rational arithmetic puts the pieces on the common line
    // about 7e-8 and 3.4e-7 apart; the rounded overlap used to report a
    // segment for both.
    let cases: [([P3; 3], [P3; 3]); 2] = [
        (
            [
                [
                    0.000_123_150_005_787_028_2,
                    -7.925e-6,
                    2.052_866_491_705_528e-7,
                ],
                [
                    0.000_123_550_005_787_028_2,
                    -7.525e-6,
                    -1.947_133_508_294_471_7e-7,
                ],
                [
                    0.000_123_350_005_787_028_2,
                    -7.925e-6,
                    -1.947_133_508_294_471_7e-7,
                ],
            ],
            [
                [
                    0.000_123_150_005_787_028_2,
                    -7.925e-6,
                    2.052_866_491_705_527_8e-7,
                ],
                [
                    0.000_123_550_005_787_028_2,
                    -8.024_999_999_999_999e-6,
                    3.052_866_491_705_528e-7,
                ],
                [
                    0.000_123_250_005_787_028_2,
                    -7.925e-6,
                    5.286_649_170_552_814e-9,
                ],
            ],
        ),
        (
            [
                [
                    0.000_123_350_067_600_672_1,
                    -7.925e-6,
                    -1.078_136_612_272_701_1e-7,
                ],
                [
                    0.000_123_250_067_600_672_1,
                    -7.525e-6,
                    1.921_863_387_727_298_7e-7,
                ],
                [
                    0.000_123_750_067_600_672_1,
                    -7.524_999_999_999_999e-6,
                    1.921_863_387_727_298_7e-7,
                ],
            ],
            [
                [
                    0.000_123_350_067_600_672_07,
                    -7.925e-6,
                    -1.078_136_612_272_701e-7,
                ],
                [
                    0.000_123_250_067_600_672_1,
                    -7.525e-6,
                    1.921_863_387_727_298_5e-7,
                ],
                [
                    0.000_123_150_067_600_672_1,
                    -7.825e-6,
                    -2.078_136_612_272_701e-7,
                ],
            ],
        ),
    ];
    for (x, y) in cases {
        assert!(reference(x, y).is_some() && reference(y, x).is_some());
        assert_eq!(triangle_triangle(x, y), None);
        assert_eq!(triangle_triangle(y, x), None);
    }
}

type PairFn = fn([P3; 3], [P3; 3]) -> Option<(P3, P3)>;

/// Deterministic workloads timed against the exact-path oracle. Run with
/// `--nocapture` (ideally optimised) to read the numbers; only agreement is
/// asserted.
#[test]
fn triangle_pair_workloads_timing() {
    let tri = |r: &mut Lcg, o: P3, s: f64| -> [P3; 3] {
        std::array::from_fn(|_| std::array::from_fn(|n| o[n] + s * r.int(20) as f64 / 2_097_152.))
    };
    let mut r = Lcg(7);
    let (mut apart, mut near, mut hit, mut flat) = (vec![], vec![], vec![], vec![]);
    while apart.len() < 512 || near.len() < 512 || hit.len() < 512 {
        let (t1, t2) = (tri(&mut r, [0.; 3], 1.), tri(&mut r, [0.; 3], 1.));
        let o = [r.int(20) as f64 / 349_525., 0.5, 0.];
        let t3 = tri(&mut r, o, 1.);
        if apart.len() < 512 && reference(t1, t3).is_none() {
            apart.push((t1, t3));
        }
        match reference(t1, t2) {
            None if near.len() < 512 => near.push((t1, t2)),
            Some(_) if hit.len() < 512 => hit.push((t1, t2)),
            _ => {}
        }
    }
    for l in lattices().take(128) {
        let t1 = [l.p(0, 0, 0), l.p(4, 0, 0), l.p(0, 4, 0)];
        flat.push((t1, [l.p(1, 1, 0), l.p(5, 1, 0), l.p(1, 5, 0)]));
        flat.push((t1, [l.p(4, 0, 0), l.p(0, 4, 0), l.p(3, 3, 1)]));
        flat.push((t1, [l.p(0, 0, 0), l.p(-1, 2, 1), l.p(2, -1, 1)]));
        flat.push((t1, [l.p(1, 1, 1), l.p(2, 1, -1), l.p(1, 2, 0)]));
    }
    for (name, pool) in [
        ("apart", apart),
        ("same cell, no crossing", near),
        ("crossing", hit),
        ("coplanar/shared/nearly flat", flat),
    ] {
        // Best of seven rounds, so a busy machine only inflates the numbers.
        let time = |f: PairFn| {
            let mut best = f64::INFINITY;
            let mut found = 0;
            for _ in 0..7 {
                let start = std::time::Instant::now();
                found = 0;
                for &(a, b) in &pool {
                    found += usize::from(std::hint::black_box(f(a, b)).is_some());
                }
                best = best.min(start.elapsed().as_nanos() as f64 / pool.len() as f64);
            }
            (best, found)
        };
        let ((old_ns, old_found), (new_ns, new_found)) = (time(reference), time(triangle_triangle));
        assert_eq!(old_found, new_found, "{name}");
        println!("{name}: exact path {old_ns:.0} ns/pair, fast path {new_ns:.0} ns/pair");
    }
}
