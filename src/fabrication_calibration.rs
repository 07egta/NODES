//! Process-specific dimensional calibration. Proposals never mutate the graph or a mesh.
//! Units are mm. No automatic application, extrapolation or print-quality guarantee.
use crate::fabrication_estimates::Catalog;
use serde::{Deserialize, Serialize};

const MAX_SAMPLES: usize = 4096;
type R<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub material_id: String,
    pub material_revision: String,
    pub printer: String,
    pub settings_revision: String,
    pub coupon_revision: String,
}

impl Process {
    fn validate(&self) -> R<()> {
        for value in [
            &self.material_id,
            &self.material_revision,
            &self.printer,
            &self.settings_revision,
            &self.coupon_revision,
        ] {
            if value.trim().is_empty()
                || value.len() > 256
                || value.chars().any(char::is_control)
            {
                return Err("材料・機種・設定・試験片の版を指定してください。".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Feature {
    OuterX,
    OuterY,
    OuterZ,
    HoleX,
    HoleY,
    FirstLayerOuterX,
    FirstLayerOuterY,
    FirstLayerHoleX,
    FirstLayerHoleY,
}

impl Feature {
    fn index(self) -> usize {
        match self {
            Self::OuterX => 0,
            Self::OuterY => 1,
            Self::OuterZ => 2,
            Self::HoleX => 3,
            Self::HoleY => 4,
            Self::FirstLayerOuterX => 5,
            Self::FirstLayerOuterY => 6,
            Self::FirstLayerHoleX => 7,
            Self::FirstLayerHoleY => 8,
        }
    }

    fn is_first_layer(self) -> bool {
        self.index() >= 5
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub feature: Feature,
    /// Original commanded (not target after correction) diameter or width.
    pub commanded_mm: f64,
    pub measured_mm: f64,
    /// Absolute measurement error bound, not a standard deviation.
    pub error_mm: f64,
    /// For first-layer samples only: same coupon, same axis/feature, above first layer.
    pub upper_mm: Option<f64>,
    pub upper_error_mm: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    pub schema: u32,
    pub process: Process,
    pub samples: Vec<Measurement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fit {
    pub coefficient: f64,
    /// Conservative propagated input-error bound; model residual is separate.
    pub coefficient_error: f64,
    pub max_residual_mm: f64,
    pub sample_count: usize,
    pub commanded_range_mm: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub process: Process,
    /// Scale factor to apply about an explicitly chosen origin (1/s).
    pub axis_scale: [Fit; 3],
    /// Additional signed diameter delta in design coordinates after scaling.
    pub hole_diameter_delta_mm: [Option<Fit>; 2],
    /// Extra first-layer inset per side; independent of the hole diameter delta.
    pub first_layer_outer_inset_mm: [Option<Fit>; 2],
    /// Extra first-layer hole expansion per side; independent of hole diameter delta.
    pub first_layer_hole_expansion_mm: [Option<Fit>; 2],
}

fn dimension(x: f64) -> bool {
    x.is_finite() && (0.01..=1e5).contains(&x)
}

fn error(x: f64, value: f64) -> bool {
    x.is_finite() && x >= 0.0 && x < value
}

impl Measurement {
    fn validate(&self) -> R<()> {
        if !dimension(self.commanded_mm)
            || !dimension(self.measured_mm)
            || !error(self.error_mm, self.measured_mm)
        {
            return Err("測定寸法または測定誤差が無効です。".into());
        }
        match (self.feature.is_first_layer(), self.upper_mm, self.upper_error_mm) {
            (true, Some(v), Some(e)) if dimension(v) && error(e, v) => Ok(()),
            (false, None, None) => Ok(()),
            _ => Err("初層測定には同一試験片の上層寸法と誤差が必要です。".into()),
        }
    }
}

impl Dataset {
    pub fn validate(&self) -> R<()> {
        self.process.validate()?;
        if self.schema != 1 || self.samples.is_empty() || self.samples.len() > MAX_SAMPLES {
            return Err("測定データの版または件数が無効です。".into());
        }
        for sample in &self.samples {
            sample.validate()?;
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> R<Self> {
        if json.len() > 2 * 1024 * 1024 {
            return Err("測定データが大きすぎます。".into());
        }
        let data: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        data.validate()?;
        Ok(data)
    }

    pub fn to_json(&self) -> R<String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }
}

fn range(samples: &[&Measurement]) -> [f64; 2] {
    samples.iter().fold([f64::INFINITY, 0.0], |[lo, hi], s| {
        [lo.min(s.commanded_mm), hi.max(s.commanded_mm)]
    })
}

#[derive(Clone, Copy)]
struct Slope {
    nominal: f64,
    error: f64,
    fit: Fit,
}

fn slope(samples: &[&Measurement], max_residual: f64) -> R<Slope> {
    let limits = range(samples);
    if samples.len() < 3 || limits[1] - limits[0] < 1.0 {
        return Err("軸ごとに3件以上、1 mm以上離れた複数寸法が必要です。".into());
    }
    // Least squares through origin: y = s*x. The model deliberately does not
    // infer a separate intercept from an arbitrary single-size coupon.
    let xx: f64 = samples.iter().map(|s| s.commanded_mm.powi(2)).sum();
    let xy: f64 = samples
        .iter()
        .map(|s| s.commanded_mm * s.measured_mm)
        .sum();
    let nominal = xy / xx;
    let uncertainty = samples
        .iter()
        .map(|s| s.commanded_mm * s.error_mm)
        .sum::<f64>()
        / xx;
    if !(0.5..=1.5).contains(&nominal)
        || nominal - uncertainty < 0.5
        || nominal + uncertainty > 1.5
    {
        return Err("収縮係数または誤差が許容範囲外です。".into());
    }
    let mut residual: f64 = 0.0;
    for s in samples {
        let r = (s.measured_mm - nominal * s.commanded_mm).abs();
        if r > max_residual + s.error_mm + uncertainty * s.commanded_mm {
            return Err("軸別収縮モデルに合わない測定値があります。".into());
        }
        residual = residual.max(r);
    }
    let coefficient = 1.0 / nominal;
    let lower = 1.0 / (nominal + uncertainty);
    let upper = 1.0 / (nominal - uncertainty);
    Ok(Slope {
        nominal,
        error: uncertainty,
        fit: Fit {
            coefficient,
            coefficient_error: (upper - coefficient).max(coefficient - lower),
            max_residual_mm: residual,
            sample_count: samples.len(),
            commanded_range_mm: limits,
        },
    })
}

/// Fit a constant residual in design coordinates, after accounting for the axis scale.
/// Refuse samples outside the axis calibration span, instead of silently extrapolating.
fn residual_fit(
    samples: &[&Measurement],
    axis: Slope,
    max_residual: f64,
    first_layer: bool,
    hole: bool,
) -> R<Option<Fit>> {
    if samples.is_empty() {
        return Ok(None);
    }
    let limits = range(samples);
    if samples.len() < 3
        || limits[0] < axis.fit.commanded_range_mm[0]
        || limits[1] > axis.fit.commanded_range_mm[1]
    {
        return Err("補正対象の測定数または軸校正範囲が不足しています。".into());
    }
    let mut residuals = Vec::with_capacity(samples.len());
    for s in samples {
        let (delta, delta_error) = if first_layer {
            let upper = s.upper_mm.ok_or("上層寸法がありません。")?;
            let upper_error = s.upper_error_mm.ok_or("上層誤差がありません。")?;
            (s.measured_mm - upper, s.error_mm + upper_error)
        } else {
            // Physical hole bias relative to a scaled nominal.
            (
                s.measured_mm - axis.nominal * s.commanded_mm,
                s.error_mm + axis.error * s.commanded_mm,
            )
        };
        residuals.push((delta, delta_error));
    }
    let count = samples.len() as f64;
    let mean = residuals.iter().map(|r| r.0).sum::<f64>() / count;
    let uncertainty = residuals.iter().map(|r| r.1).sum::<f64>() / count;
    let mut max_error: f64 = 0.0;
    for &(v, e) in &residuals {
        let r = (v - mean).abs();
        if r > max_residual + e + uncertainty {
            return Err("補正モデルに合わない測定値があります。".into());
        }
        max_error = max_error.max(r);
    }
    // Hole delta = -bias/s. Foot: outer expands and hole contracts,
    // so the required inset/expansion is half the corresponding diameter bias.
    let multiplier = if !first_layer {
        -1.0
    } else if hole {
        -0.5
    } else {
        0.5
    };
    let coefficient = multiplier * mean / axis.nominal;
    let mut coefficient_error: f64 = 0.0;
    for delta in [mean - uncertainty, mean + uncertainty] {
        for scale in [axis.nominal - axis.error, axis.nominal + axis.error] {
            coefficient_error =
                coefficient_error.max((multiplier * delta / scale - coefficient).abs());
        }
    }
    if coefficient.abs() + coefficient_error > 5.0
        || (first_layer && coefficient < 0.0)
    {
        return Err("補正量が範囲外、または初層の広がり方向と逆です。".into());
    }
    Ok(Some(Fit {
        coefficient,
        coefficient_error,
        max_residual_mm: max_error,
        sample_count: samples.len(),
        commanded_range_mm: limits,
    }))
}

/// Only for the exact material/printer/settings/coupon revision supplied by the caller.
/// Empty optional feature groups produce unknown, never zero.
pub fn propose(
    dataset: &Dataset,
    expected: &Process,
    catalog: &Catalog,
    max_residual_mm: f64,
    stop: &dyn Fn() -> bool,
) -> R<Proposal> {
    dataset.validate()?;
    catalog.validate()?;
    if catalog
        .find(&expected.material_id, &expected.material_revision)
        .is_none()
    {
        return Err("材料カタログに校正対象の材料版がありません。".into());
    }
    if &dataset.process != expected
        || !max_residual_mm.is_finite()
        || !(0.0..=5.0).contains(&max_residual_mm)
    {
        return Err("校正条件が一致しないか、残差の許容値が無効です。".into());
    }
    let mut groups: [Vec<&Measurement>; 9] = std::array::from_fn(|_| Vec::new());
    for sample in &dataset.samples {
        if stop() {
            return Err("キャンセルされました。".into());
        }
        groups[sample.feature.index()].push(sample);
    }
    let x = slope(&groups[0], max_residual_mm)?;
    let y = slope(&groups[1], max_residual_mm)?;
    let z = slope(&groups[2], max_residual_mm)?;
    let fit = |index: usize, axis, first_layer, hole| {
        if stop() {
            return Err("キャンセルされました。".into());
        }
        residual_fit(&groups[index], axis, max_residual_mm, first_layer, hole)
    };
    Ok(Proposal {
        process: expected.clone(),
        axis_scale: [x.fit, y.fit, z.fit],
        hole_diameter_delta_mm: [fit(3, x, false, true)?, fit(4, y, false, true)?],
        first_layer_outer_inset_mm: [fit(5, x, true, false)?, fit(6, y, true, false)?],
        first_layer_hole_expansion_mm: [fit(7, x, true, true)?, fit(8, y, true, true)?],
    })
}

/// Independent analytic combination contract. This is a dimension prediction, not geometry.
/// Apply the axis scale to the desired diameter/width, then the diameter delta once,
/// then (only for layer zero) twice the signed per-side first-layer adjustment.
pub fn compensated_dimension_mm(
    target_mm: f64,
    axis_scale: f64,
    diameter_delta_mm: f64,
    first_layer_signed_inset_mm: f64,
    layer: u32,
) -> R<f64> {
    if !dimension(target_mm)
        || !(0.5..=2.0).contains(&axis_scale)
        || !(-5.0..=5.0).contains(&diameter_delta_mm)
        || !(-5.0..=5.0).contains(&first_layer_signed_inset_mm)
    {
        return Err("補正入力が無効です。".into());
    }
    let result = target_mm * axis_scale + diameter_delta_mm
        - if layer == 0 {
            2.0 * first_layer_signed_inset_mm
        } else {
            0.0
        };
    if !dimension(result) {
        return Err("補正により輪郭寸法が消失または範囲外になりました。".into());
    }
    Ok(result)
}

/// An explicitly reviewed proposal. Construction re-fits the supplied dataset so edited
/// or stale serialized coefficients cannot bypass the measurement and material checks.
/// This is a read-only dimension-planning contract, not a graph-history transaction.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovedCalibration {
    proposal: Proposal,
}

pub fn approve_calibration(
    dataset: &Dataset,
    catalog: &Catalog,
    reviewed: &Proposal,
    max_residual_mm: f64,
    confirmed: bool,
    stop: &dyn Fn() -> bool,
) -> R<ApprovedCalibration> {
    if !confirmed {
        return Err("校正提案の明示的な承認が必要です。".into());
    }
    let current = propose(dataset, &reviewed.process, catalog, max_residual_mm, stop)?;
    if &current != reviewed {
        return Err("測定データまたは校正提案が変更されています。".into());
    }
    Ok(ApprovedCalibration { proposal: current })
}

impl ApprovedCalibration {
    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    /// Calculate an approved command dimension in mm. Refuse unavailable feature fits,
    /// incompatible process revisions and commands outside the calibrated domain.
    pub fn command_dimension(
        &self,
        process: &Process,
        feature: Feature,
        target_mm: f64,
    ) -> R<f64> {
        if process != &self.proposal.process {
            return Err("承認済み校正の材料・機種・設定・試験片が一致しません。".into());
        }
        let (axis_index, hole) = match feature {
            Feature::OuterX | Feature::FirstLayerOuterX => (0, false),
            Feature::OuterY | Feature::FirstLayerOuterY => (1, false),
            Feature::OuterZ => (2, false),
            Feature::HoleX | Feature::FirstLayerHoleX => (0, true),
            Feature::HoleY | Feature::FirstLayerHoleY => (1, true),
        };
        let axis = self.proposal.axis_scale[axis_index];
        let hole_fit = if hole {
            Some(
                self.proposal.hole_diameter_delta_mm[axis_index]
                    .ok_or("穴径校正が不足しています。")?,
            )
        } else {
            None
        };
        let foot_fit = if feature.is_first_layer() {
            let fit = if hole {
                self.proposal.first_layer_hole_expansion_mm[axis_index]
            } else {
                self.proposal.first_layer_outer_inset_mm[axis_index]
            };
            Some(fit.ok_or("初層校正が不足しています。")?)
        } else {
            None
        };
        let foot = foot_fit.map_or(0.0, |fit| fit.coefficient);
        let command = compensated_dimension_mm(
            target_mm,
            axis.coefficient,
            hole_fit.map_or(0.0, |fit| fit.coefficient),
            if hole { -foot } else { foot },
            u32::from(!feature.is_first_layer()),
        )?;
        for fit in [Some(axis), hole_fit, foot_fit].into_iter().flatten() {
            let [lo, hi] = fit.commanded_range_mm;
            if !(lo..=hi).contains(&command) {
                return Err("補正後の指令寸法が測定範囲外です。外挿は行いません。".into());
            }
        }
        Ok(command)
    }
}
