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

/// Match the same width and kana variants as the palette while retaining
/// the former Unicode case-insensitive matching for object names.
fn object_search_key(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        crate::ui_polish::normalize(text).to_lowercase()
    }
}

/// Rebuild only lightweight rows, only when the object list is open.
/// The existing scene ID order is retained. No geometry decoding or cloning.
fn filtered_rows(scene: &CadScene, state: &ObjectListState) -> Vec<ObjectRow> {
    let query = object_search_key(state.query.trim());
    // Bound the work of each candidate comparison. Longer needles retain
    // the standard library substring search instead of a repeated scan.
    let ascii_query = (query.len() <= 8 && query.is_ascii()).then_some(query.as_bytes());
    scene
        .objects()
        .iter()
        .filter_map(|object| {
            if !query.is_empty() {
                let name = &object.metadata().name;
                // Ordinary ASCII names need no per-row allocation. The
                // Unicode path still supports fullwidth and kana aliases.
                let matches = if let Some(needle) = ascii_query.filter(|_| name.is_ascii()) {
                    name.as_bytes()
                        .windows(needle.len())
                        .any(|candidate| candidate.eq_ignore_ascii_case(needle))
                } else {
                    object_search_key(name).contains(&query)
                };
                if !matches {
                    return None;
                }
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
) -> Result<(), String> {
    let Some(object) = project.cad_scene.get(id) else {
        return Ok(());
    };
    let mut metadata = object.metadata().clone();
    let mut local = object.presentation().clone();
    let before = (metadata.clone(), local.clone());
    ui.label("名前");
    let name_id = ui.make_persistent_id(("cad-object-name", id.0));
    if let (_, Some(name)) =
        super::ime_input::singleline(ui, name_id, &metadata.name, |ui, text, id| {
            ui.add(egui::TextEdit::singleline(text).id(id))
        })
    {
        metadata.name = name;
    }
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
    attributes(ui, &mut metadata.attributes);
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

fn show_object_list(
    ui: &mut egui::Ui,
    project: &mut Project,
    state: &mut ObjectListState,
    paths: &[String],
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
    if total == 0 {
        ui.label("CAD オブジェクトがありません。");
    } else if rows.is_empty() {
        ui.label("条件に一致するオブジェクトがありません。");
    } else {
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("filtered_cad_objects")
            .max_height(360.0)
            .show_rows(ui, height, rows.len(), |ui, range| {
                for row in &rows[range] {
                    let Some(object) = project.cad_scene.get(row.id) else {
                        continue;
                    };
                    let label = object_label(row, &object.metadata().name);
                    ui.push_id(row.id.0, |ui| {
                        if ui
                            .add(
                                egui::Button::new(label.as_str())
                                    .selected(state.selected == Some(row.id))
                                    .wrap_mode(egui::TextWrapMode::Truncate),
                            )
                            .on_hover_text(label.as_str())
                            .clicked()
                        {
                            state.selected = Some(row.id);
                        }
                    });
                }
            });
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
                    let draw = |ui: &mut egui::Ui| {
                        if let Err(message) = edit_object(ui, project, id, paths) {
                            error = Some(message);
                        }
                    };
                    let config = egui::containers::menu::MenuConfig::new()
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                    if egui::containers::menu::is_in_menu(ui) {
                        let _ = egui::containers::menu::SubMenuButton::new("選択中の属性を編集")
                            .config(config)
                            .ui(ui, draw);
                    } else {
                        let _ = egui::containers::menu::MenuButton::new("選択中の属性を編集")
                            .config(config)
                            .ui(ui, draw);
                    }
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
                                if let Err(message) = edit_layer(ui, project, path) {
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
                if let Some(message) = show_object_list(ui, project, object_list, &paths) {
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

    #[test]
    fn cad_object_name_only_publishes_committed_ime_text() {
        use egui::{Event, ImeEvent, Key, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        let mut project = Project::new("属性", Graph::default());
        let id = insert(&mut project, "部品", &Value::Point([0.; 3]), "Default");
        let object = project.cad_scene.get(id).unwrap();
        let mut metadata = object.metadata().clone();
        let mut presentation = object.presentation().clone();
        metadata.color = [21, 43, 65, 255];
        metadata.attributes.insert("製造".into(), "未検査".into());
        presentation.visible = false;
        project
            .cad_set_object_properties(id, metadata.clone(), presentation.clone())
            .unwrap();
        let original = project.clone();
        let frame = |project: &mut Project, events: Vec<Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 520.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| edit_object(ui, project, id, &[]).unwrap());
                },
            )
        };
        let _ = frame(&mut project, vec![]);
        let output = frame(&mut project, vec![]);
        let pos = find_text(&output, "部品").expect("actual CAD name editor painted");
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut project, vec![Event::PointerMoved(pos), click(true)]);
        frame(&mut project, vec![click(false)]);
        assert!(ctx.wants_keyboard_input());
        let end = |pressed| Event::Key {
            key: Key::End,
            physical_key: Some(Key::End),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for commit in [false, true] {
            frame(&mut project, vec![end(true)]);
            frame(&mut project, vec![end(false)]);
            let out = frame(
                &mut project,
                vec![
                    Event::Ime(ImeEvent::Enabled),
                    Event::Ime(ImeEvent::Preedit("みかくてい".into())),
                ],
            );
            assert!(
                find_text(&out, "部品みかくてい").is_some(),
                "preedit must paint before model assertion"
            );
            assert_eq!(
                project, original,
                "uncommitted preedit leaked into saved CAD metadata"
            );
            if commit {
                frame(
                    &mut project,
                    vec![
                        Event::Ime(ImeEvent::Commit("確定".into())),
                        Event::Ime(ImeEvent::Disabled),
                    ],
                );
            } else {
                frame(&mut project, vec![Event::Ime(ImeEvent::Disabled)]);
                assert_eq!(project, original);
            }
        }
        metadata.name = "部品確定".into();
        let object = project.cad_scene.get(id).unwrap();
        assert_eq!(object.metadata(), &metadata);
        assert_eq!(object.presentation(), &presentation);
        let committed = project.clone();
        frame(&mut project, vec![]);
        assert_eq!(
            project, committed,
            "idle frame must not append the conversion again"
        );
    }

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
                    assert!(show_object_list(ui, project, state, &[]).is_none());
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
    fn cad_nested_attributes_menu_stays_open_when_focusing_name() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        let mut project = Project::new("属性", Graph::default());
        let id = insert(
            &mut project,
            "部品ネスト",
            &Value::Point([0.; 3]),
            "Default",
        );
        let before = project.clone();
        let mut state = ObjectListState {
            selected: Some(id),
            ..Default::default()
        };
        let time = std::cell::Cell::new(0.0);
        let frame = |project: &mut Project, state: &mut ObjectListState, events| {
            time.set(time.get() + 0.2);
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 900.),
                    )),
                    focused: true,
                    time: Some(time.get()),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.menu_button("属性メニュー試験", |ui| {
                            assert!(
                                show_object_list(ui, project, state, &["Default".into()]).is_none()
                            );
                        });
                    });
                },
            )
        };
        for label in ["属性メニュー試験", "選択中の属性を編集", "部品ネスト"]
        {
            let _ = frame(&mut project, &mut state, vec![]);
            let frame_out = frame(&mut project, &mut state, vec![]);
            let pos = find_text(&frame_out, label)
                .unwrap_or_else(|| panic!("visible menu control {label}"));
            for pressed in [true, false] {
                let _ = frame(
                    &mut project,
                    &mut state,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        }
        let output = frame(&mut project, &mut state, vec![]);
        assert!(ctx.wants_keyboard_input());
        assert!(
            find_text(&output, "部品ネスト").is_some(),
            "name editor remains visible after focus click"
        );
        assert_eq!(
            project, before,
            "opening and focusing the menu must not change object metadata"
        );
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
    fn cad_object_search_matches_width_and_kana_through_paste() {
        let ctx = egui::Context::default();
        let mut project = Project::new("日本語の検索", Graph::default());
        let wanted = insert(&mut project, "Ａ面　パネル", &mesh(), "A");
        let same_but_hidden = insert(&mut project, "Ａ面　パネル", &mesh(), "非表示/子");
        let same_but_point = insert(&mut project, "Ａ面　パネル", &Value::Point([0.; 3]), "A");
        let wrong = insert(&mut project, "Ｂ面　パネル", &mesh(), "A");
        project
            .cad_set_layer_style(
                "非表示",
                CadLayerStyle {
                    visible: false,
                    ..Default::default()
                },
            )
            .unwrap();
        let before = project.clone();
        let mut state = ObjectListState {
            query: String::new(),
            kind: Some(DataType::Mesh),
            visibility: VisibilityFilter::Visible,
            selected: None,
        };
        let first = list_frame(&ctx, &mut project, &mut state, vec![]);
        assert!(find_text(&first, "2 / 4 件").is_some());
        let pos = find_text(&first, "オブジェクト名で検索").expect("visible search field");
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![egui::Event::PointerMoved(pos), click(true)],
        );
        list_frame(&ctx, &mut project, &mut state, vec![click(false)]);
        let after = list_frame(
            &ctx,
            &mut project,
            &mut state,
            vec![egui::Event::Paste("a面 ぱねる".into())],
        );
        assert_eq!(
            state.query, "a面 ぱねる",
            "paste did not reach the actual search field"
        );
        assert!(
            find_text(&after, "1 / 4 件").is_some(),
            "the Japanese spelling variant did not find the named visible mesh"
        );
        assert!(
            find_text(
                &after,
                &format!("{}: Ａ面　パネル · メッシュ · 表示", wanted.0)
            )
            .is_some()
        );
        assert!(
            find_text(
                &after,
                &format!("{}: Ａ面　パネル · メッシュ · 非表示", same_but_hidden.0)
            )
            .is_none()
        );
        assert!(
            find_text(
                &after,
                &format!("{}: Ａ面　パネル · 点 · 表示", same_but_point.0)
            )
            .is_none()
        );
        assert!(
            find_text(
                &after,
                &format!("{}: Ｂ面　パネル · メッシュ · 表示", wrong.0)
            )
            .is_none()
        );
        assert_eq!(project, before);
    }

    #[test]
    fn cad_object_search_keeps_short_long_and_unicode_substring_rules() {
        let mut project = Project::new("検索内容を保持", Graph::default());
        let repeated = insert(
            &mut project,
            "AAaAAaAAaAAaAAaAAaAAaAAaAAaAAaAAaAAaAAaB-END",
            &mesh(),
            "A",
        );
        let unicode = insert(&mut project, "Étage Ａ面　パネル", &mesh(), "A");
        let unrelated = insert(&mut project, "Coda", &mesh(), "A");
        let before = project.clone();
        let mut state = ObjectListState::default();
        for (query, expected) in [
            ("aaab-end", vec![repeated]),
            ("aaaab-end", vec![repeated]),
            ("aaaaaaaaaaaaaaaaab-end", vec![repeated]),
            ("aaaaaaaaaaaaaaaaaz-end", vec![]),
            ("ÉTAGE a面 ぱねる", vec![unicode]),
            ("　　", vec![repeated, unicode, unrelated]),
        ] {
            state.query = query.into();
            assert_eq!(
                ids(&filtered_rows(&project.cad_scene, &state)),
                expected,
                "{query:?}"
            );
        }
        assert_eq!(project, before);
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
