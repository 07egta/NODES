//! Grouped Deconstruct Brep outputs for the native multi-port migration (#1046).
//! The legacy face selectors and graph registry are intentionally unchanged.
use crate::curve_geometry::{CurveGeometry, NurbsCurve, scale};
use crate::data_tree::{validate_path, validate_topology};
use crate::kernel_bridge::{self as kb, BrepValue, R, Stop, kernel, stopped};
use crate::model::{DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use crate::multi_port::OutputPort;
use solidcraft_geom::brep::Curve;
use solidcraft_kernel::{self as sk, nodes_topology as topo};
use std::sync::Arc;

/// Stable node-local IDs, in GH output order. Face values retain their trims
/// as exact single-face B-reps rather than dropping them into SurfaceValue.
pub const PORTS: [OutputPort; 3] = [
    OutputPort {
        id: 1,
        label: "Faces",
        kind: DataType::Brep,
    },
    OutputPort {
        id: 2,
        label: "Edges",
        kind: DataType::Curve,
    },
    OutputPort {
        id: 3,
        label: "Vertices",
        kind: DataType::Point,
    },
];

// Face copies generate their ordinary display previews; bound this operation
// independently of the kernel's larger native body admission limit.
const MAX_FACES: usize = 512;

#[derive(Default)]
struct Lane {
    tree: Tree,
    items: usize,
    weight: usize,
}

impl Lane {
    fn branch(&mut self, path: &[u32]) -> R<()> {
        validate_path(path)?;
        self.weight = self.weight.saturating_add(path.len() + 1);
        if self.weight > MAX_TOTAL_WEIGHT / 2 || self.tree.branches.len() >= MAX_ITEMS {
            return Err("B-rep 分解の枝数または容量が上限を超えました。".into());
        }
        if self.tree.branches.insert(path.to_vec(), Vec::new()).is_some() {
            return Err("B-rep 分解の出力パスが重複しています。".into());
        }
        Ok(())
    }

    fn push(&mut self, path: &[u32], value: Value) -> R<()> {
        self.items = self.items.saturating_add(1);
        self.weight = self.weight.saturating_add(value.weight());
        if self.items > MAX_ITEMS || self.weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("B-rep 分解の結果が容量の上限を超えました。".into());
        }
        self.tree
            .branches
            .get_mut(path)
            .ok_or("B-rep 分解の出力パスがありません。")?
            .push(value);
        Ok(())
    }
}

fn spline(knots: &[f64], points: Vec<[f64; 3]>, weights: Vec<f64>) -> R<CurveGeometry> {
    let degree = knots
        .len()
        .checked_sub(points.len() + 1)
        .ok_or("B-rep 稜線のノット数が無効です。")?;
    Ok(CurveGeometry::nurbs(NurbsCurve::new(
        degree,
        points,
        weights,
        knots.to_vec(),
    )?))
}

/// Convert only representable native geometry; never use the display edge
/// polyline or fit a new curve through samples. A procedural intersection
/// cannot currently be represented by the NODES curve basis.
fn edge_geometry(curve: &Curve) -> R<CurveGeometry> {
    match curve {
        Curve::Line { start, end } => Ok(CurveGeometry::nurbs(NurbsCurve::polyline(
            vec![*start, *end],
            false,
        )?)),
        Curve::CircleArc {
            frame,
            radius,
            angle,
        } => CurveGeometry::arc(
            frame.origin,
            scale(frame.x_axis, *radius),
            scale(frame.y_axis, *radius),
            angle[0],
            angle[1] - angle[0],
        ),
        Curve::EllipseArc {
            frame,
            radii,
            angle,
        } => CurveGeometry::arc(
            frame.origin,
            scale(frame.x_axis, radii[0]),
            scale(frame.y_axis, radii[1]),
            angle[0],
            angle[1] - angle[0],
        ),
        Curve::Polyline { points } => Ok(CurveGeometry::nurbs(NurbsCurve::polyline(
            points.clone(),
            false,
        )?)),
        Curve::Spline { knots, points } => {
            spline(knots, points.clone(), vec![1.; points.len()])
        }
        Curve::RationalSpline { knots, homogeneous } => {
            let mut points = Vec::with_capacity(homogeneous.len());
            let mut weights = Vec::with_capacity(homogeneous.len());
            for &[x, y, z, w] in homogeneous {
                if !w.is_finite() || w <= 0. {
                    return Err("B-rep 稜線の有理重みが未対応です。".into());
                }
                points.push([x / w, y / w, z / w]);
                weights.push(w);
            }
            spline(knots, points, weights)
        }
        Curve::Intersection { .. } | Curve::SurfaceIntersection { .. } => {
            Err("B-rep の手続き的交線を精密曲線として保持できません。".into())
        }
    }
}

fn deconstruct(body: &BrepValue, path: &[u32], lanes: &mut [Lane; 3], stop: Stop) -> R<()> {
    stopped(stop)?;
    if body.body().is_mesh() {
        return Err("メッシュではなく厳密 B-rep を接続してください。".into());
    }
    let native = body.body();
    let face_count = body.face_count();
    if face_count > MAX_FACES
        || body.edge_count() > MAX_ITEMS
        || native.vertex_count() > MAX_ITEMS
    {
        return Err("B-rep 分解の位相数が上限を超えました。".into());
    }

    // The snapshot contains the producer's exact curve data and original
    // topology indices; it has no display mesh. Its IDs are shell-local.
    let snapshot = kernel("B-rep 分解", stop, || native.topology_snapshot())?;
    let portable = snapshot.to_portable();
    let faces: usize = portable.shells.iter().map(|s| s.faces.len()).sum();
    let edges: usize = portable.shells.iter().map(|s| s.edges.len()).sum();
    let vertices: usize = portable.shells.iter().map(|s| s.vertices.len()).sum();
    if faces != face_count || edges != body.edge_count() || vertices != native.vertex_count() {
        return Err("B-rep 分解の位相番号が一致しません。".into());
    }

    // Preflight the exact curve conversion before making face previews. Use
    // native snapshot ordering, not a coordinate sort or coordinate welding.
    for shell in &portable.shells {
        for edge in &shell.edges {
            stopped(stop)?;
            let curve = kb::curve_value(edge_geometry(&edge.curve)?, stop)?;
            lanes[1].push(path, Value::Curve(Arc::new(curve)))?;
        }
        for &vertex in &shell.vertices {
            stopped(stop)?;
            lanes[2].push(path, Value::Point(vertex))?;
        }
    }
    for index in 0..face_count {
        stopped(stop)?;
        let face = kernel("B-rep 面の抽出", stop, || topo::copy_face(native, index))?;
        let value = kb::brep(face, stop)?;
        if value.body().is_mesh() || value.face_count() != 1 {
            return Err("B-rep 面の精密な抽出に失敗しました。".into());
        }
        lanes[0].push(path, Value::Brep(Arc::new(value)))?;
    }
    Ok(())
}

/// Each input item gets its own list branch on every output (path + ordinal).
/// Explicit empty input branches get an empty child at ordinal zero. Appending
/// exactly one index also avoids collisions between mixed-depth source paths.
/// The paths are a NODES contract pending comparison with the GH runtime.
/// Errors and cancellation are atomic, matching standard_outputs::solve.
pub fn solve(input: &Tree, stop: Stop) -> R<Vec<(OutputPort, Tree)>> {
    stopped(stop)?;
    validate_topology(input)?;
    let mut lanes = [Lane::default(), Lane::default(), Lane::default()];
    for (path, items) in &input.branches {
        stopped(stop)?;
        for i in 0..items.len().max(1) {
            let mut child = path.clone();
            child.push(u32::try_from(i).map_err(|_| "B-rep 分解の枝番号が無効です。")?);
            for lane in &mut lanes {
                lane.branch(&child)?;
            }
            if let Some(value) = items.get(i) {
                match value {
                    Value::Brep(body) => deconstruct(body, &child, &mut lanes, stop)?,
                    // The old Solid value is restricted to exact axis-aligned
                    // boxes. Recreate its native box from its exact bounds,
                    // not from its display mesh.
                    Value::Solid(solid) => {
                        let vertices = solid.brep().vertices();
                        let mut lo = [f64::INFINITY; 3];
                        let mut hi = [f64::NEG_INFINITY; 3];
                        for v in vertices {
                            for axis in 0..3 {
                                lo[axis] = lo[axis].min(v.position[axis]);
                                hi[axis] = hi[axis].max(v.position[axis]);
                            }
                        }
                        let body = kernel("B-rep 箱", stop, || {
                            sk::box_solid(kb::v3(lo), kb::v3(hi))
                        })?;
                        deconstruct(&kb::brep(body, stop)?, &child, &mut lanes, stop)?;
                    }
                    _ => return Err("B-rep を接続してください。".into()),
                }
            }
        }
    }
    stopped(stop)?;
    PORTS
        .into_iter()
        .zip(lanes)
        .map(|(port, lane)| {
            validate_topology(&lane.tree)?;
            Ok((port, lane.tree))
        })
        .collect()
}
