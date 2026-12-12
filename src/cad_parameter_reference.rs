//! Inspector operation for binding a document CAD object to a typed input.
//! The existing scene owns the snapshot and refresh/detach semantics.

use crate::cad_scene::ObjectId;
use crate::model::{DataType, NodeId, valid_position};
use crate::persistence::Project;

/// Only explicit geometric inputs; do not guess the type of an Any input.
pub fn supports(kind: DataType) -> bool {
    matches!(
        kind,
        DataType::Point
            | DataType::Curve
            | DataType::Surface
            | DataType::Mesh
            | DataType::Brep
            | DataType::Cage
            | DataType::Geometry
            | DataType::DisplayGeometry
    )
}

/// A cancelled picker is a no-op. A confirmed selection creates one ordinary
/// CAD snapshot Reroute and connects it to the original, empty typed input.
/// Both changes are committed together, never replacing an existing wire.
pub fn assign(
    project: &mut Project,
    target: NodeId,
    input: &str,
    selected: Option<ObjectId>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<NodeId>, String> {
    let Some(object) = selected else {
        return Ok(None);
    };
    crate::engine::cancelled(cancel)?;
    let node = project
        .graph
        .node(target)
        .ok_or("参照設定先がありません。")?;
    let port = node
        .kind
        .spec()
        .inputs
        .iter()
        .find(|port| port.key == input && supports(port.kind))
        .ok_or("CAD 参照を設定できる形状入力がありません。")?;
    if node.baked.is_some() {
        return Err("固定中の入力です。先に固定を解除してください。".into());
    }
    if node.inputs.contains_key(input) {
        return Err("入力は接続済みです。先に配線を切断してください。".into());
    }
    let expected = port.kind;
    let actual = project
        .cad_scene
        .get(object)
        .ok_or("選択した CAD オブジェクトが存在しません。")?
        .world_value(cancel)?
        .kind();
    if !expected.accepts(actual) {
        return Err(format!(
            "{} 入力に {} の CAD オブジェクトは設定できません。",
            expected.label(),
            actual.label()
        ));
    }
    let mut position = [node.position[0] - 180., node.position[1]];
    if !valid_position(position) {
        position = node.position;
    }
    let mut candidate = project.clone();
    let reference = candidate.cad_reference(object, position, cancel)?;
    candidate.cad_connect(reference, target, input)?;
    crate::engine::cancelled(cancel)?;
    *project = candidate;
    Ok(Some(reference))
}
