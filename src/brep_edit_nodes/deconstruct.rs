//! Grouped Deconstruct Brep outputs for the native multi-port migration (#1046).
//! The legacy face selectors and graph registry are intentionally unchanged.
use crate::curve_geometry::{CurveGeometry, NurbsCurve, scale};
use crate::data_tree::{validate_path, validate_topology};
use crate::kernel_bridge::{self as kb, BrepValue, R, Stop, kernel, stopped};
use crate::model::{DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use crate::multi_port::OutputPort;
use solidcraft_geom::brep::{Curve, Shell, snapshot::ShellId};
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
        if self
            .tree
            .branches
            .insert(path.to_vec(), Vec::new())
            .is_some()
        {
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
        Curve::Spline { knots, points } => spline(knots, points.clone(), vec![1.; points.len()]),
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

// Consume each native edge and vertex once per shell, not once per face use.
// Equal coordinates and self-loop edges are not reasons to collapse topology.
fn append_shell(shell: &Shell, path: &[u32], lanes: &mut [Lane; 3], stop: Stop) -> R<()> {
    for edge in &shell.edges {
        stopped(stop)?;
        let curve = kb::curve_value(edge_geometry(&edge.curve)?, stop)?;
        lanes[1].push(path, Value::Curve(Arc::new(curve)))?;
    }
    for &vertex in &shell.vertices {
        stopped(stop)?;
        lanes[2].push(path, Value::Point(vertex))?;
    }
    Ok(())
}

fn deconstruct(body: &BrepValue, path: &[u32], lanes: &mut [Lane; 3], stop: Stop) -> R<()> {
    stopped(stop)?;
    if body.body().is_mesh() {
        return Err("メッシュではなく厳密 B-rep を接続してください。".into());
    }
    let native = body.body();
    let face_count = body.face_count();
    if face_count > MAX_FACES || body.edge_count() > MAX_ITEMS || native.vertex_count() > MAX_ITEMS
    {
        return Err("B-rep 分解の位相数が上限を超えました。".into());
    }

    // The snapshot contains the producer's exact curve data and original
    // topology indices; it has no display mesh. Its IDs are shell-local.
    let snapshot = kernel("B-rep 分解", stop, || native.topology_snapshot())?;
    // Borrow validated shell records; do not clone all exact curve/surface arrays.
    let mut shells = Vec::with_capacity(snapshot.shell_count());
    for index in 0..snapshot.shell_count() {
        stopped(stop)?;
        let shell = snapshot
            .shell(ShellId::new(index as u32))
            .ok_or("B-rep 分解のシェル番号が無効です。")?;
        shells.push(shell.data());
    }
    let faces: usize = shells.iter().map(|s| s.faces.len()).sum();
    let edges: usize = shells.iter().map(|s| s.edges.len()).sum();
    let vertices: usize = shells.iter().map(|s| s.vertices.len()).sum();
    if faces != face_count || edges != body.edge_count() || vertices != native.vertex_count() {
        return Err("B-rep 分解の位相番号が一致しません。".into());
    }

    // Preflight the exact curve conversion before making face previews. Use
    // native snapshot ordering, not a coordinate sort or coordinate welding.
    for shell in shells {
        append_shell(shell, path, lanes, stop)?;
    }
    for index in 0..face_count {
        stopped(stop)?;
        let face = kernel("B-rep 面の抽出", stop, || {
            topo::copy_face(native, index)
        })?;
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
                        let body =
                            kernel("B-rep 箱", stop, || sk::box_solid(kb::v3(lo), kb::v3(hi)))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use solidcraft_geom::brep::{
        Brep, Edge, EdgeUse, Face, Frame, Surface, VERSION, snapshot::BrepSnapshot,
    };
    use std::f64::consts::TAU;

    #[test]
    fn structurally_valid_degenerate_edges_keep_distinct_topology() {
        // A synthetic structural fixture, not a geometrically valid solid.
        // Two vertex IDs occupy the same point; a closed circle uses one ID.
        let p = [1., 0., 0.];
        let constant = Curve::Spline {
            knots: vec![0., 0., 1., 1.],
            points: vec![p, p],
        };
        let portable = Brep {
            version: VERSION,
            shells: vec![Shell {
                vertices: vec![p, p],
                edges: vec![
                    Edge {
                        vertices: [0, 1],
                        curve: constant.clone(),
                    },
                    Edge {
                        vertices: [1, 0],
                        curve: constant,
                    },
                    Edge {
                        vertices: [0, 0],
                        curve: Curve::CircleArc {
                            frame: Frame {
                                origin: [0.; 3],
                                x_axis: [1., 0., 0.],
                                y_axis: [0., 1., 0.],
                            },
                            radius: 1.,
                            angle: [0., TAU],
                        },
                    },
                ],
                faces: vec![Face {
                    loops: vec![
                        vec![
                            EdgeUse {
                                edge: 0,
                                forward: true,
                            },
                            EdgeUse {
                                edge: 1,
                                forward: true,
                            },
                        ],
                        vec![EdgeUse {
                            edge: 2,
                            forward: true,
                        }],
                    ],
                    surface: Surface::Plane {
                        origin: [0.; 3],
                        u_axis: [1., 0., 0.],
                        v_axis: [0., 1., 0.],
                    },
                    forward: true,
                }],
            }],
        };
        let snapshot = BrepSnapshot::new(portable.clone()).unwrap();
        let shell = snapshot.shell(ShellId::new(0)).unwrap();
        let mut lanes = [Lane::default(), Lane::default(), Lane::default()];
        let path = [0, 0];
        for lane in &mut lanes {
            lane.branch(&path).unwrap();
        }
        append_shell(shell.data(), &path, &mut lanes, &|| false).unwrap();
        assert_eq!(
            lanes[2].tree.branches[&path.to_vec()],
            vec![Value::Point(p), Value::Point(p)]
        );
        let edges = &lanes[1].tree.branches[&path.to_vec()];
        assert_eq!(edges.len(), 3);
        for (index, value) in edges.iter().enumerate() {
            let Value::Curve(curve) = value else {
                panic!("expected exact curve");
            };
            let geometry = curve.geometry.as_ref().unwrap();
            assert_eq!(geometry.point(0.).unwrap(), p);
            assert_eq!(geometry.point(1.).unwrap(), p);
            let midpoint = geometry.point(0.5).unwrap();
            if index < 2 {
                assert_eq!(midpoint, p);
            } else {
                assert!((midpoint[0] + 1.).abs() < 1e-12);
                assert!(midpoint[1].abs() < 1e-12);
            }
        }

        // A collapsed line is rejected by the existing snapshot validation;
        // the node must not silently heal or weld it.
        let mut invalid = portable;
        invalid.shells[0].edges[0].curve = Curve::Line { start: p, end: p };
        assert!(BrepSnapshot::new(invalid).is_err());
    }
}
