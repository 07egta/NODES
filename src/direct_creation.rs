//! Node-free geometry creation for the direct CAD command/scene owners.
//!
//! This module accepts resolved world-space inputs in mm and degrees. It has no
//! graph, scene, history, event loop, picking, or persistence side effects.
//! A prepared value owns the native geometry and its existing display cache.
//! The caller must bind it to its command ticket/document revision and atomically
//! insert it into the selected layer only after explicit confirmation.

use crate::curve_geometry::{
    CurveGeometry, NurbsCurve, Point3, add, cross, dot, norm, scale, sub, unit,
};
use crate::kernel_bridge::{self as kb, BrepValue, R, Stop, limits, tol};
use crate::kernel_ops;
use crate::model::{Curve, Value};
use crate::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use std::f64::consts::TAU;
use std::sync::Arc;

/// Orientation already resolved by the construction-plane/viewport owner.
/// Axes must be unit and perpendicular; they are not silently corrected.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axes {
    pub x: Point3,
    pub y: Point3,
}

impl Axes {
    pub const XY: Self = Self {
        x: [1., 0., 0.],
        y: [0., 1., 0.],
    };

    fn normal(self) -> R<Point3> {
        if (norm(self.x) - 1.).abs() > tol::ANGLE
            || (norm(self.y) - 1.).abs() > tol::ANGLE
            || dot(self.x, self.y).abs() > tol::ANGLE
            || !self.x.iter().chain(&self.y).all(|x| x.is_finite())
        {
            return Err("作業平面の軸は直交する単位ベクトルにしてください。".into());
        }
        unit(cross(self.x, self.y))
    }
}

/// Explicit mathematical NURBS control net, with V varying fastest.
#[derive(Clone, Debug)]
pub struct SurfaceNet {
    pub counts: [usize; 2],
    pub degrees: [usize; 2],
    pub knots: [Vec<f64>; 2],
    pub points: Vec<Point3>,
    pub weights: Vec<f64>,
}

/// Do not silently fall back from a requested smooth solid to a ruled solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoftMode {
    RuledSolid,
    Sheet,
}

/// Inputs are values, not node IDs. Selected source curves are immutable
/// snapshots captured by the caller under the same scene revision.
#[derive(Clone, Debug)]
pub enum CreateRequest {
    Point(Point3),
    Line {
        from: Point3,
        to: Point3,
    },
    Polyline {
        points: Vec<Point3>,
        closed: bool,
    },
    Rectangle {
        corner: Point3,
        axes: Axes,
        width: f64,
        depth: f64,
    },
    Circle {
        center: Point3,
        axes: Axes,
        radius: f64,
    },
    Arc {
        center: Point3,
        axes: Axes,
        radius: f64,
        start_deg: f64,
        sweep_deg: f64,
    },
    ArcThreePoints([Point3; 3]),
    Spline {
        points: Vec<Point3>,
        degree: usize,
    },
    NurbsCurve {
        points: Vec<Point3>,
        degree: usize,
        knots: Vec<f64>,
        weights: Vec<f64>,
    },
    Plane {
        corner: Point3,
        axes: Axes,
        width: f64,
        depth: f64,
    },
    Box {
        corner: Point3,
        axes: Axes,
        width: f64,
        depth: f64,
        height: f64,
    },
    Sphere {
        center: Point3,
        radius: f64,
    },
    Cylinder {
        base: Point3,
        axis: Point3,
        radius: f64,
        height: f64,
    },
    Cone {
        base: Point3,
        axes: Axes,
        radius: f64,
        height: f64,
    },
    BilinearSurface([Point3; 4]),
    NurbsSurface(SurfaceNet),
    Patch {
        boundary: Arc<Curve>,
    },
    Extrude {
        profile: Arc<Curve>,
        holes: Vec<Arc<Curve>>,
        height: f64,
    },
    Revolve {
        profile: Arc<Curve>,
        axis_point: Point3,
        axis: Point3,
        angle_deg: f64,
        close_open_profile: bool,
    },
    Loft {
        sections: Vec<Arc<Curve>>,
        mode: LoftMode,
    },
    /// Current bridge sweeps a polyline path; curved rails are refused rather
    /// than silently sampled into a different path.
    Sweep {
        profile: Arc<Curve>,
        rail: Arc<Curve>,
    },
}

/// A successful preview is also the exact value to insert on confirmation.
/// Not Clone: the command owner should consume it on the successful path.
#[derive(Debug)]
pub struct PreparedCreation {
    value: Value,
}

impl PreparedCreation {
    /// Read the existing point/curve/mesh preview through the native value.
    pub fn preview(&self) -> &Value {
        &self.value
    }

    /// Consumes the prepared result; does not mutate a scene or allocate an ID.
    pub fn into_value(self) -> Value {
        self.value
    }
}

fn point(p: Point3) -> R<()> {
    if p.iter()
        .all(|x| x.is_finite() && x.abs() <= limits::MAX_COORDINATE)
    {
        Ok(())
    } else {
        Err("座標は有限で既存カーネルの座標上限以内にしてください。".into())
    }
}

fn curve_controls(p: &[Point3]) -> R<()> {
    if !(2..=crate::curve_geometry::MAX_CONTROLS).contains(&p.len()) {
        return Err("制御点数が対応範囲外です。".into());
    }
    points(p)
}

fn points(p: &[Point3]) -> R<()> {
    for &p in p {
        point(p)?;
    }
    Ok(())
}

fn direction(p: Point3) -> R<Point3> {
    if norm(p) <= tol::ABS {
        return Err("方向を指定してください。".into());
    }
    unit(p)
}

fn positive(value: f64) -> R<()> {
    kb::positive("寸法", value).map(|_| ())
}

fn signed_height(height: f64) -> R<()> {
    positive(height.abs())
}

fn point_radius(center: Point3, radius: f64) -> R<()> {
    point(center)?;
    positive(radius)?;
    // Conservative bound (the ball includes any oriented circle).
    point(add(center, [radius; 3]))?;
    point(sub(center, [radius; 3]))
}

fn rectangle(corner: Point3, axes: Axes, width: f64, depth: f64) -> R<[Point3; 4]> {
    axes.normal()?;
    positive(width)?;
    positive(depth)?;
    let u = scale(axes.x, width);
    let v = scale(axes.y, depth);
    let p = [
        corner,
        add(corner, u),
        add(add(corner, u), v),
        add(corner, v),
    ];
    points(&p)?;
    Ok(p)
}

fn polyline(mut p: Vec<Point3>, closed: bool, stop: Stop) -> R<Curve> {
    if p.len() > limits::MAX_PIECES {
        return Err("ポリラインの頂点が多すぎます。".into());
    }
    points(&p)?;
    // Accept a repeated explicit closing vertex, but no zero-length edge.
    if closed && p.first() == p.last() {
        p.pop();
    }
    if p.len() < if closed { 3 } else { 2 }
        || p.windows(2).any(|w| norm(sub(w[0], w[1])) <= tol::ABS)
        || (closed && norm(sub(p[0], p[p.len() - 1])) <= tol::ABS)
    {
        return Err("頂点数または線分の長さが無効です。".into());
    }
    let g = CurveGeometry::nurbs(NurbsCurve::polyline(p, closed)?);
    let c = kb::curve_value(g, stop)?;
    if c.closed != closed {
        return Err("閉じた曲線にするか、端点を離してください。".into());
    }
    Ok(c)
}

fn curve(g: CurveGeometry, stop: Stop) -> R<Value> {
    // Positive-weight NURBS lies in the control hull. Reject oversized
    // generated controls too (e.g. a nearly collinear three-point arc).
    if let Some(n) = g.as_nurbs() {
        points(&n.control_points())?;
    }
    let c = kb::curve_value(g, stop)?;
    points(&c.points)?;
    Ok(Value::Curve(Arc::new(c)))
}

fn surface(s: Surface, stop: Stop) -> R<Value> {
    let s = SurfaceValue::new(s, stop)?;
    if s.preview().triangles.is_empty() {
        return Err("表示可能な曲面を生成できませんでした。".into());
    }
    points(&s.preview().vertices)?;
    Ok(Value::Surface(Arc::new(s)))
}

fn body(b: BrepValue, solid: bool, stop: Stop) -> R<Value> {
    kb::stopped(stop)?;
    if b.body().is_mesh() || (solid && !b.native_is_closed()) {
        return Err("結果は要求された精密 B-rep ではありません。".into());
    }
    if b.preview().triangles.is_empty() {
        return Err("表示可能な B-rep を生成できませんでした。".into());
    }
    points(&b.preview().vertices)?;
    Ok(Value::Brep(Arc::new(b)))
}

/// Bridge profile conversion otherwise samples unsupported curves or rational
/// pieces above degree two. Keep this direct-creation path conservative.
fn native_curve(c: &Curve, must_close: bool, stop: Stop) -> R<()> {
    kb::stopped(stop)?;
    let g = c
        .geometry
        .as_ref()
        .ok_or("数学曲線のない入力は未対応です。")?;
    let n = g.as_nurbs().ok_or("この種類の自由曲線は未対応です。")?;
    let degree = n.degree();
    if degree > solidcraft_geom::bspline::MAX_SPLINE_DEGREE
        || degree > 9
        || degree >= solidcraft_geom::MAX_BEZIER_CTRL
    {
        return Err("断面曲線の次数が精密変換の対応範囲を超えています。".into());
    }
    // For higher-degree rational curves the bridge can emit short line pieces.
    // Require truly equal weights (not a loose near-equality tolerance).
    if degree > 2 && n.weights().windows(2).any(|w| w[0] != w[1]) {
        return Err("3 次以上の有理断面曲線の近似変換は行いません。".into());
    }
    points(&n.control_points())?;
    let closed = g.closed()?;
    if closed != c.closed || (must_close && !closed) {
        return Err("閉じた数学曲線を指定してください。".into());
    }
    Ok(())
}

/// The bridge uses a different, larger closure tolerance. Never let it
/// silently turn a mathematically open section or rail into a closed one.
fn bridge_curve(c: &Curve, must_close: bool, stop: Stop) -> R<()> {
    native_curve(c, must_close, stop)?;
    if !c.closed && kb::curve_pieces(c, stop)?.1 {
        return Err(
            "開いた曲線がカーネルの許容差で閉曲線と判定されます。端点を離してください。".into(),
        );
    }
    Ok(())
}

/// Recognize a single affine line segment without rebuilding or sampling it.
/// Preserve source direction (including reversed or trimmed line segments).
fn linear_section(c: &Curve, stop: Stop) -> R<Option<[Point3; 2]>> {
    native_curve(c, false, stop)?;
    if c.closed {
        return Ok(None);
    }
    let g = c.geometry.as_ref().ok_or("数学曲線がありません。")?;
    let n = g.as_nurbs().ok_or("NURBS が必要です。")?;
    let weights = n.weights();
    if n.degree() != 1 || weights.len() != 2 || weights[0] != weights[1] {
        return Ok(None);
    }
    let a = g.point(0.)?;
    let b = g.point(1.)?;
    if norm(sub(a, b)) <= tol::ABS {
        return Err("ロフト断面の長さが無効です。".into());
    }
    Ok(Some([a, b]))
}

fn planar_curve(c: &Curve, must_close: bool, stop: Stop) -> R<()> {
    bridge_curve(c, must_close, stop)?;
    // The bridge derives a plane from samples. Verify the entire positive
    // weight control hull against that plane as well, using its tolerance.
    let g = c.geometry.as_ref().ok_or("数学曲線がありません。")?;
    let n = g.as_nurbs().ok_or("NURBS が必要です。")?;
    let samples = kb::sample_curve(c, 4, stop)?;
    let plane = kb::fit_plane(&samples, None)?;
    for p in n.control_points() {
        if plane.height(kb::v3(p)).abs() > tol::PLANAR {
            return Err("制御点が断面平面から外れています。".into());
        }
    }
    Ok(())
}

impl CreateRequest {
    /// Compute away from the UI thread. On cancellation or failure no value is
    /// returned; neither inputs nor document state are changed.
    pub fn prepare(&self, stop: Stop) -> R<PreparedCreation> {
        kb::stopped(stop)?;
        let value = self.build(stop)?;
        kb::stopped(stop)?;
        Ok(PreparedCreation { value })
    }

    fn build(&self, stop: Stop) -> R<Value> {
        match self {
            Self::Point(p) => {
                point(*p)?;
                Ok(Value::Point(*p))
            }
            Self::Line { from, to } => Ok(Value::Curve(Arc::new(polyline(
                vec![*from, *to],
                false,
                stop,
            )?))),
            Self::Polyline { points: p, closed } => {
                Ok(Value::Curve(Arc::new(polyline(p.clone(), *closed, stop)?)))
            }
            Self::Rectangle {
                corner,
                axes,
                width,
                depth,
            } => {
                let p = rectangle(*corner, *axes, *width, *depth)?;
                Ok(Value::Curve(Arc::new(polyline(p.to_vec(), true, stop)?)))
            }
            Self::Circle {
                center,
                axes,
                radius,
            } => {
                axes.normal()?;
                point_radius(*center, *radius)?;
                curve(
                    CurveGeometry::arc(
                        *center,
                        scale(axes.x, *radius),
                        scale(axes.y, *radius),
                        0.,
                        TAU,
                    )?,
                    stop,
                )
            }
            Self::Arc {
                center,
                axes,
                radius,
                start_deg,
                sweep_deg,
            } => {
                axes.normal()?;
                point_radius(*center, *radius)?;
                if !start_deg.is_finite()
                    || !sweep_deg.is_finite()
                    || sweep_deg.abs() <= tol::ANGLE.to_degrees()
                    || sweep_deg.abs() >= 360.
                {
                    return Err("円弧の角度は有限で 0 より大きく 360 度未満にしてください。".into());
                }
                curve(
                    CurveGeometry::arc(
                        *center,
                        scale(axes.x, *radius),
                        scale(axes.y, *radius),
                        start_deg.rem_euclid(360.).to_radians(),
                        sweep_deg.to_radians(),
                    )?,
                    stop,
                )
            }
            Self::ArcThreePoints(p) => {
                points(p)?;
                curve(CurveGeometry::through_three(p[0], p[1], p[2], false)?, stop)
            }
            Self::Spline { points: p, degree } => {
                curve_controls(p)?;
                curve(
                    CurveGeometry::nurbs(NurbsCurve::uniform(p.clone(), *degree, false)?),
                    stop,
                )
            }
            Self::NurbsCurve {
                points: p,
                degree,
                knots,
                weights,
            } => {
                curve_controls(p)?;
                if !(1..=crate::curve_geometry::MAX_DEGREE).contains(degree)
                    || weights.len() != p.len()
                    || knots.len() != p.len() + *degree + 1
                {
                    return Err("次数・重み・ノット数が無効です。".into());
                }
                curve(
                    CurveGeometry::nurbs(NurbsCurve::new(
                        *degree,
                        p.clone(),
                        weights.clone(),
                        knots.clone(),
                    )?),
                    stop,
                )
            }
            Self::Plane {
                corner,
                axes,
                width,
                depth,
            } => {
                rectangle(*corner, *axes, *width, *depth)?;
                surface(
                    Surface::from_plane(PlaneSurface::new(
                        *corner,
                        scale(axes.x, *width),
                        scale(axes.y, *depth),
                    )?),
                    stop,
                )
            }
            Self::Box {
                corner,
                axes,
                width,
                depth,
                height,
            } => {
                let z = axes.normal()?;
                let p = rectangle(*corner, *axes, *width, *depth)?;
                positive(*height)?;
                for p in p {
                    point(add(p, scale(z, *height)))?;
                }
                let center = add(
                    add(*corner, scale(axes.x, width / 2.)),
                    scale(axes.y, depth / 2.),
                );
                let source = kb::box_solid(*width, *depth, *height, stop)?;
                // SolidCraft matrices are column-major. The bridge box is
                // centered in XY and stands on Z=0; corner is the local min.
                let matrix = [
                    [axes.x[0], axes.x[1], axes.x[2], 0.],
                    [axes.y[0], axes.y[1], axes.y[2], 0.],
                    [z[0], z[1], z[2], 0.],
                    [center[0], center[1], center[2], 1.],
                ];
                let placed = kb::kernel("直方体の配置", stop, || {
                    solidcraft_kernel::transform_matrix(source.body(), matrix)
                })?;
                body(BrepValue::new(placed, stop)?, true, stop)
            }
            Self::Sphere { center, radius } => {
                point_radius(*center, *radius)?;
                body(kb::sphere(*center, *radius, stop)?, true, stop)
            }
            Self::Cylinder {
                base,
                axis,
                radius,
                height,
            } => {
                let axis = direction(*axis)?;
                positive(*height)?;
                point_radius(*base, *radius)?;
                point_radius(add(*base, scale(axis, *height)), *radius)?;
                body(
                    kb::cylinder(*base, axis, *radius, *height, stop)?,
                    true,
                    stop,
                )
            }
            Self::Cone {
                base,
                axes,
                radius,
                height,
            } => {
                let z = axes.normal()?;
                positive(*height)?;
                point_radius(*base, *radius)?;
                let tip = add(*base, scale(z, *height));
                let profile = polyline(
                    vec![*base, add(*base, scale(axes.x, *radius)), tip],
                    true,
                    stop,
                )?;
                body(kb::revolve(&profile, *base, z, 360., stop)?, true, stop)
            }
            Self::BilinearSurface(p) => {
                points(p)?;
                surface(
                    Surface::nurbs(NurbsSurface::bilinear(p[0], p[1], p[2], p[3])?),
                    stop,
                )
            }
            Self::NurbsSurface(n) => {
                // Bound the product before the native constructor multiplies.
                if n.counts.iter().any(|&count| !(2..=32).contains(&count))
                    || n.degrees.iter().any(|&degree| !(1..=8).contains(&degree))
                    || n.counts[0].checked_mul(n.counts[1]) != Some(n.points.len())
                    || n.weights.len() != n.points.len()
                    || (0..2).any(|i| n.knots[i].len() != n.counts[i] + n.degrees[i] + 1)
                {
                    return Err("制御格子のサイズが無効です。".into());
                }
                points(&n.points)?;
                surface(
                    Surface::nurbs(NurbsSurface::new(
                        n.counts[0],
                        n.counts[1],
                        n.degrees[0],
                        n.degrees[1],
                        n.knots[0].clone(),
                        n.knots[1].clone(),
                        n.points.clone(),
                        n.weights.clone(),
                    )?),
                    stop,
                )
            }
            Self::Patch { boundary } => {
                planar_curve(boundary, true, stop)?;
                body(kernel_ops::planar_patch(boundary, stop)?, false, stop)
            }
            Self::Extrude {
                profile,
                holes,
                height,
            } => {
                signed_height(*height)?;
                if holes.len() >= limits::MAX_SECTIONS {
                    return Err("穴の数が上限を超えています。".into());
                }
                planar_curve(profile, true, stop)?;
                let plane = kb::profile(profile, Some([0., 0., 1.]), stop)?.0;
                for hole in holes {
                    planar_curve(hole, true, stop)?;
                    let g = hole
                        .geometry
                        .as_ref()
                        .and_then(CurveGeometry::as_nurbs)
                        .ok_or("NURBS の穴が必要です。")?;
                    for p in g.control_points() {
                        if plane.height(kb::v3(p)).abs() > tol::PLANAR {
                            return Err("穴が外形と同じ平面上にありません。".into());
                        }
                    }
                }
                let holes: Vec<&Curve> = holes.iter().map(AsRef::as_ref).collect();
                body(kb::extrude(profile, &holes, *height, stop)?, true, stop)
            }
            Self::Revolve {
                profile,
                axis_point,
                axis,
                angle_deg,
                close_open_profile,
            } => {
                point(*axis_point)?;
                let axis = direction(*axis)?;
                planar_curve(profile, !close_open_profile, stop)?;
                let plane = kb::fit_plane(&kb::sample_curve(profile, 4, stop)?, None)?;
                if plane.height(kb::v3(*axis_point)).abs() > tol::PLANAR
                    || plane.normal().dot(kb::v3(axis)).abs() > tol::ANGLE
                {
                    return Err("回転軸は断面曲線と同じ平面上に置いてください。".into());
                }
                body(
                    kb::revolve(profile, *axis_point, axis, *angle_deg, stop)?,
                    true,
                    stop,
                )
            }
            Self::Loft { sections, mode } => {
                if !(2..=limits::MAX_SECTIONS).contains(&sections.len()) {
                    return Err("ロフト断面数が対応範囲外です。".into());
                }
                let solid = *mode == LoftMode::RuledSolid;
                // Two straight sections do not define individual profile planes.
                // Reuse the exact bilinear surface constructor for this case,
                // retaining section order and endpoint direction.
                if !solid
                    && let [first, second] = sections.as_slice()
                    && let (Some(a), Some(b)) =
                        (linear_section(first, stop)?, linear_section(second, stop)?)
                {
                    let s = Surface::nurbs(NurbsSurface::bilinear(a[0], a[1], b[0], b[1])?);
                    s.area(12, stop)?;
                    return surface(s, stop);
                }
                for c in sections {
                    planar_curve(c, solid, stop)?;
                }
                let sections: Vec<&Curve> = sections.iter().map(AsRef::as_ref).collect();
                let b = if solid {
                    kb::loft(&sections, false, stop)?
                } else {
                    kb::loft_sheet(&sections, stop)?
                };
                body(b, solid, stop)
            }
            Self::Sweep { profile, rail } => {
                planar_curve(profile, true, stop)?;
                bridge_curve(rail, false, stop)?;
                let g = rail
                    .geometry
                    .as_ref()
                    .and_then(CurveGeometry::as_nurbs)
                    .ok_or("数学レールが必要です。")?;
                if g.degree() != 1 || rail.closed {
                    return Err(
                        "現在の直接スイープは開いた直線・ポリラインレールのみ対応します。".into(),
                    );
                }
                let plane = kb::profile(profile, None, stop)?.0;
                let start = rail
                    .geometry
                    .as_ref()
                    .ok_or("数学レールが必要です。")?
                    .point(0.)?;
                if plane.height(kb::v3(start)).abs() > tol::PLANAR {
                    return Err("レールの始点は断面平面上に置いてください。".into());
                }
                body(kb::sweep1(profile, rail, stop)?, true, stop)
            }
        }
    }
}
