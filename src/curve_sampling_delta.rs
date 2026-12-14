//! Fixed-parameter local NURBS sampling. Reuse the existing scalar evaluator;
//! never reuse samples across degree, knot, weight or parameter changes.
use crate::curve_geometry::{MAX_PREVIEW, NurbsCurve, Point3};
use crate::engine::cancelled;

pub struct NurbsSampleCache {
    curve: NurbsCurve,
    controls: Vec<Point3>,
    weights: Vec<f64>,
    parameters: Vec<f64>,
    support_start: Vec<usize>,
    samples: Vec<Point3>,
}

impl NurbsSampleCache {
    /// Construct a nonperiodic curve from its authored inputs. Parameters are
    /// native knot parameters; their order and duplicates are preserved.
    pub fn new(
        degree: usize,
        controls: Vec<Point3>,
        weights: Vec<f64>,
        knots: Vec<f64>,
        parameters: Vec<f64>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        cancelled(stop)?;
        if parameters.len() > MAX_PREVIEW + 1 {
            return Err("曲線サンプル数が上限を超えています。".into());
        }
        let curve = NurbsCurve::new(degree, controls.clone(), weights.clone(), knots)?;
        let mut samples = Vec::with_capacity(parameters.len());
        let mut support_start = Vec::with_capacity(parameters.len());
        let count = controls.len();
        let knots = curve.knots();
        for (i, &t) in parameters.iter().enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            // point() validates t before indexing its support.
            samples.push(curve.point(t)?);
            // Match curve_geometry::span's right-hand span at a repeated knot
            // and left-hand span at the terminal parameter.
            let span = if t == knots[count] {
                count - 1
            } else {
                (knots.partition_point(|x| *x <= t) - 1).clamp(degree, count - 1)
            };
            support_start.push(span - degree);
        }
        cancelled(stop)?;
        Ok(Self {
            curve,
            controls,
            weights,
            parameters,
            support_start,
            samples,
        })
    }

    pub fn curve(&self) -> &NurbsCurve {
        &self.curve
    }

    pub fn samples(&self) -> &[Point3] {
        &self.samples
    }

    /// Update authored control coordinates only. Changing weights (including
    /// their global normalization), degree, knots or sample parameters requires
    /// a new cache. Invalid input/cancellation leaves the previous state intact.
    /// Return the number of scalar samples actually recomputed.
    pub fn update_control_points(
        &mut self,
        controls: Vec<Point3>,
        stop: &dyn Fn() -> bool,
    ) -> Result<usize, String> {
        cancelled(stop)?;
        if controls.len() != self.controls.len() {
            return Err("制御点数の変更にはサンプルキャッシュの再構築が必要です。".into());
        }
        let mut changed = Vec::with_capacity(controls.len() + 1);
        changed.push(0usize);
        for (i, (old, new)) in self.controls.iter().zip(&controls).enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let count = changed[i] + usize::from(old.map(f64::to_bits) != new.map(f64::to_bits));
            changed.push(count);
        }
        if changed.last() == Some(&0) {
            cancelled(stop)?;
            return Ok(0);
        }
        let degree = self.curve.degree();
        let curve = NurbsCurve::new(
            degree,
            controls.clone(),
            self.weights.clone(),
            self.curve.knots().to_vec(),
        )?;
        let mut edits = Vec::new();
        for (i, (&t, &start)) in self.parameters.iter().zip(&self.support_start).enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            if changed[start] != changed[start + degree + 1] {
                edits.push((i, curve.point(t)?));
            }
        }
        cancelled(stop)?;
        let count = edits.len();
        for (i, point) in edits {
            self.samples[i] = point;
        }
        self.curve = curve;
        self.controls = controls;
        Ok(count)
    }
}
