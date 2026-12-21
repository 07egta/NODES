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
    /// Exact sum of error-free products (floating-point expansion).
    ExactExpansion,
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

/// Unit roundoff of binary64, 2^-53.
const ROUNDOFF: f64 = f64::EPSILON / 2.;

/// Shewchuk's (1997) stage A for orient2d. With the determinant evaluated as
/// two products of rounded differences and one subtraction, the computed sign
/// is correct when it exceeds `(3 + 16u)u * (|left| + |right|)`, provided no
/// operation overflows or underflows; [`bounded_difference`] guarantees that.
/// The strict test leaves exact zeros to the later stages.
fn orient_fast(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<Ordering> {
    const BOUND: f64 = (3. + 16. * ROUNDOFF) * ROUNDOFF;
    let x = bounded_difference(b[0], a[0])?;
    let y = bounded_difference(b[1], a[1])?;
    let u = bounded_difference(c[0], a[0])?;
    let v = bounded_difference(c[1], a[1])?;
    let (left, right) = (x * v, y * u);
    beyond(left - right, BOUND * (left.abs() + right.abs()))
}

/// The sign of `det` when its magnitude exceeds the error bound.
fn beyond(det: f64, bound: f64) -> Option<Ordering> {
    if det > bound {
        Some(Ordering::Greater)
    } else if -det > bound {
        Some(Ordering::Less)
    } else {
        None
    }
}

/// Stage A for incircle2d: `(10 + 96u)u * permanent` (Shewchuk 1997). Nonzero
/// differences are limited to `[2^-200, 2^200]`, so every product of two is
/// normal, a rounded 2x2 minor is zero or at least 2^-452, and every product
/// of a lift and a minor is zero or normal and finite.
fn incircle_fast(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> Option<Ordering> {
    const BOUND: f64 = (10. + 96. * ROUNDOFF) * ROUNDOFF;
    let difference = |q: [f64; 2], i: usize| {
        let d = q[i] - p[i];
        (d == 0. || (EXPANSION_LO..=EXPANSION_HI).contains(&d.abs())).then_some(d)
    };
    let (adx, ady) = (difference(a, 0)?, difference(a, 1)?);
    let (bdx, bdy) = (difference(b, 0)?, difference(b, 1)?);
    let (cdx, cdy) = (difference(c, 0)?, difference(c, 1)?);
    let (bc, cb) = (bdx * cdy, cdx * bdy);
    let (ca, ac) = (cdx * ady, adx * cdy);
    let (ab, ba) = (adx * bdy, bdx * ady);
    let alift = adx * adx + ady * ady;
    let blift = bdx * bdx + bdy * bdy;
    let clift = cdx * cdx + cdy * cdy;
    let det = alift * (bc - cb) + blift * (ca - ac) + clift * (ab - ba);
    let permanent = (bc.abs() + cb.abs()) * alift
        + (ca.abs() + ac.abs()) * blift
        + (ab.abs() + ba.abs()) * clift;
    beyond(det, BOUND * permanent)
}

/// Magnitudes for which the product of two coordinates and its rounding error
/// are both representable: the error is a multiple of at least 2^-1004.
const PRODUCT_LO: f64 = f64::from_bits((1023 - 450) << 52);
const PRODUCT_HI: f64 = f64::from_bits((1023 + 450) << 52);

/// Exact sign of orient2d from the six coordinate products, with no rounded
/// difference. `None` when a nonzero coordinate leaves `[2^-450, 2^450]`,
/// where the error-free transforms no longer hold.
fn orient2d_expansion(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<Ordering> {
    if [a, b, c]
        .iter()
        .flatten()
        .any(|x| *x != 0. && !(PRODUCT_LO..=PRODUCT_HI).contains(&x.abs()))
    {
        return None;
    }
    let mut expansion = [0.; 12];
    let mut len = 0;
    for (p, q) in [(a, b), (b, c), (c, a)] {
        for (x, y) in [(p[0], q[1]), (-p[1], q[0])] {
            let (product, error) = two_product(x, y);
            grow_expansion(&mut expansion, &mut len, error);
            grow_expansion(&mut expansion, &mut len, product);
        }
    }
    expansion_sign(&expansion[..len])
}

/// Grow-Expansion with zero elimination: the first `len` words stay
/// nonoverlapping and increasing in magnitude, and their sum stays exact.
/// The caller provides one word per term added.
fn grow_expansion<const N: usize>(expansion: &mut [f64; N], len: &mut usize, term: f64) {
    if term == 0. {
        return;
    }
    let mut q = term;
    let mut kept = 0;
    for k in 0..*len {
        let (sum, tail) = two_sum(q, expansion[k]);
        q = sum;
        if tail != 0. {
            expansion[kept] = tail;
            kept += 1;
        }
    }
    if q != 0. {
        expansion[kept] = q;
        kept += 1;
    }
    *len = kept;
}

/// The largest word of an expansion carries its sign.
fn expansion_sign(expansion: &[f64]) -> Option<Ordering> {
    match expansion.last() {
        None => Some(Ordering::Equal),
        Some(top) => top.partial_cmp(&0.),
    }
}

/// Did the stored result u preserve the exact affine value a + t(b - a)?
/// In a translated narrow chart, adjacent represented t values may map to
/// the same u. Exact certification at that u does not certify both values.
pub(crate) fn represented_affine_is_exact(a: f64, b: f64, t: f64, u: f64) -> bool {
    if ![a, b, t, u].iter().all(|v| v.is_finite()) {
        return false;
    }
    if t == 0. {
        return u == a;
    }
    if t == 1. {
        return u == b;
    }
    let mut pos = [0; LIMBS];
    let mut neg = [0; LIMBS];
    add_product(&mut pos, &mut neg, u, 1., false);
    add_product(&mut pos, &mut neg, a, 1., true);
    add_product(&mut pos, &mut neg, b, t, true);
    add_product(&mut pos, &mut neg, a, t, false);
    pos == neg
}

/// Directed chord between two positive-weight homogeneous points. Compute
/// spatial numerators exactly, then scale their leading bits by a shared
/// power of two before direction normalization. No absolute speed epsilon.
pub(crate) fn projective_chord_direction(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 3]> {
    if !(a[3] > 0. && b[3] > 0.) || a.iter().chain(&b).any(|x| !x.is_finite()) {
        return None;
    }
    let differences: [(Magnitude, bool); 3] = std::array::from_fn(|i| {
        let mut pos = [0; LIMBS];
        let mut neg = [0; LIMBS];
        add_product(&mut pos, &mut neg, b[i], a[3], false);
        add_product(&mut pos, &mut neg, a[i], b[3], true);
        let negative = pos.iter().rev().cmp(neg.iter().rev()) == Ordering::Less;
        let (mut result, small) = if negative { (neg, pos) } else { (pos, neg) };
        let mut borrow = false;
        for (word, rhs) in result.iter_mut().zip(small) {
            let (value, first) = word.overflowing_sub(rhs);
            let (value, second) = value.overflowing_sub(borrow as u64);
            *word = value;
            borrow = first || second;
        }
        debug_assert!(!borrow);
        (result, negative)
    });
    let highest = differences.each_ref().map(|(words, _)| {
        let i = words.iter().rposition(|&word| word != 0)?;
        Some(i * 64 + 63 - words[i].leading_zeros() as usize)
    });
    let common = highest.iter().flatten().copied().max()?;
    Some(std::array::from_fn(|axis| {
        let Some(top) = highest[axis] else {
            return 0.;
        };
        let shift = top.saturating_sub(52);
        let index = shift / 64;
        let offset = shift % 64;
        let (words, negative) = &differences[axis];
        let mut leading = words[index] >> offset;
        if offset != 0
            && let Some(&next) = words.get(index + 1)
        {
            leading |= next << (64 - offset);
        }
        leading <<= 52_usize.saturating_sub(top);
        let relative = (common - top) as i32;
        if relative > 1074 {
            return 0.; // below one subnormal at the common direction scale
        }
        let mantissa = leading as f64 / ((1_u64 << 52) as f64);
        let scale = if relative <= 1022 {
            f64::from_bits(((1023 - relative) as u64) << 52)
        } else {
            f64::from_bits(1_u64 << (1074 - relative))
        };
        if *negative {
            -mantissa * scale
        } else {
            mantissa * scale
        }
    }))
}

// Finite binary64 inputs are integers in units of the least subnormal.
// Five factors occupy at most 10490 bits; the sum adds at most 7 bits.
const QUADRATIC_TANGENT_LIMBS: usize = 165;
type TangentMagnitude = [u64; QUADRATIC_TANGENT_LIMBS];

fn add_tangent_product<const N: usize, const K: usize>(
    pos: &mut [u64; N],
    neg: &mut [u64; N],
    factors: [f64; K],
    negative: bool,
) {
    let mut negative = negative;
    let mut product = [0_u64; K];
    product[0] = 1;
    let mut shift = 0;
    for factor in factors {
        let (mantissa, exponent, sign) = parts(factor);
        if mantissa == 0 {
            return;
        }
        shift += exponent;
        negative ^= sign;
        let mut carry = 0_u128;
        for word in &mut product {
            let x = *word as u128 * mantissa as u128 + carry;
            *word = x as u64;
            carry = x >> 64;
        }
        debug_assert_eq!(carry, 0);
    }
    let words = if negative { neg } else { pos };
    for (i, word) in product.into_iter().enumerate() {
        add_word(words, word, shift + 64 * i);
    }
}

fn add_tangent_group(
    pos: &mut TangentMagnitude,
    neg: &mut TangentMagnitude,
    poles: [[f64; 2]; 2],
    differences: [[f64; 2]; 3],
) {
    let [[xi, wi], [xj, wj]] = poles;
    for m in 0_usize..8 {
        let [a, b, c] = std::array::from_fn(|j| differences[j][(m >> j) & 1]);
        let negative = m.count_ones() % 2 == 1;
        add_tangent_product(pos, neg, [xj, wi, a, b, c], negative);
        add_tangent_product(pos, neg, [xi, wj, a, b, c], !negative);
    }
}

/// Exact sign of X'W-XW' on a nonempty degree-two native knot interval.
/// Work on represented inputs without forming rounded knot differences.
pub(crate) fn quadratic_projective_tangent_sign(
    poles: [[f64; 2]; 3],
    knots: [f64; 4],
    u: f64,
) -> Option<Ordering> {
    let [lambda, a, b, mu] = knots;
    if poles
        .iter()
        .any(|h| !h[0].is_finite() || !h[1].is_finite() || h[1] <= 0.)
        || knots.iter().any(|x| !x.is_finite())
        || !(lambda <= a && a < b && b <= mu && a <= u && u <= b)
    {
        return None;
    }
    let d = |i: usize, j: usize| orient2d([0.; 2], poles[i], poles[j]).map(|s| s.sign.reverse());
    if u == a {
        return d(0, 1);
    }
    if u == b {
        return d(1, 2);
    }
    let dd = [d(0, 1)?, d(0, 2)?, d(1, 2)?];
    // The three coefficients of the determinants are positive in the
    // interior, including when a neighboring knot equals the span boundary.
    if let Some(sign) = dd.iter().copied().find(|s| *s != Ordering::Equal) {
        if dd.iter().all(|s| *s == sign || *s == Ordering::Equal) {
            return Some(sign);
        }
    } else {
        return Some(Ordering::Equal);
    }
    let l = [u, a];
    let r = [b, u];
    let mut pos = [0; QUADRATIC_TANGENT_LIMBS];
    let mut neg = [0; QUADRATIC_TANGENT_LIMBS];
    // D01[(mu-a)R² + (mu-b)LR] + D02(b-a)LR
    // + D12[(a-lambda)LR + (b-lambda)L²]. The omitted denominator is positive.
    for (i, j, reference, factor, x, y) in [
        (0, 1, 0, [mu, a], r, r),
        (0, 1, 0, [mu, b], l, r),
        (0, 2, 1, [b, a], l, r),
        (1, 2, 2, [a, lambda], l, r),
        (1, 2, 2, [b, lambda], l, l),
    ] {
        // Zero coefficients are proved by the already certified minor
        // sign or exact equality of the two represented knot values.
        if dd[reference] != Ordering::Equal && factor[0] != factor[1] {
            add_tangent_group(&mut pos, &mut neg, [poles[i], poles[j]], [factor, x, y]);
        }
    }
    Some(pos.iter().rev().cmp(neg.iter().rev()))
}

// Six represented inputs need at most 12588 bits. After reducing by the
// common positive factor three, at most 320 products enter the sum,
// requiring at most nine carry bits; 197 limbs cover 12608 bits.
const CUBIC_TANGENT_LIMBS: usize = 197;
const CUBIC_PAIRS: [(usize, usize, usize, usize); 6] = [
    (0, 1, 0, 1),
    (0, 2, 1, 2),
    (0, 3, 2, 1),
    (1, 2, 2, 3),
    (1, 3, 3, 2),
    (2, 3, 4, 1),
];

fn cubic_tangent_interval(poles: [[f64; 2]; 4], a: f64, b: f64, u: f64) -> Option<Ordering> {
    let l = Interval::point(u)?.checked_sub(Interval::point(a)?)?;
    let r = Interval::point(b)?.checked_sub(Interval::point(u)?)?;
    let mut sum = Interval::point(0.)?;
    for (i, j, power, coefficient) in CUBIC_PAIRS {
        let [xi, wi] = poles[i];
        let [xj, wj] = poles[j];
        let mut term = Interval::point(xj)?
            .checked_mul(Interval::point(wi)?)?
            .checked_sub(Interval::point(xi)?.checked_mul(Interval::point(wj)?)?)?;
        term = term.checked_mul(Interval::point(coefficient as f64)?)?;
        for k in 0..4 {
            term = term.checked_mul(if k < power { l } else { r })?;
        }
        sum = sum.checked_add(term)?;
    }
    sum.strict_sign()
}

/// Exact derivative-numerator sign for a selected degree-three Bézier span.
/// The represented native parameter and endpoints are used without taking
/// rounded quotients, powers or knot differences in the exact fallback.
pub(crate) fn cubic_projective_tangent_sign(
    poles: [[f64; 2]; 4],
    a: f64,
    b: f64,
    u: f64,
) -> Option<Ordering> {
    if ![a, b, u].iter().all(|x| x.is_finite())
        || !(a < b && a <= u && u <= b)
        || poles
            .iter()
            .any(|h| !h[0].is_finite() || !h[1].is_finite() || h[1] <= 0.)
    {
        return None;
    }
    let minor =
        |i: usize, j: usize| orient2d([0.; 2], poles[i], poles[j]).map(|s| s.sign.reverse());
    if u == a {
        return minor(0, 1);
    }
    if u == b {
        return minor(2, 3);
    }
    let mut minor_signs = [Ordering::Equal; 6];
    for (index, (i, j, _, _)) in CUBIC_PAIRS.into_iter().enumerate() {
        minor_signs[index] = minor(i, j)?;
    }
    if minor_signs.iter().all(|s| *s == Ordering::Equal) {
        return Some(Ordering::Equal);
    }
    if !minor_signs.contains(&Ordering::Less) {
        return Some(Ordering::Greater);
    }
    if !minor_signs.contains(&Ordering::Greater) {
        return Some(Ordering::Less);
    }
    if let Some(sign) = cubic_tangent_interval(poles, a, b, u) {
        return Some(sign);
    }

    let mut pos = [0; CUBIC_TANGENT_LIMBS];
    let mut neg = [0; CUBIC_TANGENT_LIMBS];
    let l = [u, a];
    let r = [b, u];
    for (index, (i, j, power, coefficient)) in CUBIC_PAIRS.into_iter().enumerate() {
        if minor_signs[index] == Ordering::Equal {
            continue;
        }
        let [xi, wi] = poles[i];
        let [xj, wj] = poles[j];
        for mask in 0_usize..16 {
            let [d0, d1, d2, d3] = std::array::from_fn(|k| {
                let difference = if k < power { l } else { r };
                difference[(mask >> k) & 1]
            });
            let minus = !mask.count_ones().is_multiple_of(2);
            for _ in 0..coefficient {
                add_tangent_product(&mut pos, &mut neg, [xj, wi, d0, d1, d2, d3], minus);
                add_tangent_product(&mut pos, &mut neg, [xi, wj, d0, d1, d2, d3], !minus);
            }
        }
    }
    Some(pos.iter().rev().cmp(neg.iter().rev()))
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
    let filtered = |sign| CertifiedSign {
        sign,
        method: SignMethod::IntervalFilter,
    };
    if let Some(sign) = orient_fast(a, b, c) {
        return Some(filtered(sign));
    }
    // Collinear and nearly collinear inputs skip the interval stage, which
    // cannot certify a zero.
    if let Some(sign) = orient2d_expansion(a, b, c) {
        return Some(CertifiedSign {
            sign,
            method: SignMethod::ExactExpansion,
        });
    }
    if let Some(sign) = orient_filter(a, b, c) {
        return Some(filtered(sign));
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
    if let Some(sign) = incircle_fast(a, b, c, p).or_else(|| incircle_filter(a, b, c, p)) {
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

/// Shewchuk's semi-static stage for det(b-a, c-a, d-a): the plain binary64
/// determinant decides when it exceeds a forward error bound on its permanent.
///
/// Shewchuk (1997) bounds the rounding error of this evaluation order by
/// `(7 + 56 eps) eps * permanent` with `eps = 2^-53`; `8 eps` is used here.
/// That bound assumes no underflow or overflow, so the stage only runs when
/// every nonzero coordinate difference lies in `[2^-300, 2^300]`: then each
/// product of two differences is a normal number, a rounded difference of two
/// such products is zero or at least `2^-652`, every product of three is
/// normal and finite, and sums that land below the normal range are exact.
/// This is the only binary64 stage of `orient3d`; the interval filter follows.
/// It gives the same answer as [`OrientPlane::side`]'s first stage, without
/// keeping the prepared plane.
fn orient3_fast(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Option<Ordering> {
    let (u, v, w) = (
        static_differences(b, a)?,
        static_differences(c, a)?,
        static_differences(d, a)?,
    );
    let (minors, permanents) = static_minors(u, v);
    static_sign(w, minors, permanents)
}

const STATIC_LO: f64 = 4.909_093_465_297_727e-91; // 2^-300
const STATIC_HI: f64 = 2.037_035_976_334_486e90; // 2^300
const STATIC_ERRBOUND: f64 = 8. * f64::EPSILON / 2.; // 8 * 2^-53

/// `p - a`, or `None` when a nonzero component leaves `[2^-300, 2^300]`.
fn static_differences(p: [f64; 3], a: [f64; 3]) -> Option<[f64; 3]> {
    let diff = |i: usize| {
        let d = p[i] - a[i];
        (d == 0. || (STATIC_LO..=STATIC_HI).contains(&d.abs())).then_some(d)
    };
    Some([diff(0)?, diff(1)?, diff(2)?])
}

/// The rounded 2x2 minors of `u x v` and the permanents of their products.
fn static_minors(u: [f64; 3], v: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let products = [
        (u[1] * v[2], u[2] * v[1]),
        (u[2] * v[0], u[0] * v[2]),
        (u[0] * v[1], u[1] * v[0]),
    ];
    (
        products.map(|(p, q)| p - q),
        products.map(|(p, q)| p.abs() + q.abs()),
    )
}

/// The sign of `w . minors` when it exceeds Shewchuk's bound.
fn static_sign(w: [f64; 3], m: [f64; 3], p: [f64; 3]) -> Option<Ordering> {
    let det = w[0] * m[0] + w[1] * m[1] + w[2] * m[2];
    let permanent = w[0].abs() * p[0] + w[1].abs() * p[1] + w[2].abs() * p[2];
    let bound = STATIC_ERRBOUND * permanent;
    if det > bound {
        Some(Ordering::Greater)
    } else if -det > bound {
        Some(Ordering::Less)
    } else {
        None
    }
}

/// The oriented plane of a triangle `abc`, prepared for many [`orient3d`]
/// queries: the 2x2 minors of `b - a` and `c - a` are computed once.
///
/// `det(b-a, c-a, d-a) = (d-a) . ((b-a) x (c-a))` is evaluated in the same
/// order as Shewchuk's orient3d (one row times the rounded minors of the other
/// two), so his forward error bound applies unchanged with the permanent
/// built from the same products.
///
/// When that bound cannot decide, a corner query is exactly zero, and
/// otherwise the exact expansion stage ([`ExactMinors`]) runs before the
/// interval and integer stages of [`orient3d`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrientPlane {
    corners: [[f64; 3]; 3],
    /// The minors and their permanents, when `b - a` and `c - a` are in the
    /// static stage's range.
    minors: Option<([f64; 3], [f64; 3])>,
}

impl OrientPlane {
    /// `None` when a corner is not finite.
    pub(crate) fn new(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<Self> {
        if [a, b, c].iter().flatten().any(|x| !x.is_finite()) {
            return None;
        }
        let minors = static_differences(b, a)
            .zip(static_differences(c, a))
            .map(|(u, v)| static_minors(u, v));
        Some(Self {
            corners: [a, b, c],
            minors,
        })
    }

    /// The static stage of [`orient3_fast`] with the prepared minors.
    fn static_side(&self, d: [f64; 3]) -> Option<Ordering> {
        let (m, p) = self.minors?;
        static_sign(static_differences(d, self.corners[0])?, m, p)
    }

    /// The certified sign of [`orient3d`] for this plane and `d`.
    pub(crate) fn side(&self, d: [f64; 3]) -> Option<Ordering> {
        // The static stage only accepts finite differences from a finite
        // corner, so a decided sign implies a finite `d`.
        if let Some(sign) = self.static_side(d) {
            return Some(sign);
        }
        if !d.iter().all(|x| x.is_finite()) {
            return None;
        }
        let [a, b, c] = self.corners;
        Some(undecided_orient3d(a, b, c, d))
    }
}

/// The stages of [`OrientPlane::side`] after the static bound, for nearly or
/// exactly coplanar finite points; kept out of line so the common path stays
/// small.
#[cold]
#[inline(never)]
fn undecided_orient3d(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Ordering {
    // A corner of the plane: two equal rows make the determinant zero.
    if d == a || d == b || d == c {
        return Ordering::Equal;
    }
    ExactMinors::new(a, b, c)
        .and_then(|m| m.sign(d))
        .unwrap_or_else(|| orient3d_slow(a, b, c, d))
}

/// The certified sign of [`orient3d`] through the stages of
/// [`OrientPlane::side`], for a single query: `None` when a point is not
/// finite.
#[inline]
pub(crate) fn orient3d_side(
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    d: [f64; 3],
) -> Option<Ordering> {
    // A decided static stage implies finite points: every coordinate
    // difference it accepts is finite and nonzero ones are in range, which an
    // infinite or NaN coordinate cannot give.
    if let Some(sign) = orient3_fast(a, b, c, d) {
        return Some(sign);
    }
    if [a, b, c, d].iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    Some(undecided_orient3d(a, b, c, d))
}

/// Lower and upper magnitude of a nonzero coordinate difference accepted by
/// the expansion stage: 2^-200 and 2^200.
const EXPANSION_LO: f64 = f64::from_bits((1023 - 200) << 52);
const EXPANSION_HI: f64 = f64::from_bits((1023 + 200) << 52);

/// `p - a` when the binary64 subtraction is exact and a nonzero result lies in
/// `[2^-200, 2^200]`.
fn exact_difference(p: [f64; 3], a: [f64; 3]) -> Option<[f64; 3]> {
    let diff = |i: usize| {
        let (d, err) = two_sum(p[i], -a[i]);
        (err == 0. && (d == 0. || (EXPANSION_LO..=EXPANSION_HI).contains(&d.abs()))).then_some(d)
    };
    Some([diff(0)?, diff(1)?, diff(2)?])
}

/// Exact error-free expansions of the minors of `u = b - a` and `v = c - a`,
/// for planes whose differences are exact binary64 values (Shewchuk 1997,
/// section 6, without the adaptive tail stages).
///
/// Each minor `u_j v_k - u_k v_j` is kept as four doubles summing to it
/// exactly. A query multiplies them by the exact `d - a` with error-free
/// products and takes the sign of the 24-term sum by Grow-Expansion. In the
/// range `[2^-200, 2^200]` a nonzero difference is a multiple of `2^-252`, so
/// every product and rounding error is a multiple of `2^-756` and below
/// `2^602`: nothing underflows or overflows, and every step is exact.
#[derive(Clone, Copy, Debug)]
struct ExactMinors {
    origin: [f64; 3],
    minors: [[f64; 4]; 3],
}

impl ExactMinors {
    fn new(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<Self> {
        let (u, v) = (exact_difference(b, a)?, exact_difference(c, a)?);
        let minor = |i: usize| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let (p, e) = two_product(u[j], v[k]);
            let (q, f) = two_product(u[k], v[j]);
            [p, e, -q, -f]
        };
        Some(Self {
            origin: a,
            minors: [minor(0), minor(1), minor(2)],
        })
    }

    /// The exact sign of det(b-a, c-a, d-a), or `None` when `d - a` is not
    /// exact or out of range.
    fn sign(&self, d: [f64; 3]) -> Option<Ordering> {
        let w = exact_difference(d, self.origin)?;
        // Nonoverlapping, increasing in magnitude, zeros eliminated.
        let mut expansion = [0.; 24];
        let mut len = 0;
        for (wi, minor) in w.into_iter().zip(self.minors) {
            if wi == 0. {
                continue;
            }
            for m in minor {
                let (p, e) = two_product(m, wi);
                grow_expansion(&mut expansion, &mut len, e);
                grow_expansion(&mut expansion, &mut len, p);
            }
        }
        expansion_sign(&expansion[..len])
    }
}

/// Exact sign of det(b-a, c-a, d-a) by integer accumulation.
fn orient3d_exact(points: [[f64; 3]; 4]) -> Ordering {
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
    pos.iter().rev().cmp(neg.iter().rev())
}

/// Certified sign of det(b-a, c-a, d-a) for finite binary64 points.
/// Positive means d lies on the oriented positive side of triangle abc.
/// Zero is exact coplanarity of represented coordinates, not a distance
/// tolerance. No intersection coordinates are constructed.
///
/// Adaptive in Shewchuk's sense: a binary64 error-bound stage, then an
/// interval stage, then exact integer arithmetic, each only when the previous
/// one cannot certify the sign.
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
    Some(CertifiedSign {
        sign: orient3d_exact(points),
        method: SignMethod::ExactInteger,
    })
}

/// The interval and exact stages of [`orient3d`] for finite points.
fn orient3d_slow(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Ordering {
    orient3_filter(a, b, c, d).unwrap_or_else(|| orient3d_exact([a, b, c, d]))
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

fn fast_two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    (s, b - (s - a))
}

fn two_product(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    (p, a.mul_add(b, -p))
}

fn dd_add(x: (f64, f64), y: (f64, f64)) -> (f64, f64) {
    let (s, e) = two_sum(x.0, y.0);
    fast_two_sum(s, e + (x.1 + y.1))
}

fn dd_scale(x: (f64, f64), d: f64) -> (f64, f64) {
    let (p, e) = two_product(x.0, d);
    fast_two_sum(p, e + x.1 * d)
}

/// det(b-a, c-a, d-a) for one plane `abc` and many points `d`, estimated with
/// error-free products and double-double sums (Dekker/Shewchuk expansions of
/// two components). The coordinate differences are the only rounded inputs, so
/// nearly coplanar points keep about 100 bits of the cancelling sum instead of
/// the 53 of a plain binary64 determinant. Use [`orient3d`] for the sign; this
/// value only places points.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlaneEstimate {
    origin: [f64; 3],
    minors: [(f64, f64); 3],
}

impl PlaneEstimate {
    pub(crate) fn new(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Self {
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let minor = |i: usize| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let (p, q) = (two_product(u[j], v[k]), two_product(u[k], v[j]));
            dd_add(p, (-q.0, -q.1))
        };
        Self {
            origin: a,
            minors: [minor(0), minor(1), minor(2)],
        }
    }

    pub(crate) fn value(&self, d: [f64; 3]) -> f64 {
        let a = self.origin;
        let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
        let m = self.minors;
        let sum = dd_add(
            dd_add(dd_scale(m[0], w[0]), dd_scale(m[1], w[1])),
            dd_scale(m[2], w[2]),
        );
        sum.0 + sum.1
    }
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
    if (0..2).any(|i| a[i].max(b[i]) < c[i].min(d[i]) || c[i].max(d[i]) < a[i].min(b[i])) {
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
    fn affine_guard_does_not_equate_coincident_native_parameters() {
        let a = 2_f64.powi(29);
        let b = f64::from_bits(a.to_bits() + 8);
        let native_midpoint = f64::from_bits(a.to_bits() + 4);
        assert!(represented_affine_is_exact(a, b, 0.5, native_midpoint));
        assert!(!represented_affine_is_exact(
            a,
            b,
            0.5_f64.next_up(),
            native_midpoint
        ));
        assert!(represented_affine_is_exact(b, a, 0.5, native_midpoint));
        assert!(!represented_affine_is_exact(
            b,
            a,
            0.5_f64.next_up(),
            native_midpoint
        ));
        // Even an FMA residual would round this nonzero 2^-1075 to zero.
        assert!(!represented_affine_is_exact(0., 0.5, f64::from_bits(1), 0.));
    }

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

    /// The binary64 error-bound stage never decides a sign the exact path
    /// disagrees with, on points within a few ulps of one plane at 1e-6, 1
    /// and 1e6, translated far from the origin.
    #[test]
    fn orient3d_static_stage_agrees_with_exact_on_nearly_coplanar_points() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let (mut decided, mut left) = (0, 0);
        for scale in [1e-6, 1., 1e6] {
            for _ in 0..4000 {
                let mut unit = || (next() >> 11) as f64 / (1_u64 << 53) as f64 - 0.5;
                let origin = [unit() * 1e3, unit() * 1e3, unit() * 1e3].map(|x| x * scale);
                let (e1, e2) = ([unit(), unit(), unit()], [unit(), unit(), unit()]);
                let on_plane = |s: f64, t: f64| -> [f64; 3] {
                    std::array::from_fn(|i| origin[i] + (s * e1[i] + t * e2[i]) * scale)
                };
                let [a, b, c] = [(0., 0.), (1., 0.2), (0.3, 1.)].map(|(s, t)| on_plane(s, t));
                let mut d = on_plane(unit(), unit());
                let i = (next() % 3) as usize;
                for _ in 0..(next() % 4) {
                    d[i] = if next() % 2 == 0 {
                        d[i].next_up()
                    } else {
                        d[i].next_down()
                    };
                }
                let exact = orient3d_exact([a, b, c, d]);
                let fast = orient3_fast(a, b, c, d);
                assert_eq!(OrientPlane::new(a, b, c).unwrap().static_side(d), fast);
                match fast {
                    Some(sign) => {
                        decided += 1;
                        assert_eq!(sign, exact, "{a:?} {b:?} {c:?} {d:?}");
                    }
                    None => left += 1,
                }
                assert_eq!(orient3d(a, b, c, d).unwrap().sign, exact);
            }
        }
        // Both stages are exercised: these inputs are meant to be hard.
        assert!(decided > 0 && left > 0, "decided {decided}, left {left}");
    }

    /// The stages after the static bound (corner shortcut, exact expansions,
    /// interval and integer fallbacks) against the integer determinant, on
    /// exactly coplanar lattices, corners, points a few ulps off, mixed
    /// magnitudes whose differences round, and the expansion range edges.
    #[test]
    fn prepared_plane_exact_stages_agree_with_integer_orientation() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let (mut expansion, mut refused) = (0, 0);
        let pow2 = |e: i32| f64::from_bits(((1023 + e) as u64) << 52);
        for scale in [
            pow2(-1000),
            pow2(-190),
            pow2(-60),
            1.,
            pow2(60),
            pow2(190),
            pow2(900),
        ] {
            for round in 0..1500 {
                let mut int =
                    |bits: u32| ((next() >> 20) % (1 << bits)) as f64 - (1 << (bits - 1)) as f64;
                let far = if round % 5 == 0 { pow2(70) } else { pow2(30) };
                let origin = [int(20) * far, int(20) * far, int(20) * far];
                let (u, v) = ([int(12), int(12), int(12)], [int(12), int(12), int(12)]);
                let at = |i: f64, j: f64| -> [f64; 3] {
                    std::array::from_fn(|n| (origin[n] + i * u[n] + j * v[n]) * scale)
                };
                let [a, b, c] = [at(0., 0.), at(1., 0.), at(0., 1.)];
                let mut d = match round % 4 {
                    0 => b,
                    1 => at(int(6), int(6)),
                    2 => [a[0], a[1], -a[2]],
                    _ => at(int(4), int(4)).map(|x| x * pow2(-80)),
                };
                for _ in 0..(next() % 3) {
                    let i = (next() % 3) as usize;
                    d[i] = if next() % 2 == 0 {
                        d[i].next_up()
                    } else {
                        d[i].next_down()
                    };
                }
                let exact = orient3d_exact([a, b, c, d]);
                assert_eq!(OrientPlane::new(a, b, c).unwrap().side(d), Some(exact));
                assert_eq!(orient3d_side(a, b, c, d), Some(exact));
                match ExactMinors::new(a, b, c).and_then(|m| m.sign(d)) {
                    Some(sign) => {
                        assert_eq!(sign, exact, "{a:?} {b:?} {c:?} {d:?}");
                        expansion += 1;
                    }
                    None => refused += 1,
                }
            }
        }
        assert!(expansion > 0 && refused > 0, "{expansion} {refused}");
        assert_eq!(
            orient3d_side([0., 0., f64::NAN], [1., 0., 0.], [0., 1., 0.], [0.; 3]),
            None
        );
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
                method: SignMethod::ExactExpansion,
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

    /// Independent oracle: every coordinate used below is an integer multiple
    /// of `unit`, and the determinants of those integers fit in i128.
    fn integers<const N: usize>(p: [[f64; 2]; N]) -> [[i128; 2]; N] {
        p.map(|q| q.map(|x| x as i128))
    }

    fn orient_oracle(p: [[f64; 2]; 3]) -> Ordering {
        let [a, b, c] = integers(p);
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).cmp(&0)
    }

    fn incircle_oracle(p: [[f64; 2]; 4]) -> Ordering {
        let q = integers(p);
        let [a, b, c] = [0, 1, 2].map(|i| [q[i][0] - q[3][0], q[i][1] - q[3][1]]);
        let lift = |v: [i128; 2]| v[0] * v[0] + v[1] * v[1];
        let cross = |u: [i128; 2], v: [i128; 2]| u[0] * v[1] - u[1] * v[0];
        (lift(a) * cross(b, c) + lift(b) * cross(c, a) + lift(c) * cross(a, b)).cmp(&0)
    }

    fn nudge(x: f64, step: u64) -> f64 {
        match step % 3 {
            0 => x.next_down(),
            1 => x,
            _ => x.next_up(),
        }
    }

    const PERMUTATIONS: [([usize; 3], bool); 6] = [
        ([0, 1, 2], false),
        ([1, 2, 0], false),
        ([2, 0, 1], false),
        ([1, 0, 2], true),
        ([0, 2, 1], true),
        ([2, 1, 0], true),
    ];

    #[test]
    fn orient2d_stages_match_integer_oracle_near_collinear_at_all_scales() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut methods = [0_usize; 3];
        let pow2 = |e: i32| f64::from_bits(((1023 + e) as u64) << 52);
        for round in 0..4000 {
            // Near 2^52 one ulp is one integer; near 2^30 the coordinates are
            // small and many triples are exactly collinear.
            let base = if round % 2 == 0 { pow2(52) } else { pow2(30) };
            let (dx, dy) = ((next() % 1000) as f64, (next() % 1000) as f64);
            let mut p: [[f64; 2]; 3] = std::array::from_fn(|_| {
                let t = (next() % 4096) as f64;
                [base + t * dx, base + t * dy]
            });
            if round % 3 != 0 {
                p[2] = p[2].map(|x| nudge(x, next()).round());
            }
            let want = orient_oracle(p);
            for scale in [pow2(-700), pow2(-400), 1., pow2(400), pow2(700)] {
                let q = p.map(|v| v.map(|x| x * scale));
                for (order, odd) in PERMUTATIONS {
                    let got = orient2d(q[order[0]], q[order[1]], q[order[2]]).unwrap();
                    let want = if odd { want.reverse() } else { want };
                    assert_eq!(got.sign, want, "{q:?} {order:?}");
                    methods[got.method as usize] += 1;
                }
            }
        }
        // Filter, expansion and integer stages were all exercised.
        assert!(methods.iter().all(|&n| n > 0), "{methods:?}");
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(orient2d([0.; 2], [1., 0.], [bad, 0.]).is_none());
        }
    }

    #[test]
    fn incircle_filter_matches_integer_oracle_near_cocircular() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        // Lattice points of the circle of radius 5.
        let circle: [[f64; 2]; 12] = [
            [5., 0.],
            [4., 3.],
            [3., 4.],
            [0., 5.],
            [-3., 4.],
            [-4., 3.],
            [-5., 0.],
            [-4., -3.],
            [-3., -4.],
            [0., -5.],
            [3., -4.],
            [4., -3.],
        ];
        let pow2 = |e: i32| f64::from_bits(((1023 + e) as u64) << 52);
        let (mut decided, mut left) = (0, 0);
        for round in 0..4000 {
            let base = if round % 2 == 0 { pow2(52) } else { 0. };
            let size = (1 + next() % (1 << 20)) as f64;
            let mut p: [[f64; 2]; 4] = std::array::from_fn(|_| {
                circle[(next() % 12) as usize].map(|x| base + 16. * pow2(20) + x * size)
            });
            if round % 3 != 0 {
                p[3] = p[3].map(|x| nudge(x, next()).round());
            }
            if round % 7 == 0 {
                p[3] = p[3].map(|x| x + (next() % 1000) as f64);
            }
            let want = incircle_oracle(p);
            // The static stage accepts differences in [2^-200, 2^200] only.
            for scale in [pow2(-500), pow2(-100), 1., pow2(100), pow2(500)] {
                let q = p.map(|v| v.map(|x| x * scale));
                match incircle_fast(q[0], q[1], q[2], q[3]) {
                    Some(sign) => {
                        decided += 1;
                        assert_eq!(sign, want, "{q:?}");
                    }
                    None => left += 1,
                }
                for (order, odd) in PERMUTATIONS {
                    let got = incircle2d(q[order[0]], q[order[1]], q[order[2]], q[3]).unwrap();
                    let want = if odd { want.reverse() } else { want };
                    assert_eq!(got.sign, want, "{q:?} {order:?}");
                }
            }
        }
        assert!(decided > 0 && left > 0, "decided {decided}, left {left}");
    }
}
