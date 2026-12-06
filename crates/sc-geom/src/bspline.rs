//! B-spline machinery shared by NURBS and T-spline surfaces: homogeneous points, the
//! univariate basis (Cox–de Boor on half-open intervals, with derivatives), Boehm knot
//! insertion, knot insertion into a single basis function, Bézier extraction, and a tensor
//! NURBS surface.
//!
//! References: Piegl & Tiller, *The NURBS Book* (2nd ed.) — §2.2 (basis definition, eq. 2.5),
//! §2.3 (derivatives, eq. 2.9), A2.1 (span search), §5.2 (knot insertion, eq. 5.10 / A5.1),
//! §1.4 (de Casteljau); Sederberg, Cardon, Finnigan, North, Zheng, Lyche 2004, "T-spline
//! simplification and local refinement", §3 (knot insertion into one blending function).
//!
//! Input is hostile: every constructor checks finiteness and sizes and returns
//! [`SplineError`] instead of panicking; no function here indexes with an unchecked number.

use std::ops::{Add, AddAssign, Mul, Sub};

use crate::Vec3;

/// Highest polynomial degree accepted in either direction.
pub const MAX_SPLINE_DEGREE: usize = 7;
/// Most knots accepted in one knot vector.
pub const MAX_KNOTS: usize = 1 << 14;
/// Most control points accepted in one tensor surface.
pub const MAX_SURFACE_POINTS: usize = 1 << 20;

/// Why a spline could not be built or used.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SplineError {
    #[error("invalid spline: {0}")]
    Invalid(String),
    #[error("not supported yet: {0}")]
    Unsupported(String),
    #[error("spline too large: {0}")]
    TooLarge(String),
}

pub type SplineResult<T> = Result<T, SplineError>;

pub(crate) fn invalid<T>(msg: impl Into<String>) -> SplineResult<T> {
    Err(SplineError::Invalid(msg.into()))
}

/// A homogeneous control point `(x·w, y·w, z·w, w)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl HPoint {
    pub const ZERO: HPoint = HPoint { x: 0.0, y: 0.0, z: 0.0, w: 0.0 };

    /// The point `p` with weight `w`.
    pub fn weighted(p: Vec3, w: f64) -> HPoint {
        HPoint { x: p.x * w, y: p.y * w, z: p.z * w, w }
    }
    /// The Cartesian point, if the weight is usable.
    pub fn project(self) -> Option<Vec3> {
        // Infinite weights can otherwise turn finite numerators into a plausible zero point.
        if !self.is_finite() || self.w == 0.0 {
            return None;
        }
        let p = Vec3::new(self.x / self.w, self.y / self.w, self.z / self.w);
        p.is_finite().then_some(p)
    }
    /// The weighted coordinates `(x·w, y·w, z·w)`.
    pub fn xyz(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }
}

impl Add for HPoint {
    type Output = HPoint;
    fn add(self, o: HPoint) -> HPoint {
        HPoint { x: self.x + o.x, y: self.y + o.y, z: self.z + o.z, w: self.w + o.w }
    }
}
impl Sub for HPoint {
    type Output = HPoint;
    fn sub(self, o: HPoint) -> HPoint {
        HPoint { x: self.x - o.x, y: self.y - o.y, z: self.z - o.z, w: self.w - o.w }
    }
}
impl Mul<f64> for HPoint {
    type Output = HPoint;
    fn mul(self, k: f64) -> HPoint {
        HPoint { x: self.x * k, y: self.y * k, z: self.z * k, w: self.w * k }
    }
}
impl AddAssign for HPoint {
    fn add_assign(&mut self, o: HPoint) {
        *self = *self + o;
    }
}

/// A parameter direction: along s (u, the first) or along t (v, the second).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    S,
    T,
}

impl Dir {
    /// `s` for [`Dir::S`], `t` for [`Dir::T`].
    pub fn pick<X>(self, s: X, t: X) -> X {
        match self {
            Dir::S => s,
            Dir::T => t,
        }
    }
}

/// Homogeneous control points from finite points and positive weights, one each.
pub fn weighted_points(points: &[Vec3], weights: &[f64]) -> SplineResult<Vec<HPoint>> {
    if points.len() != weights.len() {
        return invalid("one weight per control point");
    }
    if points.iter().any(|p| !p.is_finite()) {
        return invalid("a control point is not finite");
    }
    if weights.iter().any(|w| !(w.is_finite() && *w > 0.0)) {
        return invalid("weights must be positive numbers");
    }
    let weighted: Vec<_> = points.iter().zip(weights).map(|(p, w)| HPoint::weighted(*p, *w)).collect();
    if weighted
        .iter()
        .zip(points)
        .any(|(h, p)| !h.is_finite() || (p.x != 0.0 && h.x == 0.0) || (p.y != 0.0 && h.y == 0.0) || (p.z != 0.0 && h.z == 0.0))
    {
        return invalid("weighted control coordinates overflow or underflow");
    }
    Ok(weighted)
}

/// Which one-sided limit a basis evaluation takes at a knot. Basis functions live on half-open
/// spans `[uᵢ, uᵢ₊₁)` ([`Side::Right`]); at the right end of a domain the left limit on
/// `(uᵢ, uᵢ₊₁]` ([`Side::Left`]) keeps the closing span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
}

/// Check a knot vector: finite, non-decreasing, not too long.
pub fn check_knots(knots: &[f64]) -> SplineResult<()> {
    if knots.len() > MAX_KNOTS {
        return Err(SplineError::TooLarge(format!("{} knots (at most {MAX_KNOTS})", knots.len())));
    }
    if knots.iter().any(|k| !k.is_finite()) {
        return invalid("a knot is not a finite number");
    }
    if knots.windows(2).any(|w| matches!(w, [a, b] if b < a)) {
        return invalid("knots must not decrease");
    }
    if let (Some(first), Some(last)) = (knots.first(), knots.last())
        && !(last - first).is_finite()
    {
        return invalid("knot range exceeds finite arithmetic; reparameterize the spline");
    }
    Ok(())
}

/// One B-spline basis function of degree `p = knots.len() − 2` given by its local knot vector
/// `[ξ₀ … ξₚ₊₁]`, and its derivatives up to order `n`: element `k` is the `k`-th derivative at
/// `u`. Cox–de Boor recursion (NURBS Book eq. 2.5) with the 0/0 = 0 convention, derivatives by
/// eq. 2.9 applied repeatedly (`dᵏNᵢ,ₚ = p·(dᵏ⁻¹Nᵢ,ₚ₋₁/(uᵢ₊ₚ−uᵢ) − dᵏ⁻¹Nᵢ₊₁,ₚ₋₁/(uᵢ₊ₚ₊₁−uᵢ₊₁))`).
/// A knot vector shorter than two knots gives zeros. Requests exceeding MAX_KNOTS output
/// entries return an empty vector; checked spline APIs avoid this legacy allocation entirely.
pub fn local_basis(knots: &[f64], u: f64, side: Side, n: usize) -> Vec<f64> {
    // Keep the legacy Vec result for ordinary derivative orders, but refuse
    // pathological output lengths rather than overflowing n + 1 or allocating
    // unbounded memory. Above the degree, existing entries remain zero.
    let Some(len) = n.checked_add(1).filter(|&len| len <= MAX_KNOTS) else { return Vec::new() };
    let mut out = vec![0.0; len];
    let ders = local_basis_array(knots, u, side, n);
    for (o, d) in out.iter_mut().zip(ders) {
        *o = d;
    }
    out
}

/// [`local_basis`] into a fixed array (no allocation): element `k` is the `k`-th derivative,
/// for `k ≤ min(n, MAX_SPLINE_DEGREE)`, the rest zero.
pub(crate) fn local_basis_array(knots: &[f64], u: f64, side: Side, n: usize) -> [f64; MAX_SPLINE_DEGREE + 1] {
    const W: usize = MAX_SPLINE_DEGREE + 1;
    let mut out = [0.0; W];
    let Some(p) = knots.len().checked_sub(2) else { return out };
    if p > MAX_SPLINE_DEGREE || !u.is_finite() || knots.iter().any(|k| !k.is_finite()) || knots.windows(2).any(|w| w[1] < w[0]) {
        return out;
    }
    let kn = |i: usize| knots.get(i).copied().unwrap_or(0.0);
    let ratio = |num: f64, den: f64| if den > 0.0 { num / den } else { 0.0 };
    // Inactive lower-degree bases contribute exactly zero. Do not form an
    // overflowing ratio and then multiply it by zero on a very short span.
    let contribution = |basis: f64, num: f64, den: f64| if basis == 0.0 { 0.0 } else { ratio(num, den) * basis };
    // table[k][j]: k-th derivative of N_{j,q} for the current degree q (j = 0..=p−q), updated
    // in place: k descending (level k reads level k−1 of the previous degree), j ascending
    // (N_{j,q} reads N_{j+1,q−1}, not yet overwritten). Derivatives above p are zero.
    let levels = n.min(p);
    let mut table = [[0.0f64; W]; W];
    for (j, slot) in table[0].iter_mut().enumerate().take(p + 1) {
        let (a, b) = (kn(j), kn(j + 1));
        let inside = match side {
            Side::Right => a <= u && u < b,
            Side::Left => a < u && u <= b,
        };
        *slot = if inside { 1.0 } else { 0.0 };
    }
    for q in 1..=p {
        for k in (0..=levels.min(q)).rev() {
            for j in 0..=p - q {
                let (d1, d2) = (kn(j + q) - kn(j), kn(j + q + 1) - kn(j + 1));
                let at = |k: usize, j: usize| table.get(k).and_then(|r| r.get(j)).copied().unwrap_or(0.0);
                let v = if k == 0 {
                    contribution(at(0, j), u - kn(j), d1) + contribution(at(0, j + 1), kn(j + q + 1) - u, d2)
                } else {
                    q as f64 * (ratio(at(k - 1, j), d1) - ratio(at(k - 1, j + 1), d2))
                };
                if let Some(slot) = table.get_mut(k).and_then(|r| r.get_mut(j)) {
                    *slot = v;
                }
            }
        }
    }
    for (k, o) in out.iter_mut().enumerate().take(levels + 1) {
        *o = table.get(k).map_or(0.0, |r| r[0]);
    }
    out
}

/// The coefficients `(c₁, c₂)` of knot insertion into one basis function: inserting `k`
/// (with `ξ₀ ≤ k ≤ ξₚ₊₁`) into `N[ξ₀…ξₚ₊₁]` gives `c₁·N[first p+2 merged knots] +
/// c₂·N[last p+2 merged knots]` (Sederberg et al. 2004, §3; the single-function case of the
/// NURBS Book eq. 5.10). `None` when `k` is outside the support or the knots are too few.
pub fn split_basis(knots: &[f64], k: f64) -> Option<(f64, f64)> {
    let p = knots.len().checked_sub(2)?;
    let (x0, x1, xp, xl) = (*knots.first()?, *knots.get(1)?, *knots.get(p)?, *knots.get(p + 1)?);
    if !(k >= x0 && k <= xl) {
        return None;
    }
    let c1 = if k >= xp { 1.0 } else { (k - x0) / (xp - x0) };
    let c2 = if k <= x1 { 1.0 } else { (xl - k) / (xl - x1) };
    Some((c1, c2))
}

/// The two knot vectors of a split basis function (see [`split_basis`]): `k` merged into
/// `knots` in order, then the first and the last `knots.len()` entries.
pub fn split_knots<T: Copy + PartialOrd>(knots: &[T], k: T) -> [Vec<T>; 2] {
    let at = knots.iter().position(|&x| x > k).unwrap_or(knots.len());
    let mut merged = knots.to_vec();
    merged.insert(at, k);
    let n = knots.len();
    [merged.get(..n).map(<[T]>::to_vec).unwrap_or_default(), merged.get(1..).map(<[T]>::to_vec).unwrap_or_default()]
}

/// The Bernstein coefficients of one basis function `N[knots]` on `[a, b]`: `N(u) =
/// Σ cᵢ Bᵢ,ₚ((u−a)/(b−a))` there. `[a, b]` must not contain a knot in its interior (the
/// function is one polynomial on it). Found by inserting `a` and `b` into the function until
/// every surviving piece is a Bernstein polynomial `N[a…a, b…b]` (Sederberg et al. 2004, §3;
/// NURBS Book §5.4, decomposition into Bézier segments).
pub fn basis_bezier(knots: &[f64], a: f64, b: f64) -> SplineResult<Vec<f64>> {
    let Some(p) = knots.len().checked_sub(2) else { return invalid("a basis function needs at least two knots") };
    if p > MAX_SPLINE_DEGREE {
        return Err(SplineError::Unsupported(format!("degree {p} (at most {MAX_SPLINE_DEGREE})")));
    }
    check_knots(knots)?;
    if !(a.is_finite() && b.is_finite() && a < b) {
        return invalid("a Bézier interval must be finite and non-empty");
    }
    if knots.iter().any(|&x| x > a && x < b) {
        return invalid("a knot lies inside the Bézier interval");
    }
    let mut out = vec![0.0; p + 1];
    let mut work = vec![(knots.to_vec(), 1.0)];
    let mut steps = 0usize;
    while let Some((kn, c)) = work.pop() {
        steps += 1;
        if steps > 1 << 12 {
            return Err(SplineError::TooLarge("Bézier extraction did not converge".into()));
        }
        let (Some(&lo), Some(&hi)) = (kn.first(), kn.last()) else { continue };
        if hi <= a || lo >= b || c == 0.0 {
            continue;
        }
        let insert = if kn.iter().any(|&x| x < a) {
            Some(a)
        } else if kn.iter().any(|&x| x > b) {
            Some(b)
        } else {
            None
        };
        match insert {
            Some(k) => {
                let (c1, c2) = split_basis(&kn, k).ok_or_else(|| SplineError::Invalid("knot insertion outside the support".into()))?;
                let [first, second] = split_knots(&kn, k);
                work.push((first, c * c1));
                work.push((second, c * c2));
            }
            None => {
                // Knots a×(p+1−i), b×(i+1): the Bernstein polynomial Bᵢ,ₚ.
                let nb = kn.iter().filter(|&&x| x == b).count();
                if let Some(slot) = nb.checked_sub(1).and_then(|i| out.get_mut(i)) {
                    *slot += c;
                }
            }
        }
    }
    Ok(out)
}

/// The span index `k` with `knots[k] ≤ u < knots[k+1]` among the valid spans `p ≤ k < n`
/// (`n` control points), the last span closed at the domain end (NURBS Book A2.1).
pub fn find_span(knots: &[f64], p: usize, n: usize, u: f64) -> Option<usize> {
    if n <= p || knots.len() != n.checked_add(p)?.checked_add(1)? || !u.is_finite() {
        return None;
    }
    let (lo, hi) = (*knots.get(p)?, *knots.get(n)?);
    if !lo.is_finite() || !hi.is_finite() || lo >= hi || !(hi - lo).is_finite() || u < lo || u > hi {
        return None;
    }
    // The last non-empty span in [p, n−1] that starts at or before u: by bisection (the knots
    // are sorted), and at the domain end the last non-empty span.
    let mut k = if u >= hi {
        n - 1
    } else {
        let below = knots.get(p..n)?.partition_point(|&x| x <= u);
        p + below.checked_sub(1)?
    };
    while k > p && !(knots.get(k)? < knots.get(k + 1)?) {
        k -= 1;
    }
    (knots.get(k)? < knots.get(k + 1)?).then_some(k)
}

/// Insert the knot `u` once into a B-spline with degree `p`, knots and homogeneous control
/// points (Boehm; NURBS Book eq. 5.10 / A5.1). `u` must lie in the domain `[knots[p],
/// knots[n]]`; the curve is unchanged.
pub fn insert_knot(p: usize, knots: &[f64], ctrl: &[HPoint], u: f64) -> SplineResult<(Vec<f64>, Vec<HPoint>)> {
    let n = ctrl.len();
    if n <= p || knots.len() != n + p + 1 {
        return invalid("knot and control point counts do not match the degree");
    }
    if knots.len() >= MAX_KNOTS {
        return Err(SplineError::TooLarge("too many knots".into()));
    }
    check_knots(knots)?;
    if ctrl.iter().any(|h| !h.is_finite()) {
        return invalid("control points must be finite");
    }
    let k = find_span(knots, p, n, u).ok_or_else(|| SplineError::Invalid(format!("knot {u} is outside the domain")))?;
    let kn = |i: usize| knots.get(i).copied().unwrap_or(0.0);
    let pt = |i: usize| ctrl.get(i).copied().unwrap_or(HPoint::ZERO);
    let mut q = Vec::with_capacity(n + 1);
    for i in 0..=n {
        q.push(if i + p <= k {
            pt(i)
        } else if i > k {
            pt(i - 1)
        } else {
            let (lo, hi) = (kn(i), kn(i + p));
            let den = hi - lo;
            let alpha = if den > 0.0 { (u - lo) / den } else { 1.0 };
            // Compute the smaller coefficient from its own knot distance.
            // 1 - alpha can round to zero even when (hi - u) / den is significant
            // after multiplication by a large homogeneous control coordinate.
            let (beta, alpha) = if alpha <= 0.5 {
                (1.0 - alpha, alpha)
            } else {
                let beta = if den > 0.0 { (hi - u) / den } else { 0.0 };
                (beta, 1.0 - beta)
            };
            convex_hpoint(pt(i - 1), pt(i), beta, alpha)
        });
    }
    if q.iter().any(|h| !h.is_finite()) {
        return invalid("knot insertion produced a non-finite control point");
    }
    let mut nk = knots.to_vec();
    nk.insert(k + 1, u);
    Ok((nk, q))
}

// Convex combinations of tiny homogeneous values must not round each
// product to zero before their sum. Scaling both operands by a power of two
// avoids that extra rounding and preserves a constant control coordinate.
pub(crate) fn convex_hpoint(a: HPoint, b: HPoint, wa: f64, wb: f64) -> HPoint {
    const SCALE: f64 = 18014398509481984.0; // 2^54
    let blend = |x: f64, y: f64| {
        if wa == 0.0 {
            return y;
        }
        if wb == 0.0 || x == y {
            return x;
        }
        if x.abs().max(y.abs()) < f64::MIN_POSITIVE * SCALE {
            ((x * SCALE) * wa + (y * SCALE) * wb) / SCALE
        } else {
            x * wa + y * wb
        }
    };
    HPoint { x: blend(a.x, b.x), y: blend(a.y, b.y), z: blend(a.z, b.z), w: blend(a.w, b.w) }
}

/// The binomial coefficient `(n k)` (zero for `k > n`).
pub(crate) fn binomial(n: usize, k: usize) -> f64 {
    if k > n {
        return 0.0;
    }
    (0..k).fold(1.0, |c, m| c * (n - m) as f64 / (m + 1) as f64)
}

/// Bernstein polynomial `Bᵢ,ₚ(x)`.
pub fn bernstein(p: usize, i: usize, x: f64) -> f64 {
    if i > p {
        return 0.0;
    }
    binomial(p, i) * x.powi(i as i32) * (1.0 - x).powi((p - i) as i32)
}

/// One row of a B-spline (degree `p`, knots, homogeneous control points) clamped on its domain
/// `[knots[p], knots[n]]`: each domain end inserted until it repeats `p` times (§5.2), then the
/// basis functions that vanish on the domain dropped (a basis function's last span does not
/// depend on its first knot, so that knot moves to the domain end). The curve on the domain is
/// unchanged.
pub(crate) fn clamp_row(p: usize, knots: &[f64], row: &[HPoint]) -> SplineResult<(Vec<f64>, Vec<HPoint>)> {
    let n = row.len();
    let (Some(&a), Some(&b)) = (knots.get(p), knots.get(n)) else { return invalid("too few knots") };
    let (mut knots, mut row) = (knots.to_vec(), row.to_vec());
    for (at_end, x) in [(false, a), (true, b)] {
        let mult = |k: &[f64]| k.iter().filter(|&&y| y == x).count();
        let mut guard = 0;
        while mult(&knots) < p {
            guard += 1;
            if guard > MAX_SPLINE_DEGREE + 1 {
                return invalid("clamping did not converge");
            }
            (knots, row) = insert_knot(p, &knots, &row, x)?;
        }
        let n = row.len();
        let (first, last) = if at_end {
            // Functions i with i ≥ (first index of x) start at or past the end.
            (0, knots.iter().position(|&y| y == x).unwrap_or(n).min(n))
        } else {
            // Functions i with i + p + 1 ≤ (last index of x) end at or before the start.
            (knots.iter().rposition(|&y| y == x).unwrap_or(p).saturating_sub(p), n)
        };
        if last <= first + p {
            return invalid("too few control points remain after clamping");
        }
        let mut nk: Vec<f64> = knots.get(first..last + p + 1).map(<[f64]>::to_vec).unwrap_or_default();
        if at_end {
            nk.last_mut().into_iter().for_each(|y| *y = x);
        } else {
            nk.first_mut().into_iter().for_each(|y| *y = x);
        }
        row = row.get(first..last).map(<[HPoint]>::to_vec).unwrap_or_default();
        knots = nk;
    }
    Ok((knots, row))
}

/// A Bézier curve's point at `x ∈ [0, 1]` (de Casteljau, NURBS Book §1.4).
pub fn bezier_point(ctrl: &[HPoint], x: f64) -> HPoint {
    subdivide(ctrl, x).0.last().copied().unwrap_or(HPoint::ZERO)
}

/// The control points of the piece of a Bézier curve over `[a, b] ⊂ [0, 1]` (two de Casteljau
/// subdivisions).
pub fn bezier_segment(ctrl: &[HPoint], a: f64, b: f64) -> SplineResult<Vec<HPoint>> {
    if !(a.is_finite() && b.is_finite() && 0.0 <= a && a < b && b <= 1.0) {
        return invalid("a Bézier segment must satisfy 0 ≤ a < b ≤ 1");
    }
    // Left part [0, b], then its right part from a/b.
    if ctrl.iter().any(|h| !h.is_finite()) {
        return invalid("Bezier controls must be finite");
    }
    let left = subdivide(ctrl, b).0;
    let piece = subdivide(&left, a / b).1;
    if piece.iter().any(|h| !h.is_finite()) {
        return invalid("Bezier subdivision produced non-finite controls");
    }
    Ok(piece)
}

/// Split a Bézier curve at `x` (de Casteljau): control points of `[0, x]` and `[x, 1]`.
fn subdivide(ctrl: &[HPoint], x: f64) -> (Vec<HPoint>, Vec<HPoint>) {
    let mut left = Vec::with_capacity(ctrl.len());
    let mut right = Vec::with_capacity(ctrl.len());
    let mut pts = ctrl.to_vec();
    while let (Some(&f), Some(&l)) = (pts.first(), pts.last()) {
        left.push(f);
        right.push(l);
        pts = pts
            .windows(2)
            .map(|w| {
                if let [a, b] = w {
                    if (0.0..=1.0).contains(&x) { convex_hpoint(*a, *b, 1.0 - x, x) } else { *a * (1.0 - x) + *b * x }
                } else {
                    HPoint::ZERO
                }
            })
            .collect();
    }
    right.reverse();
    (left, right)
}

/// A rational tensor Bézier patch over the parameter rectangle `s × t`: control point `(i, j)`
/// (i along s, j along t) at `ctrl[j·(degree[0]+1) + i]`.
#[derive(Clone, Debug, PartialEq)]
pub struct BezierPatch {
    pub s: [f64; 2],
    pub t: [f64; 2],
    pub degree: [usize; 2],
    pub ctrl: Vec<HPoint>,
}

impl BezierPatch {
    /// Control point `(i, j)`, or zero for an invalid index (legacy API).
    pub fn point(&self, i: usize, j: usize) -> HPoint {
        self.try_point(i, j).unwrap_or(HPoint::ZERO)
    }

    /// Checked control point access, including malformed public patch dimensions.
    pub fn try_point(&self, i: usize, j: usize) -> Option<HPoint> {
        if i > self.degree[0] || j > self.degree[1] {
            return None;
        }
        let width = self.degree[0].checked_add(1)?;
        let index = j.checked_mul(width)?.checked_add(i)?;
        self.ctrl.get(index).copied()
    }
    /// Homogeneous point at global parameters `(s, t)`.
    pub fn eval_h(&self, s: f64, t: f64) -> HPoint {
        let x = (s - self.s[0]) / (self.s[1] - self.s[0]);
        let y = (t - self.t[0]) / (self.t[1] - self.t[0]);
        let mut acc = HPoint::ZERO;
        for j in 0..=self.degree[1] {
            let bj = bernstein(self.degree[1], j, y);
            for i in 0..=self.degree[0] {
                acc += self.point(i, j) * (bernstein(self.degree[0], i, x) * bj);
            }
        }
        acc
    }
    /// Point at global parameters `(s, t)`.
    pub fn eval(&self, s: f64, t: f64) -> Option<Vec3> {
        self.eval_h(s, t).project()
    }
    /// The control points of one side as a Bézier curve: `0` t = t₀ (s rising), `1` s = s₁
    /// (t rising), `2` t = t₁ (s rising), `3` s = s₀ (t rising).
    pub fn side(&self, side: usize) -> Vec<HPoint> {
        let [ps, pt] = self.degree;
        match side {
            0 => (0..=ps).map(|i| self.point(i, 0)).collect(),
            1 => (0..=pt).map(|j| self.point(ps, j)).collect(),
            2 => (0..=ps).map(|i| self.point(i, pt)).collect(),
            _ => (0..=pt).map(|j| self.point(0, j)).collect(),
        }
    }
}

/// Maximum total derivative order of the rational curve/surface jet.
pub const MAX_RATIONAL_DERIVATIVE_ORDER: usize = 3;
const JET_WIDTH: usize = MAX_RATIONAL_DERIVATIVE_ORDER + 1;

// Represent nonzero finite terms with a normalized binary significand and an
// unrestricted (within i32) exponent. A product of two basis values and a
// homogeneous coordinate can be smaller than the least subnormal f64 while
// its quotient by the weighted denominator is still perfectly representable.
#[derive(Clone, Copy)]
struct Scaled {
    mantissa: f64,
    exponent: i32,
}

impl Scaled {
    fn new(x: f64) -> Option<Self> {
        if x == 0.0 || !x.is_finite() {
            return None;
        }
        let (x, adjustment) = if x.is_subnormal() { (x * 18014398509481984.0, -54) } else { (x, 0) };
        let bits = x.to_bits();
        let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023 + adjustment;
        let mantissa = f64::from_bits((bits & 0x800f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
        Some(Self { mantissa, exponent })
    }

    fn times(self, other: Self) -> Self {
        let mantissa = self.mantissa * other.mantissa;
        let exponent = self.exponent + other.exponent;
        if mantissa.abs() >= 2.0 { Self { mantissa: mantissa * 0.5, exponent: exponent + 1 } } else { Self { mantissa, exponent } }
    }
}

fn scale_pow2(mut x: f64, mut exponent: i32) -> f64 {
    // Construct only normal powers of two, including when the final result is
    // subnormal. The significand stays normalized until the final rounding.
    while exponent > 1023 {
        x *= f64::from_bits(0x7fe0_0000_0000_0000);
        exponent -= 1023;
    }
    while exponent < -1022 {
        x *= f64::MIN_POSITIVE;
        exponent += 1022;
    }
    x * f64::from_bits(((exponent + 1023) as u64) << 52)
}

fn sum_scaled(mut terms: Vec<Scaled>) -> Option<Scaled> {
    // Large terms first, so exact cancellation can release the scale before
    // adding much smaller terms. Neumaier compensation limits ordinary loss
    // in the aligned significands; this is not arbitrary-precision arithmetic.
    terms.sort_unstable_by_key(|term| std::cmp::Reverse(term.exponent));
    let mut scale = terms.first()?.exponent;
    let (mut sum, mut correction) = (0.0_f64, 0.0_f64);
    for term in terms {
        if sum == -correction {
            scale = term.exponent;
            sum = 0.0;
            correction = 0.0;
        }
        let x = scale_pow2(term.mantissa, term.exponent - scale);
        let next = sum + x;
        correction += if sum.abs() >= x.abs() { (sum - next) + x } else { (x - next) + sum };
        sum = next;
    }
    let value = Scaled::new(sum + correction)?;
    Some(Scaled { exponent: value.exponent + scale, ..value })
}

fn scaled_ratio(numerator: Option<Scaled>, denominator: Scaled) -> f64 {
    numerator.map_or(0.0, |n| {
        let Some(q) = Scaled::new(n.mantissa / denominator.mantissa) else { return 0.0 };
        scale_pow2(q.mantissa, q.exponent + n.exponent - denominator.exponent)
    })
}

fn scaled_homogeneous(terms: impl Iterator<Item = (HPoint, f64, f64)>) -> [Option<Scaled>; 4] {
    let mut components: [Vec<Scaled>; 4] = std::array::from_fn(|_| Vec::new());
    for (h, a, b) in terms {
        let (Some(a), Some(b)) = (Scaled::new(a), Scaled::new(b)) else { continue };
        let factor = a.times(b);
        for (component, value) in components.iter_mut().zip([h.x, h.y, h.z, h.w]) {
            if let Some(x) = Scaled::new(value) {
                component.push(x.times(factor));
            }
        }
    }
    components.map(sum_scaled)
}

fn project_scaled(sum: [Option<Scaled>; 4], weight: Scaled) -> SplineResult<Vec3> {
    let p = Vec3::new(scaled_ratio(sum[0], weight), scaled_ratio(sum[1], weight), scaled_ratio(sum[2], weight));
    if !p.is_finite() {
        return invalid("rational spline result is outside the finite coordinate range");
    }
    Ok(p)
}

#[derive(Clone, Copy)]
struct RationalSample {
    point: HPoint,
    u: [f64; JET_WIDTH],
    v: [f64; JET_WIDTH],
}

fn jet_basis(knots: &[f64], p: usize, count: usize, t: f64, order: usize) -> SplineResult<(usize, Vec<[f64; JET_WIDTH]>)> {
    let span = find_span(knots, p, count, t).ok_or_else(|| SplineError::Invalid(format!("{t} is outside the spline domain")))?;
    let side = if t == knots[count] { Side::Left } else { Side::Right };
    let first = span - p;
    let mut values = Vec::with_capacity(p + 1);
    for i in first..=span {
        let ders = local_basis_array(&knots[i..i + p + 2], t, side, order);
        let jet: [f64; JET_WIDTH] = std::array::from_fn(|k| ders[k]);
        if jet.iter().any(|x| !x.is_finite()) {
            return invalid("basis derivative exceeds the finite parameter scale");
        }
        values.push(jet);
    }
    Ok((first, values))
}

fn rational_jet(samples: &[RationalSample], order: usize) -> SplineResult<[[Vec3; JET_WIDTH]; JET_WIDTH]> {
    let mut out = [[Vec3::ZERO; JET_WIDTH]; JET_WIDTH];
    if order == 0 {
        // Keep the existing inexpensive homogeneous sum for ordinary CAD
        // coordinates. Only switch to exponent-aligned accumulation when a
        // product rounds into the subnormal range or overflows.
        let mut acc = HPoint::ZERO;
        let mut normal = true;
        for sample in samples {
            let (a, b) = (sample.u[0], sample.v[0]);
            if a == 0.0 || b == 0.0 {
                continue;
            }
            let h = sample.point;
            let factor = a * b;
            let term = h * factor;
            normal &= factor.is_normal()
                && [h.x, h.y, h.z, h.w].into_iter().zip([term.x, term.y, term.z, term.w]).all(|(x, y)| x == 0.0 || y.is_normal());
            acc += term;
        }
        if normal && acc.w.is_normal()
            && let Some(p) = acc.project()
        {
            out[0][0] = p;
            return Ok(out);
        }
    }
    let sum = scaled_homogeneous(samples.iter().map(|s| (s.point, s.u[0], s.v[0])));
    let weight = sum[3].filter(|w| w.mantissa > 0.0).ok_or_else(|| SplineError::Invalid("the spline's weights vanish there".into()))?;
    let point = project_scaled(sum, weight)?;
    out[0][0] = point;
    if order == 0 {
        return Ok(out);
    }

    // Work in a local Cartesian frame when the shifted homogeneous controls
    // remain representable. This avoids subtracting two large translated
    // coordinates in the quotient rule. Very small weights use the unshifted
    // exponent-aligned path instead of rounding the shifted control to zero.
    let mut shifted = samples.to_vec();
    let mut local = true;
    for sample in &mut shifted {
        let h = sample.point;
        let q = HPoint {
            x: (-point.x).mul_add(h.w, h.x),
            y: (-point.y).mul_add(h.w, h.y),
            z: (-point.z).mul_add(h.w, h.z),
            w: h.w,
        };
        local &= h.w.is_normal() && q.is_finite() && ![h.x, h.y, h.z, q.x, q.y, q.z].into_iter().any(f64::is_subnormal);
        sample.point = q;
    }
    let samples = if local { shifted.as_slice() } else { samples };
    let mut quotient = [[Vec3::ZERO; JET_WIDTH]; JET_WIDTH];
    let mut weights = [[0.0; JET_WIDTH]; JET_WIDTH];
    // Differentiate W*C=A in increasing total order. Both mixed and pure
    // partials use the same Leibniz recurrence, including rational derivatives
    // above the polynomial degree (which need not vanish).
    for total in 0..=order {
        for du in 0..=total {
            let dv = total - du;
            let sum = scaled_homogeneous(samples.iter().map(|s| (s.point, s.u[du], s.v[dv])));
            let w = scaled_ratio(sum[3], weight);
            if !w.is_finite() {
                return invalid("rational spline weight derivative is outside the finite range");
            }
            // The term with (a,b)=(du,dv) uses the current weight derivative
            // times the zeroth Cartesian derivative. Set it before the sum.
            weights[du][dv] = w;
            let mut p = project_scaled(sum, weight)?;
            for a in 0..=du {
                for b in 0..=dv {
                    if a + b != 0 {
                        p -= quotient[du - a][dv - b] * (binomial(du, a) * binomial(dv, b) * weights[a][b]);
                    }
                }
            }
            if !p.is_finite() {
                return invalid("rational spline derivative is outside the finite range");
            }
            quotient[du][dv] = p;
            if total != 0 {
                out[du][dv] = p;
            }
        }
    }
    Ok(out)
}

/// Evaluate a positive-weight rational B-spline curve and its derivatives through order three.
/// The returned element k is the k-th derivative in the original knot parameter; entries above
/// the requested order are zero. At an interior knot use the right limit, at the end the left.
pub fn rational_curve_derivatives(p: usize, knots: &[f64], ctrl: &[HPoint], u: f64, order: usize) -> SplineResult<[Vec3; JET_WIDTH]> {
    if p > MAX_SPLINE_DEGREE || order > MAX_RATIONAL_DERIVATIVE_ORDER {
        return Err(SplineError::Unsupported("rational curve degree or derivative order".into()));
    }
    check_knots(knots)?;
    if ctrl.iter().any(|h| !h.is_finite() || !(h.w > 0.0)) {
        return invalid("control points must be finite with positive weights");
    }
    let (first, basis) = jet_basis(knots, p, ctrl.len(), u, order)?;
    let samples: Vec<_> = basis.into_iter().zip(&ctrl[first..=first + p]).map(|(u, h)| RationalSample { point: *h, u, v: [1.0, 0.0, 0.0, 0.0] }).collect();
    let jet = rational_jet(&samples, order)?;
    Ok(std::array::from_fn(|i| jet[i][0]))
}

/// A rational tensor-product B-spline (NURBS) surface. Control point `(i, j)` (i along u, j
/// along v) is `ctrl[j·count_u + i]`; the domain is `[knots_u[p], knots_u[n]] × …`.
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsSurface {
    degree: [usize; 2],
    knots: [Vec<f64>; 2],
    count: [usize; 2],
    ctrl: Vec<HPoint>,
}

impl NurbsSurface {
    /// A surface from Cartesian points and positive weights (one per point, u fastest).
    pub fn new(degree: [usize; 2], knots: [Vec<f64>; 2], points: &[Vec3], weights: &[f64]) -> SplineResult<NurbsSurface> {
        Self::from_homogeneous(degree, knots, weighted_points(points, weights)?)
    }

    /// A surface from homogeneous control points (u fastest).
    pub fn from_homogeneous(degree: [usize; 2], knots: [Vec<f64>; 2], ctrl: Vec<HPoint>) -> SplineResult<NurbsSurface> {
        let mut count = [0; 2];
        for d in 0..2 {
            let (p, kn) = (degree[d], &knots[d]);
            if p == 0 || p > MAX_SPLINE_DEGREE {
                return Err(SplineError::Unsupported(format!("degree {p} (1 to {MAX_SPLINE_DEGREE})")));
            }
            check_knots(kn)?;
            let n = kn.len().checked_sub(p + 1).filter(|&n| n > p).ok_or_else(|| SplineError::Invalid("too few knots for the degree".into()))?;
            if !(kn.get(p) < kn.get(n)) {
                return invalid("the surface's domain is empty");
            }
            count[d] = n;
        }
        if count[0].checked_mul(count[1]).is_none_or(|c| c > MAX_SURFACE_POINTS) {
            return Err(SplineError::TooLarge(format!("more than {MAX_SURFACE_POINTS} control points")));
        }
        if ctrl.len() != count[0] * count[1] {
            return invalid(format!("{} control points, expected {}", ctrl.len(), count[0] * count[1]));
        }
        if ctrl.iter().any(|h| !h.is_finite() || !(h.w > 0.0)) {
            return invalid("control points must be finite with positive weights");
        }
        Ok(NurbsSurface { degree, knots, count, ctrl })
    }

    pub fn degree(&self) -> [usize; 2] {
        self.degree
    }
    pub fn knots(&self) -> &[Vec<f64>; 2] {
        &self.knots
    }
    /// Control point counts along u and v.
    pub fn count(&self) -> [usize; 2] {
        self.count
    }
    pub fn homogeneous(&self) -> &[HPoint] {
        &self.ctrl
    }
    /// The control net.
    pub fn net(&self) -> crate::Grid<HPoint> {
        crate::Grid::checked(self.count, self.ctrl.clone())
    }
    /// Control point `(i, j)`, or zero for an invalid index (legacy API).
    pub fn point(&self, i: usize, j: usize) -> HPoint {
        self.try_point(i, j).unwrap_or(HPoint::ZERO)
    }

    /// Checked access; invalid coordinates cannot alias another row or overflow.
    pub fn try_point(&self, i: usize, j: usize) -> Option<HPoint> {
        if i >= self.count[0] || j >= self.count[1] {
            return None;
        }
        self.ctrl.get(j.checked_mul(self.count[0])?.checked_add(i)?).copied()
    }

    /// The parameter domain `[[u₀, u₁], [v₀, v₁]]`.
    pub fn domain(&self) -> [[f64; 2]; 2] {
        let d = |k: usize| {
            let (p, n, kn) = (self.degree[k], self.count[k], &self.knots[k]);
            [kn.get(p).copied().unwrap_or(0.0), kn.get(n).copied().unwrap_or(0.0)]
        };
        [d(0), d(1)]
    }

    /// The point at `(u, v)`, which must lie in the domain.
    pub fn eval(&self, u: f64, v: f64) -> SplineResult<Vec3> {
        self.eval_partials(u, v, 0).map(|jet| jet[0][0])
    }

    /// The partial derivatives `jet[du][dv]` for `du + dv <= order` (0 to 3).
    /// Uses the original knot parameters and one-sided limits at repeated knots.
    /// Derivatives outside the requested triangular jet are zero.
    pub fn eval_partials(&self, u: f64, v: f64, order: usize) -> SplineResult<[[Vec3; JET_WIDTH]; JET_WIDTH]> {
        if order > MAX_RATIONAL_DERIVATIVE_ORDER {
            return Err(SplineError::Unsupported("rational surface derivative order".into()));
        }
        let (first_u, bu) = jet_basis(&self.knots[0], self.degree[0], self.count[0], u, order)?;
        let (first_v, bv) = jet_basis(&self.knots[1], self.degree[1], self.count[1], v, order)?;
        let mut samples = Vec::with_capacity(bu.len() * bv.len());
        for (j, v) in bv.into_iter().enumerate() {
            for (i, &u) in bu.iter().enumerate() {
                samples.push(RationalSample { point: self.point(first_u + i, first_v + j), u, v });
            }
        }
        rational_jet(&samples, order)
    }

    /// The same surface with the knot `x` inserted once in direction `dir` ([`Dir::S`] = u).
    pub fn insert_knot(&self, dir: Dir, x: f64) -> SplineResult<NurbsSurface> {
        let d = dir.pick(0, 1);
        let (p, kn) = (self.degree[d], &self.knots[d]);
        let [nu, nv] = self.count;
        let (lines, len) = if d == 0 { (nv, nu) } else { (nu, nv) };
        let at = |line: usize, k: usize| if d == 0 { self.point(k, line) } else { self.point(line, k) };
        let mut new_knots = Vec::new();
        let mut rows: Vec<Vec<HPoint>> = Vec::with_capacity(lines);
        for line in 0..lines {
            let row: Vec<HPoint> = (0..len).map(|k| at(line, k)).collect();
            let (nk, nr) = insert_knot(p, kn, &row, x)?;
            new_knots = nk;
            rows.push(nr);
        }
        let mut knots = self.knots.clone();
        knots[d] = new_knots;
        let new_len = len + 1;
        let mut ctrl = Vec::with_capacity(lines * new_len);
        if d == 0 {
            for row in &rows {
                ctrl.extend_from_slice(row);
            }
        } else {
            for j in 0..new_len {
                for row in &rows {
                    ctrl.push(row.get(j).copied().unwrap_or(HPoint::ZERO));
                }
            }
        }
        NurbsSurface::from_homogeneous(self.degree, knots, ctrl)
    }

    /// The same surface on the same domain with clamped knot vectors (`p+1` equal knots at
    /// each end, so the boundary curves are given by the boundary rows of control points): each
    /// row of control points clamped in turn ([`clamp_row`]).
    pub fn clamped(&self) -> SplineResult<NurbsSurface> {
        let mut s = self.clone();
        for d in 0..2 {
            let p = s.degree[d];
            let [nu, nv] = s.count;
            let (lines, len) = if d == 0 { (nv, nu) } else { (nu, nv) };
            let mut knots = Vec::new();
            let mut rows = Vec::with_capacity(lines);
            for line in 0..lines {
                let row: Vec<HPoint> = (0..len).map(|k| if d == 0 { s.point(k, line) } else { s.point(line, k) }).collect();
                let (k, r) = clamp_row(p, &s.knots[d], &row)?;
                knots = k;
                rows.push(r);
            }
            let new_len = rows.first().map_or(0, Vec::len);
            let mut ctrl = Vec::with_capacity(lines * new_len);
            if d == 0 {
                rows.iter().for_each(|r| ctrl.extend_from_slice(r));
            } else {
                for j in 0..new_len {
                    ctrl.extend(rows.iter().map(|r| r.get(j).copied().unwrap_or(HPoint::ZERO)));
                }
            }
            let mut all = s.knots.clone();
            all[d] = knots;
            s = NurbsSurface::from_homogeneous(s.degree, all, ctrl)?;
        }
        Ok(s)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small deterministic generator for test data.
    pub(crate) struct Lcg(pub(crate) u64);
    impl Lcg {
        pub(crate) fn unit(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    const KNOTS: [f64; 12] = [0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.5, 0.9, 1.0, 1.0, 1.0, 1.0];

    fn samples() -> Vec<f64> {
        (0..=200).map(|k| k as f64 / 200.0).collect()
    }

    #[test]
    fn inactive_subnormal_knot_span_does_not_poison_basis() {
        let knots = [0.0, 1e-310, 1.0, 1.0];
        for i in 1..100 {
            let u = i as f64 / 100.0;
            let d = local_basis(&knots, u, Side::Right, 3);
            let expected = [2.0 * u * (1.0 - u), 2.0 - 4.0 * u, -4.0, 0.0];
            for (got, want) in d.iter().zip(expected) {
                assert!((got - want).abs() < 1e-13, "u={u}: {got} != {want}");
            }
        }
    }

    #[test]
    fn knot_insertion_keeps_small_complement_and_tiny_constant() {
        let ctrl = [HPoint::weighted(Vec3::new(1e300, 0.0, 0.0), 1.0), HPoint::weighted(Vec3::ZERO, 1.0)];
        let (_, inserted) = insert_knot(1, &[-1e300, -1e300, 1.0, 1.0], &ctrl, 0.0).unwrap();
        assert!((inserted[1].project().unwrap().x - 1.0).abs() < 1e-14);

        let tiny = f64::from_bits(1);
        let h = HPoint { x: tiny, y: 0.0, z: 0.0, w: tiny };
        assert_eq!(h.project(), Some(Vec3::new(1.0, 0.0, 0.0)));
        let (_, refined) = insert_knot(1, &[0.0, 0.0, 1.0, 1.0], &[h, h], 0.5).unwrap();
        assert_eq!(refined, vec![h; 3]);
        assert_eq!(bezier_point(&[h, h], 0.5), h);
    }

    // Separable rational bilinear surface:
    // x=2u/(1+u), y=3v/(1+2v), z=x*y. Differentiating these scalar
    // functions analytically supplies an oracle independent of spline evaluation.
    #[test]
    fn rational_curve_and_surface_jets_match_analytic_oracles() {
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let scales = [
            (1.0, 1.0),
            (2.0_f64.powi(400), 2.0_f64.powi(-400)),
            (2.0_f64.powi(-400), 2.0_f64.powi(400)),
            (1.0, f64::MIN_POSITIVE * 0.5),
            (1.0, 2.0_f64.powi(1021)),
        ];
        let mut cases = 0;
        for (length, weight) in scales {
            let pts = [
                Vec3::ZERO,
                Vec3::new(length, 0.0, 0.0),
                Vec3::new(0.0, length, 0.0),
                Vec3::new(length, length, length),
            ];
            let surface = NurbsSurface::new([1, 1], [knots.clone(), knots.clone()], &pts, &[weight, 2.0 * weight, 3.0 * weight, 6.0 * weight]).unwrap();
            let curve = weighted_points(&pts[..2], &[weight, 2.0 * weight]).unwrap();
            for k in 0..2048 {
                let u = k as f64 / 2047.0;
                let v = ((k * 137) % 2048) as f64 / 2047.0;
                let a = 1.0 + u;
                let b = 1.0 + 2.0 * v;
                let x = [2.0 * u / a, 2.0 / a.powi(2), -4.0 / a.powi(3), 12.0 / a.powi(4)];
                let y = [3.0 * v / b, 3.0 / b.powi(2), -12.0 / b.powi(3), 72.0 / b.powi(4)];
                let got = surface.eval_partials(u, v, 3).unwrap();
                let cv = rational_curve_derivatives(1, &knots, &curve, u, 3).unwrap();
                let value = surface.eval(u, v).unwrap();
                let check = |actual: Vec3, expected: Vec3| {
                    assert!(actual.is_finite());
                    for (a, b) in [actual.x / length, actual.y / length, actual.z / length].into_iter().zip([expected.x, expected.y, expected.z]) {
                        assert!((a - b).abs() <= 3e-12 * b.abs().max(1.0), "scale={length:e}, weight={weight:e}, u={u}, v={v}: {a} != {b}");
                    }
                };
                for (du, &dx) in x.iter().enumerate() {
                    check(cv[du], Vec3::new(dx, 0.0, 0.0));
                    for (dv, &dy) in y.iter().enumerate().take(4 - du) {
                        check(got[du][dv], Vec3::new(if dv == 0 { dx } else { 0.0 }, if du == 0 { dy } else { 0.0 }, dx * dy));
                    }
                }
                check(value, Vec3::new(x[0], y[0], x[0] * y[0]));
                cases += 1;
            }
        }
        assert_eq!(cases, 10_240);
    }

    #[test]
    fn subnormal_tensor_products_keep_representable_rational_values() {
        let w = f64::from_bits(1);
        let p = Vec3::new(1.0, 1.0, 1.0);
        let s = NurbsSurface::new([1, 1], [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], &[p; 4], &[w; 4]).unwrap();
        assert_eq!(s.eval(0.5, 0.5).unwrap(), p);
        let jet = s.eval_partials(0.5, 0.5, 3).unwrap();
        for (du, row) in jet.iter().enumerate() {
            for (dv, point) in row.iter().enumerate().take(4 - du) {
                assert_eq!(*point, if du + dv == 0 { p } else { Vec3::ZERO });
            }
        }
        assert!(s.eval_partials(0.5, 0.5, 4).is_err());
        assert!(s.eval_partials(f64::NAN, 0.5, 3).is_err());
    }

    #[test]
    fn mixed_extreme_weights_keep_nonzero_tensor_contributions() {
        let s = NurbsSurface::new(
            [1, 1],
            [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
            &[Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)],
            &[1e-300, 1e-300, 1e-300, 1e100],
        ).unwrap();
        // The (1,1) basis product underflows on its own but contributes
        // half of the total weighted sum, so it must not be discarded.
        let p = s.eval(1e-200, 1e-200).unwrap();
        assert!(p.dist(Vec3::new(0.5, 1.0, 1.5)) < 1e-14);
        let jet = s.eval_partials(1e-200, 1e-200, 1).unwrap();
        assert!((jet[1][0].x / 1e200 - 0.25).abs() < 1e-14);
        assert!((jet[0][1].x / 1e200 - 0.25).abs() < 1e-14);
        // Higher derivatives here exceed f64: report an error, not infinity.
        assert!(s.eval_partials(1e-200, 1e-200, 3).is_err());
    }

    #[test]
    fn rational_quarter_circle_satisfies_differentiated_radius() {
        let ctrl = weighted_points(
            &[Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
            &[1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
        ).unwrap();
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let dot = |a: Vec3, b: Vec3| a.x * b.x + a.y * b.y + a.z * b.z;
        for k in 0..=1024 {
            let [p, d1, d2, d3] = rational_curve_derivatives(2, &knots, &ctrl, k as f64 / 1024.0, 3).unwrap();
            assert!((dot(p, p) - 1.0).abs() < 2e-12);
            assert!(dot(p, d1).abs() < 2e-12);
            assert!((dot(p, d2) + dot(d1, d1)).abs() < 2e-12);
            assert!((dot(p, d3) + 3.0 * dot(d1, d2)).abs() < 2e-12);
        }
    }

    #[test]
    fn public_curve_fields_and_oversized_derivatives_are_checked() {
        let curve = CurveN::<1> { degree: 3, knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], ctrl: vec![[0.0], [0.0], [0.0], [1.0]] };
        for k in 0..=256 {
            let t = k as f64 / 256.0;
            let result = curve.eval_derivatives(t, 3).unwrap();
            for (actual, expected) in result.into_iter().zip([t.powi(3), 3.0 * t * t, 6.0 * t, 6.0]) {
                assert!((actual[0] - expected).abs() < 1e-12);
            }
        }
        let mut malformed = curve.clone();
        malformed.knots[3] = f64::NAN;
        assert!(malformed.eval(0.5).is_none());
        malformed = curve.clone();
        malformed.knots[4] = -1.0;
        assert!(malformed.eval(0.5).is_none());
        assert!(curve.eval_derivatives(0.5, usize::MAX).is_none());
        assert!(local_basis(&[0.0, 1.0], 0.5, Side::Right, usize::MAX).is_empty());
        assert!(bezier_segment(&[HPoint { x: f64::NAN, y: 0.0, z: 0.0, w: 1.0 }], 0.0, 1.0).is_err());
    }

    #[test]
    fn basis_partition_of_unity_non_negative_compact_support() {
        let p = 3;
        let n = KNOTS.len() - p - 1;
        for u in samples() {
            let side = if u >= 1.0 { Side::Left } else { Side::Right };
            let mut sum = 0.0;
            for i in 0..n {
                let local = &KNOTS[i..i + p + 2];
                let b = local_basis(local, u, side, 0)[0];
                assert!(b >= -1e-15, "N{i}({u}) = {b}");
                if u < local[0] || u > local[p + 1] {
                    assert_eq!(b, 0.0, "N{i} is not zero outside its support at {u}");
                }
                sum += b;
            }
            assert!((sum - 1.0).abs() < 1e-14, "Σ N({u}) = {sum}");
        }
    }

    #[test]
    fn basis_derivatives_match_finite_differences() {
        let p = 3;
        let h = 1e-6;
        let mut worst = 0.0f64;
        for i in 0..KNOTS.len() - p - 1 {
            let local = &KNOTS[i..i + p + 2];
            for u in samples() {
                if KNOTS.iter().any(|k| (k - u).abs() < 2.0 * h) {
                    continue;
                }
                let d = local_basis(local, u, Side::Right, 2);
                let f = |x: f64| local_basis(local, x, Side::Right, 0)[0];
                let fd1 = (f(u + h) - f(u - h)) / (2.0 * h);
                let df = |x: f64| local_basis(local, x, Side::Right, 1)[1];
                let fd2 = (df(u + h) - df(u - h)) / (2.0 * h);
                worst = worst.max((d[1] - fd1).abs()).max((d[2] - fd2).abs() / 100.0);
            }
        }
        assert!(worst < 1e-5, "derivative error {worst}");
    }

    #[test]
    fn span_search_finds_the_last_non_empty_span_at_or_before_u() {
        let p = 3;
        let knots = [0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.5, 0.9, 0.9, 0.9, 1.0, 1.0, 1.0, 1.0];
        let n = knots.len() - p - 1;
        for k in 0..=1000 {
            let u = k as f64 / 1000.0;
            // The plain search: the last span [knots[i], knots[i+1]) with knots[i] ≤ u.
            let want = (p..n).filter(|&i| knots[i] <= u && knots[i] < knots[i + 1]).max().unwrap();
            assert_eq!(find_span(&knots, p, n, u), Some(want), "u = {u}");
        }
        assert_eq!(find_span(&knots, p, n, 1.5), None);
        assert_eq!(find_span(&knots, p, n, f64::NAN), None);
    }

    #[test]
    fn single_function_knot_insertion_is_exact() {
        let mut rng = Lcg(7);
        for _ in 0..200 {
            let mut kn: Vec<f64> = (0..5).map(|_| (rng.unit() * 8.0).round() / 8.0).collect();
            kn.sort_by(f64::total_cmp);
            if kn[0] == kn[4] {
                continue;
            }
            let k = kn[0] + (kn[4] - kn[0]) * (rng.unit() * 8.0).round() / 8.0;
            let (c1, c2) = split_basis(&kn, k).unwrap();
            let mut merged = kn.clone();
            let at = merged.iter().position(|&x| x > k).unwrap_or(5);
            merged.insert(at, k);
            for u in samples() {
                let u = kn[0] - 0.1 + u * (kn[4] - kn[0] + 0.2);
                let f = |k: &[f64]| local_basis(k, u, Side::Right, 0)[0];
                let lhs = f(&kn);
                let rhs = c1 * f(&merged[..5]) + c2 * f(&merged[1..]);
                assert!((lhs - rhs).abs() < 1e-14, "{kn:?} insert {k} at {u}: {lhs} vs {rhs}");
            }
        }
    }

    #[test]
    fn basis_bezier_coefficients_reproduce_the_function() {
        let p = 3;
        let spans: Vec<(f64, f64)> = KNOTS.windows(2).filter(|w| w[0] < w[1]).map(|w| (w[0], w[1])).collect();
        for i in 0..KNOTS.len() - p - 1 {
            let local = &KNOTS[i..i + p + 2];
            for &(a, b) in &spans {
                let c = basis_bezier(local, a, b).unwrap();
                for k in 0..=20 {
                    let x = k as f64 / 20.0;
                    let u = a + (b - a) * x;
                    let side = if x >= 1.0 { Side::Left } else { Side::Right };
                    let want = local_basis(local, u, side, 0)[0];
                    let got: f64 = c.iter().enumerate().map(|(j, cj)| cj * bernstein(p, j, x)).sum();
                    assert!((want - got).abs() < 1e-14, "N{i} on [{a}, {b}] at {u}: {want} vs {got}");
                }
            }
        }
        assert!(basis_bezier(&KNOTS[..5], 0.0, 0.5).is_err(), "a knot inside the interval is refused");
        assert!(basis_bezier(&KNOTS[..5], f64::NAN, 0.5).is_err());
    }

    fn curve(p: usize, knots: &[f64], ctrl: &[HPoint], u: f64) -> Vec3 {
        let n = ctrl.len();
        let side = if u >= knots[n] { Side::Left } else { Side::Right };
        let mut acc = HPoint::ZERO;
        for (i, c) in ctrl.iter().enumerate() {
            acc += *c * local_basis(&knots[i..i + p + 2], u, side, 0)[0];
        }
        acc.project().unwrap()
    }

    #[test]
    fn boehm_insertion_keeps_the_curve() {
        let p = 3;
        let mut rng = Lcg(3);
        let ctrl: Vec<HPoint> = (0..8).map(|_| HPoint::weighted(Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 10.0, 0.5 + rng.unit())).collect();
        let (mut kn, mut pts) = (KNOTS.to_vec(), ctrl.clone());
        for u in [0.0, 0.1, 0.3, 0.3, 0.77, 1.0, 1.0] {
            (kn, pts) = insert_knot(p, &kn, &pts, u).unwrap();
        }
        let mut worst = 0.0f64;
        for u in samples() {
            worst = worst.max(curve(p, &KNOTS, &ctrl, u).dist(curve(p, &kn, &pts, u)));
        }
        assert!(worst < 1e-13, "deviation {worst}");
        assert!(insert_knot(p, &KNOTS, &ctrl, 1.5).is_err());
        assert!(insert_knot(p, &KNOTS, &ctrl, f64::NAN).is_err());
    }

    pub(crate) fn random_surface(seed: u64, ku: Vec<f64>, kv: Vec<f64>, degree: [usize; 2]) -> NurbsSurface {
        let mut rng = Lcg(seed);
        let n = (ku.len() - degree[0] - 1) * (kv.len() - degree[1] - 1);
        let pts: Vec<Vec3> = (0..n).map(|_| Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 10.0).collect();
        let w: Vec<f64> = (0..n).map(|_| 0.5 + rng.unit()).collect();
        NurbsSurface::new(degree, [ku, kv], &pts, &w).unwrap()
    }

    fn max_deviation(a: &NurbsSurface, b: &NurbsSurface) -> f64 {
        let [du, dv] = a.domain();
        let mut worst = 0.0f64;
        for i in 0..=30 {
            for j in 0..=30 {
                let u = du[0] + (du[1] - du[0]) * i as f64 / 30.0;
                let v = dv[0] + (dv[1] - dv[0]) * j as f64 / 30.0;
                worst = worst.max(a.eval(u, v).unwrap().dist(b.eval(u, v).unwrap()));
            }
        }
        worst
    }

    #[test]
    fn surface_knot_insertion_and_clamping_keep_the_surface() {
        let uniform: Vec<f64> = (0..10).map(|k| k as f64).collect();
        let s = random_surface(11, uniform.clone(), (0..9).map(|k| k as f64 * 0.5).collect(), [3, 3]);
        let r = s.insert_knot(Dir::S, 4.5).unwrap().insert_knot(Dir::T, 2.25).unwrap();
        assert!(max_deviation(&s, &r) < 1e-12);
        let c = s.clamped().unwrap();
        assert_eq!(c.domain(), s.domain());
        assert_eq!(&c.knots()[0][..4], &[3.0; 4]);
        assert_eq!(&c.knots()[1][c.knots()[1].len() - 4..], &[2.5; 4]);
        let dev = max_deviation(&s, &c);
        assert!(dev < 1e-12, "clamping moved the surface by {dev}");
        // A clamped surface interpolates its corner control points.
        let corner = c.eval(3.0, 1.5).unwrap();
        assert!(corner.dist(c.point(0, 0).project().unwrap()) < 1e-12);
    }

    #[test]
    fn bezier_segments_lie_on_the_curve() {
        let mut rng = Lcg(5);
        let ctrl: Vec<HPoint> = (0..4).map(|_| HPoint::weighted(Vec3::new(rng.unit(), rng.unit(), 0.0), 0.5 + rng.unit())).collect();
        let seg = bezier_segment(&ctrl, 0.2, 0.7).unwrap();
        for k in 0..=10 {
            let x = k as f64 / 10.0;
            let want = bezier_point(&ctrl, 0.2 + 0.5 * x).project().unwrap();
            assert!(bezier_point(&seg, x).project().unwrap().dist(want) < 1e-14);
        }
        assert!(bezier_segment(&ctrl, 0.7, 0.2).is_err());
    }

    #[test]
    fn hostile_spline_input_is_refused() {
        let pts = [Vec3::ZERO; 16];
        let w = [1.0; 16];
        let k = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        assert!(NurbsSurface::new([3, 3], [k.clone(), k.clone()], &pts, &w).is_ok());
        assert!(NurbsSurface::new([3, 3], [vec![0.0, f64::NAN, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], k.clone()], &pts, &w).is_err());
        assert!(NurbsSurface::new([3, 3], [k.clone(), k.clone()], &pts, &[0.0; 16]).is_err());
        assert!(NurbsSurface::new([3, 3], [k.clone(), k.clone()], &pts[..15], &w[..15]).is_err());
        assert!(NurbsSurface::new([0, 3], [k.clone(), k.clone()], &pts, &w).is_err());
        assert!(NurbsSurface::new([9, 3], [k.clone(), k.clone()], &pts, &w).is_err());
        assert!(NurbsSurface::new([3, 3], [vec![1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], k.clone()], &pts, &w).is_err());
        assert!(check_knots(&vec![0.0; MAX_KNOTS + 1]).is_err());
        let s = NurbsSurface::new([3, 3], [k.clone(), k], &pts, &w).unwrap();
        assert!(s.eval(2.0, 0.5).is_err());
        assert!(s.eval(f64::NAN, 0.5).is_err());
        assert_eq!(local_basis(&[], 0.5, Side::Right, 1), vec![0.0, 0.0]);
    }
}

/// A non-rational B-spline curve whose control points have `N` coordinates: a point in space
/// together with other values that vary along it (an intersection curve with its parameters on
/// both surfaces).
#[derive(Clone, Debug, PartialEq)]
pub struct CurveN<const N: usize> {
    pub degree: usize,
    pub knots: Vec<f64>,
    pub ctrl: Vec<[f64; N]>,
}

impl<const N: usize> CurveN<N> {
    /// The curve of degree `degree` through `points` at the increasing parameters `params`
    /// (global interpolation, The NURBS Book A9.1: clamped, interior knots by averaging the
    /// parameters).
    pub fn interpolate(params: &[f64], points: &[[f64; N]], degree: usize) -> SplineResult<CurveN<N>> {
        let m = points.len();
        if params.len() != m || degree == 0 || degree > MAX_SPLINE_DEGREE || m <= degree {
            return invalid(format!("{m} points, {} parameters, degree {degree}", params.len()));
        }
        if m > MAX_KNOTS || params.windows(2).any(|w| !(w[1] > w[0])) || params.iter().any(|t| !t.is_finite()) {
            return invalid("the parameters must be finite and increasing");
        }
        let (first, last) = (params[0], params[m - 1]);
        let mut knots = vec![first; degree + 1];
        for j in 1..m - degree {
            knots.push(params[j..j + degree].iter().sum::<f64>() / degree as f64);
        }
        knots.extend(std::iter::repeat_n(last, degree + 1));
        // N · P = Q, dense with partial pivoting (the matrix is banded; m is small here).
        let mut a = vec![vec![0.0f64; m]; m];
        for (row, &t) in a.iter_mut().zip(params) {
            let span = crate::tess::span_of(&knots, degree, m, t);
            let Some(b) = crate::tess::basis_ders(&knots, span, degree, t) else { return invalid("basis") };
            for (x, n) in row.iter_mut().skip(span - degree).zip(&b[0][..=degree]) {
                *x = *n;
            }
        }
        let mut q: Vec<[f64; N]> = points.to_vec();
        for col in 0..m {
            let Some(piv) = (col..m).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs())) else { return invalid("empty") };
            if !(a[piv][col].abs() > 1e-14) {
                return invalid("singular interpolation system");
            }
            a.swap(col, piv);
            q.swap(col, piv);
            let (pr, pq) = (a[col].clone(), q[col]);
            for r in col + 1..m {
                let f = a[r][col] / pr[col];
                if f != 0.0 {
                    for (x, p) in a[r].iter_mut().zip(&pr).skip(col) {
                        *x -= f * p;
                    }
                    for (x, p) in q[r].iter_mut().zip(pq) {
                        *x -= f * p;
                    }
                }
            }
        }
        let mut ctrl = vec![[0.0; N]; m];
        for r in (0..m).rev() {
            let mut v = q[r];
            for (c, x) in ctrl.iter().enumerate().skip(r + 1) {
                for (vi, xi) in v.iter_mut().zip(x) {
                    *vi -= a[r][c] * xi;
                }
            }
            ctrl[r] = v.map(|x| x / a[r][r]);
        }
        if ctrl.iter().flatten().any(|x| !x.is_finite()) {
            return invalid("interpolation did not give finite control points");
        }
        Ok(CurveN { degree, knots, ctrl })
    }

    /// The point and first derivative at `t` (clamped to the curve's range).
    pub fn eval(&self, t: f64) -> Option<([f64; N], [f64; N])> {
        let derivatives = self.eval_derivatives(t, 1)?;
        Some((derivatives[0], derivatives[1]))
    }

    /// Point and derivatives through order three in the original parameter.
    /// Like eval, finite out-of-range parameters are clamped to the domain.
    /// Malformed public curve fields and non-finite results are refused.
    pub fn eval_derivatives(&self, t: f64, order: usize) -> Option<[[f64; N]; JET_WIDTH]> {
        let (p, n) = (self.degree, self.ctrl.len());
        if p > MAX_SPLINE_DEGREE || order > MAX_RATIONAL_DERIVATIVE_ORDER || n <= p || !t.is_finite() || self.knots.len() != n.checked_add(p)?.checked_add(1)? {
            return None;
        }
        check_knots(&self.knots).ok()?;
        let (a, b) = (*self.knots.get(p)?, *self.knots.get(n)?);
        if !(a < b) {
            return None;
        }
        let t = t.clamp(a, b);
        let (first, basis) = jet_basis(&self.knots, p, n, t, order).ok()?;
        let mut result = [[0.0; N]; JET_WIDTH];
        let controls = self.ctrl.get(first..=first + p)?;
        for (c, basis) in controls.iter().zip(basis) {
            if c.iter().any(|x| !x.is_finite()) {
                return None;
            }
            for (row, coefficient) in result.iter_mut().zip(basis).take(order + 1) {
                for (x, value) in row.iter_mut().zip(c) {
                    *x = coefficient.mul_add(*value, *x);
                }
            }
        }
        result.iter().flatten().all(|x| x.is_finite()).then_some(result)
    }
}

#[cfg(test)]
mod curve_n_tests {
    use super::*;

    #[test]
    fn interpolates_its_points_and_their_slope() {
        // A helix with a fourth coordinate rising linearly: the cubic passes through every
        // point and follows the curve between them.
        let at = |t: f64| [t.cos(), t.sin(), 0.3 * t, 2.0 * t];
        let params: Vec<f64> = (0..=24).map(|k| f64::from(k) * 0.25).collect();
        let points: Vec<[f64; 4]> = params.iter().map(|&t| at(t)).collect();
        let Ok(c) = CurveN::interpolate(&params, &points, 3) else { panic!("interpolates") };
        for (t, p) in params.iter().zip(&points) {
            let Some((q, _)) = c.eval(*t) else { panic!("evaluates") };
            assert!(q.iter().zip(p).all(|(a, b)| (a - b).abs() < 1e-9), "{t}");
        }
        let Some((q, d)) = c.eval(2.6) else { panic!("evaluates") };
        let w = at(2.6);
        assert!(q.iter().zip(w).all(|(a, b)| (a - b).abs() < 1e-3), "{q:?} vs {w:?}");
        assert!((d[3] - 2.0).abs() < 1e-6 && (d[2] - 0.3).abs() < 1e-3, "{d:?}");
        assert!(CurveN::interpolate(&[0.0, 0.0, 1.0, 2.0], &points[..4], 3).is_err(), "repeated parameter");
    }
}
