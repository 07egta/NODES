//! Ordinary display menu for the persistent CAD scene's metadata.
//! It does not claim to render the independent scene before integration.
use eframe::egui;
use nodes::cad_scene::{CadLayerStyle, CadLineType, CadScene, ObjectId};
use nodes::model::DataType;
use std::collections::BTreeSet;

#[path = "cad_selection_properties.rs"]
mod cad_selection_properties;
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
    document_generation: u64,
) -> Result<(egui::Response, egui::Response), String> {
    let local = project.cad_scene.cad_layer_style(path).cloned();
    let mut style = local.clone().unwrap_or_default();
    let original = style.clone();
    let effective = project.cad_scene.cad_effective_layer_style(path);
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
    // The same widget path can reappear in a different opened work. Stamp
    // only its draft; the text field's egui identity and focus stay as before.
    let mut destination = ui.data(|data| {
        data.get_temp::<(u64, String)>(draft_id)
            .filter(|(generation, _)| *generation == document_generation)
            .map_or_else(|| path.to_owned(), |(_, text)| text)
    });
    let _destination_field = ui.text_edit_singleline(&mut destination);
    #[cfg(test)]
    ui.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("test_cad_layer_destination"),
            (_destination_field.id, destination.clone()),
        );
    });
    let move_requested = ui.button("階層を移動・名前変更").clicked();
    ui.data_mut(|data| data.insert_temp(draft_id, (document_generation, destination.clone())));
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

fn attributes(
    ui: &mut egui::Ui,
    values: &mut std::collections::BTreeMap<String, String>,
    document_generation: u64,
) {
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
        // Object IDs are local to a document. Keep an unsubmitted key only
        // for the document whose object editor produced it.
        let mut key = ui.data(|data| {
            data.get_temp::<(u64, String)>(id)
                .filter(|(generation, _)| *generation == document_generation)
                .map_or_else(String::new, |(_, text)| text)
        });
        let _key_field = ui.text_edit_singleline(&mut key);
        #[cfg(test)]
        ui.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("test_new_cad_attribute_key"),
                (_key_field.id, key.clone()),
            );
        });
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
        ui.data_mut(|data| data.insert_temp(id, (document_generation, key)));
    });
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum VisibilityFilter {
    #[default]
    All,
    Visible,
    Hidden,
}

impl VisibilityFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "すべて",
            Self::Visible => "表示",
            Self::Hidden => "非表示",
        }
    }
}

#[derive(Default)]
pub(super) struct ObjectListState {
    query: String,
    kind: Option<DataType>,
    visibility: VisibilityFilter,
    selected: Option<ObjectId>,
    reveal_keyboard_row: Option<(ObjectId, f32)>,
}

impl ObjectListState {
    fn clear_filters(&mut self) {
        self.query.clear();
        self.kind = None;
        self.visibility = VisibilityFilter::All;
    }

    fn reconcile_selection(&mut self, scene: &CadScene) {
        if self.selected.is_some_and(|id| scene.get(id).is_none()) {
            self.selected = None;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ObjectRow {
    id: ObjectId,
    kind: Option<DataType>,
    visible: bool,
}

const OBJECT_TYPES: [DataType; 6] = [
    DataType::Point,
    DataType::Curve,
    DataType::Mesh,
    DataType::Surface,
    DataType::Brep,
    DataType::Cage,
];

/// Rebuild only lightweight rows, only when the object list is open.
/// The existing scene ID order is retained. No geometry decoding or cloning.
fn filtered_rows(scene: &CadScene, state: &ObjectListState) -> Vec<ObjectRow> {
    let query = state.query.trim().to_lowercase();
    scene
        .objects()
        .iter()
        .filter_map(|object| {
            if !query.is_empty() && !object.metadata().name.to_lowercase().contains(&query) {
                return None;
            }
            let kind = object.geometry_type();
            if state.kind.is_some() && state.kind != kind {
                return None;
            }
            let id = object.id();
            let visible = scene.cad_effective_presentation(id)?.visible;
            if match state.visibility {
                VisibilityFilter::All => false,
                VisibilityFilter::Visible => !visible,
                VisibilityFilter::Hidden => visible,
            } {
                return None;
            }
            Some(ObjectRow { id, kind, visible })
        })
        .collect()
}

fn object_label(row: &ObjectRow, name: &str) -> String {
    format!(
        "{}: {} · {} · {}",
        row.id.0,
        if name.is_empty() {
            "（名称なし）"
        } else {
            name
        },
        row.kind.map_or("種類不明", DataType::label),
        if row.visible { "表示" } else { "非表示" },
    )
}

fn edit_object(
    ui: &mut egui::Ui,
    project: &mut Project,
    id: ObjectId,
    paths: &[String],
    document_generation: u64,
) -> Result<(), String> {
    let Some(object) = project.cad_scene.get(id) else {
        return Ok(());
    };
    let mut metadata = object.metadata().clone();
    let mut local = object.presentation().clone();
    let before = (metadata.clone(), local.clone());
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
                        ui.selectable_value(&mut metadata.layer, path.clone(), path);
                    }
                },
            );
        });
    let _ = flags(ui, &mut local.visible, &mut local.locked);
    ui.checkbox(&mut local.use_layer_color, "レイヤー色を使用");
    rgba(ui, &mut metadata.color);
    line_type(ui, &mut local.line_type);
    attributes(ui, &mut metadata.attributes, document_generation);
    if let Some(effective) = project.cad_scene.cad_effective_presentation(id) {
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
    if metadata != before.0 || local != before.1 {
        project.cad_set_object_properties(id, metadata, local)?;
    }
    Ok(())
}

fn object_keyboard_row(ui: &egui::Ui, index: usize, count: usize) -> Option<usize> {
    let mut next = index;
    let cancel_default_vertical_move = ui.input_mut(|input| {
        let competing_navigation = input.raw.events.iter().any(|event| {
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
            else {
                return false;
            };
            matches!(
                key,
                egui::Key::Tab | egui::Key::Escape | egui::Key::ArrowLeft | egui::Key::ArrowRight
            ) || (matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown)
                && *modifiers != egui::Modifiers::NONE)
        });
        let mut consumed_vertical = false;
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                modifiers: egui::Modifiers::NONE,
                pressed: true,
                ..
            } = event
            else {
                return true;
            };
            next = match key {
                egui::Key::ArrowUp => {
                    consumed_vertical = true;
                    next.saturating_sub(1)
                }
                egui::Key::ArrowDown => {
                    consumed_vertical = true;
                    (next + 1).min(count - 1)
                }
                egui::Key::Home => 0,
                egui::Key::End => count - 1,
                _ => return true,
            };
            false
        });
        consumed_vertical && !competing_navigation
    });
    if cancel_default_vertical_move {
        // Egui may have already queued a focus move before this newly
        // focused row registered its lock, even when selection cannot advance.
        ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
    }
    (next != index).then_some(next)
}

fn show_object_list(
    ui: &mut egui::Ui,
    project: &mut Project,
    state: &mut ObjectListState,
    paths: &[String],
    document_generation: u64,
) -> Option<String> {
    ui.set_min_width(320.0);
    ui.add(
        egui::TextEdit::singleline(&mut state.query)
            .hint_text("オブジェクト名で検索")
            .desired_width(240.0),
    );
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("object_kind_filter")
            .selected_text(state.kind.map_or("すべての種類", DataType::label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.kind, None, "すべての種類");
                for kind in OBJECT_TYPES {
                    ui.selectable_value(&mut state.kind, Some(kind), kind.label());
                }
            });
        egui::ComboBox::from_id_salt("object_visibility_filter")
            .selected_text(state.visibility.label())
            .show_ui(ui, |ui| {
                for option in [
                    VisibilityFilter::All,
                    VisibilityFilter::Visible,
                    VisibilityFilter::Hidden,
                ] {
                    ui.selectable_value(&mut state.visibility, option, option.label());
                }
            });
        if ui.small_button("絞り込み解除").clicked() {
            state.clear_filters();
        }
    });
    ui.label("表示状態はオブジェクトと親レイヤーの実効設定です。");
    state.reconcile_selection(&project.cad_scene);
    let rows = filtered_rows(&project.cad_scene, state);
    let total = project.cad_scene.objects().len();
    ui.label(format!("{} / {} 件", rows.len(), total));
    let reveal = state.reveal_keyboard_row.take().filter(|(id, _)| {
        !ui.input(|input| input.pointer.any_pressed()) && rows.iter().any(|row| row.id == *id)
    });
    if total == 0 {
        ui.label("CAD オブジェクトがありません。");
    } else if rows.is_empty() {
        ui.label("条件に一致するオブジェクトがありません。");
    } else {
        let height = ui.spacing().interact_size.y;
        let stride = height + ui.spacing().item_spacing.y;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("filtered_cad_objects")
            .max_height(360.0);
        if let Some((_, offset)) = reveal {
            area = area.vertical_scroll_offset(offset);
        }
        let mut keyboard_row = None;
        let list = area.show_rows(ui, height, rows.len(), |ui, range| {
            let start = range.start;
            for (index, row) in rows[range].iter().enumerate() {
                let Some(object) = project.cad_scene.get(row.id) else {
                    continue;
                };
                let label = object_label(row, &object.metadata().name);
                ui.push_id(row.id.0, |ui| {
                    let response = ui
                        .add(
                            egui::Button::new(label.as_str())
                                .selected(state.selected == Some(row.id))
                                .wrap_mode(egui::TextWrapMode::Truncate),
                        )
                        .on_hover_text(label.as_str());
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            egui::Id::new(("test_cad_row_response", row.id.0)),
                            response.id,
                        )
                    });
                    let restoring = reveal.is_some_and(|(id, _)| id == row.id);
                    if restoring {
                        response.request_focus();
                    }
                    if response.clicked() {
                        state.selected = Some(row.id);
                    }
                    if response.has_focus() && (reveal.is_none() || restoring) {
                        ui.memory_mut(|memory| {
                            memory.set_focus_lock_filter(
                                response.id,
                                egui::EventFilter {
                                    vertical_arrows: true,
                                    ..Default::default()
                                },
                            );
                        });
                        keyboard_row = object_keyboard_row(ui, start + index, rows.len());
                    }
                });
            }
        });
        if let Some(index) = keyboard_row {
            let id = rows[index].id;
            let current = list.state.offset.y;
            let top = index as f32 * stride;
            let offset = if top < current {
                top
            } else {
                (top + height - list.inner_rect.height()).clamp(current, top)
            };
            state.selected = Some(id);
            state.reveal_keyboard_row = Some((id, offset));
            ui.ctx().request_repaint();
        }
    }
    let mut error = None;
    if let Some(id) = state.selected {
        ui.horizontal(|ui| {
            ui.label(format!("選択中: {}", id.0));
            if ui.small_button("選択解除").clicked() {
                state.selected = None;
            }
        });
        if state.selected.is_some() {
            if rows.iter().any(|row| row.id == id) {
                ui.push_id(id.0, |ui| {
                    ui.menu_button("選択中の属性を編集", |ui| {
                        if let Err(message) =
                            edit_object(ui, project, id, paths, document_generation)
                        {
                            error = Some(message);
                        }
                    });
                });
            } else {
                ui.label("選択中のオブジェクトは絞り込み対象外です。");
            }
        }
    }
    error
}

pub(super) fn show(
    ui: &mut egui::Ui,
    project: &mut Project,
    object_list: &mut ObjectListState,
    selection: &mut BTreeSet<ObjectId>,
    document_generation: u64,
) -> Option<String> {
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
            egui::ScrollArea::vertical().max_height(360.0).show_rows(
                ui,
                height,
                paths.len(),
                |ui, range| {
                    for path in &paths[range] {
                        ui.push_id(path, |ui| {
                            ui.menu_button(path, |ui| {
                                if let Err(message) =
                                    edit_layer(ui, project, path, document_generation)
                                {
                                    error = Some(message);
                                }
                            });
                        });
                    }
                },
            );
        });
        cad_selection_properties::show(ui, project, selection);
        ui.separator();
        ui.menu_button(
            format!("オブジェクト ({})", project.cad_scene.objects().len()),
            |ui| {
                if let Some(message) =
                    show_object_list(ui, project, object_list, &paths, document_generation)
                {
                    error = Some(message);
                }
            },
        );
    });
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::{CadMetadata, CadObjectPresentation, MAX_CAD_OBJECTS};
    use nodes::model::{Graph, Mesh, Value};
    use nodes::persistence;
    use std::sync::Arc;

    fn insert(project: &mut Project, name: &str, value: &Value, layer: &str) -> ObjectId {
        project
            .cad_insert(
                value,
                CadMetadata {
                    name: name.into(),
                    layer: layer.into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap()
    }

    fn ids(rows: &[ObjectRow]) -> Vec<ObjectId> {
        rows.iter().map(|row| row.id).collect()
    }

    fn mesh() -> Value {
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        }))
    }

    #[test]
    fn actual_layer_destination_draft_does_not_leak_into_another_opened_document() {
        use crate::app::{NodesApp, PendingAction};
        use std::path::PathBuf;
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-layer-draft-switch-{}-{stamp}",
            std::process::id(),
        )));
        std::fs::create_dir(&root.0).unwrap();
        let a_path = root.0.join("最初.morph");
        let b_path = root.0.join("次.morph");
        let mut a = Project::new("最初の作品", Graph::default());
        let mut b = Project::new("次の作品", Graph::default());
        insert(&mut a, "最初の部品", &mesh(), "共通階層");
        insert(&mut b, "別の部品", &Value::Point([12., 4., 2.]), "共通階層");
        persistence::save(&a_path, &a).unwrap();
        persistence::save(&b_path, &b).unwrap();
        let a_bytes = std::fs::read(&a_path).unwrap();
        let b_bytes = std::fs::read(&b_path).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(a_path.clone()), Some(root.0.join("unused.png")));
        assert_eq!(app.file_path.as_ref(), Some(&a_path));
        assert_eq!(app.project.cad_scene, a.cad_scene);
        // Mount the real ordinary CAD menu in a simple panel instead of
        // depending on the unrelated native toolbar's workspace/visibility.
        // Its document and selection still belong to the actual NodesApp.
        let draw = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1700., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(
                            show(
                                ui,
                                &mut app.project,
                                &mut app.cad_object_list,
                                &mut app.cad_object_selection,
                                app.document_generation,
                            )
                            .is_none()
                        );
                    });
                },
            )
        };
        let click = |app: &mut NodesApp, pos| {
            draw(app, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(
                    app,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            draw(app, vec![])
        };
        let open_layer = |app: &mut NodesApp| {
            let mut output = draw(app, vec![]);
            for label in ["CAD レイヤー・属性（作品保存）", "レイヤー (1)", "共通階層"]
            {
                let point = find_text(&output, label)
                    .unwrap_or_else(|| panic!("missing actual menu: {label}"));
                output = click(app, point);
            }
            assert!(
                find_text(&output, "階層を移動・名前変更").is_some(),
                "actual layer editor must be open"
            );
            output
        };
        let actual_field = || {
            ctx.data(|d| {
                d.get_temp::<(egui::Id, String)>(egui::Id::new("test_cad_layer_destination"))
            })
            .expect("actual displayed layer destination editor")
        };
        let open = open_layer(&mut app);
        let (first_field, initial) = actual_field();
        assert_eq!(initial, "共通階層");
        assert!(find_text(&open, "階層を移動・名前変更").is_some());
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            modifiers,
            repeat: false,
        };
        for _ in 0..28 {
            if ctx.memory(|m| m.focused()) == Some(first_field) {
                break;
            }
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![key(egui::Key::Tab, pressed, egui::Modifiers::NONE)],
                );
            }
        }
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(first_field),
            "Tab must reach the actual layer editor"
        );
        let typed = draw(
            &mut app,
            vec![
                key(egui::Key::A, true, egui::Modifiers::COMMAND),
                egui::Event::Text("持ち越してはいけない階層".into()),
            ],
        );
        assert_eq!(actual_field().1, "持ち越してはいけない階層");
        assert!(find_text(&typed, "持ち越してはいけない階層").is_some());
        assert_eq!(
            app.project.cad_scene, a.cad_scene,
            "draft must not mutate the first project"
        );

        let first_generation = app.document_generation;
        click(&mut app, egui::pos2(1610., 810.));
        let same_document = open_layer(&mut app);
        assert_eq!(app.document_generation, first_generation);
        assert_eq!(actual_field().1, "持ち越してはいけない階層");
        assert!(find_text(&same_document, "持ち越してはいけない階層").is_some());
        assert_eq!(
            app.project.cad_scene, a.cad_scene,
            "retained draft must remain unsaved"
        );
        click(&mut app, egui::pos2(1610., 810.));
        app.request(PendingAction::Open(b_path.clone()), &ctx);
        draw(&mut app, vec![]);
        assert_eq!(app.file_path.as_ref(), Some(&b_path));
        assert_ne!(app.document_generation, first_generation);
        assert_eq!(app.project.cad_scene, b.cad_scene);
        let second = open_layer(&mut app);
        let (_, destination) = actual_field();
        assert!(
            destination != "持ち越してはいけない階層",
            "a layer rename draft leaked into another opened document with the same layer path"
        );
        assert_eq!(destination, "共通階層");
        assert!(find_text(&second, "持ち越してはいけない階層").is_none());
        assert_eq!(app.project.cad_scene, b.cad_scene);
        assert_eq!(std::fs::read(&a_path).unwrap(), a_bytes);
        assert_eq!(std::fs::read(&b_path).unwrap(), b_bytes);
    }

    #[test]
    fn actual_cad_add_attribute_cannot_apply_another_documents_key_draft() {
        use crate::app::{NodesApp, PendingAction};
        use std::path::PathBuf;
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-attribute-key-switch-{}-{stamp}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let a_path = root.0.join("入力元.morph");
        let b_path = root.0.join("別の作品.morph");
        let mut a = Project::new("入力元", Graph::default());
        let mut b = Project::new("別の作品", Graph::default());
        let id_a = insert(&mut a, "原本部品", &mesh(), "既定");
        let id_b = insert(&mut b, "別部品", &Value::Point([12., 4., 2.]), "既定");
        assert_eq!(
            id_a, id_b,
            "numeric object IDs intentionally alias across files"
        );
        persistence::save(&a_path, &a).unwrap();
        persistence::save(&b_path, &b).unwrap();
        let a_bytes = std::fs::read(&a_path).unwrap();
        let b_bytes = std::fs::read(&b_path).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(a_path.clone()), Some(root.0.join("unused.png")));
        assert_eq!(app.file_path.as_ref(), Some(&a_path));
        let draw = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1700., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(
                            show(
                                ui,
                                &mut app.project,
                                &mut app.cad_object_list,
                                &mut app.cad_object_selection,
                                app.document_generation,
                            )
                            .is_none()
                        );
                    });
                },
            )
        };
        let click = |app: &mut NodesApp, pos| {
            draw(app, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(
                    app,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            draw(app, vec![])
        };
        let attribute_menu = |app: &mut NodesApp, id| {
            // Select the known real object so this witness concerns the
            // editable attribute controls, not virtual row navigation.
            app.cad_object_list.selected = Some(id);
            let mut output = draw(app, vec![]);
            for label in [
                "CAD レイヤー・属性（作品保存）",
                "オブジェクト (1)",
                "選択中の属性を編集",
                "オブジェクト属性",
            ] {
                let point = find_text(&output, label)
                    .unwrap_or_else(|| panic!("missing actual CAD attribute menu: {label}"));
                output = click(app, point);
            }
            assert!(
                find_text(&output, "属性を追加").is_some(),
                "actual nested attribute menu should open"
            );
            output
        };
        let key_field = || {
            ctx.data(|d| {
                d.get_temp::<(egui::Id, String)>(egui::Id::new("test_new_cad_attribute_key"))
            })
            .expect("actual attribute key input")
        };
        attribute_menu(&mut app, id_a);
        let (first, before) = key_field();
        assert!(before.is_empty());
        for _ in 0..32 {
            if ctx.memory(|m| m.focused()) == Some(first) {
                break;
            }
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: Some(egui::Key::Tab),
                        modifiers: egui::Modifiers::NONE,
                        pressed,
                        repeat: false,
                    }],
                );
            }
        }
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(first),
            "Tab must focus the actual new attribute key"
        );
        let draft = "入力元だけの属性";
        let typed = draw(&mut app, vec![egui::Event::Text(draft.into())]);
        assert_eq!(
            key_field().1,
            draft,
            "actual key input must receive the draft"
        );
        assert!(find_text(&typed, draft).is_some());
        assert_eq!(
            app.project.cad_scene, a.cad_scene,
            "typing A key must not add it"
        );

        let generation_a = app.document_generation;
        click(&mut app, egui::pos2(1610., 810.));
        let same_a = attribute_menu(&mut app, id_a);
        assert_eq!(app.document_generation, generation_a);
        assert_eq!(key_field().1, draft, "A may still finish its own draft");
        assert!(find_text(&same_a, draft).is_some());
        assert_eq!(
            app.project.cad_scene, a.cad_scene,
            "reopening A does not apply Add"
        );
        click(&mut app, egui::pos2(1610., 810.));
        app.request(PendingAction::Open(b_path.clone()), &ctx);
        draw(&mut app, vec![]);
        assert_eq!(app.file_path.as_ref(), Some(&b_path));
        assert_ne!(app.document_generation, generation_a);
        assert_eq!(app.project.cad_scene, b.cad_scene);
        let opened_b = attribute_menu(&mut app, id_b);
        let (_, b_draft) = key_field();
        let add = find_text(&opened_b, "属性を追加").expect("actual Add action in B");
        click(&mut app, add);
        assert_eq!(std::fs::read(&a_path).unwrap(), a_bytes);
        assert_eq!(std::fs::read(&b_path).unwrap(), b_bytes);
        assert!(
            !app.project
                .cad_scene
                .get(id_b)
                .unwrap()
                .metadata()
                .attributes
                .contains_key(draft),
            "Add wrote a CAD attribute key drafted only in the previously opened document"
        );
        assert!(
            b_draft.is_empty(),
            "the new document must not offer an old attribute draft"
        );
        assert_eq!(app.project.cad_scene, b.cad_scene);
    }

    #[test]
    fn cad_object_filter_combines_live_metadata_kind_and_effective_visibility() {
        let mut project = Project::new("一覧", Graph::default());
        let a = insert(&mut project, "部品 A", &Value::Point([0.; 3]), "A");
        let b = insert(&mut project, "部品 A", &mesh(), "B/Child");
        let c = insert(&mut project, "部品 A", &mesh(), "A");
        let d = insert(&mut project, "別名", &mesh(), "A");
        project
            .cad_set_layer_style(
                "B",
                CadLayerStyle {
                    visible: false,
                    ..Default::default()
                },
            )
            .unwrap();
        let metadata = project.cad_scene.get(c).unwrap().metadata().clone();
        project
            .cad_set_object_properties(
                c,
                metadata,
                CadObjectPresentation {
                    visible: false,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut state = ObjectListState {
            query: " 部品 a ".into(),
            kind: Some(DataType::Mesh),
            visibility: VisibilityFilter::Hidden,
            selected: Some(b),
            ..Default::default()
        };
        let before = project.clone();
        assert_eq!(ids(&filtered_rows(&project.cad_scene, &state)), vec![b, c]);
        state.visibility = VisibilityFilter::Visible;
        assert!(filtered_rows(&project.cad_scene, &state).is_empty());
        state.reconcile_selection(&project.cad_scene);
        assert_eq!(state.selected, Some(b));
        assert_eq!(project, before);

        let mut metadata = project.cad_scene.get(b).unwrap().metadata().clone();
        metadata.name = "改名".into();
        project.cad_set_metadata(b, metadata).unwrap();
        state.visibility = VisibilityFilter::Hidden;
        assert_eq!(ids(&filtered_rows(&project.cad_scene, &state)), vec![c]);
        state.query = "改名".into();
        assert_eq!(ids(&filtered_rows(&project.cad_scene, &state)), vec![b]);
        state.clear_filters();
        assert_eq!(
            ids(&filtered_rows(&project.cad_scene, &state)),
            vec![a, b, c, d]
        );
        assert_eq!(state.selected, Some(b));
        project.cad_remove(b).unwrap();
        state.reconcile_selection(&project.cad_scene);
        assert_eq!(state.selected, None);
    }

    fn list_frame(
        ctx: &egui::Context,
        project: &mut Project,
        state: &mut ObjectListState,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 520.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(show_object_list(ui, project, state, &[], 0).is_none());
                });
            },
        )
    }

    fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    #[test]
    fn cad_object_filter_display_fixture_preserves_selected_id() {
        let ctx = egui::Context::default();
        let mut project = Project::new("表示", Graph::default());
        let mut state = ObjectListState::default();
        let empty = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert!(find_text(&empty, "CAD オブジェクトがありません。").is_some());
        let id = insert(&mut project, "Panel-A", &Value::Point([0.; 3]), "A");
        let other = insert(&mut project, "Panel-A", &mesh(), "A");
        let before = project.clone();
        let label = format!("{}: Panel-A · 点 · 表示", id.0);
        let out = list_frame(&ctx, &mut project, &mut state, vec![]);
        let pos = find_text(&out, &label).expect("point row");
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![egui::Event::PointerMoved(pos), event(true)],
        );
        list_frame(&ctx, &mut project, &mut state, vec![event(false)]);
        assert_eq!(state.selected, Some(id));
        state.kind = Some(DataType::Mesh);
        let out = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert!(find_text(&out, "1 / 2 件").is_some());
        let other_label = format!("{}: Panel-A · メッシュ · 表示", other.0);
        assert!(find_text(&out, &other_label).is_some());
        assert!(find_text(&out, "選択中のオブジェクトは絞り込み対象外です。").is_some());
        state.query = "none".into();
        let out = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert!(find_text(&out, "条件に一致するオブジェクトがありません。").is_some());
        state.clear_filters();
        let out = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert!(find_text(&out, &label).is_some());
        assert_eq!(state.selected, Some(id));
        assert_eq!(project, before);
    }

    #[test]
    fn cad_object_list_keyboard_reaches_virtual_rows_without_editing_the_scene() {
        fn visible_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let center = t.visual_bounding_rect().center();
                        clip.contains(center).then_some(center)
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, clip, label)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, s.clip_rect, label))
        }

        let ctx = egui::Context::default();
        let mut project = Project::new("キーボード一覧", Graph::default());
        let ids: Vec<_> = (0..36)
            .map(|i| {
                insert(
                    &mut project,
                    &format!("部品{i:02}"),
                    &Value::Point([f64::from(i), 0., 0.]),
                    "A",
                )
            })
            .collect();
        let before = persistence::encode_normal_copy(&project).unwrap();
        let mut state = ObjectListState::default();
        let label = |i: usize| format!("{}: 部品{i:02} · 点 · 表示", ids[i].0);
        let mut frame = |events| list_frame(&ctx, &mut project, &mut state, events);
        let initial = frame(vec![]);
        assert!(visible_text(&initial, &label(35)).is_none());
        let pos = visible_text(&initial, &label(0)).expect("real visible first object row");
        frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        // A pointer click selects the row, but need not give it keyboard focus.
        // Reach the actual row through normal Tab traversal after the click.
        assert_eq!(state.selected, Some(ids[0]));
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::NONE,
            pressed,
            repeat: false,
        };
        let first_id = ctx
            .data(|data| {
                data.get_temp::<egui::Id>(egui::Id::new(("test_cad_row_response", ids[0].0)))
            })
            .expect("actual first row response was registered");
        for _ in 0..16 {
            if ctx.memory(|memory| memory.focused()) == Some(first_id) {
                break;
            }
            for pressed in [true, false] {
                list_frame(
                    &ctx,
                    &mut project,
                    &mut state,
                    vec![key(egui::Key::Tab, pressed)],
                );
            }
        }
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(first_id),
            "normal Tab traversal must focus the actual first row"
        );
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::End, true)],
        );
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::End, false)],
        );
        let end = list_frame(&ctx, &mut project, &mut state, vec![]);
        if state.selected == Some(ids[0]) && visible_text(&end, &label(35)).is_none() {
            assert_eq!(before, persistence::encode_normal_copy(&project).unwrap());
            panic!("focused CAD object list cannot reach its off-screen last object by keyboard");
        }
        assert_eq!(state.selected, Some(ids[35]));
        assert!(visible_text(&end, &label(35)).is_some());

        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::ArrowUp, true)],
        );
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::ArrowUp, false)],
        );
        let up = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert_eq!(state.selected, Some(ids[34]));
        assert!(visible_text(&up, &label(34)).is_some());

        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::Home, true)],
        );
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::Home, false)],
        );
        let home = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert_eq!(state.selected, Some(ids[0]));
        assert!(visible_text(&home, &label(0)).is_some());
        assert_eq!(before, persistence::encode_normal_copy(&project).unwrap());
    }

    #[test]
    fn cad_object_list_held_down_keeps_keyboard_focus_at_the_last_row() {
        fn key(key: egui::Key, pressed: bool, repeat: bool) -> egui::Event {
            egui::Event::Key {
                key,
                physical_key: Some(key),
                modifiers: egui::Modifiers::NONE,
                pressed,
                repeat,
            }
        }

        let ctx = egui::Context::default();
        let mut project = Project::new("連続キー・CAD一覧", Graph::default());
        let ids: Vec<_> = (0..36)
            .map(|i| {
                insert(
                    &mut project,
                    &format!("部品{i:02}"),
                    &Value::Point([f64::from(i), 0., 0.]),
                    "A",
                )
            })
            .collect();
        let original = persistence::encode_normal_copy(&project).unwrap();
        let mut state = ObjectListState::default();
        let focused = || ctx.memory(|memory| memory.focused());
        let row_id = |index: usize| {
            ctx.data(|data| {
                data.get_temp::<egui::Id>(egui::Id::new(("test_cad_row_response", ids[index].0)))
            })
            .unwrap_or_else(|| panic!("row {index} must have been rendered"))
        };
        list_frame(&ctx, &mut project, &mut state, vec![]);
        let first = row_id(0);
        for _ in 0..16 {
            if focused() == Some(first) {
                break;
            }
            for pressed in [true, false] {
                list_frame(
                    &ctx,
                    &mut project,
                    &mut state,
                    vec![key(egui::Key::Tab, pressed, false)],
                );
            }
        }
        assert_eq!(
            focused(),
            Some(first),
            "Tab must focus the actual first row"
        );

        for (key_code, index) in [(egui::Key::End, 35), (egui::Key::ArrowUp, 34)] {
            for pressed in [true, false] {
                list_frame(
                    &ctx,
                    &mut project,
                    &mut state,
                    vec![key(key_code, pressed, false)],
                );
            }
            list_frame(&ctx, &mut project, &mut state, vec![]);
            assert_eq!(state.selected, Some(ids[index]));
            assert_eq!(focused(), Some(row_id(index)), "fresh navigation setup");
        }

        // A single handheld Down press crosses from the penultimate row to
        // the last. The next raw batches are consecutive repeats, not fresh
        // presses; there is no empty or release frame between these calls.
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::ArrowDown, true, false)],
        );
        assert_eq!(state.selected, Some(ids[35]), "press must select last row");
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::ArrowDown, true, true)],
        );
        let last = row_id(35);
        assert_eq!(
            focused(),
            Some(last),
            "first repeat must complete focus transfer to the actual last row"
        );
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::ArrowDown, true, true)],
        );
        assert_eq!(state.selected, Some(ids[35]));
        assert_eq!(original, persistence::encode_normal_copy(&project).unwrap());
        let after_repeat = focused().expect("repeat must keep a real keyboard focus target");
        if after_repeat != last {
            assert!(
                ctx.read_response(after_repeat)
                    .is_some_and(|response| response.rect.is_positive()),
                "repeat moved to a live widget, not a vanished response"
            );
            panic!("held Down moved keyboard focus away from the last CAD object row");
        }

        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![key(egui::Key::ArrowDown, false, false)],
        );
        for pressed in [true, false] {
            list_frame(
                &ctx,
                &mut project,
                &mut state,
                vec![key(egui::Key::ArrowUp, pressed, false)],
            );
        }
        assert_eq!(state.selected, Some(ids[34]));
        assert_eq!(focused(), Some(row_id(34)));
        for pressed in [true, false] {
            list_frame(
                &ctx,
                &mut project,
                &mut state,
                vec![key(egui::Key::Tab, pressed, false)],
            );
        }
        assert!(
            focused().is_some_and(|id| id != row_id(34)),
            "ordinary Tab must retain egui focus traversal"
        );
        assert_eq!(original, persistence::encode_normal_copy(&project).unwrap());
    }

    #[test]
    fn cad_object_filter_max_scene_perf() {
        // Construct a capacity fixture from an actual inserted point and
        // validate once. Transactional insertion time is not filter time.
        let mut project = Project::new("性能", Graph::default());
        insert(&mut project, "fixture", &Value::Point([0.; 3]), "A");
        let mut scene = serde_json::to_value(&project.cad_scene).unwrap();
        let template = scene["objects"][0].clone();
        let objects: Vec<_> = (0..MAX_CAD_OBJECTS)
            .map(|i| {
                let mut object = template.clone();
                object["id"] = serde_json::json!(i);
                object["metadata"]["name"] = serde_json::json!(format!(
                    "{}-{i:04}",
                    if i % 2 == 0 { "panel" } else { "bolt" }
                ));
                object
            })
            .collect();
        scene["objects"] = serde_json::json!(objects);
        scene["next_id"] = serde_json::json!(MAX_CAD_OBJECTS);
        project.cad_scene = serde_json::from_value(scene).unwrap();
        project.validate().unwrap();
        let mut state = ObjectListState {
            query: "PANEL".into(),
            kind: Some(DataType::Point),
            visibility: VisibilityFilter::Visible,
            selected: None,
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let passes = 100;
        for _ in 0..passes {
            let rows = std::hint::black_box(filtered_rows(&project.cad_scene, &state));
            assert_eq!(rows.len(), MAX_CAD_OBJECTS / 2);
            assert!(rows.windows(2).all(|w| w[0].id < w[1].id));
        }
        let elapsed = start.elapsed();
        println!(
            "cad_object_filter objects={} passes={} total={elapsed:?} mean={:?}",
            MAX_CAD_OBJECTS,
            passes,
            elapsed / passes,
        );
        let ctx = egui::Context::default();
        let output = list_frame(&ctx, &mut project, &mut state, vec![]);
        let last = MAX_CAD_OBJECTS - 2;
        assert!(find_text(&output, "0: panel-0000 · 点 · 表示").is_some());
        assert!(find_text(&output, &format!("{last}: panel-{last:04} · 点 · 表示")).is_none());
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
                        let (visibility, lock) = edit_layer(ui, &mut project, "試験", 0).unwrap();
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
