//! Ordinary display menu for the persistent CAD scene's metadata.
//! It does not claim to render the independent scene before integration.
use eframe::egui;
use nodes::cad_scene::{CadLayerStyle, CadLineType};
use nodes::persistence::Project;
use std::collections::BTreeSet;

/// Build a display-only preorder from the scene's canonical slash paths.
/// Missing parents supplied by the existing API are kept as normal rows.
fn layer_rows(
    paths: &BTreeSet<String>,
    collapsed: &BTreeSet<String>,
) -> Vec<(String, usize, bool)> {
    let mut rows = Vec::new();
    for path in paths {
        let mut parts = path.split('/');
        let depth = path.matches('/').count();
        let mut parent = parts.next().unwrap_or("").to_owned();
        let mut hidden = false;
        for part in parts {
            if collapsed.contains(&parent) {
                hidden = true;
                break;
            }
            parent.push('/');
            parent.push_str(part);
        }
        if !hidden {
            let prefix = format!("{path}/");
            rows.push((
                path.clone(),
                depth,
                paths
                    .range(prefix.clone()..)
                    .next()
                    .is_some_and(|p| p.starts_with(&prefix)),
            ));
        }
    }
    rows
}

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
    ui.label(format!(
        "個別: {} / {}",
        if style.visible { "表示" } else { "非表示" },
        if style.locked { "ロック" } else { "解除" }
    ));
    let responses = flags(ui, &mut style.visible, &mut style.locked);
    ui.label(format!(
        "実効: {} / {}",
        if effective.visible {
            "表示"
        } else {
            "非表示"
        },
        if effective.locked {
            "ロック"
        } else {
            "解除"
        }
    ));
    let mut override_color = style.color.is_some();
    if ui
        .checkbox(&mut override_color, "レイヤー色を指定")
        .changed()
    {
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
        let layer_paths = project.cad_scene.cad_layer_paths();
        let paths: Vec<_> = layer_paths.iter().cloned().collect();
        ui.menu_button(format!("レイヤー ({})", paths.len()), |ui| {
            let state_id = ui.make_persistent_id("cad_layer_collapsed");
            let mut collapsed = ui.data_mut(|data| {
                data.get_temp::<BTreeSet<String>>(state_id)
                    .unwrap_or_default()
            });
            collapsed.retain(|path| layer_paths.contains(path));
            let rows = layer_rows(&layer_paths, &collapsed);
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(360.0).show_rows(
                ui,
                height,
                rows.len(),
                |ui, range| {
                    for (path, depth, has_children) in &rows[range] {
                        ui.push_id(path, |ui| {
                            let effective = project.cad_scene.cad_effective_layer_style(path);
                            let local = project.cad_scene.cad_layer_style(path);
                            ui.horizontal(|ui| {
                                ui.add_space(*depth as f32 * 12.0);
                                if *has_children {
                                    let folded = collapsed.contains(path);
                                    if ui
                                        .small_button(if folded { "▶" } else { "▼" })
                                        .on_hover_text(if folded {
                                            "子レイヤーを展開"
                                        } else {
                                            "子レイヤーを折りたたむ"
                                        })
                                        .clicked()
                                    {
                                        if folded {
                                            collapsed.remove(path);
                                        } else {
                                            collapsed.insert(path.clone());
                                        }
                                    }
                                } else {
                                    ui.add_space(24.0);
                                }
                                ui.menu_button(path.rsplit('/').next().unwrap_or(path), |ui| {
                                    if let Err(message) = edit_layer(ui, project, path) {
                                        error = Some(message);
                                    }
                                });
                                ui.label(if effective.visible { "◉" } else { "◯" })
                                    .on_hover_text(if effective.visible {
                                        "実効: 表示"
                                    } else {
                                        "実効: 非表示（親の設定を含む）"
                                    });
                                ui.label(if effective.locked { "🔒" } else { "🔓" })
                                    .on_hover_text(if effective.locked {
                                        "実効: ロック（親の設定を含む）"
                                    } else {
                                        "実効: 解除"
                                    });
                                if local.is_none() {
                                    ui.label("継承").on_hover_text("明示的な設定のない階層");
                                }
                            });
                        });
                    }
                },
            );
            ui.data_mut(|data| data.insert_temp(state_id, collapsed));
        });
        let ids: Vec<_> = project
            .cad_scene
            .objects()
            .iter()
            .map(|object| object.id())
            .collect();
        ui.menu_button(format!("オブジェクト ({})", ids.len()), |ui| {
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(360.0).show_rows(
                ui,
                height,
                ids.len(),
                |ui, range| {
                    for &id in &ids[range] {
                        let Some(object) = project.cad_scene.get(id) else {
                            continue;
                        };
                        let mut metadata = object.metadata().clone();
                        let mut local = object.presentation().clone();
                        let before = (metadata.clone(), local.clone());
                        ui.push_id(id.0, |ui| {
                            ui.menu_button(format!("{}: {}", id.0, metadata.name), |ui| {
                                ui.label("名前");
                                ui.text_edit_singleline(&mut metadata.name);
                                egui::ComboBox::from_id_salt("object_layer")
                                    .selected_text(&metadata.layer)
                                    .show_ui(ui, |ui| {
                                        let height = ui.spacing().interact_size.y;
                                        egui::ScrollArea::vertical().max_height(280.0).show_rows(
                                            ui,
                                            height,
                                            paths.len(),
                                            |ui, range| {
                                                for path in &paths[range] {
                                                    ui.selectable_value(
                                                        &mut metadata.layer,
                                                        path.clone(),
                                                        path,
                                                    );
                                                }
                                            },
                                        );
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
                                        if effective.visible {
                                            "表示"
                                        } else {
                                            "非表示"
                                        },
                                        if effective.locked {
                                            "ロック"
                                        } else {
                                            "解除"
                                        }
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
                },
            );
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
    fn tree_rows_preserve_hierarchy_and_folding_without_mutating_scene() {
        let mut project = Project::new("階層", Graph::default());
        for path in ["A/B/C", "A/B/D", "A/E", "別/子"] {
            project
                .cad_set_layer_style(path, CadLayerStyle::default())
                .unwrap();
        }
        let original = project.clone();
        let paths = project.cad_scene.cad_layer_paths();
        let full = layer_rows(&paths, &BTreeSet::new());
        assert_eq!(
            full.iter()
                .map(|(path, depth, _)| (path.as_str(), *depth))
                .collect::<Vec<_>>(),
            vec![
                ("A", 0),
                ("A/B", 1),
                ("A/B/C", 2),
                ("A/B/D", 2),
                ("A/E", 1),
                ("別", 0),
                ("別/子", 1)
            ]
        );
        assert!(full.iter().find(|(path, _, _)| path == "A/B").unwrap().2);
        assert!(!full.iter().find(|(path, _, _)| path == "A/E").unwrap().2);
        let folded = layer_rows(&paths, &BTreeSet::from(["A/B".to_owned()]));
        assert_eq!(
            folded.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
            vec!["A", "A/B", "A/E", "別", "別/子"]
        );
        let root_folded = layer_rows(&paths, &BTreeSet::from(["A".to_owned()]));
        assert_eq!(
            root_folded
                .iter()
                .map(|row| row.0.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "別", "別/子"]
        );
        assert_eq!(project, original);
    }

    #[test]
    fn hierarchy_rows_match_existing_effective_flags_before_and_after_toggle() {
        let mut project = Project::new("実効", Graph::default());
        project
            .cad_set_layer_style("Parent/Child", CadLayerStyle::default())
            .unwrap();
        let mut parent = CadLayerStyle {
            visible: false,
            locked: true,
            ..Default::default()
        };
        project
            .cad_set_layer_style("Parent", parent.clone())
            .unwrap();
        let paths = project.cad_scene.cad_layer_paths();
        assert!(
            layer_rows(&paths, &BTreeSet::new())
                .iter()
                .any(|(p, d, _)| p == "Parent/Child" && *d == 1)
        );
        let child = project.cad_scene.cad_effective_layer_style("Parent/Child");
        assert!(!child.visible && child.locked);
        parent.visible = true;
        parent.locked = false;
        project.cad_set_layer_style("Parent", parent).unwrap();
        let child = project.cad_scene.cad_effective_layer_style("Parent/Child");
        assert!(child.visible && !child.locked);
        let restored =
            persistence::decode_project(&persistence::encode_normal_copy(&project).unwrap())
                .unwrap();
        assert_eq!(
            restored.cad_scene.cad_effective_layer_style("Parent/Child"),
            child
        );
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
