//! Session-local destination for new independent CAD objects.
//! Only newly inserted shapes use this state; existing layer membership is never rewritten.
use nodes::cad_scene::{CadMetadata, ObjectId};
use nodes::model::Value;
use nodes::persistence::Project;

pub(super) const DEFAULT_CREATION_LAYER: &str = "Default";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CreationLayer {
    path: String,
}

impl Default for CreationLayer {
    fn default() -> Self {
        Self {
            path: DEFAULT_CREATION_LAYER.to_owned(),
        }
    }
}

impl CreationLayer {
    pub(super) fn current<'a>(&'a mut self, project: &Project) -> &'a str {
        // A renamed/deleted layer must not leave a stale destination. The
        // default is virtual until an explicit definition is created.
        if self.path != DEFAULT_CREATION_LAYER
            && project.cad_scene.cad_layer_style(&self.path).is_none()
        {
            self.reset();
        }
        &self.path
    }

    pub(super) fn set(&mut self, project: &Project, path: &str) -> Result<(), String> {
        if path != DEFAULT_CREATION_LAYER && project.cad_scene.cad_layer_style(path).is_none() {
            return Err("作成先の CAD レイヤーが見つかりません。".into());
        }
        let effective = project.cad_scene.cad_effective_layer_style(path);
        if effective.locked {
            return Err("作成先または親 CAD レイヤーがロックされています。".into());
        }
        if !effective.visible {
            return Err("作成先または親 CAD レイヤーが非表示です。".into());
        }
        self.path = path.to_owned();
        Ok(())
    }

    pub(super) fn reset(&mut self) {
        self.path = DEFAULT_CREATION_LAYER.to_owned();
    }

    /// Validate again immediately before commit, not only when the dropdown changes.
    /// All geometry and ID allocation remain in the existing atomic cad_insert API.
    pub(super) fn insert(
        &mut self,
        project: &mut Project,
        value: &Value,
        mut metadata: CadMetadata,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ObjectId, String> {
        let layer = self.current(project).to_owned();
        self.set(project, &layer)?;
        metadata.layer = layer;
        project.cad_insert(value, metadata, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::CadLayerStyle;
    use nodes::model::Graph;
    use nodes::persistence;

    fn document() -> Project {
        Project::new("作成先", Graph::default())
    }

    fn insert(layer: &mut CreationLayer, project: &mut Project, x: f64) -> ObjectId {
        layer
            .insert(
                project,
                &Value::Point([x, 0.0, 0.0]),
                CadMetadata::default(),
                &|| false,
            )
            .unwrap()
    }

    #[test]
    fn switching_destination_only_affects_new_objects_and_survives_round_trip() {
        let mut p = document();
        p.cad_set_layer_style("A", CadLayerStyle::default())
            .unwrap();
        p.cad_set_layer_style("B/子", CadLayerStyle::default())
            .unwrap();
        let graph = p.graph.clone();
        let mut target = CreationLayer::default();
        let first = insert(&mut target, &mut p, 1.0);
        target.set(&p, "A").unwrap();
        let second = insert(&mut target, &mut p, 2.0);
        target.set(&p, "B/子").unwrap();
        let third = insert(&mut target, &mut p, 3.0);
        assert_eq!(p.cad_scene.get(first).unwrap().metadata().layer, "Default");
        assert_eq!(p.cad_scene.get(second).unwrap().metadata().layer, "A");
        assert_eq!(p.cad_scene.get(third).unwrap().metadata().layer, "B/子");
        assert_eq!(p.graph, graph);
        let copy =
            persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
        assert_eq!(copy, p);
        assert_eq!(
            copy.cad_scene
                .get(third)
                .unwrap()
                .local_value(&|| false)
                .unwrap(),
            Value::Point([3.0, 0.0, 0.0])
        );
    }

    #[test]
    fn deleted_destination_falls_back_to_default_without_moving_old_objects() {
        let mut p = document();
        p.cad_set_layer_style("消去", CadLayerStyle::default())
            .unwrap();
        let mut target = CreationLayer::default();
        target.set(&p, "消去").unwrap();
        let previous = insert(&mut target, &mut p, 1.0);
        p.cad_clear_layer_style("消去").unwrap();
        // The old object's implicit layer remains, but is not an eligible
        // destination once its explicit definition is deleted.
        assert_eq!(target.current(&p), DEFAULT_CREATION_LAYER);
        let next = insert(&mut target, &mut p, 2.0);
        assert_eq!(p.cad_scene.get(previous).unwrap().metadata().layer, "消去");
        assert_eq!(p.cad_scene.get(next).unwrap().metadata().layer, "Default");
        assert!(target.set(&p, "消去").is_err());
    }

    #[test]
    fn lock_and_hidden_changes_are_checked_at_commit_boundary() {
        let mut p = document();
        p.cad_set_layer_style("親/子", CadLayerStyle::default())
            .unwrap();
        let mut target = CreationLayer::default();
        target.set(&p, "親/子").unwrap();
        let mut style = CadLayerStyle::default();
        style.locked = true;
        p.cad_set_layer_style("親", style.clone()).unwrap();
        let locked = p.clone();
        let result = target.insert(
            &mut p,
            &Value::Point([7.0; 3]),
            CadMetadata::default(),
            &|| false,
        );
        assert!(result.unwrap_err().contains("ロック"));
        assert_eq!(p, locked);
        style.locked = false;
        style.visible = false;
        p.cad_set_layer_style("親", style).unwrap();
        let hidden = p.clone();
        assert!(
            target
                .insert(
                    &mut p,
                    &Value::Point([7.0; 3]),
                    CadMetadata::default(),
                    &|| false
                )
                .is_err()
        );
        assert_eq!(p, hidden);
        p.cad_clear_layer_style("親").unwrap();
        let id = insert(&mut target, &mut p, 7.0);
        assert_eq!(p.cad_scene.get(id).unwrap().metadata().layer, "親/子");
        assert_eq!(p.cad_scene.objects().len(), 1);
    }

    #[test]
    fn stale_target_after_layer_rename_rejects_old_path_and_uses_default() {
        let mut p = document();
        p.cad_set_layer_style("旧/子", CadLayerStyle::default())
            .unwrap();
        let mut target = CreationLayer::default();
        target.set(&p, "旧/子").unwrap();
        p.cad_move_layer("旧", "新").unwrap();
        assert_eq!(target.current(&p), DEFAULT_CREATION_LAYER);
        assert!(target.set(&p, "旧/子").is_err());
        let id = insert(&mut target, &mut p, 9.0);
        assert_eq!(p.cad_scene.get(id).unwrap().metadata().layer, "Default");
    }

    #[test]
    fn reset_and_invalid_destination_are_deterministic() {
        let mut p = document();
        let mut target = CreationLayer::default();
        assert!(target.set(&p, "missing").is_err());
        assert_eq!(target.current(&p), DEFAULT_CREATION_LAYER);
        p.cad_set_layer_style("作業", CadLayerStyle::default())
            .unwrap();
        target.set(&p, "作業").unwrap();
        target.reset();
        let id = insert(&mut target, &mut p, 4.0);
        assert_eq!(p.cad_scene.get(id).unwrap().metadata().layer, "Default");
    }
}
