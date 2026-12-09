//! Ordinary display menu for the persistent CAD scene's metadata.
//! It does not claim to render the independent scene before integration.
use eframe::egui;
use nodes::cad_scene::{CadLayerStyle, CadLineType};
use nodes::persistence::Project;

fn line_type(ui: &mut egui::Ui, value: &mut Option<CadLineType>) {
    let label = |value| match value {
        None => "継承",
        Some(CadLineType::Solid) => "実線",
        Some(CadLineType::Dashed) => "破線",
        Some(CadLineType::Dotted) => "点線",
        Some(CadLineType::DashDot) => "一点鎖線",
    };
    egui::ComboBox::from_id_salt("line_type")
        .selected_text(label(*value))
        .show_ui(ui, |ui| {
            for option in [
                None,
                Some(CadLineType::Solid),
                Some(CadLineType::Dashed),
                Some(CadLineType::Dotted),
                Some(CadLineType::DashDot),
            ] {
                ui.selectable_value(value, option, label(option));
            }
        });
}

fn rgba(ui: &mut egui::Ui, color: &mut [u8; 4]) {
    ui.horizontal(|ui| {
        for (channel, name) in color.iter_mut().zip(["R ", "G ", "B ", "A "]) {
            ui.add(egui::DragValue::new(channel).range(0..=255).prefix(name));
        }
    });
}

fn flags(
    ui: &mut egui::Ui,
    visible: &mut bool,
    locked: &mut bool,
) -> (egui::Response, egui::Response) {
    let visibility = ui.checkbox(visible, "表示");
    let lock = ui.checkbox(locked, "ロック");
    (visibility, lock)
}

fn edit_layer(
    ui: &mut egui::Ui,
    project: &mut Project,
    path: &str,
) -> Result<(egui::Response, egui::Response), String> {
    let local = project.cad_scene.cad_layer_style(path).cloned();
    let mut style = local.clone().unwrap_or_default();
    let original = style.clone();
    let effective = project.cad_scene.cad_effective_layer_style(path);
    let responses = flags(ui, &mut style.visible, &mut style.locked);
    ui.label(format!(
        "実効: {} / {}",
        if effective.visible { "表示" } else { "非表示" },
        if effective.locked { "ロック" } else { "解除" }
    ));
    let mut override_color = style.color.is_some();
    if ui.checkbox(&mut override_color, "レイヤー色を指定").changed() {
        style.color = override_color.then_some(effective.color.unwrap_or([180, 180, 180, 255]));
    }
    if let Some(color) = &mut style.color {
        rgba(ui, color);
    }
    line_type(ui, &mut style.line_type);
    let draft_id = ui.make_persistent_id("move_layer_path");
    let mut destination = ui.data_mut(|data| {
        data.get_temp::<String>(draft_id)
            .unwrap_or_else(|| path.to_owned())
    });
    ui.text_edit_singleline(&mut destination);
    let move_requested = ui.button("階層を移動・名前変更").clicked();
    ui.data_mut(|data| data.insert_temp(draft_id, destination.clone()));
    if move_requested {
        project.cad_move_layer(path, &destination)?;
        return Ok(responses);
    }
    if local.is_some() && ui.button("個別設定を解除（形状は残す）").clicked() {
        project.cad_clear_layer_style(path)?;
    } else if style != original {
        project.cad_set_layer_style(path, style)?;
    }
    Ok(responses)
}

fn attributes(ui: &mut egui::Ui, values: &mut std::collections::BTreeMap<String, String>) {
    ui.menu_button("オブジェクト属性", |ui| {
        let mut remove = None;
        for (key, value) in values.iter_mut() {
            ui.push_id(key, |ui| {
                ui.label(key);
                ui.text_edit_singleline(value);
                if ui.button("この属性を削除").clicked() {
                    remove = Some(key.clone());
                }
            });
        }
        if let Some(key) = remove {
            values.remove(&key);
        }
        let id = ui.make_persistent_id("attribute_name");
        let mut key = ui.data_mut(|data| data.get_temp::<String>(id).unwrap_or_default());
        ui.text_edit_singleline(&mut key);
        if ui
            .add_enabled(
                !key.is_empty() && !values.contains_key(&key),
                egui::Button::new("属性を追加"),
            )
            .clicked()
        {
            values.insert(key.clone(), String::new());
            key.clear();
        }
        ui.data_mut(|data| data.insert_temp(id, key));
    });
}


/// Transactional inline rename. Drafts live only in egui temporary memory.
fn object_name_editor(
    ui: &mut egui::Ui,
    project: &mut Project,
    id: nodes::cad_scene::ObjectId,
) -> Option<String> {
    let committed = project.cad_scene.get(id)?.metadata().name.clone();
    let read_only = project
        .cad_scene
        .cad_effective_presentation(id)
        .is_none_or(|style| style.locked);
    let root = ui.make_persistent_id(("cad_object_name", id.0));
    let is_editing = root.with("editing");
    let draft_id = root.with("draft");
    let mut editing = ui.data(|data| data.get_temp::<bool>(is_editing).unwrap_or_default());
    let mut draft = ui.data(|data| {
        data.get_temp::<String>(draft_id)
            .unwrap_or_else(|| committed.clone())
    });
    let mut error = None;
    if !editing {
        ui.horizontal(|ui| {
            ui.label(if committed.is_empty() { "(無題)" } else { &committed });
            if ui
                .add_enabled(!read_only, egui::Button::new("名前を変更"))
                .clicked()
            {
                editing = true;
                draft = committed.clone();
                ui.memory_mut(|memory| memory.request_focus(root.with("input")));
            }
        });
    } else if read_only {
        editing = false;
        error = Some("読み取り専用の CAD オブジェクトは名前を変更できません。".into());
    } else {
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .id(root.with("input"))
                    .desired_width(180.0),
            );
            let enter = response.has_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                && !ui.input(|input| input.events.iter().any(|event| {
                    matches!(event, egui::Event::CompositionStart | egui::Event::CompositionUpdate(_))
                }));
            let escape = response.has_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Escape));
            let confirm = ui.small_button("確定").clicked() || enter;
            let cancel = ui.small_button("キャンセル").clicked() || escape;
            if cancel {
                editing = false;
            } else if confirm {
                if draft == committed {
                    editing = false;
                } else {
                    let mut metadata = project.cad_scene.get(id)?.metadata().clone();
                    metadata.name = draft.clone();
                    match project.cad_set_metadata(id, metadata) {
                        Ok(()) => editing = false,
                        Err(message) => error = Some(message),
                    }
                }
            }
        });
    }
    ui.data_mut(|data| {
        if editing {
            data.insert_temp(draft_id, draft);
            data.insert_temp(is_editing, true);
        } else {
            data.remove::<String>(draft_id);
            data.remove::<bool>(is_editing);
        }
    });
    error
}

pub(super) fn show(ui: &mut egui::Ui, project: &mut Project) -> Option<String> {
    let mut error = None;
    ui.menu_button("CAD レイヤー・属性（作品保存）", |ui| {
        ui.label("独立CAD用。ビューポートの描画連携は未実装。");
        ui.label("ロックは独立CADの形状変更・移動・削除を拒否します。");
        let id = ui.make_persistent_id("new_cad_layer");
        let mut draft = ui.data_mut(|data| data.get_temp::<String>(id).unwrap_or_default());
        ui.text_edit_singleline(&mut draft);
        if ui.button("レイヤーを作成（親/子）").clicked() {
            if project.cad_scene.cad_layer_style(&draft).is_some() {
                error = Some("同名のレイヤー設定があります。".into());
            } else {
                match project.cad_set_layer_style(&draft, CadLayerStyle::default()) {
                    Ok(()) => draft.clear(),
                    Err(message) => error = Some(message),
                }
            }
        }
        ui.data_mut(|data| data.insert_temp(id, draft));
        let paths: Vec<_> = project.cad_scene.cad_layer_paths().into_iter().collect();
        ui.menu_button(format!("レイヤー ({})", paths.len()), |ui| {
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show_rows(ui, height, paths.len(), |ui, range| {
                    for path in &paths[range] {
                        ui.push_id(path, |ui| {
                            ui.menu_button(path, |ui| {
                                if let Err(message) = edit_layer(ui, project, path) {
                                    error = Some(message);
                                }
                            });
                        });
                    }
                });
        });
        let ids: Vec<_> = project
            .cad_scene
            .objects()
            .iter()
            .map(|object| object.id())
            .collect();
        ui.menu_button(format!("オブジェクト ({})", ids.len()), |ui| {
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show_rows(ui, height, ids.len(), |ui, range| {
                    for &id in &ids[range] {
                        let Some(object) = project.cad_scene.get(id) else {
                            continue;
                        };
                        let mut metadata = object.metadata().clone();
                        let mut local = object.presentation().clone();
                        let before = (metadata.clone(), local.clone());
                        ui.push_id(id.0, |ui| {
                            ui.menu_button(format!("{}: {}", id.0, metadata.name), |ui| {
                                if let Some(message) = object_name_editor(ui, project, id) {
                                    error = Some(message);
                                }
                                egui::ComboBox::from_id_salt("object_layer")
                                    .selected_text(&metadata.layer)
                                    .show_ui(ui, |ui| {
                                        let height = ui.spacing().interact_size.y;
                                        egui::ScrollArea::vertical()
                                            .max_height(280.0)
                                            .show_rows(ui, height, paths.len(), |ui, range| {
                                                for path in &paths[range] {
                                                    ui.selectable_value(
                                                        &mut metadata.layer,
                                                        path.clone(),
                                                        path,
                                                    );
                                                }
                                            });
                                    });
                                let _ = flags(ui, &mut local.visible, &mut local.locked);
                                ui.checkbox(&mut local.use_layer_color, "レイヤー色を使用");
                                rgba(ui, &mut metadata.color);
                                line_type(ui, &mut local.line_type);
                                attributes(ui, &mut metadata.attributes);
                                if let Some(effective) =
                                    project.cad_scene.cad_effective_presentation(id)
                                {
                                    ui.label(format!(
                                        "実効: {} / {}",
                                        if effective.visible { "表示" } else { "非表示" },
                                        if effective.locked { "ロック" } else { "解除" }
                                    ));
                                }
                            });
                        });
                        if before != (metadata.clone(), local.clone())
                            && let Err(message) =
                                project.cad_set_object_properties(id, metadata, local)
                        {
                            error = Some(message);
                        }
                    }
                });
        });
    });
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::Graph;
    use nodes::persistence;


    #[test]
    fn object_rename_empty_name_keeps_object_identity() {
        use nodes::cad_scene::CadMetadata;
        use nodes::model::Value;

        let mut project = Project::new("GUI", Graph::default());
        let id = project
            .cad_insert(&Value::Point([1.0, 2.0, 3.0]), CadMetadata::default(), &|| false)
            .unwrap();
        let old = project.cad_scene.get(id).unwrap().clone();
        let mut metadata = old.metadata().clone();
        metadata.name = "仮の名前".to_string();
        project.cad_set_metadata(id, metadata).unwrap();
        let mut metadata = project.cad_scene.get(id).unwrap().metadata().clone();
        metadata.name.clear();
        project.cad_set_metadata(id, metadata).unwrap();

        let renamed = project.cad_scene.get(id).unwrap();
        assert_eq!(renamed.id(), id);
        assert!(renamed.metadata().name.is_empty());
        assert_eq!(renamed.transform(), old.transform());
        assert_eq!(renamed.source(), old.source());
        assert_eq!(renamed.revision(), old.revision());
        assert_eq!(renamed.local_value(&|| false).unwrap(), old.local_value(&|| false).unwrap());
        let restored = persistence::decode_project(&persistence::encode_normal_copy(&project).unwrap()).unwrap();
        assert!(restored.cad_scene.get(id).unwrap().metadata().name.is_empty());
    }

    #[test]
    fn object_rename_preserves_existing_cad_reference_snapshot() {
        use nodes::cad_scene::CadMetadata;
        use nodes::model::Value;

        let mut project = Project::new("GUI", Graph::default());
        let id = project
            .cad_insert(&Value::Point([2.0, 4.0, 8.0]), CadMetadata::default(), &|| false)
            .unwrap();
        let node = project.cad_reference(id, [20.0, 40.0], &|| false).unwrap();
        let original_object = project.cad_scene.get(id).unwrap().clone();
        let original_references = project.cad_scene.references().to_vec();
        let original_graph = project.graph.clone();
        let original_diagnostics = project.cad_scene.diagnostics(&project.graph);
        let mut metadata = original_object.metadata().clone();
        metadata.name = "参照先を改名（日本語）".into();
        project.cad_set_metadata(id, metadata).unwrap();

        let renamed = project.cad_scene.get(id).unwrap();
        assert_eq!(renamed.id(), id);
        assert_eq!(renamed.revision(), original_object.revision());
        assert_eq!(renamed.source(), original_object.source());
        assert_eq!(renamed.transform(), original_object.transform());
        assert_eq!(project.cad_scene.references(), original_references.as_slice());
        assert_eq!(project.graph, original_graph);
        assert_eq!(project.cad_scene.diagnostics(&project.graph), original_diagnostics);
        assert!(project.cad_scene.references().iter().any(|r| r.object == id && r.node == node));

        let restored = persistence::decode_project(&persistence::encode_normal_copy(&project).unwrap()).unwrap();
        assert_eq!(restored.cad_scene.references(), original_references.as_slice());
        assert_eq!(restored.graph, original_graph);
        assert_eq!(restored.cad_scene.diagnostics(&restored.graph), original_diagnostics);
        assert_eq!(restored.cad_scene.get(id).unwrap().metadata().name, "参照先を改名（日本語）");
    }

    #[test]
    fn object_rename_fixture_preserves_identity_and_cancels() {
        use nodes::cad_scene::{CadMetadata, ObjectId};
        use nodes::model::Value;

        let ctx = egui::Context::default();
        let mut project = Project::new("GUI", Graph::default());
        let first = project
            .cad_insert(&Value::Point([1.0, 2.0, 3.0]), CadMetadata::default(), &|| false)
            .unwrap();
        let second = project
            .cad_insert(&Value::Point([4.0, 5.0, 6.0]), CadMetadata::default(), &|| false)
            .unwrap();
        assert_ne!(first, second);
        fn apply(project: &mut Project, id: ObjectId, name: &str) {
            let mut metadata = project.cad_scene.get(id).unwrap().metadata().clone();
            metadata.name = name.into();
            project.cad_set_metadata(id, metadata).unwrap();
        }
        apply(&mut project, first, "部品 A");
        apply(&mut project, second, "部品 A"); // Duplicate labels are legal, IDs are not labels.
        assert_eq!(project.cad_scene.get(first).unwrap().metadata().name, "部品 A");
        assert_eq!(project.cad_scene.get(second).unwrap().metadata().name, "部品 A");
        let before = project.clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                object_name_editor(ui, &mut project, first);
            });
        });
        assert_eq!(project, before); // Display-only frame/cancel path cannot mutate the scene.
        apply(&mut project, first, "  日本語 名前  ");
        assert_eq!(project.cad_scene.get(first).unwrap().metadata().name, "  日本語 名前  ");
        assert_eq!(project.cad_scene.get(second).unwrap().metadata().name, "部品 A");
        assert_eq!(project.cad_scene.get(first).unwrap().metadata().layer, "Default");
        let restored = persistence::decode_project(&persistence::encode_normal_copy(&project).unwrap()).unwrap();
        assert_eq!(restored.cad_scene.get(first).unwrap().metadata().name, "  日本語 名前  ");
        assert_eq!(restored.cad_scene.get(second).unwrap().metadata().name, "部品 A");
    }

    #[test]
    fn object_rename_long_name_and_locked_state_fixture() {
        use nodes::cad_scene::{CadLayerStyle, CadMetadata};
        use nodes::model::Value;
        let mut project = Project::new("GUI", Graph::default());
        let id = project
            .cad_insert(&Value::Point([0.0, 0.0, 0.0]), CadMetadata::default(), &|| false)
            .unwrap();
        let original = project.clone();
        let long_name = "日本語".repeat(100);
        assert!(long_name.len() > 512);
        let mut metadata = project.cad_scene.get(id).unwrap().metadata().clone();
        metadata.name = long_name;
        assert!(project.cad_set_metadata(id, metadata).is_err());
        assert_eq!(project, original);

        let valid = "部品".repeat(80);
        let mut metadata = project.cad_scene.get(id).unwrap().metadata().clone();
        metadata.name = valid.clone();
        project.cad_set_metadata(id, metadata).unwrap();
        assert_eq!(project.cad_scene.get(id).unwrap().metadata().name, valid);

        let mut locked = CadLayerStyle::default();
        locked.locked = true;
        project.cad_set_layer_style("Default", locked).unwrap();
        let before = project.clone();
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(object_name_editor(ui, &mut project, id).is_none());
                assert!(object_name_editor(ui, &mut project, nodes::cad_scene::ObjectId(u64::MAX)).is_none());
            });
        });
        assert_eq!(project, before);
    }

    #[test]
    fn layer_editor_pointer_actions_commit_and_reload() {
        let ctx = egui::Context::default();
        let mut project = Project::new("GUI", Graph::default());
        project
            .cad_set_layer_style("試験", CadLayerStyle::default())
            .unwrap();
        let mut centers = [egui::Pos2::ZERO; 2];
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 400.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (visibility, lock) = edit_layer(ui, &mut project, "試験").unwrap();
                        centers = [visibility.rect.center(), lock.rect.center()];
                    });
                },
            );
            (centers, project.clone())
        };
        let (centers, initial) = frame(Vec::new());
        assert_eq!(
            initial.cad_scene.cad_layer_style("試験"),
            Some(&CadLayerStyle::default())
        );
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![
            egui::Event::PointerMoved(centers[0]),
            event(centers[0], true),
        ]);
        let (centers, hidden) = frame(vec![event(centers[0], false)]);
        let style = hidden.cad_scene.cad_layer_style("試験").unwrap();
        assert!(!style.visible && !style.locked);
        frame(vec![
            egui::Event::PointerMoved(centers[1]),
            event(centers[1], true),
        ]);
        let (_, locked) = frame(vec![event(centers[1], false)]);
        let restored =
            persistence::decode_project(&persistence::encode_normal_copy(&locked).unwrap())
                .unwrap();
        let style = restored.cad_scene.cad_layer_style("試験").unwrap();
        assert!(!style.visible && style.locked);
        assert_eq!(initial.graph, restored.graph);
    }
}
