//! Read-only independent CAD object properties. Never edits geometry or layer state.
use eframe::egui;
use nodes::cad_scene::ObjectId;
use nodes::model::Value;
use nodes::persistence::Project;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Properties {
    rows: Vec<(&'static str, String)>,
    missing: usize,
}

/// All values are observed from the current scene. No approximate bounding box
/// or derived lengths are presented as exact dimensions.
fn inspect(project: &Project, selection: &BTreeSet<ObjectId>) -> Properties {
    let mut missing = 0;
    let mut records = Vec::new();
    for id in selection {
        let Some(object) = project.cad_scene.get(*id) else {
            missing += 1;
            continue;
        };
        let metadata = object.metadata();
        let kind = match object.local_value(&|| false) {
            Ok(value) => value.kind().label().to_owned(),
            Err(_) => "取得不可".to_owned(),
        };
        let effective = project.cad_scene.cad_effective_presentation(*id);
        let state = effective
            .map(|p| {
                format!(
                    "{} / {}",
                    if p.visible { "表示" } else { "非表示" },
                    if p.locked { "ロック" } else { "編集可" }
                )
            })
            .unwrap_or_else(|| "取得不可".to_owned());
        let dimensions = match object.world_value(&|| false) {
            Ok(Value::Point(point)) => {
                format!("位置 X={} Y={} Z={} mm", point[0], point[1], point[2])
            }
            Ok(_) => "未取得（既存の寸法計測値なし）".to_owned(),
            Err(_) => "取得不可".to_owned(),
        };
        records.push([
            kind,
            if metadata.name.is_empty() {
                "(無題)".into()
            } else {
                metadata.name.clone()
            },
            metadata.layer.clone(),
            dimensions,
            state,
        ]);
    }
    let keys = ["種類", "名前", "レイヤー", "寸法・位置", "表示・ロック"];
    let rows = keys
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let value = if records.is_empty() {
                "取得不可".to_owned()
            } else if records.iter().all(|row| row[i] == records[0][i]) {
                records[0][i].clone()
            } else {
                "複数の値".to_owned()
            };
            (key, value)
        })
        .collect();
    Properties { rows, missing }
}

pub(super) fn show(ui: &mut egui::Ui, project: &Project, selection: &mut BTreeSet<ObjectId>) {
    let known: BTreeSet<_> = project.cad_scene.objects().iter().map(|o| o.id()).collect();
    ui.heading("CAD オブジェクト情報（閲覧専用）");
    if known.is_empty() {
        ui.label("独立CADオブジェクトがありません。");
        selection.clear();
        return;
    }
    ui.horizontal(|ui| {
        ui.label(format!("選択: {} 件", selection.len()));
        if ui.button("選択解除").clicked() {
            selection.clear();
        }
    });
    // The existing object list is the selection source until viewport picking
    // for independent CAD geometry is integrated.
    egui::ScrollArea::vertical()
        .max_height(140.0)
        .show(ui, |ui| {
            for object in project.cad_scene.objects() {
                let id = object.id();
                let mut selected = selection.contains(&id);
                let name = if object.metadata().name.is_empty() {
                    "(無題)"
                } else {
                    &object.metadata().name
                };
                if ui
                    .checkbox(&mut selected, format!("#{} {name}", id.0))
                    .changed()
                {
                    if selected {
                        selection.insert(id);
                    } else {
                        selection.remove(&id);
                    }
                }
            }
        });
    if selection.is_empty() {
        ui.label("オブジェクトを選択すると情報を表示します。");
        return;
    }
    let details = inspect(project, selection);
    if details.missing > 0 {
        ui.label(format!("削除済み・参照不可: {} 件", details.missing));
    }
    egui::Grid::new("cad_selected_properties")
        .striped(true)
        .show(ui, |ui| {
            for (name, value) in details.rows {
                ui.label(name);
                ui.label(value);
                ui.end_row();
            }
        });
    ui.small("寸法は既存の取得可能な値のみ表示します。形状の測定値を推測しません。");
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::CadMetadata;
    use nodes::model::Graph;

    fn fixture() -> (Project, ObjectId, ObjectId) {
        let mut project = Project::new("selection properties", Graph::default());
        let a = project
            .cad_insert(
                &Value::Point([1.0, 2.0, 3.0]),
                CadMetadata {
                    name: "球の中心".into(),
                    layer: "設計/部品".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        let b = project
            .cad_insert(
                &Value::Point([4.0, 5.0, 6.0]),
                CadMetadata {
                    name: "別の点".into(),
                    layer: "設計/別".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        (project, a, b)
    }

    #[test]
    fn single_object_uses_stored_name_layer_and_point_coordinates() {
        let (project, a, _) = fixture();
        let before = project.clone();
        let view = inspect(&project, &BTreeSet::from([a]));
        assert_eq!(view.missing, 0);
        assert_eq!(view.rows[0], ("種類", "点".into()));
        assert_eq!(view.rows[1], ("名前", "球の中心".into()));
        assert_eq!(view.rows[2], ("レイヤー", "設計/部品".into()));
        assert!(view.rows[3].1.contains("X=1"));
        assert_eq!(project, before);
    }

    #[test]
    fn mixed_selection_never_picks_an_arbitrary_metadata_value() {
        let (project, a, b) = fixture();
        let view = inspect(&project, &BTreeSet::from([a, b]));
        assert_eq!(view.rows[0].1, "点");
        for index in [1, 2, 3] {
            assert_eq!(view.rows[index].1, "複数の値");
        }
    }

    #[test]
    fn missing_and_empty_selection_are_explicit_and_non_mutating() {
        let (project, a, _) = fixture();
        let missing = ObjectId(u64::MAX);
        let view = inspect(&project, &BTreeSet::from([a, missing]));
        assert_eq!(view.missing, 1);
        assert_eq!(view.rows[1].1, "球の中心");
        assert_eq!(inspect(&project, &BTreeSet::new()).rows[0].1, "取得不可");
    }

    #[test]
    fn widget_shows_empty_and_multi_selection_without_editing_project() {
        let (project, a, b) = fixture();
        let original = project.clone();
        let ctx = egui::Context::default();
        let mut selection = BTreeSet::from([a, b]);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &project, &mut selection);
            });
        });
        assert_eq!(selection, BTreeSet::from([a, b]));
        assert_eq!(project, original);
    }
}
