//! Exact frame-based curve generators. No changes to the shared NURBS kernel.
use super::{CurveGeometry, NurbsCurve, Point3, R, arg, cancelled, cg, num, polyline, preview};
use crate::model::{DataType, InputSpec, NodeKind, NodeSpec, Value, g, i, n};
use std::f64::consts::TAU;

const O: InputSpec = g("origin", "平面原点", DataType::Point);
const X: InputSpec = g("x_axis", "平面 X 方向 (XYZ)", DataType::Point);
const Y: InputSpec = g("y_axis", "平面 Y 方向 (XYZ)", DataType::Point);
const RAD: InputSpec = n("radius", "半径", 30., 0.000001, 1000000., 0.5);
const ROUND: InputSpec = n("fillet_radius", "角丸半径", 0., 0., 1000000., 0.1);
const SEG: InputSpec = i("segments", "表示分割", 96., 4., 1024.);
const SIDES: InputSpec = i("sides", "辺数", 6., 3., 256.);

macro_rules! primitive_spec {
    ($label:literal, $keys:literal, $desc:literal, [$($input:expr),* $(,)?]) => {{
        static S: NodeSpec = NodeSpec {
            label: $label,
            category: "曲線",
            keywords: $keys,
            description: $desc,
            inputs: &[O, X, Y, $($input),*],
            output: DataType::Curve,
        };
        &S
    }};
}

pub(super) fn is_kind(kind: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        kind,
        CurveCircleInFrame
            | CurveArcInFrame
            | CurveEllipseInFrame
            | CurveRectangleInFrame
            | CurvePolygonInFrame
    )
}

pub(super) fn spec(kind: NodeKind) -> &'static NodeSpec {
    use NodeKind::*;
    match kind {
        CurveCircleInFrame => primitive_spec!(
            "円・任意平面",
            "circle plane frame rational",
            "原点とX/Y方向で平面を指定する精密な円。X方向が継ぎ目です。",
            [RAD, SEG]
        ),
        CurveArcInFrame => primitive_spec!(
            "円弧・任意平面",
            "arc plane frame angle radians",
            "平面、半径、開始角・終了角（ラジアン）で精密な有理円弧を作ります。",
            [
                RAD,
                n("start", "開始角 (rad)", 0., -TAU, TAU, 0.01),
                n("end", "終了角 (rad)", TAU / 4., -TAU, TAU, 0.01),
                SEG
            ]
        ),
        CurveEllipseInFrame => primitive_spec!(
            "楕円・任意平面",
            "ellipse plane frame rational",
            "平面のX/Y方向に沿った2半径から精密な有理楕円を作ります。",
            [
                n("rx", "X 半径", 30., 0.000001, 1000000., 0.5),
                n("ry", "Y 半径", 15., 0.000001, 1000000., 0.5),
                SEG
            ]
        ),
        CurveRectangleInFrame => primitive_spec!(
            "長方形・任意平面",
            "rectangle plane frame rounded fillet",
            "平面のX/Y区間から長方形を作成。角丸は厳密な有理円弧です。",
            [
                n("x_min", "X 始点", 0., -1000000., 1000000., 0.5),
                n("x_max", "X 終点", 40., -1000000., 1000000., 0.5),
                n("y_min", "Y 始点", 0., -1000000., 1000000., 0.5),
                n("y_max", "Y 終点", 30., -1000000., 1000000., 0.5),
                ROUND,
                SEG
            ]
        ),
        CurvePolygonInFrame => primitive_spec!(
            "正多角形・任意平面",
            "polygon plane frame rounded fillet",
            "平面原点を中心に外接円半径と辺数で作成。角丸は厳密な有理円弧です。",
            [RAD, SIDES, ROUND, SEG]
        ),
        _ => unreachable!("not a frame curve generator"),
    }
}

fn direction(v: Point3) -> R<Point3> {
    if v.iter().any(|x| !x.is_finite()) {
        return Err("平面の方向が有限ではありません。".into());
    }
    let max = v.iter().map(|x| x.abs()).fold(0., f64::max);
    if max == 0. {
        return Err("平面の方向がゼロです。".into());
    }
    cg::unit(v.map(|x| x / max))
}

struct Frame {
    origin: Point3,
    x: Point3,
    y: Point3,
}

impl Frame {
    fn new(origin: Point3, x: Point3, y: Point3) -> R<Self> {
        if origin.iter().any(|v| !v.is_finite()) {
            return Err("平面原点が有限ではありません。".into());
        }
        let x = direction(x)?;
        let y = direction(y)?;
        let normal = cg::cross(x, y);
        if cg::norm(normal) <= 1e-12 {
            return Err("平面のX/Y方向が平行です。".into());
        }
        let y = cg::unit(cg::cross(cg::unit(normal)?, x))?;
        Ok(Self { origin, x, y })
    }

    fn at(&self, p: Point3) -> R<Point3> {
        let v = cg::add(
            self.origin,
            cg::add(cg::scale(self.x, p[0]), cg::scale(self.y, p[1])),
        );
        if v.iter().any(|x| !x.is_finite()) {
            return Err("曲線座標が有限ではありません。".into());
        }
        Ok(v)
    }

    fn conic(&self, rx: f64, ry: f64, start: f64, sweep: f64) -> R<CurveGeometry> {
        if rx <= 0. || ry <= 0. {
            return Err("半径は正の値にしてください。".into());
        }
        // A positive radius can still disappear at a large translated origin.
        for p in [[rx, 0., 0.], [-rx, 0., 0.], [0., ry, 0.], [0., -ry, 0.]] {
            if self.at(p)? == self.origin {
                return Err("原点に対して半径が小さすぎます。".into());
            }
        }
        let g = CurveGeometry::arc(
            self.origin,
            cg::scale(self.x, rx),
            cg::scale(self.y, ry),
            start,
            sweep,
        )?;
        if sweep.abs() != TAU && g.point(0.)? == g.point(1.)? {
            return Err("円弧の端点を数値精度内で区別できません。".into());
        }
        Ok(g)
    }
}

fn integer(value: f64, min: usize, max: usize) -> R<usize> {
    if !value.is_finite() || value.fract() != 0. || !(min as f64..=max as f64).contains(&value) {
        return Err("整数設定が範囲外です。".into());
    }
    Ok(value as usize)
}

fn mapped(frame: &Frame, vertices: &[Point3]) -> R<Vec<Point3>> {
    vertices.iter().map(|&p| frame.at(p)).collect()
}

// Each corner is an exact rational quadratic: tangent point, intersection
// of endpoint tangents, tangent point. Straight spans use a quadratic with
// unit weights. Join spans at multiplicity two; no fit or sampling occurs.
struct Corner {
    start: Point3,
    vertex: Point3,
    end: Point3,
    weight: f64,
    setback: f64,
}

fn round_profile(
    frame: &Frame,
    vertices: &[Point3],
    radius: f64,
    segments: usize,
    cancel: &dyn Fn() -> bool,
) -> R<Value> {
    if radius < 0. {
        return Err("角丸半径は負にできません。".into());
    }
    if radius == 0. {
        return polyline(mapped(frame, vertices)?, true);
    }
    let count = vertices.len();
    let mut corners = Vec::with_capacity(count);
    for j in 0..count {
        cancelled(cancel)?;
        let vertex = vertices[j];
        let prev = cg::unit(cg::sub(vertices[(j + count - 1) % count], vertex))?;
        let next = cg::unit(cg::sub(vertices[(j + 1) % count], vertex))?;
        let dot = cg::dot(prev, next).clamp(-1., 1.);
        if dot.abs() >= 1. {
            return Err("角丸を定義できない頂点です。".into());
        }
        let setback = radius * ((1. + dot) / (1. - dot)).sqrt();
        let weight = ((1. - dot) / 2.).sqrt();
        if !setback.is_finite() || setback <= 0. {
            return Err("角丸半径が無効です。".into());
        }
        corners.push(Corner {
            start: cg::add(vertex, cg::scale(prev, setback)),
            vertex,
            end: cg::add(vertex, cg::scale(next, setback)),
            weight,
            setback,
        });
    }
    // Do not silently reduce an oversized radius or emit overlapping arcs.
    for j in 0..count {
        let next = (j + 1) % count;
        let edge = cg::norm(cg::sub(vertices[next], vertices[j]));
        if corners[j].setback + corners[next].setback >= edge {
            return Err("角丸半径が辺の長さに対して大きすぎます。".into());
        }
    }

    let spans = 2 * count;
    let mut controls = Vec::with_capacity(2 * spans + 1);
    let mut weights = Vec::with_capacity(2 * spans + 1);
    let first = frame.at(corners[0].start)?;
    controls.push(first);
    weights.push(1.);
    for j in 0..count {
        cancelled(cancel)?;
        let c = &corners[j];
        let next = &corners[(j + 1) % count];
        let middle = cg::add(c.end, cg::scale(cg::sub(next.start, c.end), 0.5));
        controls.extend([
            frame.at(c.vertex)?,
            frame.at(c.end)?,
            frame.at(middle)?,
            frame.at(next.start)?,
        ]);
        weights.extend([c.weight, 1., 1., 1.]);
    }
    // Reject lost tangent points at extreme world coordinates, even if the
    // local calculation succeeded. The final endpoint must close exactly.
    if controls.windows(2).any(|p| p[0] == p[1]) {
        return Err("数値精度内で角丸の制御点を区別できません。".into());
    }
    let mut knots = vec![0.; 3];
    for j in 1..spans {
        knots.extend([j as f64 / spans as f64; 2]);
    }
    knots.extend([1.; 3]);
    let g = CurveGeometry::nurbs(NurbsCurve::new(2, controls, weights, knots)?);
    preview(g, segments, cancel)
}

pub(super) fn run(kind: NodeKind, a: &[&Value], cancel: &dyn Fn() -> bool) -> R<Vec<Value>> {
    use NodeKind::*;
    let frame = Frame::new(arg(a, 0)?, arg(a, 1)?, arg(a, 2)?)?;
    let segments = |index| integer(num(a, index)?, 4, 1024);
    let value = match kind {
        CurveCircleInFrame => {
            let r = num(a, 3)?;
            preview(frame.conic(r, r, 0., TAU)?, segments(4)?, cancel)?
        }
        CurveArcInFrame => {
            let r = num(a, 3)?;
            let start = num(a, 4)?;
            let end = num(a, 5)?;
            preview(frame.conic(r, r, start, end - start)?, segments(6)?, cancel)?
        }
        CurveEllipseInFrame => preview(
            frame.conic(num(a, 3)?, num(a, 4)?, 0., TAU)?,
            segments(5)?,
            cancel,
        )?,
        CurveRectangleInFrame => {
            let (x0, x1) = (num(a, 3)?, num(a, 4)?);
            let (y0, y1) = (num(a, 5)?, num(a, 6)?);
            if x0 >= x1 || y0 >= y1 {
                return Err("長方形の区間は正の幅で指定してください。".into());
            }
            round_profile(
                &frame,
                &[[x0, y0, 0.], [x1, y0, 0.], [x1, y1, 0.], [x0, y1, 0.]],
                num(a, 7)?,
                segments(8)?,
                cancel,
            )?
        }
        CurvePolygonInFrame => {
            let r = num(a, 3)?;
            let sides = integer(num(a, 4)?, 3, 256)?;
            if r <= 0. {
                return Err("半径は正の値にしてください。".into());
            }
            let vertices: Vec<_> = (0..sides)
                .map(|j| {
                    let t = TAU * j as f64 / sides as f64;
                    [r * t.cos(), r * t.sin(), 0.]
                })
                .collect();
            round_profile(&frame, &vertices, num(a, 5)?, segments(6)?, cancel)?
        }
        _ => return Err("任意平面曲線ノードが無効です。".into()),
    };
    Ok(vec![value])
}
