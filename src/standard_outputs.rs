//! Node-local grouped output kernels for #1046.
//!
//! This is a consumer of the existing PortId/OutputPort and Data Tree contracts,
//! not a graph evaluator. Inputs have already had their input transforms applied;
//! legacy selector inputs are intentionally excluded from named outputs.
//! The graph's currently declared/routable outputs are unchanged.
use crate::data_tree::{self as dt, ItemMatches, MatchMode};
use crate::engine::cancelled;
use crate::model::{DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind as K, Tree, Value};
use crate::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, OutputPort, PortId, X_PORT, Y_PORT, Z_PORT,
};

/// The new node-local port schema, in component output order. Not the graph
/// registry: integration must explicitly consume this schema. Port zero and
/// existing XYZ projections on point-producing nodes stay reserved.
pub fn ports(kind: K) -> Vec<OutputPort> {
    use DataType::{Any, Mesh, Number, Point};
    let spec: &[(PortId, &'static str, DataType)] = match kind {
        K::PointComponent | K::VectorComponent => &[
            (X_PORT, "X", Number),
            (Y_PORT, "Y", Number),
            (Z_PORT, "Z", Number),
        ],
        K::SetDispatch => &[(DISPATCH_A_PORT, "A", Any), (DISPATCH_B_PORT, "B", Any)],
        K::SetSplitHead | K::SetSplitTail => &[(1, "A", Any), (2, "B", Any)],
        K::SetSortByKeys => &[(1, "Keys", Number), (2, "Values A", Any)],
        K::SplitTree => &[(1, "Positive", Any), (2, "Negative", Any)],
        // GH Paths is not a Value type yet; keep ID 1 reserved.
        K::TreeStatistics => &[(2, "Length", Number), (3, "Count", Number)],
        K::PlaneDeconstruct => &[
            (4, "Origin", Point),
            (5, "X-Axis", Point),
            (6, "Y-Axis", Point),
            (7, "Z-Axis", Point),
        ],
        K::CurveStart | K::CurveEnd => &[(4, "Start", Point), (5, "End", Point)],
        K::CurveEvaluate => &[
            (4, "Point", Point),
            (5, "Tangent", Point),
            (6, "Angle", Number),
        ],
        K::CurveEvaluateLength => &[
            (4, "Point", Point),
            (5, "Tangent", Point),
            (6, "Parameter", Number),
        ],
        K::CurveClosestPoint | K::CurveClosestParameter => &[
            (4, "Point", Point),
            (5, "Parameter", Number),
            (6, "Distance", Number),
        ],
        K::SurfaceClosestPoint | K::SurfaceClosestUv => &[
            (4, "Point", Point),
            (5, "UV Point", Point),
            (6, "Distance", Number),
        ],
        // The frame is deliberately absent until there is a Plane value.
        K::EvaluateSurface => &[
            (4, "Point", Point),
            (5, "Normal", Point),
            (6, "U direction", Point),
            (7, "V direction", Point),
        ],
        // GH's Frame is not representable; reserve its ID.
        K::SurfaceGaussianCurvature | K::SurfaceMeanCurvature => {
            &[(2, "Gaussian", Number), (3, "Mean", Number)]
        }
        // NODES extension: signed ascending order, not GH absolute order.
        K::SurfacePrincipalCurvatures => &[(1, "Minimum", Number), (2, "Maximum", Number)],
        // Reserve IDs 5 and 6 for the unrepresentable Face and Colour types.
        K::MeshVertices | K::MeshVertexNormals => &[(4, "Vertices", Point), (7, "Normals", Point)],
        K::MeshArea | K::MeshCenter => &[(4, "Area", Number), (5, "Centroid", Point)],
        K::MeshSplitPlane => &[(1, "Above", Mesh), (2, "Below", Mesh)],
        _ => &[],
    };
    spec.iter()
        .map(|&(id, label, kind)| OutputPort { id, label, kind })
        .collect()
}

fn input_count(kind: K) -> usize {
    match kind {
        K::PointComponent
        | K::VectorComponent
        | K::CurveStart
        | K::CurveEnd
        | K::SplitTree
        | K::TreeStatistics
        | K::MeshVertices
        | K::MeshVertexNormals
        | K::MeshArea
        | K::MeshCenter => 1,
        K::SetDispatch
        | K::SetSplitHead
        | K::SetSplitTail
        | K::SetSortByKeys
        | K::CurveEvaluate
        | K::CurveEvaluateLength
        | K::CurveClosestPoint
        | K::CurveClosestParameter
        | K::SurfaceClosestPoint
        | K::SurfaceClosestUv => 2,
        K::PlaneDeconstruct
        | K::EvaluateSurface
        | K::SurfaceGaussianCurvature
        | K::SurfaceMeanCurvature
        | K::SurfacePrincipalCurvatures => 3,
        K::MeshSplitPlane => 4,
        _ => 0,
    }
}

fn single(values: impl IntoIterator<Item = Value>) -> Vec<Vec<Value>> {
    values.into_iter().map(|value| vec![value]).collect()
}

/// Stable Euclidean distance without squaring large coordinate differences.
fn distance(a: [f64; 3], b: [f64; 3]) -> Result<f64, String> {
    let value = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
    if !value.is_finite() {
        return Err("距離が有限値ではありません。".into());
    }
    Ok(value)
}

/// Explicit input clock for Evaluate Curve. The native option follows GH1's
/// curve-domain parameter; the normalized option corresponds to reparameterize.
/// Neither option changes the geometry or interprets the parameter as arc length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveParameterSpace {
    Native,
    Normalized,
}

/// Point, oriented tangent and unsigned kink angle from existing derivative jets.
/// Open endpoints have one inward side; a closed seam compares both ends.
fn curve_evaluation(
    geometry: &crate::curve_geometry::CurveGeometry,
    parameter: f64,
    space: CurveParameterSpace,
) -> Result<Vec<Vec<Value>>, String> {
    use crate::curve_geometry::{KnotSide, Point3, cross, dot, norm, unit};
    let [start, end] = match space {
        CurveParameterSpace::Native => geometry.domain(),
        CurveParameterSpace::Normalized => [0., 1.],
    };
    if !parameter.is_finite()
        || start == end
        || !start.is_finite()
        || !end.is_finite()
        || parameter < start.min(end)
        || parameter > start.max(end)
    {
        return Err("曲線パラメータが区間外です。".into());
    }
    let jet = |t: f64, side: KnotSide| -> Result<Vec<Point3>, String> {
        if space == CurveParameterSpace::Normalized {
            return geometry.derivative_jet(t, 1, side);
        }
        if let Some(curve) = geometry.as_nurbs() {
            // Do not round-trip an exact native knot through [0, 1].
            // Select the inward side of a trim and orient the tangent along
            // traversal. The native derivative magnitude is immaterial.
            let side = if t == start {
                KnotSide::Right
            } else if t == end {
                KnotSide::Left
            } else {
                side
            };
            let side = match (start > end, side) {
                (true, KnotSide::Left) => KnotSide::Right,
                (true, KnotSide::Right) => KnotSide::Left,
                (_, side) => side,
            };
            let mut result = curve.derivative_jet(t, 1, side)?;
            if start > end {
                let derivative = result
                    .get_mut(1)
                    .ok_or("曲線の微分結果が不足しています。")?;
                *derivative = derivative.map(|x| -x);
            }
            return Ok(result);
        }
        // Analytic non-NURBS curves have no knot-side ambiguity. Use the
        // existing normalized evaluator without changing their geometry.
        let normalized = if t == start {
            0.
        } else if t == end {
            1.
        } else {
            (t - start) / (end - start)
        };
        geometry.derivative_jet(normalized, 1, side)
    };
    let current = jet(parameter, KnotSide::Right)?;
    let [point, derivative] = current.as_slice() else {
        return Err("曲線の微分結果が不足しています。".into());
    };
    // Normalize the direction rather than its physical speed. Even finite
    // derivative components can have an overflowing or subnormal length.
    let unit_tangent = |d: Point3| {
        let scale = d.iter().map(|x| x.abs()).fold(0_f64, f64::max);
        if scale > 0. && scale.is_finite() {
            unit(d.map(|x| x / scale))
        } else {
            unit(d)
        }
    };
    let tangent = unit_tangent(*derivative)?;
    let endpoint = parameter == start || parameter == end;
    let angle = if endpoint && !geometry.closed()? {
        0.
    } else {
        let (other_t, side) = if parameter == end {
            (start, KnotSide::Right)
        } else if parameter == start {
            (end, KnotSide::Left)
        } else {
            (parameter, KnotSide::Left)
        };
        let other = jet(other_t, side)?;
        let [_, derivative] = other.as_slice() else {
            return Err("曲線の微分結果が不足しています。".into());
        };
        let other = unit_tangent(*derivative)?;
        norm(cross(tangent, other)).atan2(dot(tangent, other))
    };
    Ok(single([
        Value::Point(*point),
        Value::Point(tangent),
        Value::Number(angle),
    ]))
}

fn item_values(
    kind: K,
    args: &[&Value],
    curve_space: CurveParameterSpace,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Vec<Value>>, String> {
    cancelled(stop)?;
    match kind {
        K::PointComponent | K::VectorComponent => {
            let Value::Point(p) = args[0] else {
                return Err("点またはベクトルを接続してください。".into());
            };
            if p.iter().any(|x| !x.is_finite()) {
                return Err("座標は有限値にしてください。".into());
            }
            Ok(single(p.iter().copied().map(Value::Number)))
        }
        K::PlaneDeconstruct => Ok(single(crate::gh_vector::deconstruct_plane_parts(args)?)),
        K::CurveStart | K::CurveEnd | K::CurveEvaluate | K::CurveEvaluateLength => {
            let Value::Curve(curve) = args[0] else {
                return Err("曲線を接続してください。".into());
            };
            let geometry = crate::curve_nodes::geometry(curve)?;
            if matches!(kind, K::CurveStart | K::CurveEnd) {
                return Ok(single([
                    Value::Point(geometry.point(0.)?),
                    Value::Point(geometry.point(1.)?),
                ]));
            }
            if kind == K::CurveEvaluate {
                return curve_evaluation(&geometry, args[1].number()?, curve_space);
            }
            // Preserve the legacy arc-length inversion and tangent convention.
            let table = geometry.length_table(stop)?;
            let parameter = table.parameter(&geometry, args[1].number()?, stop)?;
            Ok(single([
                Value::Point(geometry.point(parameter)?),
                Value::Point(geometry.tangent(parameter)?),
                Value::Number(parameter),
            ]))
        }
        K::CurveClosestPoint | K::CurveClosestParameter => {
            let (Value::Curve(curve), Value::Point(query)) = (args[0], args[1]) else {
                return Err("曲線と検索点を接続してください。".into());
            };
            let geometry = crate::curve_nodes::geometry(curve)?;
            let parameter = geometry.closest_parameter(*query, stop)?;
            let point = geometry.point(parameter)?;
            Ok(single([
                Value::Point(point),
                Value::Number(parameter),
                Value::Number(distance(point, *query)?),
            ]))
        }
        K::SurfaceClosestPoint | K::SurfaceClosestUv => {
            let (Value::Surface(surface), Value::Point(query)) = (args[0], args[1]) else {
                return Err("曲面と検索点を接続してください。".into());
            };
            if query.iter().any(|x| !x.is_finite()) {
                return Err("点の座標が無効です。".into());
            }
            // Use the existing UV search once, then evaluate its selected UV.
            // Do not run the separate legacy closest-point search as well.
            let uv = crate::gh_curve_surface::run_item(K::SurfaceClosestUv, args, stop)?;
            let [u, v] = uv.as_slice() else {
                return Err("UVの出力数が一致しません。".into());
            };
            let (u, v) = (u.number()?, v.number()?);
            let point = surface.geometry().evaluate(u, v)?.point;
            Ok(single([
                Value::Point(point),
                Value::Point([u, v, 0.]),
                Value::Number(distance(point, *query)?),
            ]))
        }
        K::EvaluateSurface => {
            let Value::Surface(surface) = args[0] else {
                return Err("曲面を接続してください。".into());
            };
            let geometry = surface.geometry();
            let (u, v) = (args[1].number()?, args[2].number()?);
            let sample = geometry.evaluate(u, v)?;
            // Analytic sphere normals remain defined at the UV poles even
            // when the U derivative vanishes. Keep generic singularities
            // as errors by delegating to the existing surface normal API.
            let normal = sample.normal().or_else(|_| geometry.normal(u, v))?;
            Ok(single([
                Value::Point(sample.point),
                Value::Point(normal),
                Value::Point(sample.du),
                Value::Point(sample.dv),
            ]))
        }
        K::SurfaceGaussianCurvature | K::SurfaceMeanCurvature => {
            let Value::Surface(surface) = args[0] else {
                return Err("曲面を接続してください。".into());
            };
            let (u, v) = (args[1].number()?, args[2].number()?);
            let curvature = surface.geometry().curvature(u, v, stop)?;
            Ok(single([
                Value::Number(curvature.gaussian),
                Value::Number(curvature.mean),
            ]))
        }
        K::MeshVertices | K::MeshVertexNormals => {
            let Value::Mesh(mesh) = args[0] else {
                return Err("メッシュを接続してください。".into());
            };
            // Use the existing checked normal computation, retaining vertex order.
            if mesh.vertices.iter().flatten().any(|x| !x.is_finite()) {
                return Err("頂点の座標が無効です。".into());
            }
            let normals = crate::gh_params_mesh::run_item(K::MeshVertexNormals, args, stop)?;
            if normals.len() != mesh.vertices.len() {
                return Err("頂点と法線の数が一致しません。".into());
            }
            let vertices = mesh.vertices.iter().copied().map(Value::Point).collect();
            Ok(vec![vertices, normals])
        }
        K::MeshArea | K::MeshCenter => {
            let Value::Mesh(mesh) = args[0] else {
                return Err("メッシュを接続してください。".into());
            };
            // The existing area integration already computes both area and centroid.
            let (area, center) = crate::mesh_fabrication::area_center(mesh, stop)?;
            if !area.is_finite() || area <= 0. || center.iter().any(|v| !v.is_finite()) {
                return Err("有効な面積と面積重心がありません。".into());
            }
            Ok(single([Value::Number(area), Value::Point(center)]))
        }
        K::MeshSplitPlane => {
            let (Value::Mesh(mesh), Value::Point(origin), Value::Point(normal)) =
                (args[0], args[1], args[2])
            else {
                return Err("メッシュと平面上の点、法線を接続してください。".into());
            };
            let cap = match args[3].number()? {
                0. => false,
                1. => true,
                _ => return Err("蓋は0または1です。".into()),
            };
            let (above, below) =
                crate::mesh_geometry_checks::split_by_plane(mesh, *origin, *normal, cap, stop)?;
            // Do not lose the side identity when one result is empty.
            let lane = |mesh: crate::model::Mesh| {
                if mesh.triangles.is_empty() {
                    Vec::new()
                } else {
                    vec![Value::Mesh(std::sync::Arc::new(mesh))]
                }
            };
            Ok(vec![lane(above), lane(below)])
        }
        K::SurfacePrincipalCurvatures => {
            let values = crate::surface_nodes::run(kind, args, stop)?;
            if values.len() != 2 {
                return Err("主曲率の出力数が一致しません。".into());
            }
            Ok(single(values))
        }
        _ => Err("未対応の複数出力アイテムノードです。".into()),
    }
}

fn list_values(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Vec<Value>>, String> {
    cancelled(stop)?;
    let list = lists[0];
    let other = lists[1];
    match kind {
        K::SetDispatch => {
            if list.is_empty() && other.is_empty() {
                return Ok(vec![Vec::new(), Vec::new()]);
            }
            let pattern = other
                .iter()
                .map(|v| v.number().map(|n| n != 0.))
                .collect::<Result<Vec<_>, _>>()?;
            let (a, b) = dt::dispatch(list, &pattern)?;
            cancelled(stop)?;
            Ok(vec![a, b])
        }
        K::SetSplitHead | K::SetSplitTail => {
            let index = other.first().ok_or("分割位置がありません。")?.number()?;
            // GH1's Index input is Int32; a split does not allocate by index.
            // Negative indices are not tail-relative in GH1 Split List.
            if index.fract() != 0. || !(0. ..=f64::from(i32::MAX)).contains(&index) {
                return Err("分割位置は 0 以上の32ビット整数にしてください。".into());
            }
            let (a, b) = dt::split_list(list, index as usize);
            Ok(vec![a.to_vec(), b.to_vec()])
        }
        K::SetSortByKeys => {
            if list.len() != other.len() {
                return Err("キーの数と値の数が同じではありません。".into());
            }
            // Sort bounded ordinal values with the existing stable keyed sort.
            // Both lanes use that single permutation, never two independent sorts.
            let ordinals: Vec<_> = (0..list.len())
                .map(|index| Value::Number(index as f64))
                .collect();
            let order = crate::gh_gaps2::run_list(kind, &[&ordinals, other], stop)?;
            let mut keys = Vec::with_capacity(order.len());
            let mut values = Vec::with_capacity(order.len());
            for ordinal in order {
                cancelled(stop)?;
                let index = ordinal.number()? as usize;
                keys.push(other.get(index).ok_or("キーの順序が無効です。")?.clone());
                values.push(list.get(index).ok_or("値の順序が無効です。")?.clone());
            }
            Ok(vec![keys, values])
        }
        _ => Err("未対応の複数出力リストノードです。".into()),
    }
}

fn append(
    branch: &mut [Vec<Value>],
    counts: &mut [usize],
    weights: &mut [usize],
    values: Vec<Vec<Value>>,
) -> Result<(), String> {
    if values.len() != branch.len() {
        return Err("出力数が一致しません。".into());
    }
    for (i, values) in values.into_iter().enumerate() {
        counts[i] = counts[i].saturating_add(values.len());
        weights[i] = values
            .iter()
            .fold(weights[i], |n, v| n.saturating_add(v.weight()));
        if counts[i] > MAX_ITEMS || weights[i] > MAX_TOTAL_WEIGHT / 2 {
            return Err("複数出力が容量の上限を超えました。".into());
        }
        branch[i].extend(values);
    }
    Ok(())
}

/// Compute all supported named outputs once per matched item/branch. Returns
/// ports in schema order; each Tree is independent. The function does not mutate
/// the graph or input trees, and returns no partial output on error/cancellation.
/// `mask` is the existing Split Tree script text (required only for Split Tree).
/// Legacy side/axis/part selectors are not accepted as additional inputs.
pub fn solve(
    kind: K,
    inputs: &[Tree],
    mode: MatchMode,
    mask: Option<&str>,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<(OutputPort, Tree)>, String> {
    // Preserve the existing grouped API's normalized input convention.
    solve_with_curve_space(
        kind,
        inputs,
        mode,
        mask,
        CurveParameterSpace::Normalized,
        stop,
    )
}

/// GH1-facing Evaluate Curve adapter. Inputs are C and t, outputs are P, T, A.
/// The caller selects the curve input's parameter space explicitly rather than
/// guessing from the numeric value. The existing matching and output budgets
/// apply unchanged; there is no third component input or new graph port.
pub fn solve_evaluate_curve(
    inputs: &[Tree],
    mode: MatchMode,
    space: CurveParameterSpace,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<(OutputPort, Tree)>, String> {
    solve_with_curve_space(K::CurveEvaluate, inputs, mode, None, space, stop)
}

fn solve_with_curve_space(
    kind: K,
    inputs: &[Tree],
    mode: MatchMode,
    mask: Option<&str>,
    curve_space: CurveParameterSpace,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<(OutputPort, Tree)>, String> {
    cancelled(stop)?;
    let ports = ports(kind);
    if ports.is_empty() || inputs.len() != input_count(kind) {
        return Err("未対応のノード、または入力数が一致しません。".into());
    }
    for input in inputs {
        dt::validate_topology(input)?;
    }
    let trees = match kind {
        K::SplitTree => crate::gh_tree_mask::split_tree_pair(
            &inputs[0],
            mask.ok_or("分割マスクがありません。")?,
            stop,
        )?
        .into_iter()
        .collect(),
        K::TreeStatistics => {
            let stats = dt::statistics(&inputs[0]);
            // GH exposes Length as an ordered list, not a list of path components.
            let lengths = Tree {
                branches: [(
                    vec![0],
                    stats
                        .iter()
                        .map(|(_, n)| Value::Number(*n as f64))
                        .collect(),
                )]
                .into(),
            };
            vec![lengths, Tree::single(Value::Number(stats.len() as f64))]
        }
        _ => {
            let mut trees = vec![Tree::default(); ports.len()];
            let mut counts = vec![0; ports.len()];
            let mut weights = vec![0usize; ports.len()];
            let mut matched = 0;
            let mut args = Vec::new();
            for entry in dt::match_branches(inputs)? {
                cancelled(stop)?;
                let mut branch = vec![Vec::new(); ports.len()];
                for weight in &mut weights {
                    *weight = weight.saturating_add(entry.path.len() + 1);
                    if *weight > MAX_TOTAL_WEIGHT / 2 {
                        return Err("複数出力が容量の上限を超えました。".into());
                    }
                }
                if matches!(
                    kind,
                    K::SetDispatch | K::SetSplitHead | K::SetSplitTail | K::SetSortByKeys
                ) {
                    append(
                        &mut branch,
                        &mut counts,
                        &mut weights,
                        list_values(kind, &entry.lists, stop)?,
                    )?;
                } else {
                    let mut items = ItemMatches::new(&entry.lists, mode, MAX_ITEMS - matched)?;
                    matched += items.cardinality();
                    while items.next_into(&mut args) {
                        append(
                            &mut branch,
                            &mut counts,
                            &mut weights,
                            item_values(kind, &args, curve_space, stop)?,
                        )?;
                    }
                    args.clear();
                }
                for (tree, values) in trees.iter_mut().zip(branch) {
                    tree.branches.insert(entry.path.clone(), values);
                }
            }
            trees
        }
    };
    cancelled(stop)?;
    if trees.len() != ports.len() {
        return Err("出力数が一致しません。".into());
    }
    for (port, tree) in ports.iter().zip(&trees) {
        cancelled(stop)?;
        dt::validate_topology(tree)?;
        for value in tree.branches.values().flatten() {
            if port.kind != DataType::Any && port.kind != value.kind() {
                return Err("出力の型が一致しません。".into());
            }
        }
    }
    Ok(ports.into_iter().zip(trees).collect())
}
