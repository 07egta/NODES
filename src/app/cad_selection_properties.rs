//! Read-only independent CAD object properties. Never edits geometry or layer state.
use eframe::egui;
use nodes::cad_scene::{CadLineType, ObjectId};
use nodes::model::Value;
use nodes::persistence::Project;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Properties {
    rows: Vec<(&'static str, String)>,
    missing: usize,
    attributes: Vec<(String, String)>,
}

// Distinguish actual stored names from UI status markers and escaped text.
fn display_metadata_text(value: &str) -> String {
    if value.is_empty() {
        "(無題)".into()
    } else if matches!(value, "(無題)" | "取得不可" | "複数の値")
        || value.starts_with('"')
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        format!("{value:?}")
    } else {
        value.to_owned()
    }
}

fn rgba([r, g, b, a]: [u8; 4]) -> String {
    format!("{r}, {g}, {b}, {a}")
}

fn line_label(line: CadLineType) -> &'static str {
    match line {
        CadLineType::Solid => "実線",
        CadLineType::Dashed => "破線",
        CadLineType::Dotted => "点線",
        CadLineType::DashDot => "一点鎖線",
    }
}

/// All values are observed from the current scene. No approximate bounding box
/// or derived lengths are presented as exact dimensions.
fn inspect(project: &Project, selection: &BTreeSet<ObjectId>) -> Properties {
    let mut missing = 0;
    let mut records = Vec::new();
    // First value, number of present entries, and whether values differ.
    let mut attributes: BTreeMap<&str, (&str, usize, bool)> = BTreeMap::new();
    for id in selection {
        let Some(object) = project.cad_scene.get(*id) else {
            missing += 1;
            continue;
        };
        let metadata = object.metadata();
        for (key, value) in &metadata.attributes {
            let entry = attributes.entry(key).or_insert((value.as_str(), 0, false));
            entry.1 += 1;
            entry.2 |= entry.0 != value.as_str();
        }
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
            display_metadata_text(&metadata.name),
            display_metadata_text(&metadata.layer),
            dimensions,
            state,
            rgba(metadata.color),
            effective
                .map(|p| rgba(p.color))
                .unwrap_or_else(|| "取得不可".into()),
            effective
                .map(|p| line_label(p.line_type).to_owned())
                .unwrap_or_else(|| "取得不可".into()),
        ]);
    }
    let keys = [
        "種類",
        "名前",
        "レイヤー",
        "寸法・位置",
        "表示・ロック",
        "保存色 (RGBA)",
        "有効色 (RGBA)",
        "有効線種",
    ];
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
    let attributes = attributes
        .into_iter()
        .map(|(key, (first, count, mixed))| {
            let value = if count != records.len() {
                if mixed {
                    "一部未設定（複数の値）".into()
                } else {
                    "一部未設定".into()
                }
            } else if mixed {
                "複数の値".into()
            } else {
                format!("{first:?}")
            };
            (format!("{key:?}"), value)
        })
        .collect();
    Properties {
        rows,
        missing,
        attributes,
    }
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
                let name = display_metadata_text(&object.metadata().name);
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
    ui.label(format!("選択: {} 件", selection.len()));
    if selection.is_empty() {
        ui.label("オブジェクトを選択すると情報を表示します。");
        return;
    }
    let details = inspect(project, selection);
    if details.missing > 0 {
        ui.label(format!("削除済み・参照不可: {} 件", details.missing));
        ui.label(format!(
            "取得済み {} 件のみの情報",
            selection.len() - details.missing
        ));
        if details.missing == selection.len() {
            return;
        }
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
    ui.label("既存属性");
    if details.attributes.is_empty() {
        ui.label("既存属性なし");
    } else {
        egui::Grid::new("cad_selected_attributes")
            .striped(true)
            .show(ui, |ui| {
                for (key, value) in details.attributes {
                    ui.label(key);
                    ui.label(value);
                    ui.end_row();
                }
            });
    }
    ui.small("寸法は既存の取得可能な値のみ表示します。形状の測定値を推測しません。");
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::{CadLayerStyle, CadMetadata, CadObjectPresentation, IDENTITY_TRANSFORM};
    use nodes::model::{Graph, Mesh};
    use std::sync::Arc;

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
    fn persisted_attributes_layer_and_effective_presentation_match_scene() {
        let (mut project, a, _) = fixture();
        let mut metadata = project.cad_scene.get(a).unwrap().metadata().clone();
        metadata.color = [10, 20, 30, 128];
        metadata.attributes = BTreeMap::from([
            ("part.no".into(), "A-01".into()),
            ("空".into(), String::new()),
        ]);
        project
            .cad_set_object_properties(
                a,
                metadata,
                CadObjectPresentation {
                    use_layer_color: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut transform = IDENTITY_TRANSFORM;
        transform[0][3] = 12.;
        project.cad_set_transform(a, transform, &|| false).unwrap();
        project
            .cad_set_layer_style(
                "設計",
                CadLayerStyle {
                    visible: false,
                    locked: true,
                    color: Some([50, 60, 70, 0]),
                    line_type: Some(CadLineType::Dashed),
                },
            )
            .unwrap();
        let bytes = nodes::persistence::encode_normal_copy(&project).unwrap();
        let project = nodes::persistence::decode_project(&bytes).unwrap();
        let original = project.clone();
        let view = inspect(&project, &BTreeSet::from([a]));
        assert_eq!(view.rows[0].1, "点");
        assert_eq!(view.rows[1].1, "球の中心");
        assert_eq!(view.rows[2].1, "設計/部品");
        assert_eq!(view.rows[3].1, "位置 X=13 Y=2 Z=3 mm");
        assert_eq!(view.rows[4].1, "非表示 / ロック");
        assert_eq!(view.rows[5].1, "10, 20, 30, 128");
        assert_eq!(view.rows[6].1, "50, 60, 70, 0");
        assert_eq!(view.rows[7].1, "破線");
        assert_eq!(
            view.attributes,
            vec![
                ("\"part.no\"".into(), "\"A-01\"".into()),
                ("\"空\"".into(), "\"\"".into()),
            ]
        );
        assert_eq!(project, original);
    }

    #[test]
    fn mixed_names_types_attributes_and_missing_values_are_not_conflated() {
        let (mut project, a, b) = fixture();
        let mut first = project.cad_scene.get(a).unwrap().metadata().clone();
        first.name.clear();
        first.attributes = BTreeMap::from([
            ("common".into(), "複数の値".into()),
            ("mixed".into(), "A".into()),
            ("only_a".into(), String::new()),
        ]);
        project.cad_set_metadata(a, first.clone()).unwrap();
        let mut second = first;
        second.name = "(無題)".into();
        second.attributes.remove("only_a");
        second.attributes.insert("mixed".into(), "B".into());
        second.color = [1, 2, 3, 4];
        project.cad_set_metadata(b, second).unwrap();
        let before = project.clone();
        let view = inspect(&project, &BTreeSet::from([a, b]));
        assert_eq!(view.rows[1].1, "複数の値");
        assert_eq!(view.rows[5].1, "複数の値");
        assert_eq!(
            view.attributes,
            vec![
                ("\"common\"".into(), "\"複数の値\"".into()),
                ("\"mixed\"".into(), "複数の値".into()),
                ("\"only_a\"".into(), "一部未設定".into()),
            ]
        );
        assert_eq!(
            inspect(&project, &BTreeSet::from([a])).rows[1].1,
            "(無題)"
        );
        assert_eq!(
            inspect(&project, &BTreeSet::from([b])).rows[1].1,
            "\"(無題)\""
        );
        assert_eq!(project, before);

        let mesh = project
            .cad_insert(
                &Value::Mesh(Arc::new(Mesh {
                    vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    triangles: vec![[0, 1, 2]],
                })),
                CadMetadata::default(),
                &|| false,
            )
            .unwrap();
        assert_ne!(
            inspect(&project, &BTreeSet::from([mesh])).rows[0].1,
            "点"
        );
        assert_eq!(
            inspect(&project, &BTreeSet::from([mesh, a])).rows[0].1,
            "複数の値"
        );
        assert_eq!(
            inspect(&project, &BTreeSet::from([mesh])).rows[3].1,
            "未取得（既存の寸法計測値なし）"
        );
    }

    #[test]
    fn redraw_uses_current_metadata_and_empty_selection_has_no_old_attributes() {
        let (mut project, a, b) = fixture();
        let mut metadata = project.cad_scene.get(a).unwrap().metadata().clone();
        metadata.name = "更新後".into();
        metadata.layer = "新規/所属".into();
        metadata.attributes.insert("revision".into(), "2".into());
        project.cad_set_metadata(a, metadata).unwrap();
        let before = project.clone();
        let view = inspect(&project, &BTreeSet::from([a]));
        assert_eq!(view.rows[1].1, "更新後");
        assert_eq!(view.rows[2].1, "新規/所属");
        assert_eq!(view.attributes[0].1, "\"2\"");
        assert!(
            inspect(&project, &BTreeSet::from([b]))
                .attributes
                .is_empty()
        );
        let stale = ObjectId(u64::MAX);
        assert_eq!(inspect(&project, &BTreeSet::from([stale])).missing, 1);
        assert!(
            inspect(&project, &BTreeSet::from([stale]))
                .attributes
                .is_empty()
        );
        assert!(inspect(&project, &BTreeSet::new()).attributes.is_empty());

        fn labels(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => out.push(text.galley.job.text.clone()),
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        labels(shape, out);
                    }
                }
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let frame = |mut selection: BTreeSet<ObjectId>| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 1000.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, &project, &mut selection);
                    });
                },
            );
            let mut text = Vec::new();
            for clipped in output.shapes {
                labels(&clipped.shape, &mut text);
            }
            text
        };
        let text = frame(BTreeSet::from([a]));
        assert!(text.iter().any(|s| s == "更新後"));
        assert!(text.iter().any(|s| s == "新規/所属"));
        assert!(text.iter().any(|s| s == "\"revision\""));
        assert!(text.iter().any(|s| s == "\"2\""));
        let text = frame(BTreeSet::from([a, stale]));
        assert!(text.iter().any(|s| s == "取得済み 1 件のみの情報"));
        let text = frame(BTreeSet::from([stale]));
        assert!(!text.iter().any(|s| s == "\"revision\""));
        let text = frame(BTreeSet::new());
        assert!(
            text.iter()
                .any(|s| s == "オブジェクトを選択すると情報を表示します。")
        );
        assert!(!text.iter().any(|s| s == "\"revision\""));
        assert!(!text.iter().any(|s| s == "新規/所属"));
        assert_eq!(project, before);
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
