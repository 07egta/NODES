//! Node-local Brep Edges contract for native multi-output integration.
//! Legacy BrepEdges keeps its single all-edges output until graph migration.
use crate::curve_geometry::{CurveGeometry, NurbsCurve, scale};
use crate::data_tree::{validate_path, validate_topology};
use crate::kernel_bridge::{self as kb, R, Stop, kernel, stopped};
use crate::model::{DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use crate::multi_port::OutputPort;
use solidcraft_geom::brep::Curve;
use solidcraft_geom::brep::snapshot::{BrepSnapshot, EdgeId, ShellId};
use std::sync::Arc;

/// Node-local output IDs; ID zero remains the legacy all-edges result.
/// Final registration and routing belong to the native multi-port migration.
pub const PORTS: [OutputPort; 3] = [
    OutputPort {
        id: 1,
        label: "Naked",
        kind: DataType::Curve,
    },
    OutputPort {
        id: 2,
        label: "Interior",
        kind: DataType::Curve,
    },
    OutputPort {
        id: 3,
        label: "Non-Manifold",
        kind: DataType::Curve,
    },
];

fn spline(knots: &[f64], points: Vec<[f64; 3]>, weights: Vec<f64>) -> R<CurveGeometry> {
    let degree = knots
        .len()
        .checked_sub(points.len() + 1)
        .ok_or("稜線のノット数が無効です。")?;
    Ok(CurveGeometry::nurbs(NurbsCurve::new(
        degree,
        points,
        weights,
        knots.to_vec(),
    )?))
}

// The exact portable curve, not its endpoint chord or tessellation.
// Procedural intersections have no exact NODES curve basis yet.
fn geometry(curve: &Curve) -> R<CurveGeometry> {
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
                    return Err("稜線の有理重みが無効です。".into());
                }
                points.push([x / w, y / w, z / w]);
                weights.push(w);
            }
            spline(knots, points, weights)
        }
        Curve::Intersection { .. } | Curve::SurfaceIntersection { .. } => {
            Err("手続き的な交線を精密曲線として出力できません。".into())
        }
    }
}

#[derive(Default)]
struct Budget {
    items: usize,
    weight: usize,
}

impl Budget {
    fn add(&mut self, items: usize, weight: usize) -> R<()> {
        self.items = self.items.saturating_add(items);
        self.weight = self.weight.saturating_add(weight);
        if self.items > MAX_ITEMS || self.weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("B-rep 稜線出力が容量の上限を超えました。".into());
        }
        Ok(())
    }
}

/// Classify one immutable portable B-rep into the three curve lanes.
/// Each local edge is emitted exactly once, in shell/edge order. Count
/// coedges (including two uses of a periodic seam on the same face), not
/// distinct face IDs, endpoint pairs, or tessellation triangles.
/// Zero-use redundant records are rejected, not mislabeled as naked.
pub fn solve_snapshot(snapshot: &BrepSnapshot, stop: Stop) -> R<[Vec<Value>; 3]> {
    stopped(stop)?;
    let mut output: [Vec<Value>; 3] = std::array::from_fn(|_| Vec::new());
    let mut budget = Budget::default();
    for s in 0..snapshot.shell_count() {
        stopped(stop)?;
        let shell = snapshot
            .shell(ShellId::new(s as u32))
            .ok_or("B-rep シェルがありません。")?;
        for (i, edge) in shell.data().edges.iter().enumerate() {
            stopped(stop)?;
            let uses = shell
                .edge_uses(EdgeId::new(i as u32))
                .ok_or("B-rep 稜線参照が無効です。")?;
            let lane = match uses.len() {
                0 => return Err("使用されていない B-rep 稜線があります。".into()),
                1 => 0,
                2 => 1,
                _ => 2,
            };
            budget.add(1, 0)?;
            let value = Value::Curve(Arc::new(kb::curve_value(geometry(&edge.curve)?, stop)?));
            budget.add(0, value.weight())?;
            output[lane].push(value);
        }
    }
    stopped(stop)?;
    Ok(output)
}

fn groups(value: &Value, stop: Stop) -> R<[Vec<Value>; 3]> {
    match value {
        Value::Brep(brep) if !brep.body().is_mesh() => {
            let snapshot = kernel("B-rep 稜線", stop, || brep.body().topology_snapshot())?;
            solve_snapshot(&snapshot, stop)
        }
        // ClosedSolid is restricted to exact axis-aligned boxes. Preserve
        // the existing all-edges curve values; each edge is interior.
        Value::Solid(_) => Ok([
            Vec::new(),
            super::run(NodeKind::BrepEdges, &[value], stop)?,
            Vec::new(),
        ]),
        _ => Err("厳密 B-rep または箱を接続してください。".into()),
    }
}

/// One list branch per input item, with the same path on all three lanes.
/// Explicit empty input branches are retained as an empty child at ordinal
/// zero. Errors and cancellation return no partial lane results.
pub fn solve(input: &Tree, stop: Stop) -> R<Vec<(OutputPort, Tree)>> {
    stopped(stop)?;
    validate_topology(input)?;
    let mut trees: [Tree; 3] = std::array::from_fn(|_| Tree::default());
    let mut budget = Budget::default();
    for (path, items) in &input.branches {
        for i in 0..items.len().max(1) {
            stopped(stop)?;
            let mut child = path.clone();
            child.push(i as u32);
            validate_path(&child)?;
            budget.add(0, 3 * (child.len() + 1))?;
            let groups = match items.get(i) {
                Some(value) => groups(value, stop)?,
                None => std::array::from_fn(|_| Vec::new()),
            };
            for (tree, values) in trees.iter_mut().zip(groups) {
                for value in &values {
                    budget.add(1, value.weight())?;
                }
                if tree.branches.insert(child.clone(), values).is_some() {
                    return Err("B-rep 稜線の出力パスが重複しています。".into());
                }
            }
        }
    }
    stopped(stop)?;
    PORTS
        .into_iter()
        .zip(trees)
        .map(|(port, tree)| {
            validate_topology(&tree)?;
            Ok((port, tree))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use solidcraft_geom::Vec3;
    use solidcraft_geom::brep::{Brep, Edge, EdgeUse, Face, Frame, Shell, Surface, VERSION};
    use solidcraft_kernel as sk;
    use std::f64::consts::TAU;

    fn line(vertices: &[[f64; 3]], a: u32, b: u32) -> Edge {
        Edge {
            vertices: [a, b],
            curve: Curve::Line {
                start: vertices[a as usize],
                end: vertices[b as usize],
            },
        }
    }

    fn usage(edge: u32, forward: bool) -> EdgeUse {
        EdgeUse { edge, forward }
    }

    fn snapshot(shells: Vec<Shell>) -> BrepSnapshot {
        BrepSnapshot::new(Brep {
            version: VERSION,
            shells,
        })
        .unwrap()
    }

    // One, two or three planar triangles around the same straight edge.
    // Opposite traversal on the second face; no geometric welding.
    fn fan(count: usize) -> Shell {
        let mut vertices = vec![[0., 0., 0.], [1., 0., 0.]];
        vertices.extend_from_slice(&[[0., 1., 0.], [0., -1., 0.], [0., 0., 1.]][..count]);
        let mut edges = vec![line(&vertices, 0, 1)];
        let mut faces = Vec::new();
        for i in 0..count {
            let v = i as u32 + 2;
            let e = edges.len() as u32;
            edges.push(line(&vertices, 1, v));
            edges.push(line(&vertices, v, 0));
            let wire = if i == 1 {
                vec![usage(0, false), usage(e + 1, false), usage(e, false)]
            } else {
                vec![usage(0, true), usage(e, true), usage(e + 1, true)]
            };
            faces.push(Face {
                loops: vec![wire],
                surface: Surface::Plane {
                    origin: [0.; 3],
                    u_axis: [1., 0., 0.],
                    v_axis: vertices[v as usize],
                },
                forward: i != 1,
            });
        }
        Shell {
            vertices,
            edges,
            faces,
        }
    }

    // Analytic unit cylindrical side: two circular rims and one
    // longitudinal seam, used twice in one face's trim loop.
    fn cylinder_sheet() -> Shell {
        let vertices = vec![[1., 0., 0.], [1., 0., 2.]];
        let frame = Frame {
            origin: [0.; 3],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let top = Frame {
            origin: [0., 0., 2.],
            ..frame.clone()
        };
        let circle = |v, f| Edge {
            vertices: [v, v],
            curve: Curve::CircleArc {
                frame: f,
                radius: 1.,
                angle: [0., TAU],
            },
        };
        Shell {
            edges: vec![
                circle(0, frame.clone()),
                line(&vertices, 0, 1),
                circle(1, top),
            ],
            vertices,
            faces: vec![Face {
                loops: vec![vec![
                    usage(0, true),
                    usage(1, true),
                    usage(2, false),
                    usage(1, false),
                ]],
                surface: Surface::Cylinder {
                    frame,
                    radius: 1.,
                    angle: [0., TAU],
                    height: [0., 2.],
                },
                forward: true,
            }],
        }
    }

    fn counts(groups: &[Vec<Value>; 3]) -> [usize; 3] {
        std::array::from_fn(|i| groups[i].len())
    }

    fn assert_point(actual: [f64; 3], expected: [f64; 3]) {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-9, "{actual:?} != {expected:?}");
        }
    }

    fn curve(value: &Value) -> &CurveGeometry {
        let Value::Curve(c) = value else {
            panic!("expected curve");
        };
        c.geometry.as_ref().expect("exact native curve")
    }

    #[test]
    fn native_box_and_open_face() {
        let body = sk::box_solid(Vec3::ZERO, Vec3::new(2., 3., 4.)).unwrap();
        let closed = body.topology_snapshot().unwrap();
        assert_eq!(
            counts(&solve_snapshot(&closed, &|| false).unwrap()),
            [0, 12, 0]
        );
        let face = sk::nodes_topology::copy_face(&body, 0).unwrap();
        let open = face.topology_snapshot().unwrap();
        assert_eq!(
            counts(&solve_snapshot(&open, &|| false).unwrap()),
            [4, 0, 0]
        );

        let value = Value::Brep(Arc::new(kb::BrepValue::new(body, &|| false).unwrap()));
        let result = solve(&Tree::single(value), &|| false).unwrap();
        assert_eq!(result[0].1.item_count(), 0);
        assert_eq!(result[1].1.item_count(), 12);
        assert_eq!(result[2].1.item_count(), 0);
        for value in &result[1].1.branches[&vec![0, 0]] {
            assert!(curve(value).length_value(&|| false).unwrap() > 0.);
        }
    }

    #[test]
    fn one_two_three_uses_and_shell_local_identity() {
        for (n, expected) in [(1, [3, 0, 0]), (2, [4, 1, 0]), (3, [6, 0, 1])] {
            let snap = snapshot(vec![fan(n)]);
            let before = snap.to_portable();
            let grouped = solve_snapshot(&snap, &|| false).unwrap();
            assert_eq!(counts(&grouped), expected);
            let shared = curve(&grouped[n - 1][0]);
            let [lo, hi] = shared.domain();
            assert_point(shared.point(lo).unwrap(), [0.; 3]);
            assert_point(shared.point(hi).unwrap(), [1., 0., 0.]);
            assert_eq!(snap.to_portable(), before);
        }
        let separate = snapshot(vec![fan(1), fan(1)]);
        assert_eq!(
            counts(&solve_snapshot(&separate, &|| false).unwrap()),
            [6, 0, 0]
        );
    }

    #[test]
    fn seam_is_one_interior_curve_and_rims_stay_curved() {
        let snap = snapshot(vec![cylinder_sheet()]);
        let grouped = solve_snapshot(&snap, &|| false).unwrap();
        assert_eq!(counts(&grouped), [2, 1, 0]);
        let seam = curve(&grouped[1][0]);
        let [lo, hi] = seam.domain();
        assert_point(seam.point(lo).unwrap(), [1., 0., 0.]);
        assert_point(seam.point(hi).unwrap(), [1., 0., 2.]);
        for (rim, z) in grouped[0].iter().zip([0., 2.]) {
            let circle = curve(rim);
            let [lo, hi] = circle.domain();
            assert!(circle.closed().unwrap());
            assert_point(circle.point(lo + (hi - lo) * 0.25).unwrap(), [0., 1., z]);
        }
    }

    #[test]
    fn unused_edge_and_cancellation_fail_closed() {
        let mut shell = fan(1);
        shell.edges.push(line(&shell.vertices, 0, 1));
        assert!(solve_snapshot(&snapshot(vec![shell]), &|| false).is_err());
        assert_eq!(
            solve_snapshot(&snapshot(vec![fan(1)]), &|| true).unwrap_err(),
            kb::STOPPED
        );
        assert!(solve(&Tree::single(Value::Number(1.)), &|| false).is_err());
    }

    #[test]
    fn legacy_box_and_empty_branches_keep_lane_identity() {
        let solid = crate::surface_kernel::ClosedSolid::centered_box(2., 3., 4.).unwrap();
        let input = Tree {
            branches: std::collections::BTreeMap::from([
                (vec![2], vec![Value::Solid(Arc::new(solid))]),
                (vec![2, 0], Vec::new()),
            ]),
        };
        let output = solve(&input, &|| false).unwrap();
        assert_eq!(output.len(), 3);
        for (i, (port, tree)) in output.iter().enumerate() {
            assert_eq!(*port, PORTS[i]);
            assert_eq!(tree.branches.len(), 2);
            assert_eq!(
                tree.branches[&vec![2, 0]].len(),
                if i == 1 { 12 } else { 0 }
            );
            assert!(tree.branches[&vec![2, 0, 0]].is_empty());
        }
    }
}
