//! Independent spatial deformation maps. Coordinates and offsets are in model units.
//! Non-identity curve deformation is a sampled approximation, not exact NURBS.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use crate::engine::{
    cancelled, checked_size, cross, dot, finite_point, length, sub, validate_mesh,
};
use crate::model::{Curve, Mesh, Value};
use std::f64::consts::TAU;
use std::sync::Arc;

type Point = [f64; 3];
type Result<T> = std::result::Result<T, String>;

const MIN_JACOBIAN: f64 = 1e-8;

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: Point, s: f64) -> Point {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn norm(a: Point) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn finite(a: Point) -> bool {
    a.into_iter().all(f64::is_finite)
}

fn unit(a: Point) -> Result<Point> {
    let max = a.into_iter().map(f64::abs).fold(0., f64::max);
    if !finite(a) || max == 0. {
        return Err("変形の座標軸が無効です。".into());
    }
    // Component-wise division is safe even for subnormal vectors.
    let p = a.map(|v| v / max);
    Ok(scale(p, 1. / length(p)))
}

/// Right-handed orthonormal local frame. Local Z is the deformation axis.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    origin: Point,
    x: Point,
    y: Point,
    z: Point,
}

impl Frame {
    /// Axis and transverse hint need not have unit length; parallel hints are rejected.
    pub fn new(origin: Point, axis: Point, x_hint: Point) -> Result<Self> {
        if !finite_point(origin) {
            return Err("変形の原点が無効です。".into());
        }
        let z = unit(axis)?;
        let transverse = cross(z, unit(x_hint)?);
        if length(transverse) <= 1e-12 {
            return Err("変形の座標軸が平行です。".into());
        }
        let y = unit(transverse)?;
        let x = unit(cross(y, z))?;
        Ok(Self { origin, x, y, z })
    }

    pub const fn world() -> Self {
        Self {
            origin: [0., 0., 0.],
            x: [1., 0., 0.],
            y: [0., 1., 0.],
            z: [0., 0., 1.],
        }
    }

    fn local(self, p: Point) -> Point {
        let d = sub(p, self.origin);
        [dot(d, self.x), dot(d, self.y), dot(d, self.z)]
    }

    // Apply a displacement, rather than reconstructing the original position from
    // its projection. This preserves fixed points and reduces round-trip error.
    fn displace(self, p: Point, d: Point) -> Result<Point> {
        let q = add(
            p,
            add(
                scale(self.x, d[0]),
                add(scale(self.y, d[1]), scale(self.z, d[2])),
            ),
        );
        if finite_point(q) {
            Ok(q)
        } else {
            Err("変形後の座標が無効です。".into())
        }
    }
}

/// How twist, taper or stretch progresses between the two axial bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Linear,
    /// Cubic smoothstep: zero profile derivative at both ends.
    Smooth,
}

impl Profile {
    fn at(self, t: f64) -> f64 {
        match self {
            Self::Linear => t,
            Self::Smooth => t * t * (3. - 2. * t),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum AxialKind {
    /// Circular centreline, bending from local +Z toward local +X.
    Bend { radians: f64 },
    /// Rotation around local +Z, measured from the start bound.
    Twist { radians: f64 },
    /// Uniform radial scale at the two bounds.
    Taper { start_scale: f64, end_scale: f64 },
    /// Axial scale averaged across the interval; outside the interval the
    /// near side is fixed and the far side translates without further strain.
    Stretch { factor: f64 },
}

/// Validated axial deformation. Outside the interval, bend uses tangent
/// extensions, twist/taper hold their endpoint parameters, and stretch
/// translates the distal region. The start region is fixed when its scale is 1.
/// Strength interpolates the deformation parameters from identity, not points.
#[derive(Clone, Copy, Debug)]
pub struct AxialMap {
    frame: Frame,
    start: f64,
    end: f64,
    span: f64,
    kind: AxialKind,
    profile: Profile,
}

impl AxialMap {
    pub fn new(
        frame: Frame,
        start: f64,
        end: f64,
        kind: AxialKind,
        profile: Profile,
        strength: f64,
    ) -> Result<Self> {
        let span = end - start;
        if !start.is_finite() || !end.is_finite() || !span.is_finite() || span <= 0. {
            return Err("変形区間の長さが無効です。".into());
        }
        if !(0. ..=1.).contains(&strength) {
            return Err("変形の強さは 0〜1 にしてください。".into());
        }
        let kind = match kind {
            AxialKind::Bend { radians } => {
                if !radians.is_finite() || profile != Profile::Linear {
                    return Err("円弧曲げには有限角度と線形プロファイルが必要です。".into());
                }
                let radians = radians * strength;
                if radians.abs() >= TAU {
                    return Err("一周以上の曲げは重なります。".into());
                }
                AxialKind::Bend { radians }
            }
            AxialKind::Twist { radians } => {
                if !radians.is_finite() {
                    return Err("ねじり角が無効です。".into());
                }
                AxialKind::Twist {
                    radians: radians * strength,
                }
            }
            AxialKind::Taper {
                start_scale,
                end_scale,
            } => {
                if !start_scale.is_finite() || !end_scale.is_finite() {
                    return Err("テーパーの倍率が無効です。".into());
                }
                let start_scale = 1. + (start_scale - 1.) * strength;
                let end_scale = 1. + (end_scale - 1.) * strength;
                if start_scale.min(end_scale) <= MIN_JACOBIAN {
                    return Err("テーパーで断面が潰れるか反転します。".into());
                }
                AxialKind::Taper {
                    start_scale,
                    end_scale,
                }
            }
            AxialKind::Stretch { factor } => {
                if !factor.is_finite() {
                    return Err("伸縮倍率が無効です。".into());
                }
                let factor = 1. + (factor - 1.) * strength;
                // smoothstep has max derivative 1.5; compression may otherwise
                // reverse the axial direction even with a positive endpoint scale.
                let max_slope = if profile == Profile::Smooth { 1.5 } else { 1. };
                if 1. + (factor - 1.).min(0.) * max_slope <= MIN_JACOBIAN {
                    return Err("伸縮で変形区間が潰れるか反転します。".into());
                }
                AxialKind::Stretch { factor }
            }
        };
        Ok(Self {
            frame,
            start,
            end,
            span,
            kind,
            profile,
        })
    }

    fn identity(&self) -> bool {
        match self.kind {
            AxialKind::Bend { radians } | AxialKind::Twist { radians } => radians == 0.,
            AxialKind::Taper {
                start_scale,
                end_scale,
            } => start_scale == 1. && end_scale == 1.,
            AxialKind::Stretch { factor } => factor == 1.,
        }
    }

    /// Evaluate an individual model-space point. Bend checks the signed
    /// local Jacobian throughout the bent portion at the sampled radial offset.
    pub fn map_point(&self, p: Point) -> Result<Point> {
        if !finite_point(p) {
            return Err("変形前の座標が無効です。".into());
        }
        if self.identity() {
            return Ok(p);
        }
        let [x, y, z] = self.frame.local(p);
        let clamped = z.clamp(self.start, self.end);
        let t = ((clamped - self.start) / self.span).clamp(0., 1.);
        let u = self.profile.at(t);
        let d = match self.kind {
            AxialKind::Twist { radians } => {
                let (half_sin, half_cos) = (radians * u / 2.).sin_cos();
                let s = 2. * half_sin * half_cos;
                let cm1 = -2. * half_sin * half_sin;
                [x * cm1 - y * s, x * s + y * cm1, 0.]
            }
            AxialKind::Taper {
                start_scale,
                end_scale,
            } => {
                let s = (start_scale - 1.) * (1. - u) + (end_scale - 1.) * u;
                [x * s, y * s, 0.]
            }
            AxialKind::Stretch { factor } => [0., 0., (factor - 1.) * (self.span * u)],
            AxialKind::Bend { radians } => {
                if z < self.start {
                    return Ok(p);
                }
                // Choose the finite intermediate when the region is very small.
                let k = radians / self.span;
                let kx = if x == 0. {
                    0.
                } else if k.is_finite() {
                    k * x
                } else {
                    radians * (x / self.span)
                };
                if !kx.is_finite() || 1. - kx <= MIN_JACOBIAN {
                    return Err("曲げで内側が潰れるか折り返します。".into());
                }
                let theta = radians * t;
                let (sin, _) = theta.sin_cos();
                let cm1 = -2. * (theta / 2.).sin().powi(2);
                let along = clamped - self.start;
                let extension = z - clamped;
                // sin(theta)/theta-1 and (1-cos(theta))/theta are stable
                // for small bends, unlike constructing a huge circle radius.
                let (sinc_m1, cosc) = if theta.abs() < 1e-4 {
                    let t2 = theta * theta;
                    (
                        t2 * (-1. / 6. + t2 / 120.),
                        theta * (0.5 - t2 / 24. + t2 * t2 / 720.),
                    )
                } else {
                    (sin / theta - 1., -cm1 / theta)
                };
                [
                    x * cm1 + along * cosc + extension * sin,
                    0.,
                    along * sinc_m1 - x * sin + extension * cm1,
                ]
            }
        };
        if d == [0.; 3] {
            return Ok(p);
        }
        self.frame.displace(p, d)
    }

    /// Preserve mesh connectivity and curve closure; clear stale precise curve
    /// geometry for nonidentity maps. No mutation or partial result on error.
    pub fn apply(&self, value: &Value, stop: &dyn Fn() -> bool) -> Result<Value> {
        map_value(value, self.identity(), |p| self.map_point(p), stop)
    }
}

/// Boundary behavior of a trilinear displacement cage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CageBoundary {
    /// Extend the nearest boundary displacement to exterior points (C0).
    Clamp,
    /// Leave exterior and boundary points fixed; a smooth polynomial window
    /// attenuates the interior field. Corner offsets are then field coefficients,
    /// not literal movements of the boundary handles.
    Fixed,
}

/// Eight-corner local-space displacement cage. Offsets are indexed by
/// x + 2*y + 4*z, with 0 denoting the lower face and 1 the upper face.
#[derive(Clone, Copy, Debug)]
pub struct CageMap {
    frame: Frame,
    min: Point,
    max: Point,
    span: Point,
    offsets: [Point; 8],
    boundary: CageBoundary,
}

impl CageMap {
    pub fn new(
        frame: Frame,
        min: Point,
        max: Point,
        offsets: [Point; 8],
        strength: f64,
        boundary: CageBoundary,
    ) -> Result<Self> {
        let span = sub(max, min);
        if !finite(min) || !finite(max) || !finite(span) || span.iter().any(|s| *s <= 0.) {
            return Err("ケージの寸法が無効です。".into());
        }
        if !(0. ..=1.).contains(&strength) || offsets.iter().any(|p| !finite_point(*p)) {
            return Err("ケージの変位または強さが無効です。".into());
        }
        let offsets = offsets.map(|p| scale(p, strength));
        let max_offset = offsets.iter().map(|p| norm(*p)).fold(0., f64::max);
        // Each partial derivative of the trilinear field is a convex
        // combination of opposing edge differences divided by axis length.
        // A Frobenius bound < 1 implies the displacement is globally
        // Lipschitz with constant < 1, hence identity + displacement is injective.
        // For Fixed, product-rule terms include the window derivative bound 8.
        let mut bound = 0_f64;
        for (axis, width) in span.into_iter().enumerate() {
            let bit = 1 << axis;
            let mut max_edge = 0_f64;
            for (i, &offset) in offsets.iter().enumerate() {
                if i & bit == 0 {
                    max_edge = max_edge.max(norm(sub(offsets[i | bit], offset)));
                }
            }
            let extra = if boundary == CageBoundary::Fixed {
                8. * max_offset
            } else {
                0.
            };
            bound = bound.hypot((max_edge + extra) / width);
        }
        if !bound.is_finite() || bound >= 1. - MIN_JACOBIAN {
            return Err("ケージの変形が大きすぎます。折り返しのない範囲を確認できません。".into());
        }
        Ok(Self {
            frame,
            min,
            max,
            span,
            offsets,
            boundary,
        })
    }

    fn identity(&self) -> bool {
        self.offsets.iter().all(|p| *p == [0.; 3])
    }

    pub fn map_point(&self, p: Point) -> Result<Point> {
        if !finite_point(p) {
            return Err("変形前の座標が無効です。".into());
        }
        if self.identity() {
            return Ok(p);
        }
        let local = self.frame.local(p);
        if self.boundary == CageBoundary::Fixed
            && (0..3).any(|i| local[i] <= self.min[i] || local[i] >= self.max[i])
        {
            return Ok(p);
        }
        let t: Point = std::array::from_fn(|i| {
            ((local[i].clamp(self.min[i], self.max[i]) - self.min[i]) / self.span[i]).clamp(0., 1.)
        });
        let mut d = [0.; 3];
        for (i, offset) in self.offsets.into_iter().enumerate() {
            let w = t.iter().enumerate().fold(1., |w, (axis, &v)| {
                w * if i & (1 << axis) == 0 { 1. - v } else { v }
            });
            d = add(d, scale(offset, w));
        }
        if self.boundary == CageBoundary::Fixed {
            let w = t
                .into_iter()
                .map(|v| 16. * v * v * (1. - v).powi(2))
                .product();
            d = scale(d, w);
        }
        if d == [0.; 3] {
            Ok(p)
        } else {
            self.frame.displace(p, d)
        }
    }

    pub fn apply(&self, value: &Value, stop: &dyn Fn() -> bool) -> Result<Value> {
        map_value(value, self.identity(), |p| self.map_point(p), stop)
    }
}

fn points(value: &Value) -> Result<&[Point]> {
    match value {
        Value::Point(p) => Ok(std::slice::from_ref(p)),
        Value::Curve(c) => Ok(&c.points),
        Value::Mesh(m) => Ok(&m.vertices),
        _ => {
            Err("点・曲線・メッシュを接続してください。精密形状は明示的に変換してください。".into())
        }
    }
}

fn map_value(
    value: &Value,
    identity: bool,
    map: impl Fn(Point) -> Result<Point>,
    stop: &dyn Fn() -> bool,
) -> Result<Value> {
    cancelled(stop)?;
    let source = points(value)?;
    if source.is_empty() {
        return Err("形状に頂点がありません。".into());
    }
    checked_size(
        source.len(),
        if let Value::Mesh(m) = value {
            m.triangles.len()
        } else {
            0
        },
    )?;
    if identity {
        for chunk in source.chunks(256) {
            cancelled(stop)?;
            if chunk.iter().any(|p| !finite_point(*p)) {
                return Err("変形前の座標が無効です。".into());
            }
        }
        if let Value::Mesh(m) = value {
            validate_mesh(m, stop)?;
        }
        return Ok(value.clone());
    }
    let mut mapped = Vec::with_capacity(source.len());
    for (i, &p) in source.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(stop)?;
        }
        mapped.push(map(p)?);
    }
    cancelled(stop)?;
    match value {
        Value::Point(_) => Ok(Value::Point(mapped[0])),
        Value::Curve(c) => {
            let collapsed = |a: usize, b: usize| source[a] != source[b] && mapped[a] == mapped[b];
            for i in 1..source.len() {
                if i % 256 == 0 {
                    cancelled(stop)?;
                }
                if collapsed(i - 1, i) {
                    return Err("曲線の区間が変形で潰れました。".into());
                }
            }
            if c.closed && collapsed(source.len() - 1, 0) {
                return Err("閉曲線の境界が変形で潰れました。".into());
            }
            Ok(Value::Curve(Arc::new(Curve {
                points: mapped,
                closed: c.closed,
                geometry: None,
            })))
        }
        Value::Mesh(m) => {
            let result = Mesh {
                vertices: mapped,
                triangles: m.triangles.clone(),
            };
            validate_mesh(&result, stop)?;
            // Detect extreme relative collapse of a previously nondegenerate
            // facet as well as absolute zero-area failures. Not a global
            // self-intersection test or a guarantee for undersampled surfaces.
            for (i, tri) in result.triangles.iter().enumerate() {
                if i % 256 == 0 {
                    cancelled(stop)?;
                }
                let area2 = |p: &[Point]| {
                    let [a, b, c] = tri.map(|j| p[j as usize]);
                    length(cross(sub(b, a), sub(c, a)))
                };
                let before = area2(source);
                let after = area2(&result.vertices);
                if before < 1e-12 {
                    return Err("変形前のメッシュに面積がゼロの面があります。".into());
                }
                if after / before < 1e-10 {
                    return Err(
                        "メッシュ面が変形で極端に潰れました。分割や強さを調整してください。".into(),
                    );
                }
            }
            Ok(Value::Mesh(Arc::new(result)))
        }
        _ => Err("未対応の変形対象です。".into()),
    }
}

fn bounds(value: &Value, axis: usize, stop: &dyn Fn() -> bool) -> Result<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for chunk in points(value)?.chunks(256) {
        cancelled(stop)?;
        for &p in chunk {
            if !finite_point(p) {
                return Err("変形前の座標が無効です。".into());
            }
            lo = lo.min(p[axis]);
            hi = hi.max(p[axis]);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return Err("形状に頂点がありません。".into());
    }
    Ok((lo, hi))
}

pub(crate) fn legacy_twist(value: &Value, radians: f64, stop: &dyn Fn() -> bool) -> Result<Value> {
    if radians == 0. {
        return map_value(value, true, Ok, stop);
    }
    let (start, end) = bounds(value, 2, stop)?;
    AxialMap::new(
        Frame::world(),
        start,
        end,
        AxialKind::Twist { radians },
        Profile::Linear,
        1.,
    )?
    .apply(value, stop)
}

pub(crate) fn legacy_taper(
    value: &Value,
    start_scale: f64,
    end_scale: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Value> {
    if start_scale == 1. && end_scale == 1. {
        return map_value(value, true, Ok, stop);
    }
    let (start, end) = bounds(value, 2, stop)?;
    AxialMap::new(
        Frame::world(),
        start,
        end,
        AxialKind::Taper {
            start_scale,
            end_scale,
        },
        Profile::Linear,
        1.,
    )?
    .apply(value, stop)
}

pub(crate) fn legacy_bend(
    value: &Value,
    radians: f64,
    around: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Value> {
    if around > 2 {
        return Err("曲げ軸が無効です。".into());
    }
    if radians == 0. {
        return map_value(value, true, Ok, stop);
    }
    let along = (around + 2) % 3;
    let across = (around + 1) % 3;
    let (start, end) = bounds(value, along, stop)?;
    let (min, max) = bounds(value, across, stop)?;
    let mut origin = [0.; 3];
    origin[across] = min + (max - min) / 2.;
    let mut axis = [0.; 3];
    axis[along] = 1.;
    let mut hint = [0.; 3];
    hint[across] = 1.;
    // Preserve the historical conservative half-width guard on either side.
    if radians.abs() * ((max - min) / 2. / (end - start)) >= 1. - MIN_JACOBIAN {
        return Err("曲げ角が大きすぎて形が折り重なります。".into());
    }
    AxialMap::new(
        Frame::new(origin, axis, hint)?,
        start,
        end,
        AxialKind::Bend { radians },
        Profile::Linear,
        1.,
    )?
    .apply(value, stop)
}
