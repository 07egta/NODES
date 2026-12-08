//! Verified viewport-to-parameter edits and non-destructive profile extrusion.
//! The GUI owns selection, revision, approval, insertion and history.
use super::{ParameterChange, ParameterPreview, Stamp, curve_geometry, prepare_parameters};
use crate::engine::{Evaluation, Evaluator, checked_tree};
use crate::kernel_bridge::{self as kb, R, Stop};
use crate::model::{Graph, MAX_TOTAL_WEIGHT, NodeId, NodeKind, Tree, Value};
use std::sync::Arc;

/// World coordinates in millimetres. The observed point must be taken from
/// the evaluated selection, not reconstructed from a rounded screen pixel.
#[derive(Clone, Copy, Debug)]
pub struct PointDragRequest {
    pub target: NodeId,
    pub observed: [f64; 3],
    pub requested: [f64; 3],
}

/// A successful, fully evaluated inverse edit. The original graph is still
/// untouched. The caller must display the destinations before approval.
#[derive(Debug)]
pub struct PointDragPreview {
    inner: ParameterPreview,
    before: [f64; 3],
    after: [f64; 3],
}

impl PointDragPreview {
    pub fn before(&self) -> [f64; 3] {
        self.before
    }

    pub fn after(&self) -> [f64; 3] {
        self.after
    }

    pub fn destinations(&self) -> &[(NodeId, String)] {
        self.inner.destinations()
    }

    pub fn candidate(&self) -> &Graph {
        self.inner.candidate()
    }

    /// Call only after explicit approval. The document owner checkpoints its
    /// existing history once if this returns true.
    pub fn accept(self, stamp: Stamp, graph: &mut Graph, stop: Stop) -> R<bool> {
        self.inner.accept(stamp, graph, stop)
    }
}

fn unique_point(evaluation: &Evaluation, target: NodeId) -> R<(&[u32], [f64; 3])> {
    if evaluation.cancelled {
        return Err("点の評価が中止されました。".into());
    }
    let tree = evaluation
        .outputs
        .get(&target)
        .ok_or("選択点が評価されていません。")?
        .as_ref()
        .map_err(|error| format!("選択点の評価失敗: {error}"))?;
    let mut items = tree
        .branches
        .iter()
        .flat_map(|(path, values)| values.iter().map(move |value| (path, value)));
    match (items.next(), items.next()) {
        (Some((path, Value::Point(point))), None) if point.iter().all(|v| v.is_finite()) => {
            Ok((path.as_slice(), *point))
        }
        _ => Err("単一の有限な点を選択してください。複数点の逆解は不明です。".into()),
    }
}

/// Solve only a single Point node's explicitly changed world-coordinate
/// components. Use the existing scalar binding resolver; never solve an
/// arbitrary graph or rewrite a wire. Snap/axis constraints are applied by
/// the caller before supplying the requested point.
///
/// Run this on the normal evaluation worker at confirmation, not per pixel.
/// Returns None for a validated no-op (including numerically equal signed
/// zeros); do not create a history entry in that case.
pub fn prepare_point_drag(
    stamp: Stamp,
    graph: &Graph,
    request: PointDragRequest,
    evaluator: &mut Evaluator,
    stop: &(dyn Fn() -> bool + Sync),
) -> R<Option<PointDragPreview>> {
    kb::stopped(stop)?;
    if !request
        .observed
        .into_iter()
        .chain(request.requested)
        .all(f64::is_finite)
    {
        return Err("点の座標は有限で指定してください。".into());
    }
    let node = graph.node(request.target).ok_or("選択点が存在しません。")?;
    if node.kind != NodeKind::Point || node.off || node.baked.is_some() {
        return Err("編集可能な点ノードを選択してください。".into());
    }
    graph.validate_with_cancel(stop)?;
    let baseline = evaluator.evaluate(graph, stop);
    kb::stopped(stop)?;
    let (path, before) = unique_point(&baseline, request.target)?;
    if before != request.observed {
        return Err("表示点が古い評価結果です。選択し直してください。".into());
    }
    let changes: Vec<_> = ["x", "y", "z"]
        .into_iter()
        .enumerate()
        .filter(|(axis, _)| before[*axis] != request.requested[*axis])
        .map(|(axis, input)| ParameterChange {
            target: request.target,
            input,
            value: request.requested[axis],
        })
        .collect();
    if changes.is_empty() {
        return Ok(None);
    }

    let mut inner = prepare_parameters(stamp, graph, &changes, stop)?;
    let candidate = inner.verify(evaluator, stop)?;
    let (new_path, after) = unique_point(&candidate, request.target)?;
    // Do not accept a merely nonempty output: the evaluated point and its
    // branch identity must match the actual drag goal. Point coordinates
    // are scalar values, not approximate curve/mesh measurements.
    if new_path != path || after != request.requested {
        return Err("逆更新で要求した点座標・枝を再現できませんでした。".into());
    }
    kb::stopped(stop)?;
    Ok(Some(PointDragPreview {
        inner,
        before,
        after,
    }))
}

/// The result of a profile extrusion is an additional independent solid, not
/// a replacement for the source profile. The owner retains the source ID and
/// metadata and inserts the new solid as one undoable operation.
#[derive(Debug)]
pub struct ProfileExtrusionPreview {
    stamp: Stamp,
    source: Value,
    solid: Value,
}

impl ProfileExtrusionPreview {
    pub fn source(&self) -> &Value {
        &self.source
    }

    pub fn result(&self) -> &Value {
        &self.solid
    }

    /// A stale selection/document or cancellation cannot publish the solid.
    pub fn accept(self, current: Stamp, stop: Stop) -> R<Value> {
        kb::stopped(stop)?;
        if current != self.stamp {
            return Err("選択または作品が変更されました。操作をやり直してください。".into());
        }
        Ok(self.solid)
    }
}

/// Extrude one exact closed planar NURBS profile along the signed normal
/// defined by the existing kernel (towards +Z where possible). No sampled
/// fallback, open profiles, holes, face extrusion or arbitrary vector
/// extrusion are introduced here. Reuse the native extrusion API.
pub fn prepare_profile_extrusion(
    stamp: Stamp,
    source: &Value,
    height: f64,
    stop: Stop,
) -> R<ProfileExtrusionPreview> {
    kb::stopped(stop)?;
    if source.weight() > MAX_TOTAL_WEIGHT {
        return Err("断面が編集作業の上限を超えています。".into());
    }
    let geometry = curve_geometry(source)?;
    let Value::Curve(curve) = source else {
        return Err("精密曲線を選択してください。".into());
    };
    if geometry
        .as_nurbs()
        .is_none_or(|n| n.degree() > solidcraft_geom::bspline::MAX_SPLINE_DEGREE)
        || !geometry.closed()?
        || !curve.closed
    {
        return Err("近似せず押し出せる閉じた精密曲線を選択してください。".into());
    }
    checked_tree(Tree::single(source.clone()), stop)?;
    let brep = kb::extrude(curve, &[], height, stop)?;
    if brep.body().is_mesh() || !brep.native_is_closed() {
        return Err("閉じた精密 B-rep の押し出し結果を確認できません。".into());
    }
    let solid = Value::Brep(Arc::new(brep));
    if source.weight().saturating_add(solid.weight()) > MAX_TOTAL_WEIGHT {
        return Err("押し出し結果が編集作業の上限を超えています。".into());
    }
    checked_tree(Tree::single(solid.clone()), stop)?;
    kb::stopped(stop)?;
    Ok(ProfileExtrusionPreview {
        stamp,
        source: source.clone(),
        solid,
    })
}
