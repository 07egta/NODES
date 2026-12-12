//! Session-only, explicit-apply color editing for independent CAD objects.
//! No material, shader, scene schema or Bake codec changes.
use eframe::egui;
use nodes::cad_scene::{CadMetadata, CadObjectPresentation, ObjectId};
use nodes::persistence::Project;
use std::collections::BTreeSet;

const DEFAULT_COLOR: [u8; 4] = [180, 180, 180, 255];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorChoice {
    Explicit([u8; 4]),
    Default,
    InheritLayer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ColorDraft {
    targets: BTreeSet<ObjectId>,
    rgba: [u8; 4],
}

fn snapshot(project: &Project, selected: &BTreeSet<ObjectId>) -> Result<ColorDraft, String> {
    if selected.is_empty() {
        return Err("CAD オブジェクトが選択されていません。".into());
    }
    let mut first: Option<[u8; 4]> = None;
    for id in selected {
        let object = project
            .cad_scene
            .get(*id)
            .ok_or("選択した CAD オブジェクトが見つかりません。")?;
        first.get_or_insert(object.metadata().color);
    }
    Ok(ColorDraft {
        targets: selected.clone(),
        rgba: first.unwrap_or(DEFAULT_COLOR),
    })
}

/// Every target is validated first; a failed target never leaves a partially
/// applied batch. Reuse the existing per-object metadata transaction.
fn apply(project: &mut Project, draft: &ColorDraft, choice: ColorChoice) -> Result<(), String> {
    if draft.targets.is_empty() {
        return Err("CAD オブジェクトが選択されていません。".into());
    }
    let mut updates: Vec<(ObjectId, CadMetadata, CadObjectPresentation)> = Vec::new();
    for id in &draft.targets {
        let object = project
            .cad_scene
            .get(*id)
            .ok_or("選択した CAD オブジェクトが見つかりません。")?;
        let mut metadata = object.metadata().clone();
        let mut presentation = object.presentation().clone();
        match choice {
            ColorChoice::Explicit(rgba) => {
                metadata.color = rgba;
                presentation.use_layer_color = false;
            }
            ColorChoice::Default => {
                metadata.color = DEFAULT_COLOR;
                presentation.use_layer_color = false;
            }
            ColorChoice::InheritLayer => {
                presentation.use_layer_color = true;
            }
        }
        updates.push((*id, metadata, presentation));
    }
    let mut candidate = project.clone();
    for (id, metadata, presentation) in updates {
        candidate.cad_set_object_properties(id, metadata, presentation)?;
    }
    *project = candidate;
    Ok(())
}

/// Drafts are held by egui only; closing/cancelling never persists a change.
/// The selected IDs are captured when the editor opens, and a changed selection
/// invalidates the pending draft instead of silently editing other objects.
pub(super) fn show(
    ui: &mut egui::Ui,
    project: &mut Project,
    selection: &BTreeSet<ObjectId>,
) -> Option<String> {
    let id = ui.make_persistent_id("cad_color_draft");
    let mut draft = ui.data_mut(|data| data.get_temp::<ColorDraft>(id));
    if draft.as_ref().is_some_and(|d| d.targets != *selection) {
        draft = None;
    }
    let mut error = None;
    ui.group(|ui| {
        ui.label("CAD オブジェクト色（一括変更）");
        ui.label(format!("対象: {} 件", selection.len()));
        if draft.is_none() {
            if ui
                .add_enabled(!selection.is_empty(), egui::Button::new("色を編集"))
                .clicked()
            {
                match snapshot(project, selection) {
                    Ok(value) => draft = Some(value),
                    Err(message) => error = Some(message),
                }
            }
        }
        if let Some(mut editing) = draft.take() {
            ui.label("RGBA (0-255)");
            ui.horizontal(|ui| {
                for (channel, label) in editing.rgba.iter_mut().zip(["R ", "G ", "B ", "A "]) {
                    ui.add(egui::DragValue::new(channel).range(0..=255).prefix(label));
                }
            });
            let mut action = None;
            ui.horizontal(|ui| {
                if ui.button("適用").clicked() {
                    action = Some(ColorChoice::Explicit(editing.rgba));
                }
                if ui.button("既定色に戻す").clicked() {
                    action = Some(ColorChoice::Default);
                }
                if ui.button("レイヤー色を継承").clicked() {
                    action = Some(ColorChoice::InheritLayer);
                }
                if ui.button("取消").clicked() {
                    editing.targets.clear();
                    action = None;
                }
            });
            if let Some(choice) = action {
                if let Err(message) = apply(project, &editing, choice) {
                    error = Some(message);
                    draft = Some(editing);
                }
            } else if !editing.targets.is_empty() {
                draft = Some(editing);
            }
        }
    });
    ui.data_mut(|data| {
        if let Some(draft) = draft {
            data.insert_temp(id, draft);
        } else {
            data.remove::<ColorDraft>(id);
        }
    });
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::{CadLayerStyle, CadMetadata};
    use nodes::model::{Graph, Value};
    use nodes::persistence;

    fn fixture() -> (Project, ObjectId, ObjectId, ObjectId) {
        let mut project = Project::new("color", Graph::default());
        let add = |project: &mut Project, name: &str, color| {
            project
                .cad_insert(
                    &Value::Point([1.0, 2.0, 3.0]),
                    CadMetadata {
                        name: name.into(),
                        layer: "親/子".into(),
                        color,
                        ..Default::default()
                    },
                    &|| false,
                )
                .unwrap()
        };
        let a = add(&mut project, "A", [1, 2, 3, 4]);
        let b = add(&mut project, "B", [5, 6, 7, 8]);
        let c = add(&mut project, "C", [9, 10, 11, 12]);
        project
            .cad_set_layer_style(
                "親",
                CadLayerStyle {
                    color: Some([12, 34, 56, 78]),
                    ..Default::default()
                },
            )
            .unwrap();
        (project, a, b, c)
    }

    #[test]
    fn single_selection_color_roundtrip_does_not_modify_geometry() {
        let (mut project, a, _, _) = fixture();
        let before = project
            .cad_scene
            .get(a)
            .unwrap()
            .world_value(&|| false)
            .unwrap();
        let draft = snapshot(&project, &BTreeSet::from([a])).unwrap();
        apply(
            &mut project,
            &draft,
            ColorChoice::Explicit([99, 88, 77, 66]),
        )
        .unwrap();
        let object = project.cad_scene.get(a).unwrap();
        assert_eq!(object.metadata().color, [99, 88, 77, 66]);
        assert!(!object.presentation().use_layer_color);
        assert_eq!(object.world_value(&|| false).unwrap(), before);
        assert_eq!(object.revision(), 0);
        let loaded =
            persistence::decode_project(&persistence::encode_normal_copy(&project).unwrap())
                .unwrap();
        assert_eq!(loaded, project);
    }

    #[test]
    fn multiple_selection_changes_exact_targets_only() {
        let (mut project, a, b, c) = fixture();
        let before_c = project.cad_scene.get(c).unwrap().clone();
        let draft = snapshot(&project, &BTreeSet::from([a, b])).unwrap();
        apply(
            &mut project,
            &draft,
            ColorChoice::Explicit([0, 128, 255, 255]),
        )
        .unwrap();
        for id in [a, b] {
            assert_eq!(
                project.cad_scene.get(id).unwrap().metadata().color,
                [0, 128, 255, 255]
            );
        }
        assert_eq!(project.cad_scene.get(c), Some(&before_c));
    }

    #[test]
    fn default_and_inherited_layer_colors_are_distinct() {
        let (mut project, a, _, _) = fixture();
        let draft = snapshot(&project, &BTreeSet::from([a])).unwrap();
        apply(&mut project, &draft, ColorChoice::InheritLayer).unwrap();
        assert_eq!(
            project
                .cad_scene
                .cad_effective_presentation(a)
                .unwrap()
                .color,
            [12, 34, 56, 78]
        );
        assert_eq!(
            project.cad_scene.get(a).unwrap().metadata().color,
            [1, 2, 3, 4]
        );
        apply(&mut project, &draft, ColorChoice::Default).unwrap();
        assert_eq!(
            project
                .cad_scene
                .cad_effective_presentation(a)
                .unwrap()
                .color,
            DEFAULT_COLOR
        );
        assert!(
            !project
                .cad_scene
                .get(a)
                .unwrap()
                .presentation()
                .use_layer_color
        );
    }

    #[test]
    fn cancel_and_stale_targets_leave_project_unchanged() {
        let (mut project, a, b, _) = fixture();
        let original = project.clone();
        let draft = snapshot(&project, &BTreeSet::from([a, b])).unwrap();
        let mut edited = draft.clone();
        edited.rgba = [255, 0, 0, 255];
        assert_eq!(project, original); // UI cancel discards this local draft.
        project.cad_remove(b).unwrap();
        let before_failed = project.clone();
        assert!(apply(&mut project, &edited, ColorChoice::Explicit(edited.rgba)).is_err());
        assert_eq!(project, before_failed);
        assert!(snapshot(&project, &BTreeSet::new()).is_err());
    }

    #[test]
    fn headless_editor_does_not_mutate_without_apply() {
        let (mut project, a, _, _) = fixture();
        let original = project.clone();
        let ctx = egui::Context::default();
        let selection = BTreeSet::from([a]);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(show(ui, &mut project, &selection).is_none());
            });
        });
        assert_eq!(project, original);
    }
}
