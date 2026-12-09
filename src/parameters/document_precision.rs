//! Per-document precision policy at the boundary of the existing mm/rad model.
//!
//! Opt-in: this does not change geometry coordinates, graph evaluation, file
//! schemas or the operation-specific tolerances of the current kernels.

use super::Unit;
use crate::kernel_bridge::{limits, tol};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_DISPLAY_DECIMALS: u8 = 15;
/// Round-trip drift allowed by strict boundary conversion, not a CAD tolerance.
pub const MAX_CONVERSION_RELATIVE_ERROR: f64 = 8.0 * f64::EPSILON;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Mm,
    Cm,
    M,
    Inch,
}

impl LengthUnit {
    pub fn unit(self) -> Unit {
        match self {
            Self::Mm => Unit::Mm,
            Self::Cm => Unit::Cm,
            Self::M => Unit::M,
            Self::Inch => Unit::Inch,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::M => "m",
            Self::Inch => "in",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecisionError {
    IncompatibleUnits,
    MissingSourceUnit,
    NonFinite,
    Overflow,
    Underflow,
    PrecisionLoss,
    InvalidAbsoluteTolerance,
    InvalidRelativeTolerance,
    InvalidAngleTolerance,
    InvalidDisplayPrecision,
    InvalidBounds,
    InvalidFeatureSize,
}

impl fmt::Display for PrecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::IncompatibleUnits => "異なる次元の単位には変換できません。",
            Self::MissingSourceUnit => "入力元の長さ単位を指定してください。",
            Self::NonFinite => "有限の数値を指定してください。",
            Self::Overflow => "数値が表現可能な範囲を超えました。",
            Self::Underflow => "単位変換で非ゼロの値がゼロになりました。",
            Self::PrecisionLoss => "単位変換の往復で数値の精度が失われました。",
            Self::InvalidAbsoluteTolerance => "絶対許容誤差は有限の正数にしてください。",
            Self::InvalidRelativeTolerance => "相対許容誤差は 0 以上 1 未満にしてください。",
            Self::InvalidAngleTolerance => "角度許容誤差は 0 より大きく π 以下にしてください。",
            Self::InvalidDisplayPrecision => "表示小数桁数は 0〜15 にしてください。",
            Self::InvalidBounds => "形状の境界または寸法が無効です。",
            Self::InvalidFeatureSize => "最小形状寸法は有限の正数にしてください。",
        })
    }
}

impl std::error::Error for PrecisionError {}

type Result<T> = std::result::Result<T, PrecisionError>;

/// Reuse the named parameter unit definitions, without an intermediate mm/rad
/// value that could overflow even when the requested target is representable.
/// Identity conversion preserves the exact bits, including negative zero.
pub fn convert_units(value: f64, from: Unit, to: Unit) -> Result<f64> {
    if from.dimension() != to.dimension() {
        return Err(PrecisionError::IncompatibleUnits);
    }
    if !value.is_finite() {
        return Err(PrecisionError::NonFinite);
    }
    if from == to {
        return Ok(value);
    }
    let from_scale = from.scale();
    let to_scale = to.scale();
    let converted = if from_scale >= to_scale {
        value * (from_scale / to_scale)
    } else {
        value / (to_scale / from_scale)
    };
    if !converted.is_finite() {
        return Err(PrecisionError::Overflow);
    }
    if value != 0.0 && converted == 0.0 {
        return Err(PrecisionError::Underflow);
    }
    Ok(converted)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConversionReport {
    pub value: f64,
    pub round_trip_relative_error: f64,
}

impl ConversionReport {
    pub fn loses_precision(self) -> bool {
        self.round_trip_relative_error > MAX_CONVERSION_RELATIVE_ERROR
    }
}

/// Reports relative round-trip drift; a failed reverse conversion is an error.
/// This is a binary64 diagnostic, not a proof of exact physical conversion.
pub fn audit_conversion(value: f64, from: Unit, to: Unit) -> Result<ConversionReport> {
    let converted = convert_units(value, from, to)?;
    let restored = convert_units(converted, to, from)?;
    let round_trip_relative_error = if value == 0.0 {
        0.0
    } else {
        ((restored - value) / value).abs()
    };
    Ok(ConversionReport {
        value: converted,
        round_trip_relative_error,
    })
}

fn stable_conversion(value: f64, from: Unit, to: Unit) -> Result<f64> {
    let report = audit_conversion(value, from, to)?;
    if report.loses_precision() {
        Err(PrecisionError::PrecisionLoss)
    } else {
        Ok(report.value)
    }
}

/// Independent settings value owned by a document's caller. Physical
/// tolerances are canonical mm/rad; changing display units never rescales
/// existing graph values or silently changes the physical tolerance.
///
/// Serializable for future integration, but not inserted in the v1 Project
/// schema. Deserialization uses the same validation as the constructor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SettingsWire")]
pub struct DocumentSettings {
    length_unit: LengthUnit,
    absolute_mm: f64,
    relative: f64,
    angle_rad: f64,
    display_decimals: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsWire {
    length_unit: LengthUnit,
    absolute_mm: f64,
    relative: f64,
    angle_rad: f64,
    display_decimals: u8,
}

impl TryFrom<SettingsWire> for DocumentSettings {
    type Error = PrecisionError;

    fn try_from(wire: SettingsWire) -> Result<Self> {
        Self::new(
            wire.length_unit,
            wire.absolute_mm,
            wire.relative,
            wire.angle_rad,
            wire.display_decimals,
        )
    }
}

impl Default for DocumentSettings {
    fn default() -> Self {
        Self {
            length_unit: LengthUnit::Mm,
            absolute_mm: tol::ABS,
            relative: 0.0,
            angle_rad: tol::ANGLE,
            display_decimals: 6,
        }
    }
}

impl DocumentSettings {
    /// Absolute tolerance is in mm, angle tolerance in rad; relative is a
    /// dimensionless fraction of the local model scale, not a percentage.
    pub fn new(
        length_unit: LengthUnit,
        absolute_mm: f64,
        relative: f64,
        angle_rad: f64,
        display_decimals: u8,
    ) -> Result<Self> {
        if !absolute_mm.is_finite() || absolute_mm <= 0.0 {
            return Err(PrecisionError::InvalidAbsoluteTolerance);
        }
        if !(0.0..1.0).contains(&relative) {
            return Err(PrecisionError::InvalidRelativeTolerance);
        }
        if !angle_rad.is_finite() || angle_rad <= 0.0 || angle_rad > std::f64::consts::PI {
            return Err(PrecisionError::InvalidAngleTolerance);
        }
        if display_decimals > MAX_DISPLAY_DECIMALS {
            return Err(PrecisionError::InvalidDisplayPrecision);
        }
        Ok(Self {
            length_unit,
            absolute_mm,
            relative,
            angle_rad,
            display_decimals,
        })
    }

    pub fn length_unit(self) -> LengthUnit {
        self.length_unit
    }

    pub fn absolute_mm(self) -> f64 {
        self.absolute_mm
    }

    pub fn relative(self) -> f64 {
        self.relative
    }

    pub fn angle_rad(self) -> f64 {
        self.angle_rad
    }

    pub fn display_decimals(self) -> u8 {
        self.display_decimals
    }

    /// Re-label the input/display boundary only; mm geometry stays unchanged.
    pub fn with_length_unit(self, length_unit: LengthUnit) -> Self {
        Self {
            length_unit,
            ..self
        }
    }

    /// Interpret a length typed in the document's current unit.
    pub fn to_model_length(self, value: f64) -> Result<f64> {
        stable_conversion(value, self.length_unit.unit(), Unit::Mm)
    }

    /// Convert canonical geometry to the document's current display unit.
    pub fn model_length_in_document(self, value_mm: f64) -> Result<f64> {
        stable_conversion(value_mm, Unit::Mm, self.length_unit.unit())
    }

    /// For an exchange boundary, require the source unit explicitly.
    /// Never assume that untagged input shares the document's unit.
    pub fn input_length_mm(self, value: f64, source: Option<LengthUnit>) -> Result<f64> {
        let source = source.ok_or(PrecisionError::MissingSourceUnit)?;
        stable_conversion(value, source.unit(), Unit::Mm)
    }

    pub fn to_model_point(self, point: [f64; 3]) -> Result<[f64; 3]> {
        Ok([
            self.to_model_length(point[0])?,
            self.to_model_length(point[1])?,
            self.to_model_length(point[2])?,
        ])
    }

    pub fn model_point_in_document(self, point_mm: [f64; 3]) -> Result<[f64; 3]> {
        Ok([
            self.model_length_in_document(point_mm[0])?,
            self.model_length_in_document(point_mm[1])?,
            self.model_length_in_document(point_mm[2])?,
        ])
    }

    /// Convert an axis-aligned input box transactionally. Even when each
    /// endpoint individually round-trips, rounding can collapse or distort
    /// their separation. Reject that case using the local length policy.
    pub fn to_model_bounds(self, min: [f64; 3], max: [f64; 3]) -> Result<([f64; 3], [f64; 3])> {
        if (0..3)
            .any(|axis| !min[axis].is_finite() || !max[axis].is_finite() || min[axis] > max[axis])
        {
            return Err(PrecisionError::InvalidBounds);
        }
        let lo = self.to_model_point(min)?;
        let hi = self.to_model_point(max)?;
        for axis in 0..3 {
            let span = max[axis] - min[axis];
            let observed = hi[axis] - lo[axis];
            if !span.is_finite() || !observed.is_finite() {
                return Err(PrecisionError::Overflow);
            }
            let expected = self.to_model_length(span)?;
            if (expected > 0.0 && observed <= 0.0)
                || (observed - expected).abs() > self.effective_tolerance_mm(expected)?
            {
                return Err(PrecisionError::PrecisionLoss);
            }
        }
        Ok((lo, hi))
    }

    pub fn absolute_in_document_unit(self) -> Result<f64> {
        self.model_length_in_document(self.absolute_mm)
    }

    pub fn angle_in(self, unit: Unit) -> Result<f64> {
        stable_conversion(self.angle_rad, Unit::Rad, unit)
    }

    /// Opt-in length policy: max(absolute, relative * local scale).
    /// A translation must not change the caller's local length scale.
    /// A machine-resolution warning never silently increases this tolerance.
    pub fn effective_tolerance_mm(self, local_scale_mm: f64) -> Result<f64> {
        if !local_scale_mm.is_finite() || local_scale_mm < 0.0 {
            return Err(PrecisionError::InvalidBounds);
        }
        Ok(self.absolute_mm.max(self.relative * local_scale_mm))
    }

    /// Pure presentation: do not store or feed the rounded text to the kernel.
    pub fn format_length(self, value_mm: f64) -> Result<String> {
        let value = self.model_length_in_document(value_mm)?;
        let digits = usize::from(self.display_decimals);
        Ok(format!("{value:.digits$} {}", self.length_unit.symbol()))
    }

    /// Physical size of one last-place digit in the display, not a solver tolerance.
    pub fn display_step_mm(self) -> f64 {
        10.0_f64.powi(-i32::from(self.display_decimals)) * self.length_unit.unit().scale()
    }

    /// Check explicitly declared source units. Raw magnitudes cannot establish
    /// units; this audit never guesses a scale from the geometry.
    pub fn audit_input_units(self, sources: &[Option<LengthUnit>]) -> UnitAudit {
        let mut report = UnitAudit::default();
        let mut first = None;
        for &source in sources {
            match source {
                None => report.missing += 1,
                Some(unit) => {
                    if unit != self.length_unit {
                        report.different_from_document += 1;
                    }
                    if let Some(previous) = first {
                        report.mixed_known_units |= previous != unit;
                    } else {
                        first = Some(unit);
                    }
                }
            }
        }
        report
    }

    /// Diagnose a canonical mm bounding box and an optional known smallest
    /// feature length (not inferred from the box). Degenerate extents are valid
    /// for points/sheets. Invalid/overflowing bounds are rejected, not clamped.
    /// This does not certify an individual geometry operation.
    pub fn audit_model(
        self,
        min_mm: [f64; 3],
        max_mm: [f64; 3],
        smallest_feature_mm: Option<f64>,
    ) -> Result<ModelAudit> {
        if smallest_feature_mm.is_some_and(|v| !v.is_finite() || v <= 0.0) {
            return Err(PrecisionError::InvalidFeatureSize);
        }
        let mut spans = [0.0; 3];
        let mut max_coordinate_mm = 0.0_f64;
        for axis in 0..3 {
            let (lo, hi) = (min_mm[axis], max_mm[axis]);
            if !lo.is_finite() || !hi.is_finite() || lo > hi {
                return Err(PrecisionError::InvalidBounds);
            }
            spans[axis] = hi - lo;
            max_coordinate_mm = max_coordinate_mm.max(lo.abs()).max(hi.abs());
        }
        let extent_mm = spans[0].hypot(spans[1]).hypot(spans[2]);
        if !extent_mm.is_finite() {
            return Err(PrecisionError::Overflow);
        }
        let effective_tolerance_mm = self.effective_tolerance_mm(extent_mm)?;
        let coordinate_spacing_mm = coordinate_spacing(max_coordinate_mm);
        Ok(ModelAudit {
            extent_mm,
            max_coordinate_mm,
            effective_tolerance_mm,
            coordinate_spacing_mm,
            coordinate_spacing_exceeds_tolerance: coordinate_spacing_mm > effective_tolerance_mm,
            extent_at_or_below_tolerance: extent_mm > 0.0 && extent_mm <= effective_tolerance_mm,
            feature_at_or_below_tolerance: smallest_feature_mm
                .is_some_and(|v| v <= effective_tolerance_mm),
            feature_at_or_below_coordinate_spacing: smallest_feature_mm
                .is_some_and(|v| v <= coordinate_spacing_mm),
            outside_kernel_coordinate_limit: max_coordinate_mm > limits::MAX_COORDINATE,
            display_step_exceeds_tolerance: self.display_step_mm() > effective_tolerance_mm,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnitAudit {
    pub missing: usize,
    pub different_from_document: usize,
    pub mixed_known_units: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelAudit {
    pub extent_mm: f64,
    pub max_coordinate_mm: f64,
    pub effective_tolerance_mm: f64,
    /// Worst adjacent binary64 coordinate spacing over the box magnitude.
    pub coordinate_spacing_mm: f64,
    pub coordinate_spacing_exceeds_tolerance: bool,
    /// A positive entire extent below the tolerance, even without feature metadata.
    pub extent_at_or_below_tolerance: bool,
    pub feature_at_or_below_tolerance: bool,
    pub feature_at_or_below_coordinate_spacing: bool,
    /// Current bridge limit, not a universal limit of every geometry backend.
    pub outside_kernel_coordinate_limit: bool,
    pub display_step_exceeds_tolerance: bool,
}

/// Input is finite and nonnegative. At MAX the upward neighbor is infinite;
/// use the finite backward spacing instead. At zero use the first subnormal.
fn coordinate_spacing(magnitude: f64) -> f64 {
    let up = magnitude.next_up();
    if up.is_finite() {
        up - magnitude
    } else {
        magnitude - magnitude.next_down()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_unit_pairs_and_angles_round_trip() {
        let units = [Unit::Mm, Unit::Cm, Unit::M, Unit::Inch];
        let mm_per_unit = [1.0, 10.0, 1000.0, 25.4];
        for (i, from) in units.into_iter().enumerate() {
            for (j, to) in units.into_iter().enumerate() {
                for value in [-123.456, -0.0, 0.0, 1e-250, 0.001, 1.0, 1e250] {
                    let report = audit_conversion(value, from, to).unwrap();
                    assert!(!report.loses_precision());
                    let expected = value * (mm_per_unit[i] / mm_per_unit[j]);
                    if value == 0.0 {
                        assert_eq!(report.value.to_bits(), value.to_bits());
                    } else {
                        assert!(((report.value - expected) / expected).abs() <= 4.0 * f64::EPSILON);
                    }
                }
            }
        }
        assert_eq!(convert_units(1.0, Unit::Inch, Unit::Mm).unwrap(), 25.4);
        assert_eq!(convert_units(2.5, Unit::M, Unit::Cm).unwrap(), 250.0);
        let pi = convert_units(180.0, Unit::Deg, Unit::Rad).unwrap();
        assert!((pi - std::f64::consts::PI).abs() <= f64::EPSILON * 2.0);
        assert!(
            !audit_conversion(pi, Unit::Rad, Unit::Deg)
                .unwrap()
                .loses_precision()
        );
    }

    #[test]
    fn invalid_units_and_binary64_boundaries() {
        assert_eq!(
            convert_units(1.0, Unit::Mm, Unit::Deg),
            Err(PrecisionError::IncompatibleUnits)
        );
        assert_eq!(
            convert_units(f64::NAN, Unit::Mm, Unit::Mm),
            Err(PrecisionError::NonFinite)
        );
        assert_eq!(
            convert_units(f64::INFINITY, Unit::Cm, Unit::M),
            Err(PrecisionError::NonFinite)
        );
        assert_eq!(
            convert_units(f64::MAX, Unit::M, Unit::Mm),
            Err(PrecisionError::Overflow)
        );
        assert_eq!(
            convert_units(f64::from_bits(1), Unit::Mm, Unit::M),
            Err(PrecisionError::Underflow)
        );
        // The old canonical intermediate in mm would overflow, though the
        // direct conversion to metres is representable.
        assert!(
            convert_units(f64::MAX, Unit::Inch, Unit::M)
                .unwrap()
                .is_finite()
        );
        assert_eq!(
            convert_units(-0.0, Unit::M, Unit::Inch).unwrap().to_bits(),
            (-0.0_f64).to_bits()
        );
        let tiny = f64::from_bits(1001);
        assert!(
            audit_conversion(tiny, Unit::Mm, Unit::M)
                .unwrap()
                .loses_precision()
        );
        let settings = DocumentSettings::default().with_length_unit(LengthUnit::M);
        assert_eq!(
            settings.model_length_in_document(tiny),
            Err(PrecisionError::PrecisionLoss)
        );
    }

    #[test]
    fn settings_validate_and_serialize_without_changing_geometry() {
        let settings = DocumentSettings::new(LengthUnit::Mm, 0.01, 1e-8, 0.001, 4).unwrap();
        let inch = settings.with_length_unit(LengthUnit::Inch);
        assert_eq!(inch.absolute_mm(), settings.absolute_mm());
        assert_eq!(inch.relative(), settings.relative());
        assert_eq!(inch.angle_rad(), settings.angle_rad());
        assert_eq!(inch.display_decimals(), 4);
        assert_eq!(inch.length_unit(), LengthUnit::Inch);
        assert_eq!(
            inch.to_model_point([1.0, -2.0, 0.0]).unwrap(),
            [25.4, -50.8, 0.0]
        );
        assert_eq!(
            inch.model_point_in_document([25.4, -50.8, 0.0]).unwrap(),
            [1.0, -2.0, 0.0]
        );
        assert_eq!(inch.format_length(25.4).unwrap(), "1.0000 in");
        assert!((inch.absolute_in_document_unit().unwrap() * 25.4 - 0.01).abs() < 1e-15);
        let json = serde_json::to_string(&inch).unwrap();
        assert_eq!(
            serde_json::from_str::<DocumentSettings>(&json).unwrap(),
            inch
        );
        let mut bad = serde_json::to_value(inch).unwrap();
        bad["absolute_mm"] = serde_json::json!(0.0);
        assert!(serde_json::from_value::<DocumentSettings>(bad).is_err());
        let mut extra = serde_json::to_value(inch).unwrap();
        extra["unknown"] = serde_json::json!(true);
        assert!(serde_json::from_value::<DocumentSettings>(extra).is_err());
        assert!(serde_json::from_str::<DocumentSettings>("{}").is_err());
        assert_eq!(DocumentSettings::default().absolute_mm(), tol::ABS);
        assert_eq!(DocumentSettings::default().angle_rad(), tol::ANGLE);
    }

    #[test]
    fn settings_reject_invalid_values() {
        for abs in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                DocumentSettings::new(LengthUnit::Mm, abs, 0.0, 0.1, 6),
                Err(PrecisionError::InvalidAbsoluteTolerance)
            );
        }
        for rel in [-0.1, 1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                DocumentSettings::new(LengthUnit::Mm, 0.01, rel, 0.1, 6),
                Err(PrecisionError::InvalidRelativeTolerance)
            );
        }
        for angle in [0.0, -0.1, 4.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                DocumentSettings::new(LengthUnit::Mm, 0.01, 0.0, angle, 6),
                Err(PrecisionError::InvalidAngleTolerance)
            );
        }
        assert_eq!(
            DocumentSettings::new(LengthUnit::Mm, 0.01, 0.0, 0.1, 16),
            Err(PrecisionError::InvalidDisplayPrecision)
        );
    }

    #[test]
    fn relative_tolerance_uses_local_scale_and_detects_coordinate_spacing() {
        let settings = DocumentSettings::new(LengthUnit::Mm, 1e-6, 1e-8, 1e-9, 6).unwrap();
        assert_eq!(settings.effective_tolerance_mm(0.0).unwrap(), 1e-6);
        assert_eq!(settings.effective_tolerance_mm(1000.0).unwrap(), 1e-5);
        assert_eq!(
            settings.effective_tolerance_mm(-1.0),
            Err(PrecisionError::InvalidBounds)
        );
        let near = settings
            .audit_model([0.0; 3], [1.0, 0.0, 0.0], Some(1e-8))
            .unwrap();
        let far = settings
            .audit_model([1e12, 0.0, 0.0], [1e12 + 1.0, 0.0, 0.0], Some(1e-8))
            .unwrap();
        assert_eq!(near.extent_mm, far.extent_mm);
        assert_eq!(near.effective_tolerance_mm, far.effective_tolerance_mm);
        assert!(near.feature_at_or_below_tolerance);
        assert!(!near.feature_at_or_below_coordinate_spacing);
        assert!(!near.coordinate_spacing_exceeds_tolerance);
        assert!(far.feature_at_or_below_coordinate_spacing);
        assert!(far.coordinate_spacing_exceeds_tolerance);
        assert!(far.outside_kernel_coordinate_limit);
        assert_eq!(far.coordinate_spacing_mm, 2.0_f64.powi(-13));
        assert_eq!(coordinate_spacing(0.0), f64::from_bits(1));
        assert!(coordinate_spacing(f64::MAX).is_finite());
        let point = settings.audit_model([0.0; 3], [0.0; 3], None).unwrap();
        assert!(!point.feature_at_or_below_tolerance);
        assert!(!point.extent_at_or_below_tolerance);
        assert_eq!(point.extent_mm, 0.0);
    }

    #[test]
    fn bounds_and_display_diagnostics() {
        let settings = DocumentSettings::default().with_length_unit(LengthUnit::M);
        assert!(
            settings
                .audit_model([0.0; 3], [1.0; 3], None)
                .unwrap()
                .display_step_exceeds_tolerance
        );
        assert_eq!(
            settings.audit_model([1.0; 3], [0.0; 3], None),
            Err(PrecisionError::InvalidBounds)
        );
        assert_eq!(
            settings.audit_model([f64::NAN; 3], [0.0; 3], None),
            Err(PrecisionError::InvalidBounds)
        );
        assert_eq!(
            settings.audit_model([-f64::MAX; 3], [f64::MAX; 3], None),
            Err(PrecisionError::Overflow)
        );
        assert_eq!(
            settings.audit_model([0.0; 3], [1.0; 3], Some(0.0)),
            Err(PrecisionError::InvalidFeatureSize)
        );
        let tiny = settings
            .audit_model([0.0; 3], [1e-9, 0.0, 0.0], Some(1e-9))
            .unwrap();
        assert!(tiny.feature_at_or_below_tolerance);
        assert!(tiny.extent_at_or_below_tolerance);
        assert!(!tiny.outside_kernel_coordinate_limit);
    }

    #[test]
    fn bounds_conversion_rejects_collapsed_or_distorted_separations() {
        let inch = DocumentSettings::default().with_length_unit(LengthUnit::Inch);
        assert_eq!(
            inch.to_model_bounds([-1.0, 0.0, 0.0], [1.0, 2.0, 0.0])
                .unwrap(),
            ([-25.4, 0.0, 0.0], [25.4, 50.8, 0.0])
        );
        let a = 1e12_f64;
        let b = a.next_up();
        assert_eq!(
            inch.to_model_bounds([a, 0.0, 0.0], [b, 0.0, 0.0]),
            Err(PrecisionError::PrecisionLoss)
        );
        let cm = DocumentSettings::default().with_length_unit(LengthUnit::Cm);
        assert_eq!(
            cm.to_model_bounds([a, 0.0, 0.0], [b, 0.0, 0.0]),
            Err(PrecisionError::PrecisionLoss)
        );
        assert_eq!(
            cm.to_model_bounds([1.0; 3], [0.0; 3]),
            Err(PrecisionError::InvalidBounds)
        );
    }

    #[test]
    fn legacy_v1_project_stays_in_canonical_units() {
        use crate::persistence::decode_project;

        let project = decode_project(include_bytes!(
            "../../examples/reality/12-precision-block.morph"
        ))
        .unwrap();
        let original = serde_json::to_vec(&project).unwrap();
        let inch = DocumentSettings::default().with_length_unit(LengthUnit::Inch);
        let label = inch.format_length(25.4).unwrap();
        assert_eq!(label, "1.000000 in");
        assert_eq!(serde_json::to_vec(&project).unwrap(), original);
        let reopened = decode_project(&original).unwrap();
        assert_eq!(project, reopened);
        let value = serde_json::to_value(&reopened).unwrap();
        assert!(value.get("length_unit").is_none());
        assert_eq!(DocumentSettings::default().length_unit(), LengthUnit::Mm);
    }

    #[test]
    fn mixed_units_and_missing_unit_are_explicit() {
        let settings = DocumentSettings::default().with_length_unit(LengthUnit::Cm);
        let audit = settings.audit_input_units(&[
            Some(LengthUnit::Cm),
            Some(LengthUnit::Mm),
            None,
            Some(LengthUnit::Inch),
        ]);
        assert_eq!(audit.missing, 1);
        assert_eq!(audit.different_from_document, 2);
        assert!(audit.mixed_known_units);
        assert!(
            !settings
                .audit_input_units(&[Some(LengthUnit::M); 2])
                .mixed_known_units
        );
        assert_eq!(
            settings
                .input_length_mm(2.0, Some(LengthUnit::Inch))
                .unwrap(),
            50.8
        );
        assert_eq!(
            settings.input_length_mm(2.0, None),
            Err(PrecisionError::MissingSourceUnit)
        );
        assert_eq!(settings.to_model_length(2.0).unwrap(), 20.0);
        assert_eq!(
            super::super::parse_numeric_input("2cm", Unit::Mm).unwrap(),
            settings.to_model_length(2.0).unwrap()
        );
    }
}
