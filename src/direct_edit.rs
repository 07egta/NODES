//! Direct CAD operation adapters. No scene, picking, persistence or graph evaluator is
//! implemented here. The document owner supplies independent geometry and a session stamp;
//! previews never write to either the scene or a source graph.
use crate::curve_geometry::{add, cross, dot, scale, sub, unit};
use crate::engine::{Evaluation, Evaluator, checked_tree, map_affine_shape};
use crate::kernel_bridge::{self as kb, BrepValue, R, Stop};
use crate::kernel_ops as ko;
use crate::model::{DataType, Graph, MAX_TOTAL_WEIGHT, NodeId, NodeKind, Tree, Value};
use crate::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use solidcraft_geom::Plane;
use solidcraft_kernel as sk;
use std::collections::BTreeSet;
use std::sync::Arc;

mod verified_handles;
pub use verified_handles::{
    PointDragPreview, PointDragRequest, ProfileExtrusionPreview, prepare_point_drag,
    prepare_profile_extrusion,
};

type P3 = [f64; 3];

/// Supplied by the document owner. A new document must have a distinct session,
/// and every edit (including undo/redo and selection/topology changes) a fresh revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub session: u64,
    pub revision: u64,
}

/// Native local topology indices, not indices of triangles in a viewport mesh.
/// All lengths are mm; rotation is in degrees. Tool objects are read-only,
/// except that Join replaces its entire explicit selection.
#[derive(Clone, Debug)]
pub enum DirectCommand {
    Move(P3),
    Rotate {
        pivot: P3,
        axis: P3,
        degrees: f64,
    },
    Scale {
        pivot: P3,
        factors: P3,
    },
    Mirror {
        origin: P3,
        normal: P3,
    },
    MoveCageControls {
        indices: Vec<usize>,
        delta: P3,
    },
    TrimPlane {
        origin: P3,
        normal: P3,
        keep_normal: bool,
    },
    SplitPlane {
        origin: P3,
        normal: P3,
    },
    TrimCurve {
        start: f64,
        end: f64,
    },
    SplitCurve {
        parameter: f64,
    },
    Join,
    Boolean(kb::Bool),
    Fillet {
        radius: f64,
        edges: Vec<usize>,
    },
    Chamfer {
        distance: f64,
        edges: Vec<usize>,
    },
    Shell {
        thickness: f64,
        openings: Vec<usize>,
    },
    OffsetSolid {
        distance: f64,
        face: Option<usize>,
    },
}

/// A reversible replacement, not an alternative document/history store.
/// The caller checkpoints its existing document exactly once before replacing
/// the selected objects; secondary Boolean/trim tools are not removed.
#[derive(Debug)]
pub struct Replacement {
    pub before: Vec<Value>,
    pub after: Vec<Value>,
}

/// Can be rendered or discarded. Consuming it with a matching stamp gives
/// the document owner a replacement to apply atomically. The owner must also
/// retain the selected object IDs and check locks and source/link policy.
#[derive(Debug)]
pub struct DirectPreview {
    stamp: Stamp,
    replacement: Replacement,
}

impl DirectPreview {
    pub fn result(&self) -> &[Value] {
        &self.replacement.after
    }

    pub fn accept(self, current: Stamp, stop: Stop) -> R<Replacement> {
        kb::stopped(stop)?;
        if current != self.stamp {
            return Err("選択または作品が変更されました。操作をやり直してください。".into());
        }
        Ok(self.replacement)
    }
}

fn bounded(p: P3) -> bool {
    p.iter()
        .all(|x| x.is_finite() && x.abs() <= kb::limits::MAX_COORDINATE)
}

fn check_point(p: P3) -> R<P3> {
    if bounded(p) {
        Ok(p)
    } else {
        Err("座標・移動量が無効または上限を超えています。".into())
    }
}

fn checked_axis(axis: P3) -> R<P3> {
    check_point(axis)?;
    unit(axis).map_err(|_| "軸または法線が無効です。".into())
}

fn native(value: &Value) -> R<&BrepValue> {
    match value {
        Value::Brep(b) if !b.body().is_mesh() => Ok(b),
        _ => Err("厳密 B-rep を選択してください。表示メッシュでは編集できません。".into()),
    }
}

fn as_brep(b: BrepValue) -> Value {
    Value::Brep(Arc::new(b))
}

fn check_indices(indices: &[usize], count: usize) -> R<()> {
    if indices.is_empty() || indices.len() > count {
        return Err("編集する要素を明示的に選択してください。".into());
    }
    let mut seen = BTreeSet::new();
    for &i in indices {
        if i >= count || !seen.insert(i) {
            return Err(format!("要素番号 {i} が範囲外または重複しています。"));
        }
    }
    Ok(())
}

/// Only construct affine command arguments here; the geometry mapping and
/// native matrix transformation remain in the existing engine/kernel.
struct Affine {
    columns: [P3; 3],
    translation: P3,
    reflected: bool,
}

impl Affine {
    fn vector(&self, p: P3) -> P3 {
        add(
            add(scale(self.columns[0], p[0]), scale(self.columns[1], p[1])),
            scale(self.columns[2], p[2]),
        )
    }

    fn point(&self, p: P3) -> P3 {
        add(self.vector(p), self.translation)
    }

    fn about(pivot: P3, linear: impl Fn(P3) -> P3, reflected: bool) -> Self {
        let columns = [
            linear([1., 0., 0.]),
            linear([0., 1., 0.]),
            linear([0., 0., 1.]),
        ];
        let mut result = Self {
            columns,
            translation: [0.; 3],
            reflected,
        };
        result.translation = sub(pivot, result.vector(pivot));
        result
    }

    fn matrix(&self) -> [[f64; 4]; 4] {
        let [a, b, c] = self.columns;
        let t = self.translation;
        [
            [a[0], a[1], a[2], 0.],
            [b[0], b[1], b[2], 0.],
            [c[0], c[1], c[2], 0.],
            [t[0], t[1], t[2], 1.],
        ]
    }
}

fn affine(value: &Value, a: &Affine, stop: Stop) -> R<Value> {
    match value {
        Value::Brep(_) => {
            let b = native(value)?;
            let body = kb::kernel("直接変形", stop, || {
                sk::transform_matrix(b.body(), a.matrix())
            })?;
            let transformed = BrepValue::new(body, stop)?;
            if b.native_is_closed() && !transformed.native_is_closed() {
                return Err("変形により閉じた B-rep の位相が失われました。".into());
            }
            Ok(as_brep(transformed))
        }
        Value::Surface(s) => {
            let mut form = s.geometry().exact_form()?;
            match &mut form {
                ExactSurface::Plane { origin, u, v } => {
                    *origin = a.point(*origin);
                    *u = a.vector(*u);
                    *v = a.vector(*v);
                }
                ExactSurface::Nurbs { points, .. } => {
                    for p in points {
                        kb::stopped(stop)?;
                        *p = check_point(a.point(*p))?;
                    }
                }
                _ => {
                    return Err(
                        "この解析曲面の直接変形は未対応です。精密 B-rep を使用してください。"
                            .into(),
                    );
                }
            }
            Ok(Value::Surface(Arc::new(SurfaceValue::new(
                Surface::from_exact_form(form)?,
                stop,
            )?)))
        }
        Value::Point(_) | Value::Curve(_) | Value::Mesh(_) => {
            let mut result = map_affine_shape(value, |p| a.point(p), stop)?;
            if a.reflected
                && let Value::Mesh(mesh) = &mut result
            {
                for (i, triangle) in Arc::make_mut(mesh).triangles.iter_mut().enumerate() {
                    if i % 256 == 0 {
                        kb::stopped(stop)?;
                    }
                    triangle.swap(1, 2);
                }
            }
            Ok(result)
        }
        _ => Err("この形状の直接変形は未対応です。メッシュへの自動変換は行いません。".into()),
    }
}

fn move_controls(value: &Value, indices: &[usize], delta: P3, stop: Stop) -> R<Value> {
    check_point(delta)?;
    let Value::Cage(cage) = value else {
        return Err(
            "SubD/T-spline ケージを選択してください。NURBS 制御点編集は専用 API で行います。"
                .into(),
        );
    };
    check_indices(indices, cage.vertices().len())?;
    let op = crate::subd::EditOp::Move {
        verts: indices.to_vec(),
        d: delta,
        sym: None,
    };
    Ok(Value::Cage(Arc::new(cage.edit(&op, stop)?)))
}

fn curve_geometry(value: &Value) -> R<&crate::curve_geometry::CurveGeometry> {
    match value {
        Value::Curve(c) => c
            .geometry
            .as_ref()
            .ok_or_else(|| "精密曲線を選択してください。".into()),
        _ => Err("精密曲線を選択してください。".into()),
    }
}

fn curve_part(
    g: &crate::curve_geometry::CurveGeometry,
    start: f64,
    end: f64,
    stop: Stop,
) -> R<Value> {
    let [a, b] = g.domain();
    if !start.is_finite()
        || !end.is_finite()
        || start == end
        || start < a.min(b)
        || start > a.max(b)
        || end < a.min(b)
        || end > a.max(b)
    {
        return Err("曲線の有効パラメータ範囲内を指定してください。".into());
    }
    Ok(Value::Curve(Arc::new(kb::curve_value(
        g.subcurve(start, end)?,
        stop,
    )?)))
}

fn is_batch_transform(command: &DirectCommand) -> bool {
    matches!(
        command,
        DirectCommand::Move(_)
            | DirectCommand::Rotate { .. }
            | DirectCommand::Scale { .. }
            | DirectCommand::Mirror { .. }
    )
}

fn execute(selection: &[Value], command: &DirectCommand, stop: Stop) -> R<Vec<Value>> {
    kb::stopped(stop)?;
    let first = selection
        .first()
        .ok_or("独立 CAD 形状を選択してください。")?;
    // Resolve and validate every selected value before publishing a replacement.
    // One unsupported or cancelled object rejects the entire selection.
    if selection.len() > 1 && is_batch_transform(command) {
        let mut results = Vec::with_capacity(selection.len());
        let mut total_weight = 0usize;
        for value in selection {
            kb::stopped(stop)?;
            let mut result = execute(std::slice::from_ref(value), command, stop)?;
            total_weight = total_weight.saturating_add(weight(&result));
            if total_weight > MAX_TOTAL_WEIGHT {
                return Err("結果が編集作業の上限を超えています。".into());
            }
            results.append(&mut result);
        }
        return Ok(results);
    }
    let expected = match command {
        DirectCommand::Boolean(_) => 2,
        DirectCommand::Join if (2..=64).contains(&selection.len()) => selection.len(),
        DirectCommand::Join => return Err("結合する 2〜64 個の B-rep を選択してください。".into()),
        _ => 1,
    };
    if selection.len() != expected {
        return Err(format!("この操作には {expected} 個の選択が必要です。"));
    }
    match command {
        DirectCommand::Move(delta) => {
            check_point(*delta)?;
            match first {
                Value::Cage(c) => move_controls(
                    first,
                    &(0..c.vertices().len()).collect::<Vec<_>>(),
                    *delta,
                    stop,
                ),
                _ => {
                    let mut a = Affine::about([0.; 3], |p| p, false);
                    a.translation = *delta;
                    affine(first, &a, stop)
                }
            }
            .map(|v| vec![v])
        }
        DirectCommand::Rotate {
            pivot,
            axis,
            degrees,
        } => {
            check_point(*pivot)?;
            let axis = checked_axis(*axis)?;
            if !degrees.is_finite() || degrees.abs() > 360. {
                return Err("回転角は -360〜360 度で指定してください。".into());
            }
            let (s, c) = degrees.to_radians().sin_cos();
            let a = Affine::about(
                *pivot,
                |p| {
                    add(
                        add(scale(p, c), scale(cross(axis, p), s)),
                        scale(axis, dot(axis, p) * (1. - c)),
                    )
                },
                false,
            );
            affine(first, &a, stop).map(|v| vec![v])
        }
        DirectCommand::Scale { pivot, factors } => {
            check_point(*pivot)?;
            if factors
                .iter()
                .any(|f| !f.is_finite() || !(1e-6..=1e6).contains(f))
            {
                return Err("倍率は 0 より大きい有限の範囲にしてください。反転は Mirror を使用してください。".into());
            }
            let a = Affine::about(
                *pivot,
                |p| std::array::from_fn(|i| p[i] * factors[i]),
                false,
            );
            affine(first, &a, stop).map(|v| vec![v])
        }
        DirectCommand::Mirror { origin, normal } => {
            check_point(*origin)?;
            let n = checked_axis(*normal)?;
            let a = Affine::about(*origin, |p| sub(p, scale(n, 2. * dot(n, p))), true);
            affine(first, &a, stop).map(|v| vec![v])
        }
        DirectCommand::MoveCageControls { indices, delta } => {
            move_controls(first, indices, *delta, stop).map(|v| vec![v])
        }
        DirectCommand::TrimPlane {
            origin,
            normal,
            keep_normal,
        } => {
            check_point(*origin)?;
            Ok(vec![as_brep(ko::trim_by_any_plane(
                native(first)?,
                *origin,
                checked_axis(*normal)?,
                *keep_normal,
                stop,
            )?)])
        }
        DirectCommand::SplitPlane { origin, normal } => {
            let b = native(first)?;
            let plane = Plane::from_normal(
                kb::v3(check_point(*origin)?),
                kb::v3(checked_axis(*normal)?),
            )
            .ok_or("切断平面を作れません。")?;
            let pieces = kb::kernel("分割", stop, || {
                sk::split_body(b.body(), &sk::SplitTool::Plane(plane))
            })?;
            if !(2..=64).contains(&pieces.len()) {
                return Err("分割結果は 2〜64 個である必要があります。".into());
            }
            let mut out = Vec::with_capacity(pieces.len());
            for body in pieces {
                kb::stopped(stop)?;
                let piece = BrepValue::new(body, stop)?;
                if b.native_is_closed() && !piece.native_is_closed() {
                    return Err("分割後の閉じた位相を確認できません。".into());
                }
                out.push(as_brep(piece));
            }
            Ok(out)
        }
        DirectCommand::TrimCurve { start, end } => {
            curve_part(curve_geometry(first)?, *start, *end, stop).map(|v| vec![v])
        }
        DirectCommand::SplitCurve { parameter } => {
            let g = curve_geometry(first)?;
            let [start, end] = g.domain();
            Ok(vec![
                curve_part(g, start, *parameter, stop)?,
                curve_part(g, *parameter, end, stop)?,
            ])
        }
        DirectCommand::Join => {
            let mut bodies = Vec::with_capacity(selection.len());
            let mut face_count = 0usize;
            for value in selection {
                kb::stopped(stop)?;
                let b = native(value)?;
                if b.native_is_closed() {
                    return Err("閉じた立体の結合には Boolean Union を使用してください。".into());
                }
                face_count = face_count.saturating_add(b.face_count());
                bodies.push(b.body().clone());
            }
            let joined = kb::stitch_bodies(&bodies, stop)?;
            if joined.face_count() != face_count || joined.body().shell_count() != 1 {
                return Err("全ての面を保持した一つの連結形状に結合できませんでした。".into());
            }
            Ok(vec![as_brep(joined)])
        }
        DirectCommand::Boolean(op) => Ok(vec![as_brep(kb::boolean(
            native(first)?,
            native(&selection[1])?,
            *op,
            stop,
        )?)]),
        DirectCommand::Fillet { radius, edges } => {
            let b = native(first)?;
            check_indices(edges, b.edge_count())?;
            Ok(vec![as_brep(kb::fillet(b, *radius, edges, stop)?)])
        }
        DirectCommand::Chamfer { distance, edges } => {
            let b = native(first)?;
            check_indices(edges, b.edge_count())?;
            Ok(vec![as_brep(kb::chamfer(b, *distance, edges, stop)?)])
        }
        DirectCommand::Shell {
            thickness,
            openings,
        } => {
            let b = native(first)?;
            let result = if openings.is_empty() {
                kb::shell(b, *thickness, None, stop)?
            } else {
                check_indices(openings, b.face_count())?;
                ko::shell_faces(b, *thickness, openings, stop)?
            };
            Ok(vec![as_brep(result)])
        }
        DirectCommand::OffsetSolid { distance, face } => {
            let b = native(first)?;
            if face.is_some_and(|i| i >= b.face_count()) {
                return Err("面番号が範囲外です。".into());
            }
            Ok(vec![as_brep(ko::offset_solid_edit(
                b,
                face.map(|i| i as f64),
                *distance,
                stop,
            )?)])
        }
    }
}

fn weight(values: &[Value]) -> usize {
    values
        .iter()
        .fold(0usize, |sum, v| sum.saturating_add(v.weight()))
}

/// Independent object editing. Does not modify selection, linked geometry,
/// source nodes, or their wires. Pass only resolved independent objects.
pub fn prepare_direct(
    stamp: Stamp,
    selection: &[Value],
    command: &DirectCommand,
    stop: Stop,
) -> R<DirectPreview> {
    kb::stopped(stop)?;
    if selection.len() > 64 || weight(selection) > MAX_TOTAL_WEIGHT {
        return Err("選択形状が編集作業の上限を超えています。".into());
    }
    let after = execute(selection, command, stop)?;
    if after.is_empty() || weight(&after) > MAX_TOTAL_WEIGHT {
        return Err("結果が空、または編集作業の上限を超えています。".into());
    }
    for value in &after {
        checked_tree(Tree::single(value.clone()), stop)?;
    }
    kb::stopped(stop)?;
    let replaced = if matches!(command, DirectCommand::Join) || is_batch_transform(command) {
        selection.len()
    } else {
        1
    };
    Ok(DirectPreview {
        stamp,
        replacement: Replacement {
            before: selection[..replaced].to_vec(),
            after,
        },
    })
}

/// An explicit inverse-update request; the handle supplies a known scalar
/// binding, not a guessed solution of an arbitrary graph.
#[derive(Clone, Copy, Debug)]
pub struct ParameterChange<'a> {
    pub target: NodeId,
    pub input: &'a str,
    pub value: f64,
}

#[derive(Debug)]
pub struct ParameterPreview {
    stamp: Stamp,
    original: Graph,
    candidate: Graph,
    destinations: Vec<(NodeId, String)>,
    targets: BTreeSet<NodeId>,
    verified: bool,
}

impl ParameterPreview {
    /// Evaluate this candidate with the existing preview worker before confirming.
    pub fn candidate(&self) -> &Graph {
        &self.candidate
    }

    /// Exact destinations to disclose before confirmation (including upstream Number).
    pub fn destinations(&self) -> &[(NodeId, String)] {
        &self.destinations
    }

    /// Run on the application's normal evaluation worker in a trusted project.
    /// Refuse cancellation, incomplete evaluation, empty edited targets, and
    /// any graph error; do not publish a failed or partially evaluated candidate.
    pub fn verify(
        &mut self,
        evaluator: &mut Evaluator,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> R<Evaluation> {
        self.verified = false;
        kb::stopped(stop)?;
        let evaluation = evaluator.evaluate(&self.candidate, stop);
        kb::stopped(stop)?;
        if evaluation.cancelled || evaluation.outputs.len() != self.candidate.nodes.len() {
            return Err("逆更新の評価が完了しませんでした。".into());
        }
        for (id, result) in &evaluation.outputs {
            if let Err(error) = result {
                return Err(format!("逆更新の評価失敗 (ノード {id}): {error}"));
            }
        }
        for target in &self.targets {
            if !evaluation
                .outputs
                .get(target)
                .is_some_and(|r| r.as_ref().is_ok_and(|tree| tree.item_count() > 0))
            {
                return Err(format!("逆更新先 {target} の形状が空です。"));
            }
        }
        self.verified = true;
        Ok(evaluation)
    }

    /// Caller confirms only after successful preview and user approval.
    /// Existing EditTracker/History remains responsible for one Undo checkpoint.
    pub fn accept(self, stamp: Stamp, graph: &mut Graph, stop: Stop) -> R<bool> {
        kb::stopped(stop)?;
        if stamp != self.stamp
            || *graph != self.original
            || !crate::persistence::same_parameter_bits(graph, &self.original)
        {
            return Err("グラフが変更されました。逆更新をやり直してください。".into());
        }
        if !self.verified {
            return Err("逆更新の精密評価を先に完了してください。".into());
        }
        let changed = *graph != self.candidate
            || !crate::persistence::same_parameter_bits(graph, &self.candidate);
        if changed {
            *graph = self.candidate;
        }
        Ok(changed)
    }
}

fn handle_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Point
            | NodeKind::Circle
            | NodeKind::ExactBox
            | NodeKind::ExactCylinder
            | NodeKind::ExactSphere
            | NodeKind::Move
            | NodeKind::Rotate
            | NodeKind::Scale
            | NodeKind::ScaleXyz
            | NodeKind::ExactMove
    )
}

/// Read-only description of a handle's unique editable destination. UI callers
/// must resolve again when preparing a change; this is not an authorization token.
#[derive(Clone, Copy, Debug)]
pub struct ParameterBinding {
    pub target: NodeId,
    pub input: &'static str,
    pub destination: NodeId,
    pub parameter: &'static str,
    pub current_value: f64,
    pub min: f64,
    pub max: f64,
    pub integer: bool,
}

impl ParameterBinding {
    fn accepts(&self, value: f64) -> bool {
        value.is_finite()
            && value >= self.min
            && value <= self.max
            && (!self.integer || value.fract() == 0.)
    }
}

/// Inspect a known handle port without changing the graph. Shared or computed
/// sources are rejected with a diagnostic; never guess a different destination.
pub fn resolve_parameter_binding(
    graph: &Graph,
    target: NodeId,
    input: &str,
) -> R<ParameterBinding> {
    let node = graph.node(target).ok_or("逆更新先が存在しません。")?;
    if !handle_kind(node.kind) || node.off || node.baked.is_some() {
        return Err("無効、固定済み、または未対応の操作ハンドルです。".into());
    }
    let key = node.kind.canonical_input_key(input);
    let spec = node
        .kind
        .spec()
        .inputs
        .iter()
        .find(|s| s.key == key && s.kind == DataType::Number && s.default.is_some())
        .ok_or("数値パラメータを選択してください。")?;
    let (destination, contract) = if let Some(source) = node.inputs.get(key).copied() {
        let number = graph.node(source).ok_or("上流ノードがありません。")?;
        if number.kind != NodeKind::Number
            || number.off
            || number.baked.is_some()
            || !number.inputs.is_empty()
        {
            return Err("逆解が不明です。上流の数値を直接指定してください。".into());
        }
        let consumers = graph
            .nodes
            .iter()
            .flat_map(|n| {
                n.inputs
                    .values()
                    .chain(n.baked.iter().flat_map(|b| b.inputs.values()))
            })
            .filter(|&&id| id == source)
            .count();
        if consumers != 1 {
            return Err("上流数値は複数の入力で共有されています。個別に編集してください。".into());
        }
        let contract = graph
            .number_control_spec(source)
            .ok_or("上流数値の入力契約が不明です。")?;
        (number, contract)
    } else {
        (node, *spec)
    };
    let current_value = destination
        .params
        .get(contract.key)
        .copied()
        .or(contract.default)
        .ok_or("現在の数値を取得できません。")?;
    if !current_value.is_finite() {
        return Err("現在の数値が有限ではありません。".into());
    }
    Ok(ParameterBinding {
        target,
        input: spec.key,
        destination: destination.id,
        parameter: contract.key,
        current_value,
        min: spec.min.max(contract.min),
        max: spec.max.min(contract.max),
        integer: spec.integer || contract.integer,
    })
}

/// Only explicit scalar handle bindings are supported. Never disconnect a
/// wire, rewrite a computed source, edit a baked/disabled node, or silently
/// modify a Number that is shared by other consumers (including dormant wires).
pub fn prepare_parameters(
    stamp: Stamp,
    graph: &Graph,
    changes: &[ParameterChange<'_>],
    stop: Stop,
) -> R<ParameterPreview> {
    kb::stopped(stop)?;
    if changes.is_empty() || changes.len() > 64 {
        return Err("逆更新の対象数が無効です。".into());
    }
    graph.validate_with_cancel(stop)?;
    let mut candidate = graph.clone();
    let mut destinations = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for change in changes {
        targets.insert(change.target);
        kb::stopped(stop)?;
        let binding = resolve_parameter_binding(graph, change.target, change.input)?;
        if !binding.accepts(change.value) {
            return Err("逆更新値がパラメータの範囲外です。".into());
        }
        let id = binding.destination;
        let parameter = binding.parameter;
        if !destinations.insert((id, parameter.to_owned())) {
            return Err("同じ数値への複数の逆更新は曖昧です。".into());
        }
        candidate
            .node_mut(id)
            .ok_or("逆更新先が存在しません。")?
            .params
            .insert(parameter.to_owned(), change.value);
    }
    candidate.validate_with_cancel(stop)?;
    kb::stopped(stop)?;
    Ok(ParameterPreview {
        stamp,
        original: graph.clone(),
        candidate,
        destinations: destinations.into_iter().collect(),
        targets,
        verified: false,
    })
}
