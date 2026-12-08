//! UI operation adapter for assigning an existing document CAD object to a
//! typed graph input. The scene's reference and Bake contracts remain unchanged.
use crate::cad_scene::ObjectId;
use crate::engine::cancelled;
use crate::model::{DataType, NodeId};
use crate::persistence::Project;

/// Only existing geometry input contracts are exposed by the selection menu.
/// Solid is not included: CadScene does not store Value::Solid.
pub fn is_cad_input(kind: DataType) -> bool {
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

/// Select one object, or cancel with None. A successful selection creates an
/// ordinary scene-backed reference Reroute and connects the existing input.
/// The old source is deliberately retained (it can have other consumers).
/// Missing objects, incompatible types, cycles and cancellation leave the
/// entire project, including ID allocation, unchanged.
pub fn set_cad_input(
    project: &mut Project,
    target: NodeId,
    key: &str,
    selected: Option<ObjectId>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<NodeId>, String> {
    let Some(id) = selected else {
        return Ok(None);
    };
    cancelled(cancel)?;
    let node = project.graph.node(target).ok_or("接続先が見つかりません。")?;
    if node.off || node.baked.is_some() {
        return Err("無効または固定中のノードには参照を設定できません。".into());
    }
    let input = node
        .kind
        .spec()
        .inputs
        .iter()
        .find(|input| input.key == key && is_cad_input(input.kind))
        .ok_or("CAD 参照を設定できる入力が見つかりません。")?;
    let object = project
        .cad_scene
        .get(id)
        .ok_or("選択した CAD オブジェクトが見つかりません。")?;
    // Do not use Reroute's Any output as a type check. Check the actual
    // stored value and preserve the existing typed input contract.
    let actual = object.local_value(cancel)?.kind();
    if !input.kind.accepts(actual) {
        return Err(format!(
            "{} に {} を参照設定できません。",
            input.kind.label(),
            actual.label()
        ));
    }
    let position = [(node.position[0] - 60.).clamp(-1e6, 1e6), node.position[1]];
    let mut candidate = project.clone();
    let reference = candidate.cad_reference(id, position, cancel)?;
    candidate.cad_connect(reference, target, key)?;
    cancelled(cancel)?;
    *project = candidate;
    Ok(Some(reference))
}
