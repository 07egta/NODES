//! Batch reassignment of existing independent CAD objects to a defined layer.
//! Selection IDs are supplied by the caller, not inferred from node preview state.
use crate::cad_scene::ObjectId;
use crate::persistence::Project;
use std::collections::BTreeSet;

impl Project {
    /// Atomically change only object-layer membership. Missing or duplicate
    /// selections, unknown layers and effectively locked destinations fail closed.
    /// Locked source objects remain managed metadata: this is not a geometry edit.
    pub fn cad_reassign_objects_to_layer(
        &mut self,
        selected: &[ObjectId],
        destination: &str,
    ) -> Result<usize, String> {
        if selected.is_empty() {
            return Ok(0);
        }
        if !self.cad_scene.cad_layer_paths().contains(destination) {
            return Err("移動先の CAD レイヤーがありません。".into());
        }
        if self.cad_scene.cad_effective_layer_style(destination).locked {
            return Err("移動先の CAD レイヤーまたは親レイヤーがロックされています。".into());
        }
        let unique: BTreeSet<_> = selected.iter().copied().collect();
        if unique.len() != selected.len() {
            return Err("同じ CAD オブジェクトが複数回指定されています。".into());
        }
        // Validate the full selection before touching the candidate project.
        for &id in &unique {
            if self.cad_scene.get(id).is_none() {
                return Err("選択した CAD オブジェクトが見つかりません。".into());
            }
        }
        let mut candidate = self.clone();
        let mut changed = 0;
        for id in unique {
            let object = candidate
                .cad_scene
                .objects()
                .iter()
                .find(|object| object.id() == id)
                .ok_or("選択した CAD オブジェクトが見つかりません。")?;
            if object.metadata().layer == destination {
                continue;
            }
            let mut metadata = object.metadata().clone();
            let presentation = object.presentation().clone();
            metadata.layer = destination.to_owned();
            candidate.cad_set_object_properties(id, metadata, presentation)?;
            changed += 1;
        }
        if changed != 0 {
            *self = candidate;
        }
        Ok(changed)
    }
}
