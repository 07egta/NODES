//! Read-only independent CAD object properties. Never edits geometry or layer state.
use eframe::egui;
use nodes::cad_scene::{CadLineType, ObjectId};
use nodes::persistence::Project;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Properties {
    rows: Vec<(&'static str, String)>,
    attributes: Vec<(String, String)>,
    missing: usize,
}

// Render stored text without colliding with missing/mixed UI markers.
fn display_metadata_text(value: &str) -> String {
    if value.is_empty() {
        "(無題)".to_owned()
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

/// All values are observed from the current scene. No approximate bounding box
/// or derived lengths are presented as exact dimensions.
fn inspect(project: &Project, selection: &BTreeSet<ObjectId>) -> Properties {
    let mut missing = 0;
    let mut records = Vec::new();
    let mut attribute_sets = Vec::new();
    for id in selection {
        let Some(object) = project.cad_scene.get(*id) else {
            missing += 1;
            continue;
        };
        let metadata = object.metadata();
        attribute_sets.push(&metadata.attributes);
        let (kind, dimensions) = match object.geometry_properties() {
            Ok(properties) => (
                properties.kind.label().to_owned(),
                match properties.world_point {
                    Ok(Some([x, y, z])) => format!("位置 X={x} Y={y} Z={z} mm"),
                    Ok(None) => "未取得（既存の寸法計測値なし）".to_owned(),
                    Err(_) => "取得不可".to_owned(),
                },
            ),
            Err(_) => ("取得不可".to_owned(), "取得不可".to_owned()),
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
        let effective_color = effective
            .map(|p| format!("{:?}", p.color))
            .unwrap_or_else(|| "取得不可".to_owned());
        let effective_line = effective
            .map(|p| match p.line_type {
                CadLineType::Solid => "実線",
                CadLineType::Dashed => "破線",
                CadLineType::Dotted => "点線",
                CadLineType::DashDot => "一点鎖線",
            })
            .unwrap_or("取得不可");
        records.push([
            kind,
            metadata.name.clone(),
            metadata.layer.clone(),
            dimensions,
            state,
            format!("{:?}", metadata.color),
            effective_color,
            effective_line.to_owned(),
        ]);
    }
    let keys = [
        "種類",
        "名前",
        "レイヤー",
        "寸法・位置",
        "表示・ロック",
        "保存色 RGBA",
        "実効色 RGBA",
        "実効線種",
    ];
    let rows = keys
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let value = if records.is_empty() || missing > 0 {
                "取得不可".to_owned()
            } else if records.iter().all(|row| row[i] == records[0][i]) {
                if i == 1 || i == 2 {
                    display_metadata_text(&records[0][i])
                } else {
                    records[0][i].clone()
                }
            } else {
                "複数の値".to_owned()
            };
            (key, value)
        })
        .collect();
    // Compare raw optional values, not display labels. An empty string is
    // a stored attribute, while a missing key is not an empty string.
    let attribute_keys: BTreeSet<_> = attribute_sets
        .iter()
        .flat_map(|attributes| attributes.keys())
        .collect();
    let attributes = attribute_keys
        .into_iter()
        .map(|key| {
            let first = attribute_sets[0].get(key);
            let value = if missing > 0 {
                "取得不可".to_owned()
            } else if attribute_sets.iter().any(|attrs| !attrs.contains_key(key)) {
                "一部未設定".to_owned()
            } else if attribute_sets.iter().all(|attrs| attrs.get(key) == first) {
                // Quoting preserves empty strings and distinguishes literal
                // values such as "複数の値" from the mixed-state indicator.
                match first {
                    Some(value) => format!("{value:?}"),
                    None => "取得不可".to_owned(),
                }
            } else {
                "複数の値".to_owned()
            };
            (key.to_owned(), value)
        })
        .collect();
    Properties {
        rows,
        attributes,
        missing,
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
    if ui.button("選択解除").clicked() {
        selection.clear();
    }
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
        ui.label("選択全体の値を取得できません。");
    }
    egui::Grid::new("cad_selected_properties")
        .striped(true)
        .show(ui, |ui| {
            for (name, value) in details.rows {
                ui.label(name);
                ui.label(value);
                ui.end_row();
            }
            if details.attributes.is_empty() {
                ui.label("保存属性");
                ui.label(if details.missing > 0 {
                    "取得不可"
                } else {
                    "なし"
                });
                ui.end_row();
            } else {
                for (key, value) in details.attributes {
                    ui.label(format!("属性: {key:?}"));
                    ui.label(value);
                    ui.end_row();
                }
            }
        });
    ui.small("寸法は既存の取得可能な値のみ表示します。形状の測定値を推測しません。");
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::{CadLayerStyle, CadMetadata, CadObjectPresentation, IDENTITY_TRANSFORM};
    use nodes::model::{Graph, Mesh, Value};
    use std::collections::BTreeMap;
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
        assert!(view.rows.iter().all(|(_, value)| value == "取得不可"));
        assert_eq!(inspect(&project, &BTreeSet::new()).rows[0].1, "取得不可");
        let stale = inspect(&project, &BTreeSet::from([missing]));
        assert_eq!(stale.missing, 1);
        assert!(stale.attributes.is_empty());
        assert!(stale.rows.iter().all(|(_, value)| value == "取得不可"));
    }

    #[test]
    fn stored_and_effective_attributes_are_read_only_and_distinct() {
        let (mut project, a, b) = fixture();
        let mut metadata = project.cad_scene.get(a).unwrap().metadata().clone();
        metadata.color = [1, 2, 3, 4];
        metadata.attributes = BTreeMap::from([
            ("common".to_owned(), "同じ".to_owned()),
            ("different".to_owned(), "A".to_owned()),
            ("empty".into(), String::new()),
            ("literal".to_owned(), "複数の値".to_owned()),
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
        let mut metadata = project.cad_scene.get(b).unwrap().metadata().clone();
        metadata.attributes = BTreeMap::from([
            ("common".to_owned(), "同じ".to_owned()),
            ("different".to_owned(), "B".to_owned()),
            ("literal".to_owned(), "複数の値".to_owned()),
        ]);
        project
            .cad_set_object_properties(b, metadata, CadObjectPresentation::default())
            .unwrap();
        project
            .cad_set_layer_style(
                "設計/部品",
                CadLayerStyle {
                    visible: false,
                    locked: true,
                    color: Some([9, 8, 7, 6]),
                    line_type: Some(CadLineType::Dashed),
                },
            )
            .unwrap();
        let before = project.clone();
        let single = inspect(&project, &BTreeSet::from([a]));
        assert_eq!(single.rows[4].1, "非表示 / ロック");
        assert_eq!(single.rows[5].1, "[1, 2, 3, 4]");
        assert_eq!(single.rows[6].1, "[9, 8, 7, 6]");
        assert_eq!(single.rows[7].1, "破線");
        assert_eq!(
            single.attributes,
            vec![
                ("common".to_owned(), "\"同じ\"".to_owned()),
                ("different".to_owned(), "\"A\"".to_owned()),
                ("empty".to_owned(), "\"\"".to_owned()),
                ("literal".to_owned(), "\"複数の値\"".to_owned()),
            ]
        );
        let mixed = inspect(&project, &BTreeSet::from([a, b]));
        assert!(mixed.rows[4..].iter().all(|(_, value)| value == "複数の値"));
        assert_eq!(
            mixed.attributes,
            vec![
                ("common".to_owned(), "\"同じ\"".to_owned()),
                ("different".to_owned(), "複数の値".to_owned()),
                ("empty".to_owned(), "一部未設定".to_owned()),
                ("literal".to_owned(), "\"複数の値\"".to_owned()),
            ]
        );
        let stale = inspect(&project, &BTreeSet::from([a, ObjectId(u64::MAX)]));
        assert!(
            stale
                .attributes
                .iter()
                .all(|(_, value)| value == "取得不可")
        );
        assert_eq!(project, before);
    }

    #[test]
    fn heterogeneous_shapes_and_untitled_names_do_not_collide() {
        let (mut project, a, _) = fixture();
        let mut metadata = project.cad_scene.get(a).unwrap().metadata().clone();
        metadata.name.clear();
        project
            .cad_set_object_properties(a, metadata, CadObjectPresentation::default())
            .unwrap();
        let mesh = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        }));
        let b = project
            .cad_insert(
                &mesh,
                CadMetadata {
                    name: "(無題)".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        let before = project.clone();
        let single = inspect(&project, &BTreeSet::from([b]));
        assert_eq!(single.rows[0].1, mesh.kind().label());
        assert_eq!(single.rows[1].1, "\"(無題)\"");
        let unnamed = inspect(&project, &BTreeSet::from([a]));
        assert_eq!(unnamed.rows[1].1, "(無題)");
        assert_eq!(single.rows[3].1, "未取得（既存の寸法計測値なし）");
        let mixed = inspect(&project, &BTreeSet::from([a, b]));
        assert_eq!(mixed.rows[0].1, "複数の値");
        assert_eq!(mixed.rows[1].1, "複数の値");
        assert_eq!(project, before);
    }

    #[test]
    fn property_geometry_errors_keep_kind_and_metadata_boundaries() {
        let (project, a, _) = fixture();
        let original = serde_json::to_value(&project).unwrap();

        let mut bad_bake = original.clone();
        bad_bake["cad_scene"]["objects"][0]["geometry"]["branches"][0]["items"][0]["point"] =
            serde_json::json!([1.0]);
        let bad_bake: Project = serde_json::from_value(bad_bake).unwrap();
        let before = bad_bake.clone();
        let view = inspect(&bad_bake, &BTreeSet::from([a]));
        assert_eq!(view.rows[0].1, "取得不可");
        assert_eq!(view.rows[1].1, "球の中心");
        assert_eq!(view.rows[3].1, "取得不可");
        assert_eq!(bad_bake, before);

        let mut bad_world = original;
        bad_world["cad_scene"]["objects"][0]["transform"][1][1] = serde_json::json!(0.0);
        let bad_world: Project = serde_json::from_value(bad_world).unwrap();
        let before = bad_world.clone();
        let view = inspect(&bad_world, &BTreeSet::from([a]));
        assert_eq!(view.rows[0].1, "点");
        assert_eq!(view.rows[1].1, "球の中心");
        assert_eq!(view.rows[3].1, "取得不可");
        assert_eq!(bad_world, before);
    }

    #[test]
    fn transformed_non_point_still_shows_no_measurement_and_keeps_project_bytes() {
        let (mut project, point, _) = fixture();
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
        let mut translated = IDENTITY_TRANSFORM;
        translated[0][3] = 10.0;
        translated[1][3] = -20.0;
        translated[2][3] = 30.0;
        project
            .cad_set_transform(mesh, translated, &|| false)
            .unwrap();
        project
            .cad_set_transform(point, translated, &|| false)
            .unwrap();
        let before = nodes::persistence::encode_normal_copy(&project).unwrap();

        let point_view = inspect(&project, &BTreeSet::from([point]));
        assert_eq!(point_view.rows[3].1, "位置 X=11 Y=-18 Z=33 mm");
        let mesh_view = inspect(&project, &BTreeSet::from([mesh]));
        assert_eq!(mesh_view.rows[3].1, "未取得（既存の寸法計測値なし）");
        let mixed = inspect(&project, &BTreeSet::from([point, mesh]));
        assert_eq!(mixed.rows[3].1, "複数の値");
        assert_eq!(
            nodes::persistence::encode_normal_copy(&project).unwrap(),
            before
        );
    }

    #[test]
    fn persisted_metadata_and_world_point_match_after_reload() {
        let (mut project, a, _) = fixture();
        let mut metadata = project.cad_scene.get(a).unwrap().metadata().clone();
        metadata.name = "複数の値".into();
        metadata.layer = "新規/所属".into();
        metadata.color = [10, 20, 30, 128];
        metadata.attributes.insert("revision".into(), "2".into());
        project.cad_set_metadata(a, metadata).unwrap();
        let mut transform = IDENTITY_TRANSFORM;
        transform[0][3] = 12.;
        project.cad_set_transform(a, transform, &|| false).unwrap();
        let bytes = nodes::persistence::encode_normal_copy(&project).unwrap();
        let restored = nodes::persistence::decode_project(&bytes).unwrap();
        let original = restored.clone();
        let view = inspect(&restored, &BTreeSet::from([a]));
        assert_eq!(view.rows[0].1, "点");
        assert_eq!(view.rows[1].1, "\"複数の値\"");
        assert_eq!(view.rows[2].1, "新規/所属");
        assert_eq!(view.rows[3].1, "位置 X=13 Y=2 Z=3 mm");
        assert_eq!(view.rows[5].1, "[10, 20, 30, 128]");
        assert_eq!(
            view.attributes,
            vec![("revision".to_owned(), "\"2\"".to_owned())]
        );
        assert_eq!(restored, original);
    }

    #[test]
    fn drawn_labels_follow_selection_and_current_metadata() {
        let (mut project, a, b) = fixture();
        let mut metadata = project.cad_scene.get(a).unwrap().metadata().clone();
        metadata.name = "更新後".into();
        metadata.layer = "新規/所属".into();
        metadata.attributes.insert("revision".into(), "2".into());
        project.cad_set_metadata(a, metadata).unwrap();
        let before = project.clone();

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
        // Warm up grid layout before checking its actual painted text.
        frame(BTreeSet::from([a]));
        let text = frame(BTreeSet::from([a]));
        assert!(text.iter().any(|s| s == "更新後"));
        assert!(text.iter().any(|s| s == "新規/所属"));
        assert!(text.iter().any(|s| s == "属性: \"revision\""));
        assert!(text.iter().any(|s| s == "\"2\""));
        let text = frame(BTreeSet::from([a, b]));
        assert!(text.iter().any(|s| s == "複数の値"));
        assert!(text.iter().any(|s| s == "一部未設定"));
        assert!(!text.iter().any(|s| s == "\"2\""));
        let text = frame(BTreeSet::from([a, ObjectId(u64::MAX)]));
        assert!(text.iter().any(|s| s == "選択全体の値を取得できません。"));
        assert!(!text.iter().any(|s| s == "新規/所属"));
        assert!(!text.iter().any(|s| s == "\"2\""));
        let text = frame(BTreeSet::new());
        assert!(
            text.iter()
                .any(|s| s == "オブジェクトを選択すると情報を表示します。")
        );
        assert!(!text.iter().any(|s| s == "属性: \"revision\""));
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
        selection.clear();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &project, &mut selection);
            });
        });
        assert!(selection.is_empty());
        assert_eq!(project, original);
    }
}
