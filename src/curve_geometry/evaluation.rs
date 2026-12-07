//! Native curve-only evaluation. The original homogeneous de Boor arithmetic
//! is retained; the optimization removes repeated span searches and derivative
//! control construction, not numerical checks or rational projection.
use super::{
    H, MAX_DEGREE, NurbsCurve, Point3, R, check_t, checked, deboor_in_span, mix, scale, span, stopped,
    sub, xyz,
};

/// The cursor tries the previous and adjacent spans, then falls back to the
/// original binary search. It never scans an unbounded run of repeated knots.
#[derive(Default)]
struct SpanCursor {
    previous: Option<usize>,
}

impl SpanCursor {
    fn locate(&mut self, curve: &NurbsCurve, t: f64) -> usize {
        let p = curve.degree;
        let n = curve.h.len();
        let k = &curve.knots;
        let contains = |s: usize| {
            t >= k[s] && (t < k[s + 1] || (s == n - 1 && t == k[s + 1]))
        };
        let next = match self.previous {
            Some(s) if contains(s) => s,
            Some(s) if s + 1 < n && contains(s + 1) => s + 1,
            Some(s) if s > p && contains(s - 1) => s - 1,
            _ => span(p, n, k, t),
        };
        self.previous = Some(next);
        next
    }
}

/// The active first/second derivative control polygons depend on the knot span,
/// not the evaluation parameter. Each control is computed once and reused.
struct DerivativeSpan {
    span: usize,
    first: [H; MAX_DEGREE],
    second: [H; MAX_DEGREE - 1],
}

impl DerivativeSpan {
    fn new(curve: &NurbsCurve, s: usize) -> Self {
        let p = curve.degree;
        let k = &curve.knots;
        let first_index = s - p;
        let mut first = [[0.; 4]; MAX_DEGREE];
        let mut second = [[0.; 4]; MAX_DEGREE - 1];
        for (j, control) in first.iter_mut().take(p).enumerate() {
            *control = curve.first_control(first_index + j);
        }
        for (j, control) in second.iter_mut().take(p - 1).enumerate() {
            let i = first_index + j;
            let den = k[i + p + 1] - k[i + 2];
            if den != 0. {
                let a = first[j];
                let b = first[j + 1];
                *control = std::array::from_fn(|axis| {
                    (b[axis] - a[axis]) * ((p - 1) as f64 / den)
                });
            }
        }
        Self {
            span: s,
            first,
            second,
        }
    }

    fn evaluate(&self, curve: &NurbsCurve, t: f64) -> R<[Point3; 3]> {
        let p = curve.degree;
        let k = &curve.knots;
        let s = self.span;
        let first_index = s - p;
        let mut h = [[0.; 4]; MAX_DEGREE + 1];
        h[..=p].copy_from_slice(&curve.h[first_index..=s]);
        let mut dh = self.first;
        let mut ddh = self.second;

        // For a derivative of order m, the reduced degree is p-m and the
        // knot slice begins at m. Its (level, j) interpolation coefficient
        // is exactly the original coefficient at (level+m, j+m).
        // Apply it to all active nets without repeating knot subtraction or
        // division. Every individual net retains the original update order.
        for level in 1..=p {
            for j in (level..=p).rev() {
                let i = first_index + j;
                let den = k[i + p - level + 1] - k[i];
                let alpha = if den == 0. { 0. } else { (t - k[i]) / den };
                h[j] = mix(h[j - 1], h[j], alpha);
                if level >= 2 {
                    dh[j - 1] = mix(dh[j - 2], dh[j - 1], alpha);
                }
                if level >= 3 {
                    ddh[j - 2] = mix(ddh[j - 3], ddh[j - 2], alpha);
                }
            }
        }
        let h = h[p];
        let dh = dh[p - 1];
        let ddh = if p >= 2 { ddh[p - 2] } else { [0.; 4] };
        let c = checked(xyz(h).map(|x| x / h[3]))?;
        let d = checked(sub(xyz(dh), scale(c, dh[3])).map(|x| x / h[3]))?;
        let dd =
            checked(sub(sub(xyz(ddh), scale(d, 2. * dh[3])), scale(c, ddh[3])).map(|x| x / h[3]))?;
        Ok([c, d, dd])
    }
}

impl NurbsCurve {
    pub(super) fn homogeneous_in_span(&self, t: f64, s: usize) -> H {
        deboor_in_span(self.degree, s, &self.knots, t, |j| self.h[j])
    }

    pub(super) fn derivatives_in_span(&self, t: f64, s: usize) -> R<[Point3; 3]> {
        DerivativeSpan::new(self, s).evaluate(self, t)
    }

    /// Evaluate native knot parameters in input order. Repeated, ascending,
    /// descending and randomly ordered parameters are all accepted.
    /// The result is all-or-error; cancellation is checked before allocation
    /// and each evaluation. No persistent cache or geometry mutation occurs.
    pub fn points_at(&self, parameters: &[f64], cancel: &dyn Fn() -> bool) -> R<Vec<Point3>> {
        self.evaluate_batch(parameters, cancel, |t, s| {
            let h = self.homogeneous_in_span(t, s);
            checked(xyz(h).map(|x| x / h[3]))
        })
    }

    /// Evaluate native C, C', C'' at each parameter, reusing the derivative
    /// control polygons while consecutive samples remain in the same span.
    /// Uses the same right-hand knot and inward final-endpoint semantics as
    /// the scalar derivatives method. Like points_at, returns no partial result.
    pub fn derivatives_at(
        &self,
        parameters: &[f64],
        cancel: &dyn Fn() -> bool,
    ) -> R<Vec<[Point3; 3]>> {
        let mut cached: Option<DerivativeSpan> = None;
        self.evaluate_batch(parameters, cancel, |t, s| {
            if cached.as_ref().is_some_and(|data| data.span != s) {
                cached = None;
            }
            let data = cached.get_or_insert_with(|| DerivativeSpan::new(self, s));
            data.evaluate(self, t)
        })
    }

    fn evaluate_batch<T>(
        &self,
        parameters: &[f64],
        cancel: &dyn Fn() -> bool,
        mut evaluate: impl FnMut(f64, usize) -> R<T>,
    ) -> R<Vec<T>> {
        stopped(cancel)?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(parameters.len())
            .map_err(|_| "曲線評価の出力を確保できません。")?;
        let [a, b] = self.domain();
        let mut cursor = SpanCursor::default();
        for &t in parameters {
            stopped(cancel)?;
            check_t(t, a, b)?;
            let s = cursor.locate(self, t);
            output.push(evaluate(t, s)?);
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests;
