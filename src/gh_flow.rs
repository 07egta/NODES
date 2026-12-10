//! Transform "Flow" (mesh and curve) and Curve "Pull" onto a mesh.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Independent implementation written from the public behaviour of the Grasshopper
//! components: geometry is moved from a base curve to a target curve, keeping its arc-length
//! position and its offset in a rotation-minimising frame; points are pulled onto the nearest
//! place of a mesh. Curves are read as their stored points (display polylines), so results are
//! polylines and approximate. Not yet compared with Grasshopper output (unverified).
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::engine::{as_mesh, cancelled, cross, dot, finite_point, length, sub};
use crate::mesh_tools::closest_on_triangle;
use crate::model::{Curve, DataType, InputSpec, Mesh, NodeKind as K, NodeSpec, Value, g};
use std::sync::Arc;

type P = [f64; 3];
type R<T> = Result<T, String>;

const EPS: f64 = 1e-12;
/// Most points one base or target curve may hold.
const MAX_RAIL: usize = 2048;
/// Most points one curve output may hold.
const MAX_POINTS: usize = 8192;
/// Points times rail points (or triangles) stays under this bound.
const MAX_WORK: usize = 50_000_000;

const MESH_SHAPE: InputSpec = g("mesh", "形状", DataType::Mesh);
const CURVE_SHAPE: InputSpec = g("curve", "形状", DataType::Curve);
const BASE_CURVE: InputSpec = g("base", "元の曲線", DataType::Curve);
const TARGET_CURVE: InputSpec = g("target", "先の曲線", DataType::Curve);
const MESH_TARGET: InputSpec = g("mesh", "メッシュ", DataType::Mesh);
const CURVE_TARGET: InputSpec = g("curve", "曲線", DataType::Curve);

pub fn is_kind(kind: K) -> bool {
    matches!(kind, K::FlowMesh | K::FlowCurve | K::PullCurveToMesh)
}

/// All nodes here are evaluated once per matched item, like the other curve nodes.
pub fn is_item_kind(kind: K) -> bool {
    is_kind(kind)
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::FlowMesh => {
            static SPEC: NodeSpec = NodeSpec {
                label: "流す（メッシュ）",
                category: "変形",
                description: "メッシュの各点を、元の曲線に対する位置と向きのまま、先の曲線の上へ移します。曲線の長さの比で伸び縮みします。",
                keywords: "flow morph base target curve mesh 流す 移す 変形 曲線",
                inputs: &[MESH_SHAPE, BASE_CURVE, TARGET_CURVE],
                output: DataType::Mesh,
            };
            Some(&SPEC)
        }
        K::FlowCurve => {
            static SPEC: NodeSpec = NodeSpec {
                label: "流す（曲線）",
                category: "変形",
                description: "曲線の各点を、元の曲線に対する位置と向きのまま、先の曲線の上へ移します。曲線の長さの比で伸び縮みします。",
                keywords: "flow morph base target curve 流す 移す 変形 曲線",
                inputs: &[CURVE_SHAPE, BASE_CURVE, TARGET_CURVE],
                output: DataType::Curve,
            };
            Some(&SPEC)
        }
        K::PullCurveToMesh => {
            static SPEC: NodeSpec = NodeSpec {
                label: "曲線をメッシュに引き寄せる",
                category: "曲線",
                description: "曲線の各点を、メッシュの表面の最も近い点へ移します。閉じた曲線は閉じたままです。",
                keywords: "pull project mesh curve closest 引き寄せ 投影 メッシュ 曲線 最近点",
                inputs: &[CURVE_TARGET, MESH_TARGET],
                output: DataType::Curve,
            };
            Some(&SPEC)
        }
        _ => None,
    }
}

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    cancelled(stop)?;
    match kind {
        K::FlowMesh => {
            let mesh = mesh_at(a, 0)?;
            let base = rail(curve_at(a, 1)?)?;
            let target = rail(curve_at(a, 2)?)?;
            check_work(mesh.vertices.len(), base.pts.len())?;
            let mut out = Mesh {
                vertices: Vec::with_capacity(mesh.vertices.len()),
                triangles: mesh.triangles.clone(),
            };
            for v in &mesh.vertices {
                cancelled(stop)?;
                out.vertices.push(flow_point(&base, &target, *v)?);
            }
            as_mesh(out, stop)
        }
        K::FlowCurve => {
            let c = curve_at(a, 0)?;
            let base = rail(curve_at(a, 1)?)?;
            let target = rail(curve_at(a, 2)?)?;
            check_work(c.points.len(), base.pts.len())?;
            let mut points = Vec::with_capacity(c.points.len());
            for v in &c.points {
                cancelled(stop)?;
                points.push(flow_point(&base, &target, *v)?);
            }
            curve_output(points, c.closed)
        }
        K::PullCurveToMesh => {
            let c = curve_at(a, 0)?;
            let tris = triangles_of(mesh_at(a, 1)?)?;
            if c.points.len().saturating_mul(tris.len()) > MAX_WORK {
                return Err("曲線の点と面の数の積が大きすぎます。点を間引いてください。".into());
            }
            let mut points = Vec::with_capacity(c.points.len());
            for v in &c.points {
                cancelled(stop)?;
                points.push(pull_point(&tris, *v)?);
            }
            curve_output(points, c.closed)
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

// ---------------------------------------------------------------- argument helpers

fn curve_at<'a>(a: &[&'a Value], k: usize) -> R<&'a Curve> {
    match a.get(k).copied() {
        Some(Value::Curve(c)) => Ok(c.as_ref()),
        _ => Err("曲線を接続してください。".into()),
    }
}

fn mesh_at<'a>(a: &[&'a Value], k: usize) -> R<&'a Mesh> {
    match a.get(k).copied() {
        Some(Value::Mesh(m)) => Ok(m.as_ref()),
        _ => Err("メッシュを接続してください。".into()),
    }
}

fn check_work(points: usize, rail_points: usize) -> R<()> {
    if points.saturating_mul(rail_points) > MAX_WORK {
        Err("点の数と曲線の点の数の積が大きすぎます。点を間引いてください。".into())
    } else {
        Ok(())
    }
}

/// Corner positions of every face; an index outside the vertex list is an error.
fn triangles_of(mesh: &Mesh) -> R<Vec<[P; 3]>> {
    if mesh.triangles.is_empty() {
        return Err("メッシュに面がありません。".into());
    }
    mesh.triangles
        .iter()
        .map(|t| -> R<[P; 3]> {
            let corner = |i: u32| {
                mesh.vertices
                    .get(i as usize)
                    .copied()
                    .ok_or_else(|| "メッシュの面番号が頂点の範囲外です。".to_string())
            };
            Ok([corner(t[0])?, corner(t[1])?, corner(t[2])?])
        })
        .collect()
}

// ---------------------------------------------------------------- vector helpers

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn lerp(a: P, b: P, t: f64) -> P {
    add(a, scale(sub(b, a), t))
}

fn dist(a: P, b: P) -> f64 {
    length(sub(a, b))
}

fn unit(a: P) -> Option<P> {
    let l = length(a);
    (l.is_finite() && l > EPS).then(|| scale(a, 1. / l))
}

/// Mirror `x` in the plane whose normal is `v` (`c` = |v|²).
fn reflect(x: P, v: P, c: f64) -> P {
    sub(x, scale(v, 2. * dot(v, x) / c))
}

/// The coordinate axis that is least aligned with `t`.
fn least_axis(t: P) -> P {
    let ax = [t[0].abs(), t[1].abs(), t[2].abs()];
    if ax[0] <= ax[1] && ax[0] <= ax[2] {
        [1., 0., 0.]
    } else if ax[1] <= ax[2] {
        [0., 1., 0.]
    } else {
        [0., 0., 1.]
    }
}

// ---------------------------------------------------------------- rails

/// A base or target curve as a walkable polyline with arc lengths and frames per vertex.
struct Rail {
    pts: Vec<P>,
    cum: Vec<f64>,
    total: f64,
    /// Per vertex: [tangent, normal, binormal], orthonormal.
    frames: Vec<[P; 3]>,
}

fn rail(c: &Curve) -> R<Rail> {
    let mut pts = c.points.clone();
    pts.dedup_by(|cur, prev| dist(*cur, *prev) <= 1e-9);
    if c.closed
        && pts.len() > 1
        && let (Some(&f), Some(&l)) = (pts.first(), pts.last())
        && dist(f, l) <= 1e-9
    {
        pts.pop();
    }
    if c.closed
        && let Some(&f) = pts.first()
    {
        pts.push(f);
    }
    if pts.len() < 2 {
        return Err("曲線の点が足りません。".into());
    }
    if pts.len() > MAX_RAIL {
        return Err("曲線の点が多すぎます。点を間引いてから使ってください。".into());
    }
    if pts.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    let mut cum = vec![0.];
    for w in pts.windows(2) {
        let last = cum.last().copied().unwrap_or(0.);
        cum.push(last + dist(w[0], w[1]));
    }
    let total = cum.last().copied().unwrap_or(0.);
    if total <= EPS {
        return Err("曲線の長さがほぼ 0 です。".into());
    }
    let frames = frames_along(&pts)?;
    Ok(Rail {
        pts,
        cum,
        total,
        frames,
    })
}

/// Rotation-minimising frames by double reflection (Wang et al.), one per vertex.
fn frames_along(pts: &[P]) -> R<Vec<[P; 3]>> {
    let err = || "曲線の向きを決められません。".to_string();
    let segs: Vec<P> = pts.windows(2).map(|w| sub(w[1], w[0])).collect();
    let dirs: Vec<P> = segs
        .iter()
        .map(|s| unit(*s).ok_or_else(err))
        .collect::<R<Vec<P>>>()?;
    let m = dirs.len();
    let tangents: Vec<P> = (0..=m)
        .map(|k| {
            if k == 0 {
                dirs[0]
            } else if k == m {
                dirs[m - 1]
            } else {
                unit(add(dirs[k - 1], dirs[k])).unwrap_or(dirs[k])
            }
        })
        .collect();
    let t0 = tangents[0];
    let mut normal = unit(cross(t0, least_axis(t0))).ok_or_else(err)?;
    let mut frames = vec![frame(t0, normal).ok_or_else(err)?];
    for k in 0..m {
        let v1 = segs[k];
        let c1 = dot(v1, v1);
        let (r_l, t_l) = if c1 > 0. {
            (reflect(normal, v1, c1), reflect(tangents[k], v1, c1))
        } else {
            (normal, tangents[k])
        };
        let v2 = sub(tangents[k + 1], t_l);
        let c2 = dot(v2, v2);
        let r = if c2 > EPS { reflect(r_l, v2, c2) } else { r_l };
        normal = unit(r).ok_or_else(err)?;
        frames.push(frame(tangents[k + 1], normal).ok_or_else(err)?);
    }
    Ok(frames)
}

/// Orthonormal [t, n, b] from a unit tangent and an approximate normal.
fn frame(t: P, n: P) -> Option<[P; 3]> {
    let n2 = unit(sub(n, scale(t, dot(n, t))))?;
    Some([t, n2, cross(t, n2)])
}

/// Closest point on the rail: arc length and the point itself.
struct Hit {
    s: f64,
    q: P,
}

fn nearest(rail: &Rail, v: P) -> Hit {
    let mut best = Hit {
        s: 0.,
        q: rail.pts.first().copied().unwrap_or([0.; 3]),
    };
    let mut best_d = f64::INFINITY;
    for (k, w) in rail.pts.windows(2).enumerate() {
        let ab = sub(w[1], w[0]);
        let l2 = dot(ab, ab);
        let u = if l2 > 0. {
            (dot(sub(v, w[0]), ab) / l2).clamp(0., 1.)
        } else {
            0.
        };
        let q = add(w[0], scale(ab, u));
        let d = dot(sub(v, q), sub(v, q));
        if d < best_d {
            best_d = d;
            let seg_len = rail.cum[k + 1] - rail.cum[k];
            best = Hit {
                s: rail.cum[k] + u * seg_len,
                q,
            };
        }
    }
    best
}

/// Point at arc length `s` on the rail, and the index of the nearer vertex's frame.
fn locate(rail: &Rail, s: f64) -> (P, usize) {
    let s = s.clamp(0., rail.total);
    let idx = rail
        .cum
        .partition_point(|x| *x < s)
        .clamp(1, rail.pts.len() - 1);
    let (c0, c1) = (rail.cum[idx - 1], rail.cum[idx]);
    let span = c1 - c0;
    let t = if span > EPS {
        ((s - c0) / span).clamp(0., 1.)
    } else {
        0.
    };
    let p = lerp(rail.pts[idx - 1], rail.pts[idx], t);
    let near = if s - c0 <= c1 - s { idx - 1 } else { idx };
    (p, near)
}

/// Moves one point from the base rail to the target rail, keeping its frame offset.
fn flow_point(base: &Rail, target: &Rail, v: P) -> R<P> {
    let hit = nearest(base, v);
    // Use the same arc-length frame selection (including midpoint ties) for
    // both rails. Otherwise even flowing a rail onto itself can rotate offsets.
    let (_, bi) = locate(base, hit.s);
    let fb = base.frames[bi];
    let o = sub(v, hit.q);
    let (x, y, z) = (dot(o, fb[0]), dot(o, fb[1]), dot(o, fb[2]));
    // Preserve the exact source arc length when both rails have equal length.
    // A divide/multiply round trip can cross a frame-selection boundary.
    let s = if base.total == target.total {
        hit.s
    } else {
        hit.s / base.total * target.total
    };
    let (center, fi) = locate(target, s);
    let ft = target.frames[fi];
    let p = add(
        center,
        add(scale(ft[0], x), add(scale(ft[1], y), scale(ft[2], z))),
    );
    if finite_point(p) {
        Ok(p)
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

/// Nearest point on the mesh surface, by a scan over all faces.
fn pull_point(tris: &[[P; 3]], v: P) -> R<P> {
    let mut best: Option<(f64, P)> = None;
    for t in tris {
        let q = closest_on_triangle(v, t[0], t[1], t[2]);
        let d = dot(sub(v, q), sub(v, q));
        let better = match best {
            None => true,
            Some((bd, _)) => d < bd,
        };
        if better {
            best = Some((d, q));
        }
    }
    match best {
        Some((_, q)) if finite_point(q) => Ok(q),
        _ => Err("メッシュの面から最近点を求められませんでした。".into()),
    }
}

/// A polyline curve value; a repeated closing point is dropped for closed curves.
fn curve_output(mut points: Vec<P>, closed: bool) -> R<Vec<Value>> {
    points.dedup_by(|cur, prev| dist(*cur, *prev) <= 1e-9);
    if closed
        && points.len() > 1
        && let (Some(&f), Some(&l)) = (points.first(), points.last())
        && dist(f, l) <= 1e-9
    {
        points.pop();
    }
    if points.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    if points.len() < if closed { 3 } else { 2 } {
        return Err("この設定では曲線が残りません。入力を確認してください。".into());
    }
    if points.len() > MAX_POINTS {
        return Err("曲線の点が多すぎます。点を間引いてください。".into());
    }
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), closed)?);
    Ok(vec![Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    }))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_preserves_offsets_at_bent_rail_midpoints() {
        let points = vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.]];
        let base = rail(&Curve {
            points: points.clone(),
            closed: false,
            geometry: None,
        })
        .unwrap();
        let translation = [10., -4., 3.];
        let translated = rail(&Curve {
            points: points.into_iter().map(|p| add(p, translation)).collect(),
            closed: false,
            geometry: None,
        })
        .unwrap();
        // The closest point is exactly halfway along a segment, or just to
        // either side. A nonzero offset exposes inconsistent frame choices.
        for p in [
            [0.9999, -0.5, 0.3],
            [1., -0.5, 0.3],
            [1.0001, -0.5, 0.3],
            [2.5, 1., 0.3],
        ] {
            let unchanged = flow_point(&base, &base, p).unwrap();
            assert!(dist(unchanged, p) < 1e-12, "{p:?} -> {unchanged:?}");
            let moved = flow_point(&base, &translated, p).unwrap();
            let expected = add(p, translation);
            assert!(dist(moved, expected) < 1e-12, "{expected:?} != {moved:?}");
        }
    }
}
