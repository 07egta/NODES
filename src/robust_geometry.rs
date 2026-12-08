//! Conservative binary64 interval filters and exact planar predicate signs.
//! Certification concerns the represented inputs, not their measurement error.
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    lo: f64,
    hi: f64,
}

impl Interval {
    pub fn new(lo: f64, hi: f64) -> Option<Self> {
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self { lo, hi })
    }

    pub fn bounds(self) -> (f64, f64) {
        (self.lo, self.hi)
    }

    fn point(x: f64) -> Option<Self> {
        Self::new(x, x)
    }

    fn outward(lo: f64, hi: f64) -> Option<Self> {
        Self::new(lo.next_down(), hi.next_up())
    }

    pub fn checked_add(self, rhs: Self) -> Option<Self> {
        Self::outward(self.lo + rhs.lo, self.hi + rhs.hi)
    }

    pub fn checked_sub(self, rhs: Self) -> Option<Self> {
        Self::outward(self.lo - rhs.hi, self.hi - rhs.lo)
    }

    pub fn checked_mul(self, rhs: Self) -> Option<Self> {
        let p = [
            self.lo * rhs.lo,
            self.lo * rhs.hi,
            self.hi * rhs.lo,
            self.hi * rhs.hi,
        ];
        if p.iter().any(|x| !x.is_finite()) {
            return None;
        }
        Self::outward(
            p.iter().copied().fold(f64::INFINITY, f64::min),
            p.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    fn strict_sign(self) -> Option<Ordering> {
        if self.lo > 0. {
            Some(Ordering::Greater)
        } else if self.hi < 0. {
            Some(Ordering::Less)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignMethod {
    /// A strict sign certified by an error-bound or outward-rounded interval filter.
    IntervalFilter,
    ExactInteger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CertifiedSign {
    pub sign: Ordering,
    pub method: SignMethod,
}

// Finite binary64 values are integers times 2^-1074. A product occupies
// fewer than 4196 bits; the predicates below fit in 68 limbs including carry.
const LIMBS: usize = 68;
type Magnitude = [u64; LIMBS];

fn parts(x: f64) -> (u64, usize, bool) {
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as usize;
    let mantissa = (bits & ((1_u64 << 52) - 1)) | if exponent == 0 { 0 } else { 1_u64 << 52 };
    (mantissa, exponent.saturating_sub(1), bits >> 63 != 0)
}

fn add_word<const N: usize>(words: &mut [u64; N], word: u64, shift: usize) {
    let mut i = shift / 64;
    let mut carry = (word as u128) << (shift % 64);
    while carry != 0 {
        let sum = words[i] as u128 + (carry as u64) as u128;
        words[i] = sum as u64;
        carry = (carry >> 64) + (sum >> 64);
        i += 1;
    }
}

fn add_product(pos: &mut Magnitude, neg: &mut Magnitude, a: f64, b: f64, minus: bool) {
    let (am, ae, an) = parts(a);
    let (bm, be, bn) = parts(b);
    let p = am as u128 * bm as u128;
    let words = if an ^ bn ^ minus { neg } else { pos };
    add_word(words, p as u64, ae + be);
    add_word(words, (p >> 64) as u64, ae + be + 64);
}

// A deliberately restricted binary64 error filter. Nonzero differences are
// normal and in [1e-90, 1e90], so products of up to three factors, their
// sums and the error bound cannot overflow or underflow. A zero difference
// is accepted only for identical represented coordinates.
fn bounded_difference(a: f64, b: f64) -> Option<f64> {
    let d = a - b;
    if a == b || (1e-90..=1e90).contains(&d.abs()) {
        Some(d)
    } else {
        None
    }
}

// Each signed monomial contains at most three rounded differences and two
// rounded products. Six terms need at most five further additions. With
// u = EPSILON/2, gamma_10 < 11u; 32 EPSILON times the computed absolute
// sum also allows for rounding that sum and the bound itself. The strict
// test excludes cancellation and leaves the original filters in charge.
fn bounded_sum_sign<const N: usize>(terms: [f64; N]) -> Option<Ordering> {
    let det: f64 = terms.iter().sum();
    let magnitude: f64 = terms.iter().map(|x| x.abs()).sum();
    let error = (32. * f64::EPSILON) * magnitude;
    if det > error {
        Some(Ordering::Greater)
    } else if det < -error {
        Some(Ordering::Less)
    } else {
        None
    }
}

fn orient_fast(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<Ordering> {
    let x = bounded_difference(b[0], a[0])?;
    let y = bounded_difference(b[1], a[1])?;
    let u = bounded_difference(c[0], a[0])?;
    let v = bounded_difference(c[1], a[1])?;
    bounded_sum_sign([x * v, -(y * u)])
}

fn orient3_fast(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Option<Ordering> {
    let diff = |p: [f64; 3]| -> Option<[f64; 3]> {
        Some([
            bounded_difference(p[0], a[0])?,
            bounded_difference(p[1], a[1])?,
            bounded_difference(p[2], a[2])?,
        ])
    };
    let (b, c, d) = (diff(b)?, diff(c)?, diff(d)?);
    bounded_sum_sign([
        b[0] * c[1] * d[2],
        b[1] * c[2] * d[0],
        b[2] * c[0] * d[1],
        -(b[0] * c[2] * d[1]),
        -(b[1] * c[0] * d[2]),
        -(b[2] * c[1] * d[0]),
    ])
}

fn orient_filter(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<Ordering> {
    let x = |p: [f64; 2], q: [f64; 2], i: usize| {
        Interval::point(p[i])?.checked_sub(Interval::point(q[i])?)
    };
    let left = x(b, a, 0)?.checked_mul(x(c, a, 1)?)?;
    let right = x(b, a, 1)?.checked_mul(x(c, a, 0)?)?;
    left.checked_sub(right)?.strict_sign()
}

/// Exact sign of the orientation determinant of three finite binary64 points.
/// Positive means counterclockwise. Nonfinite inputs return None.
pub fn orient2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<CertifiedSign> {
    if [a, b, c].iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    if let Some(sign) = orient_fast(a, b, c).or_else(|| orient_filter(a, b, c)) {
        return Some(CertifiedSign {
            sign,
            method: SignMethod::IntervalFilter,
        });
    }
    let mut pos = [0; LIMBS];
    let mut neg = [0; LIMBS];
    for (p, q) in [(a, b), (b, c), (c, a)] {
        add_product(&mut pos, &mut neg, p[0], q[1], false);
        add_product(&mut pos, &mut neg, p[1], q[0], true);
    }
    Some(CertifiedSign {
        sign: pos.iter().rev().cmp(neg.iter().rev()),
        method: SignMethod::ExactInteger,
    })
}

fn distance_order_filter(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> Option<Ordering> {
    let mut sum = Interval::point(0.)?;
    for i in 0..3 {
        // Equal coordinates contribute zero regardless of the query's offset.
        if a[i] == b[i] {
            continue;
        }
        let (p, a, b) = (
            Interval::point(p[i])?,
            Interval::point(a[i])?,
            Interval::point(b[i])?,
        );
        let local = a.checked_sub(p)?.checked_add(b.checked_sub(p)?)?;
        sum = sum.checked_add(a.checked_sub(b)?.checked_mul(local)?)?;
    }
    sum.strict_sign()
}

/// Compare squared distances to represented candidates without calculating the
/// two rounded absolute distances. This does not certify how they were found.
pub(crate) fn compare_squared_distances(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> Option<Ordering> {
    if [p, a, b].iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    if a == b {
        return Some(Ordering::Equal);
    }
    if let Some(order) = distance_order_filter(p, a, b) {
        return Some(order);
    }
    let mut pos = [0; LIMBS];
    let mut neg = [0; LIMBS];
    for i in 0..3 {
        if a[i] == b[i] {
            continue;
        }
        // Expand (a-p)^2 - (b-p)^2 without first rounding the subtractions.
        add_product(&mut pos, &mut neg, a[i], a[i], false);
        add_product(&mut pos, &mut neg, b[i], b[i], true);
        for _ in 0..2 {
            add_product(&mut pos, &mut neg, p[i], a[i], true);
            add_product(&mut pos, &mut neg, p[i], b[i], false);
        }
    }
    Some(pos.iter().rev().cmp(neg.iter().rev()))
}

// Four binary64 factors occupy fewer than 8392 bits in units of
// 2^-4296. Forty-eight signed terms need at most six additional bits.
const INCIRCLE_LIMBS: usize = 132;
type CircleMagnitude = [u64; INCIRCLE_LIMBS];

fn add_product4(
    pos: &mut CircleMagnitude,
    neg: &mut CircleMagnitude,
    factors: [f64; 4],
    minus: bool,
) {
    let mut product = [1_u64, 0, 0, 0];
    let mut shift = 0;
    let mut negative = minus;
    for factor in factors {
        let (mantissa, exponent, sign) = parts(factor);
        if mantissa == 0 {
            return;
        }
        shift += exponent;
        negative ^= sign;
        let mut carry = 0_u128;
        for word in &mut product {
            let value = *word as u128 * mantissa as u128 + carry;
            *word = value as u64;
            carry = value >> 64;
        }
        // Four 53-bit mantissas fit into the 256-bit product.
        debug_assert_eq!(carry, 0);
    }
    let words = if negative { neg } else { pos };
    for (i, word) in product.into_iter().enumerate() {
        add_word(words, word, shift + i * 64);
    }
}

fn incircle_filter(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> Option<Ordering> {
    let diff = |q: [f64; 2]| -> Option<[Interval; 2]> {
        Some([
            Interval::point(q[0])?.checked_sub(Interval::point(p[0])?)?,
            Interval::point(q[1])?.checked_sub(Interval::point(p[1])?)?,
        ])
    };
    let cross = |a: [Interval; 2], b: [Interval; 2]| {
        a[0].checked_mul(b[1])?.checked_sub(a[1].checked_mul(b[0])?)
    };
    let lift = |a: [Interval; 2]| a[0].checked_mul(a[0])?.checked_add(a[1].checked_mul(a[1])?);
    let (a, b, c) = (diff(a)?, diff(b)?, diff(c)?);
    let x = lift(a)?.checked_mul(cross(b, c)?)?;
    let y = lift(b)?.checked_mul(cross(c, a)?)?;
    let z = lift(c)?.checked_mul(cross(a, b)?)?;
    x.checked_add(y)?.checked_add(z)?.strict_sign()
}

/// Exact sign of the incircle determinant on finite binary64 coordinates.
/// For counterclockwise a,b,c, positive means inside and zero means cocircular.
/// Swapping two defining points reverses the sign. Nonfinite inputs return None.
/// The sign certifies the represented inputs, not uncertainty in measured data.
pub fn incircle2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> Option<CertifiedSign> {
    let points = [a, b, c, p];
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    if let Some(sign) = incircle_filter(a, b, c, p) {
        return Some(CertifiedSign {
            sign,
            method: SignMethod::IntervalFilter,
        });
    }
    // Expand det([x, y, x*x+y*y, 1]) along the last column.
    // Each cyclic rotation of the three remaining rows has even parity.
    let mut pos = [0; INCIRCLE_LIMBS];
    let mut neg = [0; INCIRCLE_LIMBS];
    for omit in 0..4_usize {
        let rows = [
            points[(omit + 1) % 4],
            points[(omit + 2) % 4],
            points[(omit + 3) % 4],
        ];
        let minus = omit.is_multiple_of(2);
        for i in 0..3 {
            let (a, b, c) = (rows[i], rows[(i + 1) % 3], rows[(i + 2) % 3]);
            for coordinate in c {
                add_product4(
                    &mut pos,
                    &mut neg,
                    [a[0], b[1], coordinate, coordinate],
                    minus,
                );
                add_product4(
                    &mut pos,
                    &mut neg,
                    [b[0], a[1], coordinate, coordinate],
                    !minus,
                );
            }
        }
    }
    Some(CertifiedSign {
        sign: pos.iter().rev().cmp(neg.iter().rev()),
        method: SignMethod::ExactInteger,
    })
}

fn orient3_filter(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Option<Ordering> {
    let diff = |p: [f64; 3]| -> Option<[Interval; 3]> {
        Some([
            Interval::point(p[0])?.checked_sub(Interval::point(a[0])?)?,
            Interval::point(p[1])?.checked_sub(Interval::point(a[1])?)?,
            Interval::point(p[2])?.checked_sub(Interval::point(a[2])?)?,
        ])
    };
    let (b, c, d) = (diff(b)?, diff(c)?, diff(d)?);
    let term = |i: usize| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        b[i].checked_mul(
            c[j].checked_mul(d[k])?
                .checked_sub(c[k].checked_mul(d[j])?)?,
        )
    };
    term(0)?
        .checked_add(term(1)?)?
        .checked_add(term(2)?)?
        .strict_sign()
}

/// Certified sign of det(b-a, c-a, d-a) for finite binary64 points.
/// Positive means d lies on the oriented positive side of triangle abc.
/// Zero is exact coplanarity of represented coordinates, not a distance
/// tolerance. No intersection coordinates are constructed.
pub fn orient3d(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Option<CertifiedSign> {
    let points = [a, b, c, d];
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    if let Some(sign) = orient3_fast(a, b, c, d).or_else(|| orient3_filter(a, b, c, d)) {
        return Some(CertifiedSign {
            sign,
            method: SignMethod::IntervalFilter,
        });
    }
    // det(b,c,d) - det(a,c,d) + det(a,b,d) - det(a,b,c).
    // Use the existing exact four-factor accumulator with a factor 1.
    // Its 132 limbs already accommodate all finite binary64 factors and
    // more signed terms than the 24 terms of this determinant.
    let mut pos = [0; INCIRCLE_LIMBS];
    let mut neg = [0; INCIRCLE_LIMBS];
    for omit in 0..4_usize {
        let rows = [
            points[(omit + 1) % 4],
            points[(omit + 2) % 4],
            points[(omit + 3) % 4],
        ];
        let minus = !omit.is_multiple_of(2);
        for i in 0..3 {
            let (p, q, r) = (rows[i], rows[(i + 1) % 3], rows[(i + 2) % 3]);
            add_product4(&mut pos, &mut neg, [p[0], q[1], r[2], 1.], minus);
            add_product4(&mut pos, &mut neg, [p[0], r[1], q[2], 1.], !minus);
        }
    }
    Some(CertifiedSign {
        sign: pos.iter().rev().cmp(neg.iter().rev()),
        method: SignMethod::ExactInteger,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentContact {
    Disjoint,
    ProperCrossing,
    PointContact,
    CollinearOverlap,
}

fn on_box(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    (0..2).all(|i| a[i].min(b[i]) <= p[i] && p[i] <= a[i].max(b[i]))
}

/// Classifies closed planar segments without a modelling tolerance.
/// Point segments are supported. No intersection coordinates are constructed.
pub fn segment_contact(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    d: [f64; 2],
) -> Option<SegmentContact> {
    use Ordering::{Equal, Greater, Less};
    if [a, b, c, d].iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    // Strict separation uses only comparisons of represented coordinates:
    // touching boxes, point segments and collinear overlap remain candidates.
    if (0..2).any(|i| {
        a[i].max(b[i]) < c[i].min(d[i]) || c[i].max(d[i]) < a[i].min(b[i])
    }) {
        return Some(SegmentContact::Disjoint);
    }
    let o = [
        orient2d(a, b, c)?.sign,
        orient2d(a, b, d)?.sign,
        orient2d(c, d, a)?.sign,
        orient2d(c, d, b)?.sign,
    ];
    let opposite = |x, y| matches!((x, y), (Less, Greater) | (Greater, Less));
    if opposite(o[0], o[1]) && opposite(o[2], o[3]) {
        return Some(SegmentContact::ProperCrossing);
    }
    if o == [Equal; 4] {
        if a == b {
            return Some(if on_box(c, d, a) {
                SegmentContact::PointContact
            } else {
                SegmentContact::Disjoint
            });
        }
        let i = usize::from(a[0] == b[0]);
        let lo = a[i].min(b[i]).max(c[i].min(d[i]));
        let hi = a[i].max(b[i]).min(c[i].max(d[i]));
        return Some(if lo < hi {
            SegmentContact::CollinearOverlap
        } else if lo == hi {
            SegmentContact::PointContact
        } else {
            SegmentContact::Disjoint
        });
    }
    Some(
        if (o[0] == Equal && on_box(a, b, c))
            || (o[1] == Equal && on_box(a, b, d))
            || (o[2] == Equal && on_box(c, d, a))
            || (o[3] == Equal && on_box(c, d, b))
        {
            SegmentContact::PointContact
        } else {
            SegmentContact::Disjoint
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squared_distance_order_keeps_ties_and_handles_extreme_products() {
        let origin = [0.; 3];
        let p = [0.00075, 0., 100000.];
        let right = [0.001, 0., 0.];
        assert_eq!(
            distance_order_filter(p, right, origin),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_squared_distances(p, origin, right),
            Some(Ordering::Greater)
        );
        let midpoint = [0.0005, 0., 100000.];
        assert_eq!(
            compare_squared_distances(midpoint, right, origin),
            Some(Ordering::Equal)
        );
        for size in [f64::from_bits(1), 1e-150, 1., 1e150, f64::MAX] {
            let a = [size, 0., 0.];
            let b = [0., size, 0.];
            assert_eq!(
                compare_squared_distances(origin, a, b),
                Some(Ordering::Equal)
            );
            assert_eq!(
                compare_squared_distances(origin, a, origin),
                Some(Ordering::Greater)
            );
        }
        assert_eq!(
            compare_squared_distances(origin, [f64::NAN; 3], origin),
            None
        );
    }

    #[test]
    fn squared_distance_order_matches_independent_integer_oracle() {
        let mut seed = 1923_u64;
        let mut point = || {
            std::array::from_fn(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((seed >> 32) % 2001) as i128 - 1000
            })
        };
        for _ in 0..512 {
            let p: [i128; 3] = point();
            let a = point();
            let b = point();
            let d2 = |x: [i128; 3]| (0..3).map(|i| (x[i] - p[i]).pow(2)).sum::<i128>();
            assert_eq!(
                compare_squared_distances(
                    p.map(|x| x as f64),
                    a.map(|x| x as f64),
                    b.map(|x| x as f64)
                ),
                Some(d2(a).cmp(&d2(b)))
            );
        }
    }

    #[test]
    fn spatial_orientation_extreme_exponents_and_translation() {
        for size in [f64::from_bits(1), 1e-150, 1., 1e150, f64::MAX] {
            let a = [0.; 3];
            let b = [size, 0., 0.];
            let c = [0., size, 0.];
            let d = [0., 0., size];
            assert_eq!(orient3d(a, b, c, d).unwrap().sign, Ordering::Greater);
            assert_eq!(orient3d(a, c, b, d).unwrap().sign, Ordering::Less);
            assert_eq!(orient3d(a, b, c, b).unwrap().sign, Ordering::Equal);
        }
        let h: f64 = 1e15;
        let a = [h, h, h];
        let b = [h + 1., h, h + 1.];
        let c = [h, h + 1., h + 1.];
        let d = [h + 1., h + 1., h + 2.];
        assert_eq!(orient3d(a, b, c, d).unwrap().sign, Ordering::Equal);
        let d = [d[0], d[1], d[2].next_up()];
        assert_eq!(orient3d(a, b, c, d).unwrap().sign, Ordering::Greater);
        assert!(orient3d(a, b, c, [f64::NAN; 3]).is_none());
    }

    #[test]
    fn spatial_orientation_matches_independent_integer_determinant() {
        let mut seed = 109_u64;
        let mut point = || {
            std::array::from_fn(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((seed >> 32) % 2001) as i128 - 1000
            })
        };
        for _ in 0..512 {
            let a: [i128; 3] = point();
            let b = point();
            let c = point();
            let d = point();
            let u: [i128; 3] = std::array::from_fn(|i| b[i] - a[i]);
            let v: [i128; 3] = std::array::from_fn(|i| c[i] - a[i]);
            let w: [i128; 3] = std::array::from_fn(|i| d[i] - a[i]);
            let det = u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
                + u[2] * (v[0] * w[1] - v[1] * w[0]);
            let p = |x: [i128; 3]| x.map(|y| y as f64);
            let expected = det.cmp(&0);
            assert_eq!(orient3d(p(a), p(b), p(c), p(d)).unwrap().sign, expected);
            // Scaling by a dyadic factor forces the exact path, with no
            // rounding of the integer fixture coordinates themselves.
            let tiny = |x: [i128; 3]| x.map(|y| (y as f64) * 2_f64.powi(-400));
            let actual = orient3d(tiny(a), tiny(b), tiny(c), tiny(d)).unwrap();
            assert_eq!(actual.sign, expected);
            assert_eq!(actual.method, SignMethod::ExactInteger);
        }
    }

    #[test]
    fn orientation_extreme_exponents() {
        let tiny = f64::from_bits(1);
        for size in [tiny, 1e-150, 1., 1e150, f64::MAX] {
            let a = [0., 0.];
            let b = [size, 0.];
            let c = [0., size];
            assert_eq!(orient2d(a, b, c).unwrap().sign, Ordering::Greater);
            assert_eq!(orient2d(a, c, b).unwrap().sign, Ordering::Less);
            assert_eq!(orient2d(a, b, b).unwrap().sign, Ordering::Equal);
        }
        assert_eq!(
            orient2d([-f64::MAX, 0.], [f64::MAX, 0.], [0., 1.])
                .unwrap()
                .sign,
            Ordering::Greater
        );
        assert!(orient2d([f64::NAN, 0.], [0., 0.], [1., 1.]).is_none());
    }

    #[test]
    fn near_collinear_cancellation() {
        let n = 134_217_728.;
        let a = [0., 0.];
        let b = [n, n - 1.];
        let c = [n + 1., n];
        assert_eq!(b[0] * c[1] - b[1] * c[0], 0.);
        assert_eq!(
            orient2d(a, b, c),
            Some(CertifiedSign {
                sign: Ordering::Greater,
                method: SignMethod::ExactInteger,
            })
        );
        assert_eq!(
            orient2d([0., 0.], [1., 0.], [0., 1.]).unwrap().method,
            SignMethod::IntervalFilter
        );
    }

    #[test]
    fn interval_contains_underflow_and_rejects_overflow() {
        let t = Interval::new(f64::from_bits(1), f64::from_bits(1)).unwrap();
        let (lo, hi) = t.checked_mul(t).unwrap().bounds();
        assert!(lo < 0. && hi > 0.);
        let m = Interval::new(f64::MAX, f64::MAX).unwrap();
        assert!(m.checked_add(m).is_none());
        assert!(Interval::new(2., 1.).is_none());
    }

    #[test]
    fn incircle_exact_cocircular_and_extreme_scales() {
        for size in [f64::from_bits(1), 1e-150, 1., 1e150, f64::MAX] {
            let a = [0., 0.];
            let b = [size, 0.];
            let c = [0., size];
            let p = [size, size];
            assert_eq!(incircle2d(a, b, c, p).unwrap().sign, Ordering::Equal);
            assert_eq!(incircle2d(a, c, b, p).unwrap().sign, Ordering::Equal);
        }
        let a = [0., 0.];
        let b = [1., 0.];
        let c = [1., 1.];
        let inside = [0., 1_f64.next_down()];
        let outside = [0., 1_f64.next_up()];
        assert_eq!(incircle2d(a, b, c, inside).unwrap().sign, Ordering::Greater);
        assert_eq!(incircle2d(a, b, c, outside).unwrap().sign, Ordering::Less);
        assert_eq!(incircle2d(a, c, b, inside).unwrap().sign, Ordering::Less);
        assert_eq!(
            incircle2d(a, b, c, [0.5, 0.5]).unwrap().sign,
            Ordering::Greater
        );
        assert!(incircle2d(a, b, c, [f64::NAN, 0.]).is_none());
        let m = f64::MAX;
        assert_eq!(
            incircle2d([0., 0.], [m, 0.], [0., m], [m / 2., m / 2.])
                .unwrap()
                .sign,
            Ordering::Greater
        );
    }

    #[test]
    fn fast_filters_defer_uncertain_and_extreme_inputs() {
        assert_eq!(
            orient_fast([0., 0.], [2., 0.], [0., 3.]),
            Some(Ordering::Greater)
        );
        assert_eq!(
            orient3_fast([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
            Some(Ordering::Greater)
        );
        let n = 134_217_728.;
        assert_eq!(orient_fast([0.; 2], [n, n - 1.], [n + 1., n]), None);
        assert_eq!(
            orient3_fast([0.; 3], [1., 0., 1.], [0., 1., 1.], [1., 1., 2.]),
            None
        );
        for s in [f64::from_bits(1), 1e-150, 1e150, f64::MAX] {
            assert_eq!(orient_fast([0.; 2], [s, 0.], [0., s]), None);
            assert_eq!(
                orient3_fast([0.; 3], [s, 0., 0.], [0., s, 0.], [0., 0., s]),
                None
            );
        }
        assert_eq!(
            segment_contact([0.; 2], [1., 0.], [2., 0.], [f64::NAN, 0.]),
            None
        );
    }

    #[test]
    fn segment_classification() {
        use SegmentContact::*;
        assert_eq!(
            segment_contact([0., 0.], [2., 2.], [0., 2.], [2., 0.]),
            Some(ProperCrossing)
        );
        assert_eq!(
            segment_contact([0., 0.], [2., 0.], [1., 0.], [3., 0.]),
            Some(CollinearOverlap)
        );
        assert_eq!(
            segment_contact([0., 0.], [2., 0.], [2., 0.], [3., 0.]),
            Some(PointContact)
        );
        assert_eq!(
            segment_contact([0., 0.], [0., 0.], [1., 0.], [1., 0.]),
            Some(Disjoint)
        );
        assert_eq!(
            segment_contact([0., 0.], [2., 0.], [1., 0.], [1., 0.]),
            Some(PointContact)
        );
    }
}
