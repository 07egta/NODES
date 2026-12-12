//! Read-only drafting annotations in a projected model plane (mm), laid out in paper mm.
//! These are not driving sketch constraints. Call layout with the current feature snapshot;
//! no cached measured value is retained when a source disappears or changes type.
use solidcraft_geom::drawing_view::ViewFrame;
use solidcraft_geom::paper::{MAX_COORDINATE_MM, MAX_LINE_MM};
use solidcraft_geom::{EPS, Seg2, Vec2};
use solidcraft_sketch::{DimFrame, DimLayout, dim_layout};

const MAX_MODEL_MM: f64 = 1e12;
const MAX_TEXT_BYTES: usize = 4096;
const MAX_SERIES: usize = 256;

/// The caller owns persistent identity and must not reuse an ID for a different feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FeatureId {
    pub object: u64,
    pub feature: u64,
}

/// Resolved in the view's model plane, not in paper coordinates. Circular data must
/// describe a true circle in that plane; an obliquely projected circle is not circular.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feature {
    Point(Vec2),
    Circle {
        center: Vec2,
        radius: f64,
        /// Optional CCW arc start and positive sweep in radians.
        arc: Option<(f64, f64)>,
    },
}

impl Feature {
    /// Endpoints of an existing projected drawing/section segment.
    pub fn segment_start(segment: &Seg2) -> Self {
        Self::Point(segment.start())
    }

    pub fn segment_end(segment: &Seg2) -> Self {
        Self::Point(segment.end())
    }

    /// Reuse exact circular segments, never infer a circle from tessellation.
    /// Clockwise source arcs are converted to the same CCW geometric interval.
    pub fn circular_segment(segment: &Seg2) -> Result<Self> {
        let Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        } = *segment
        else {
            return Err(DraftError::InvalidGeometry);
        };
        model(center)?;
        if !(EPS..=MAX_MODEL_MM).contains(&radius)
            || !start.is_finite()
            || !(EPS..=std::f64::consts::TAU).contains(&sweep.abs())
        {
            return Err(DraftError::InvalidGeometry);
        }
        let start = start.rem_euclid(std::f64::consts::TAU);
        let start = if sweep < 0.0 {
            (start + sweep).rem_euclid(std::f64::consts::TAU)
        } else {
            start
        };
        Ok(Self::Circle {
            center,
            radius,
            arc: Some((start, sweep.abs())),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointRef {
    Fixed(Vec2),
    Feature(FeatureId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinearMode {
    Aligned,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleMode {
    Minor,
    CounterClockwise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinearSeries {
    Chain,
    Baseline,
}

/// A dimensional tolerance in the *displayed* unit (mm or degrees).
/// Deviation uses signed offsets; lower must be <= upper.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tolerance {
    #[default]
    None,
    Symmetric(f64),
    Deviation {
        lower: f64,
        upper: f64,
    },
    Limits {
        lower: f64,
        upper: f64,
    },
}

/// Reusable annotation style. Sizes are in paper mm, not model mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub text_height_mm: f64,
    pub arrow_mm: f64,
    pub line_width_mm: f64,
    pub length_decimals: usize,
    pub angle_decimals: usize,
    pub tolerance_decimals: usize,
    pub suppress_trailing_zeros: bool,
    pub prefix: String,
    pub length_suffix: String,
    pub tolerance: Tolerance,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            text_height_mm: 3.5,
            arrow_mm: 2.5,
            line_width_mm: 0.25,
            length_decimals: 2,
            angle_decimals: 1,
            tolerance_decimals: 2,
            suppress_trailing_zeros: false,
            prefix: String::new(),
            length_suffix: " mm".into(),
            tolerance: Tolerance::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureUnit {
    Millimetre,
    Degree,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    Linear {
        start: PointRef,
        end: PointRef,
        mode: LinearMode,
        /// Signed offset from the midpoint in paper mm, perpendicular to the dimension.
        offset_mm: f64,
    },
    Angular {
        vertex: PointRef,
        start: PointRef,
        end: PointRef,
        mode: AngleMode,
        radius_mm: f64,
    },
    Radial {
        circle: FeatureId,
        diameter: bool,
        /// Paper direction in radians and additional clearance beyond the rim.
        angle: f64,
        clearance_mm: f64,
    },
    Ordinate {
        datum: PointRef,
        feature: PointRef,
        axis: Axis,
        /// Relative paper-space end of the two-leg leader.
        leader_mm: Vec2,
    },
    Leader {
        anchor: PointRef,
        elbow_mm: Vec2,
        end_mm: Vec2,
        text: String,
    },
    Text {
        anchor: PointRef,
        offset_mm: Vec2,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DraftError {
    InvalidStyle,
    InvalidText,
    InvalidGeometry,
    MissingFeature(FeatureId),
    WrongFeatureType(FeatureId),
    Degenerate,
    OutOfPaperRange,
    InvalidTextMetrics,
    TooManyDimensions,
}

impl std::fmt::Display for DraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStyle => f.write_str("寸法スタイルが無効です"),
            Self::InvalidText => f.write_str("注釈文字が無効です"),
            Self::InvalidGeometry => f.write_str("参照形状が無効です"),
            Self::MissingFeature(id) => write!(f, "参照形状がありません: {id:?}"),
            Self::WrongFeatureType(id) => write!(f, "参照形状の種類が変わりました: {id:?}"),
            Self::Degenerate => f.write_str("寸法を定義できない退化形状です"),
            Self::OutOfPaperRange => f.write_str("用紙座標の範囲または精度を超えました"),
            Self::InvalidTextMetrics => f.write_str("文字の表示範囲が無効です"),
            Self::TooManyDimensions => f.write_str("寸法の個数が上限を超えました"),
        }
    }
}

impl std::error::Error for DraftError {}

type Result<T> = std::result::Result<T, DraftError>;

/// Consumer draws polylines, arrow tips/directions and text using the stated
/// paper sizes. Text stays horizontal; glyph generation belongs to the consumer.
#[derive(Clone, Debug, PartialEq)]
pub struct DraftLayout {
    pub measured: Option<(f64, MeasureUnit)>,
    pub label: String,
    pub geometry: DimLayout,
    pub text_height_mm: f64,
    pub arrow_mm: f64,
    pub line_width_mm: f64,
}

fn bounded(v: Vec2, max: f64) -> bool {
    v.is_finite() && v.x.abs() <= max && v.y.abs() <= max
}

fn paper(p: Vec2) -> Result<Vec2> {
    if bounded(p, MAX_COORDINATE_MM) {
        Ok(p)
    } else {
        Err(DraftError::OutOfPaperRange)
    }
}

fn model(p: Vec2) -> Result<Vec2> {
    if bounded(p, MAX_MODEL_MM) {
        Ok(p)
    } else {
        Err(DraftError::InvalidGeometry)
    }
}

fn unit(v: Vec2) -> Result<Vec2> {
    v.normalized().ok_or(DraftError::Degenerate)
}

fn resolve(point: PointRef, source: &impl Fn(FeatureId) -> Option<Feature>) -> Result<Vec2> {
    let p = match point {
        PointRef::Fixed(p) => p,
        PointRef::Feature(id) => match source(id) {
            Some(Feature::Point(p)) => p,
            Some(_) => return Err(DraftError::WrongFeatureType(id)),
            None => return Err(DraftError::MissingFeature(id)),
        },
    };
    model(p)
}

fn project(view: &ViewFrame, point: Vec2) -> Result<Vec2> {
    paper(view.paper_map().apply(point))
}

/// Refuse a collapsed or materially distorted paper-space difference.
fn check_projection(view: &ViewFrame, delta: Vec2, mapped: Vec2) -> Result<()> {
    let expected = delta * view.scale().factor();
    if (expected - mapped).len() > EPS + 1e-9 * expected.len()
        || (expected.len() > EPS && mapped.len() <= EPS)
    {
        Err(DraftError::OutOfPaperRange)
    } else {
        Ok(())
    }
}

fn plain_text(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_TEXT_BYTES && s.chars().all(|c| !c.is_control() || c == '\n')
}

fn affix(s: &str) -> bool {
    s.len() <= 256 && s.chars().all(|c| !c.is_control())
}

fn valid_deviation(lower: f64, upper: f64) -> bool {
    lower.is_finite()
        && upper.is_finite()
        && lower <= upper
        && lower.abs() <= MAX_MODEL_MM
        && upper.abs() <= MAX_MODEL_MM
}

impl Style {
    pub fn validate(&self) -> Result<()> {
        let positive_size = |v: f64| v.is_finite() && (0.01..=100.0).contains(&v);
        let tol = match self.tolerance {
            Tolerance::None => true,
            Tolerance::Symmetric(v) => (0.0..=MAX_MODEL_MM).contains(&v),
            Tolerance::Deviation { lower, upper } | Tolerance::Limits { lower, upper } => {
                valid_deviation(lower, upper)
            }
        };
        if !positive_size(self.text_height_mm)
            || !positive_size(self.arrow_mm)
            || !(0.01..=MAX_LINE_MM).contains(&self.line_width_mm)
            || self.length_decimals > 12
            || self.angle_decimals > 12
            || self.tolerance_decimals > 12
            || !affix(&self.prefix)
            || !affix(&self.length_suffix)
            || !tol
        {
            return Err(DraftError::InvalidStyle);
        }
        Ok(())
    }

    fn decimal(&self, value: f64, precision: usize) -> String {
        let mut s = format!("{value:.precision$}");
        if self.suppress_trailing_zeros && s.contains('.') {
            s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
        }
        // Never display negative zero after rounding.
        if s.starts_with('-') && s[1..].bytes().all(|b| b == b'0' || b == b'.') {
            s.remove(0);
        }
        s
    }

    fn signed(&self, value: f64) -> String {
        let magnitude = self.decimal(value.abs(), self.tolerance_decimals);
        let zero = magnitude.bytes().all(|b| b == b'0' || b == b'.');
        let sign = if value < 0.0 && !zero { "-" } else { "+" };
        format!("{sign}{magnitude}")
    }

    fn label(&self, value: f64, unit: MeasureUnit, symbol: &str) -> Result<String> {
        if !value.is_finite() || value < 0.0 {
            return Err(DraftError::InvalidGeometry);
        }
        let (precision, suffix) = match unit {
            MeasureUnit::Millimetre => (self.length_decimals, self.length_suffix.as_str()),
            MeasureUnit::Degree => (self.angle_decimals, "°"),
        };
        let nominal = self.decimal(value, precision);
        let body = match self.tolerance {
            Tolerance::None => format!("{symbol}{nominal}"),
            Tolerance::Symmetric(v) => {
                format!(
                    "{symbol}{nominal} ±{}",
                    self.decimal(v, self.tolerance_decimals)
                )
            }
            Tolerance::Deviation { lower, upper } => {
                format!(
                    "{symbol}{nominal} {}/{}",
                    self.signed(upper),
                    self.signed(lower)
                )
            }
            Tolerance::Limits { lower, upper } => {
                let hi = value + upper;
                let lo = value + lower;
                if !hi.is_finite() || !lo.is_finite() || lo < 0.0 {
                    return Err(DraftError::InvalidStyle);
                }
                format!(
                    "{symbol}{} / {symbol}{}",
                    self.decimal(hi, self.tolerance_decimals),
                    self.decimal(lo, self.tolerance_decimals)
                )
            }
        };
        Ok(format!("{}{body}{suffix}", self.prefix))
    }
}

fn half_extent(half: Vec2, dir: Vec2) -> f64 {
    half.x * dir.x.abs() + half.y * dir.y.abs()
}

fn text_half(label: &str, style: &Style, measure: &impl Fn(&str, f64) -> Vec2) -> Result<Vec2> {
    if !plain_text(label) {
        return Err(DraftError::InvalidText);
    }
    let half = measure(label, style.text_height_mm);
    if !bounded(half, MAX_COORDINATE_MM) || half.x <= 0.0 || half.y <= 0.0 {
        return Err(DraftError::InvalidTextMetrics);
    }
    Ok(half)
}

fn line_direction(mode: LinearMode, delta: Vec2) -> Result<Vec2> {
    match mode {
        LinearMode::Aligned => unit(delta),
        LinearMode::Horizontal => Ok(Vec2::X),
        LinearMode::Vertical => Ok(Vec2::Y),
    }
}

fn gap(style: &Style) -> f64 {
    // Matches the existing sketch dimension layout's gap/arrow ratio.
    style.arrow_mm / 3.0
}

fn leader_layout(
    anchor: Vec2,
    elbow: Vec2,
    end: Vec2,
    half: Vec2,
    style: &Style,
) -> Result<DimLayout> {
    let first = unit(elbow - anchor)?;
    let last = unit(end - elbow)?;
    let text = end + last * (half_extent(half, last) + gap(style));
    Ok(DimLayout {
        lines: vec![vec![anchor, elbow, end]],
        arrows: vec![(anchor, -first)],
        text,
    })
}

impl Annotation {
    /// Resolve live feature IDs on every call. Missing/type-changed references return errors,
    /// never a last-known nominal value. The view and resolver must represent the same revision.
    /// The text callback returns actual half extents in paper mm (including multiline text).
    pub fn layout(
        &self,
        view: &ViewFrame,
        source: &impl Fn(FeatureId) -> Option<Feature>,
        style: &Style,
        measure: &impl Fn(&str, f64) -> Vec2,
    ) -> Result<DraftLayout> {
        style.validate()?;
        let px = style.arrow_mm / 9.0;
        let (measured, label, geometry, half) = match self {
            Self::Linear {
                start,
                end,
                mode,
                offset_mm,
            } => {
                let a = resolve(*start, source)?;
                let b = resolve(*end, source)?;
                let dir = line_direction(*mode, b - a)?;
                let value = (b - a).dot(dir).abs();
                let p0 = project(view, a)?;
                let p1 = project(view, b)?;
                check_projection(view, b - a, p1 - p0)?;
                let span = (p1 - p0).dot(dir).abs();
                if value <= EPS || span <= EPS {
                    return Err(DraftError::Degenerate);
                }
                if !offset_mm.is_finite() || offset_mm.abs() > MAX_COORDINATE_MM {
                    return Err(DraftError::OutOfPaperRange);
                }
                let label = style.label(value, MeasureUnit::Millimetre, "")?;
                let half = text_half(&label, style, measure)?;
                let frame = DimFrame::Linear { p0, p1, dir };
                let mut geometry = dim_layout(&frame, Some(Vec2::new(0.0, *offset_mm)), px, half);
                // The short-span branch draws an unbroken dimension line. Move the
                // label clear of it, rather than obscuring the dimension value.
                if span <= 2.0 * style.arrow_mm + 2.0 * (half_extent(half, dir) + gap(style)) {
                    let n = dir.perp();
                    let side = if *offset_mm < 0.0 { -1.0 } else { 1.0 };
                    geometry.text += n * (side * (half_extent(half, n) + gap(style)));
                }
                (
                    Some((value, MeasureUnit::Millimetre)),
                    label,
                    geometry,
                    half,
                )
            }
            Self::Angular {
                vertex,
                start,
                end,
                mode,
                radius_mm,
            } => {
                let v = resolve(*vertex, source)?;
                let a = resolve(*start, source)?;
                let b = resolve(*end, source)?;
                let mut d0 = unit(a - v)?;
                let d1 = unit(b - v)?;
                let mut sweep = d0
                    .cross(d1)
                    .atan2(d0.dot(d1))
                    .rem_euclid(std::f64::consts::TAU);
                if *mode == AngleMode::Minor && sweep > std::f64::consts::PI {
                    d0 = d1;
                    sweep = std::f64::consts::TAU - sweep;
                }
                if sweep <= EPS || std::f64::consts::TAU - sweep <= EPS {
                    return Err(DraftError::Degenerate);
                }
                if !(style.arrow_mm..=MAX_COORDINATE_MM).contains(radius_mm) {
                    return Err(DraftError::OutOfPaperRange);
                }
                let vertex = project(view, v)?;
                check_projection(view, a - v, project(view, a)? - vertex)?;
                check_projection(view, b - v, project(view, b)? - vertex)?;
                let value = sweep.to_degrees();
                let label = style.label(value, MeasureUnit::Degree, "")?;
                let half = text_half(&label, style, measure)?;
                let mid = Vec2::from_angle(d0.angle() + sweep * 0.5);
                let frame = DimFrame::Angular { vertex, d0, sweep };
                let mut geometry = dim_layout(&frame, Some(mid * *radius_mm), px, half);
                // Existing angular arc remains intact; keep the label outside it.
                geometry.text = vertex + mid * (*radius_mm + half_extent(half, mid) + gap(style));
                (Some((value, MeasureUnit::Degree)), label, geometry, half)
            }
            Self::Radial {
                circle,
                diameter,
                angle,
                clearance_mm,
            } => {
                let (center, radius, arc) = match source(*circle) {
                    Some(Feature::Circle {
                        center,
                        radius,
                        arc,
                    }) => (model(center)?, radius, arc),
                    Some(_) => return Err(DraftError::WrongFeatureType(*circle)),
                    None => return Err(DraftError::MissingFeature(*circle)),
                };
                if !(EPS..=MAX_MODEL_MM).contains(&radius)
                    || arc.is_some_and(|(start, sweep)| {
                        !start.is_finite()
                            || start.abs() > std::f64::consts::TAU
                            || !(EPS..=std::f64::consts::TAU).contains(&sweep)
                    })
                    || !angle.is_finite()
                    || angle.abs() > std::f64::consts::TAU
                    || !(0.0..=MAX_COORDINATE_MM).contains(clearance_mm)
                {
                    return Err(DraftError::InvalidGeometry);
                }
                let center = project(view, center)?;
                let paper_radius = radius * view.scale().factor();
                if !(EPS..=MAX_COORDINATE_MM).contains(&paper_radius) {
                    return Err(DraftError::OutOfPaperRange);
                }
                let value = if *diameter { 2.0 * radius } else { radius };
                let label = style.label(
                    value,
                    MeasureUnit::Millimetre,
                    if *diameter { "Ø" } else { "R" },
                )?;
                let half = text_half(&label, style, measure)?;
                let dir = Vec2::from_angle(*angle);
                let frame = DimFrame::Radial {
                    center,
                    radius: paper_radius,
                    diameter: *diameter,
                    arc,
                };
                let offset =
                    dir * (paper_radius + *clearance_mm + half_extent(half, dir) + gap(style));
                let geometry = dim_layout(&frame, Some(offset), px, half);
                (
                    Some((value, MeasureUnit::Millimetre)),
                    label,
                    geometry,
                    half,
                )
            }
            Self::Ordinate {
                datum,
                feature,
                axis,
                leader_mm,
            } => {
                let datum = resolve(*datum, source)?;
                let feature = resolve(*feature, source)?;
                let delta = feature - datum;
                let value = match axis {
                    Axis::X => delta.x.abs(),
                    Axis::Y => delta.y.abs(),
                };
                let label = style.label(value, MeasureUnit::Millimetre, "")?;
                let half = text_half(&label, style, measure)?;
                let anchor = project(view, feature)?;
                check_projection(view, delta, anchor - project(view, datum)?)?;
                let elbow = match axis {
                    Axis::X => Vec2::new(0.0, leader_mm.y),
                    Axis::Y => Vec2::new(leader_mm.x, 0.0),
                };
                let geometry =
                    leader_layout(anchor, anchor + elbow, anchor + *leader_mm, half, style)?;
                (
                    Some((value, MeasureUnit::Millimetre)),
                    label,
                    geometry,
                    half,
                )
            }
            Self::Leader {
                anchor,
                elbow_mm,
                end_mm,
                text,
            } => {
                let anchor = project(view, resolve(*anchor, source)?)?;
                let half = text_half(text, style, measure)?;
                let geometry =
                    leader_layout(anchor, anchor + *elbow_mm, anchor + *end_mm, half, style)?;
                (None, text.clone(), geometry, half)
            }
            Self::Text {
                anchor,
                offset_mm,
                text,
            } => {
                let anchor = project(view, resolve(*anchor, source)?)?;
                let half = text_half(text, style, measure)?;
                let geometry = DimLayout {
                    text: anchor + *offset_mm,
                    ..DimLayout::default()
                };
                (None, text.clone(), geometry, half)
            }
        };
        for p in geometry.lines.iter().flatten() {
            paper(*p)?;
        }
        for (tip, direction) in &geometry.arrows {
            paper(*tip)?;
            if !direction.is_finite() || (direction.len() - 1.0).abs() > 1e-8 {
                return Err(DraftError::InvalidGeometry);
            }
            paper(*tip - *direction * style.arrow_mm)?;
        }
        paper(geometry.text - half)?;
        paper(geometry.text + half)?;
        Ok(DraftLayout {
            measured,
            label,
            geometry,
            text_height_mm: style.text_height_mm,
            arrow_mm: style.arrow_mm,
            line_width_mm: style.line_width_mm,
        })
    }
}

/// Construct a bounded chain or baseline series. Offsets are relative to each
/// pair's midpoint; use a collinear row for a common dimension line.
pub fn linear_series(
    points: &[PointRef],
    mode: LinearMode,
    series: LinearSeries,
    offset_mm: f64,
    spacing_mm: f64,
) -> Result<Vec<Annotation>> {
    if points.len() < 2 {
        return Err(DraftError::Degenerate);
    }
    if points.len() > MAX_SERIES + 1 {
        return Err(DraftError::TooManyDimensions);
    }
    if !offset_mm.is_finite() || !(0.0..=MAX_COORDINATE_MM).contains(&spacing_mm) {
        return Err(DraftError::OutOfPaperRange);
    }
    let side = if offset_mm < 0.0 { -1.0 } else { 1.0 };
    let mut result = Vec::with_capacity(points.len() - 1);
    for (i, pair) in points.windows(2).enumerate() {
        let (start, offset) = match series {
            LinearSeries::Chain => (pair[0], offset_mm),
            LinearSeries::Baseline => (points[0], offset_mm + side * spacing_mm * i as f64),
        };
        if offset.abs() > MAX_COORDINATE_MM {
            return Err(DraftError::OutOfPaperRange);
        }
        result.push(Annotation::Linear {
            start,
            end: pair[1],
            mode,
            offset_mm: offset,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solidcraft_geom::drawing_view::{NamedView, Scale};

    fn p(x: f64, y: f64) -> PointRef {
        PointRef::Fixed(Vec2::new(x, y))
    }

    fn view() -> ViewFrame {
        ViewFrame::new(
            NamedView::Top.basis(),
            Scale::new(1.0, 2.0).unwrap(),
            Vec2::ZERO,
            Vec2::new(100.0, 100.0),
        )
        .unwrap()
    }

    fn metrics(s: &str, height: f64) -> Vec2 {
        // Fixed test oracle for an axis-aligned text box; no claim about real fonts.
        Vec2::new(s.chars().count() as f64 * height * 0.25, height * 0.5)
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-8, "{a} != {b}");
    }

    fn linear(mode: LinearMode, end: PointRef) -> Annotation {
        Annotation::Linear {
            start: p(0.0, 0.0),
            end,
            mode,
            offset_mm: 12.0,
        }
    }

    #[test]
    fn projected_linear_values_do_not_follow_paper_scale() {
        for (mode, expected) in [
            (LinearMode::Aligned, 100.0),
            (LinearMode::Horizontal, 60.0),
            (LinearMode::Vertical, 80.0),
        ] {
            let result = linear(mode, p(60.0, 80.0))
                .layout(&view(), &|_| None, &Style::default(), &metrics)
                .unwrap();
            near(result.measured.unwrap().0, expected);
            assert_eq!(result.geometry.arrows.len(), 2);
        }
        let r = linear(LinearMode::Horizontal, p(100.0, 0.0))
            .layout(&view(), &|_| None, &Style::default(), &metrics)
            .unwrap();
        near(r.geometry.text.x, 125.0);
        near(r.geometry.text.y, 112.0);
        near(r.geometry.arrows[0].0.x, 100.0);
        near(r.geometry.arrows[1].0.x, 150.0);
    }

    #[test]
    fn small_linear_span_puts_label_clear_of_line() {
        let r = linear(LinearMode::Horizontal, p(1.0, 0.0))
            .layout(&view(), &|_| None, &Style::default(), &metrics)
            .unwrap();
        assert!(r.geometry.text.y - 1.75 > 112.0);
        near(r.geometry.arrows[1].0.x - r.geometry.arrows[0].0.x, 0.5);
    }

    #[test]
    fn angular_minor_and_reflex() {
        for (mode, expected) in [
            (AngleMode::Minor, 90.0),
            (AngleMode::CounterClockwise, 270.0),
        ] {
            let a = Annotation::Angular {
                vertex: p(0.0, 0.0),
                start: p(10.0, 0.0),
                end: p(0.0, -20.0),
                mode,
                radius_mm: 20.0,
            };
            let r = a
                .layout(&view(), &|_| None, &Style::default(), &metrics)
                .unwrap();
            near(r.measured.unwrap().0, expected);
            assert_eq!(r.geometry.arrows.len(), 2);
            for (tip, _) in r.geometry.arrows {
                near(tip.dist(Vec2::new(100.0, 100.0)), 20.0);
            }
            assert!(r.geometry.text.dist(Vec2::new(100.0, 100.0)) > 20.0);
        }
    }

    #[test]
    fn radial_value_and_rim_arrow_follow_circle_edits() {
        let id = FeatureId {
            object: 1,
            feature: 2,
        };
        for (diameter, multiplier, symbol) in [(false, 1.0, "R"), (true, 2.0, "Ø")] {
            let a = Annotation::Radial {
                circle: id,
                diameter,
                angle: 0.0,
                clearance_mm: 3.0,
            };
            for radius in [10.0, 18.0] {
                let r = a
                    .layout(
                        &view(),
                        &|key| {
                            (key == id).then_some(Feature::Circle {
                                center: Vec2::new(20.0, 0.0),
                                radius,
                                arc: Some((0.0, 1.0)),
                            })
                        },
                        &Style::default(),
                        &metrics,
                    )
                    .unwrap();
                near(r.measured.unwrap().0, radius * multiplier);
                assert!(r.label.starts_with(symbol));
                near(r.geometry.arrows[0].0.x, 110.0 + radius * 0.5);
                assert_eq!(r.geometry.arrows.len(), if diameter { 2 } else { 1 });
            }
        }
    }

    #[test]
    fn ordinate_is_absolute_and_independent_of_chain_error() {
        for (axis, expected, elbow) in [
            (Axis::X, 30.0, Vec2::new(85.0, 130.0)),
            (Axis::Y, 40.0, Vec2::new(95.0, 120.0)),
        ] {
            let a = Annotation::Ordinate {
                datum: p(0.0, 0.0),
                feature: p(-30.0, 40.0),
                axis,
                leader_mm: Vec2::new(10.0, 10.0),
            };
            let r = a
                .layout(&view(), &|_| None, &Style::default(), &metrics)
                .unwrap();
            near(r.measured.unwrap().0, expected);
            assert_eq!(r.geometry.lines[0][1], elbow);
        }
    }

    #[test]
    fn chain_and_baseline_series() {
        let points = [p(0.0, 0.0), p(30.0, 0.0), p(80.0, 0.0)];
        for (series, expected) in [
            (LinearSeries::Chain, [30.0, 50.0]),
            (LinearSeries::Baseline, [30.0, 80.0]),
        ] {
            let annotations =
                linear_series(&points, LinearMode::Horizontal, series, 10.0, 8.0).unwrap();
            for (a, value) in annotations.iter().zip(expected) {
                let r = a
                    .layout(&view(), &|_| None, &Style::default(), &metrics)
                    .unwrap();
                near(r.measured.unwrap().0, value);
            }
            if series == LinearSeries::Baseline {
                assert!(matches!(
                    annotations[1],
                    Annotation::Linear { offset_mm, .. } if offset_mm == 18.0
                ));
            }
        }
    }

    #[test]
    fn tolerance_styles_and_display_rounding_do_not_change_measurement() {
        for (tolerance, label) in [
            (Tolerance::None, "12.35 mm"),
            (Tolerance::Symmetric(0.1), "12.35 ±0.10 mm"),
            (
                Tolerance::Deviation {
                    lower: -0.05,
                    upper: 0.12,
                },
                "12.35 +0.12/-0.05 mm",
            ),
            (
                Tolerance::Limits {
                    lower: -0.05,
                    upper: 0.12,
                },
                "12.47 / 12.30 mm",
            ),
        ] {
            let style = Style {
                tolerance,
                ..Style::default()
            };
            let r = linear(LinearMode::Horizontal, p(12.3451, 0.0))
                .layout(&view(), &|_| None, &style, &metrics)
                .unwrap();
            assert_eq!(r.label, label);
            near(r.measured.unwrap().0, 12.3451);
        }
        let style = Style {
            suppress_trailing_zeros: true,
            ..Style::default()
        };
        assert_eq!(style.decimal(-0.00001, 2), "0");
        assert_eq!(style.decimal(10.50, 2), "10.5");
    }

    #[test]
    fn feature_changes_move_text_and_deleted_or_wrong_type_never_use_stale_values() {
        let id = FeatureId {
            object: 2,
            feature: 1,
        };
        let a = linear(LinearMode::Horizontal, PointRef::Feature(id));
        let style = Style::default();
        let run = |x| {
            a.layout(
                &view(),
                &|_| Some(Feature::Point(Vec2::new(x, 0.0))),
                &style,
                &metrics,
            )
            .unwrap()
        };
        let before = run(100.0);
        let after = run(120.0);
        near(after.measured.unwrap().0, 120.0);
        near(after.geometry.text.x - before.geometry.text.x, 5.0);
        assert_eq!(
            a.layout(&view(), &|_| None, &style, &metrics),
            Err(DraftError::MissingFeature(id))
        );
        assert_eq!(
            a.layout(
                &view(),
                &|_| Some(Feature::Circle {
                    center: Vec2::ZERO,
                    radius: 5.0,
                    arc: None
                }),
                &style,
                &metrics
            ),
            Err(DraftError::WrongFeatureType(id))
        );
    }

    #[test]
    fn unicode_leader_and_text_use_paper_offsets() {
        let a = Annotation::Leader {
            anchor: p(20.0, 0.0),
            elbow_mm: Vec2::new(0.0, 10.0),
            end_mm: Vec2::new(10.0, 10.0),
            text: "穴加工".into(),
        };
        let r = a
            .layout(&view(), &|_| None, &Style::default(), &metrics)
            .unwrap();
        assert_eq!(r.label, "穴加工");
        assert_eq!(r.measured, None);
        assert_eq!(r.geometry.arrows[0], (Vec2::new(110.0, 100.0), -Vec2::Y));
        assert!(r.geometry.text.x > 120.0);
        let a = Annotation::Text {
            anchor: p(20.0, 0.0),
            offset_mm: Vec2::new(3.0, 4.0),
            text: "仕上げ\n注意".into(),
        };
        let r = a
            .layout(&view(), &|_| None, &Style::default(), &metrics)
            .unwrap();
        assert_eq!(r.geometry.text, Vec2::new(113.0, 104.0));
        assert!(r.geometry.lines.is_empty());
    }

    #[test]
    fn exact_arc_adapter_handles_clockwise_input() {
        let arc = Seg2::Arc {
            center: Vec2::new(2.0, 3.0),
            radius: 10.0,
            start: std::f64::consts::FRAC_PI_2,
            sweep: -std::f64::consts::FRAC_PI_2,
        };
        assert_eq!(Feature::segment_start(&arc), Feature::Point(arc.start()));
        assert_eq!(Feature::segment_end(&arc), Feature::Point(arc.end()));
        let feature = Feature::circular_segment(&arc).unwrap();
        assert_eq!(
            feature,
            Feature::Circle {
                center: Vec2::new(2.0, 3.0),
                radius: 10.0,
                arc: Some((0.0, std::f64::consts::FRAC_PI_2)),
            }
        );
    }

    #[test]
    fn invalid_inputs_fail_closed() {
        let a = linear(LinearMode::Horizontal, p(0.0, 10.0));
        let style = Style::default();
        assert_eq!(
            a.layout(&view(), &|_| None, &style, &metrics),
            Err(DraftError::Degenerate)
        );
        let a = linear(LinearMode::Aligned, p(f64::NAN, 0.0));
        assert_eq!(
            a.layout(&view(), &|_| None, &style, &metrics),
            Err(DraftError::InvalidGeometry)
        );
        let a = linear(LinearMode::Aligned, p(10.0, 0.0));
        let bad = Style {
            arrow_mm: f64::INFINITY,
            ..Style::default()
        };
        assert_eq!(
            a.layout(&view(), &|_| None, &bad, &metrics),
            Err(DraftError::InvalidStyle)
        );
        assert_eq!(
            a.layout(&view(), &|_| None, &style, &|_, _| Vec2::ZERO),
            Err(DraftError::InvalidTextMetrics)
        );
        assert_eq!(
            linear_series(
                &[p(0.0, 0.0); 258],
                LinearMode::Aligned,
                LinearSeries::Chain,
                10.0,
                2.0
            ),
            Err(DraftError::TooManyDimensions)
        );
    }
}
