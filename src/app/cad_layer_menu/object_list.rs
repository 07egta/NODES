//! Display-only filtering for the existing independent CAD object menu.
use super::{attributes, flags, line_type, rgba};
use eframe::egui;
use nodes::cad_scene::{CadScene, ObjectId};
use nodes::model::DataType;
use nodes::persistence::Project;

const KINDS: [DataType; 6] = [
    DataType::Point,
    DataType::Curve,
    DataType::Surface,
    DataType::Brep,
    DataType::Mesh,
    DataType::Cage,
];

/// Session-only list selection, not a graph or viewport selection. Reset when
/// a different document is loaded; never write this state into the Project.
#[derive(Default)]
pub(crate) struct ObjectList {
    query: String,
    kind: Option<DataType>,
    visible: Option<bool>,
    selected: Option<ObjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    id: ObjectId,
    kind: Option<DataType>,
    visible: bool,
}

impl ObjectList {
    fn clear_filters(&mut self) {
        self.query.clear();
        self.kind = None;
        self.visible = None;
    }

    fn reconcile_selection(&mut self, scene: &CadScene) {
        if self.selected.is_some_and(|id| scene.get(id).is_none()) {
            self.selected = None;
        }
    }

    /// Always read the live metadata (rename does not advance geometry revision).
    /// Filter before rendering and never deserialize geometry on the UI thread.
    fn rows(&self, scene: &CadScene) -> Vec<Row> {
        let needle = self.query.trim().to_lowercase();
        scene
            .objects()
            .iter()
            .filter_map(|object| {
                if !needle.is_empty() && !object.metadata().name.to_lowercase().contains(&needle) {
                    return None;
                }
                let kind = object.geometry_kind();
                if self.kind.is_some() && self.kind != kind {
                    return None;
                }
                let id = object.id();
                let visible = scene.cad_effective_presentation(id)?.visible;
                if self.visible.is_some_and(|wanted| wanted != visible) {
                    return None;
                }
                Some(Row { id, kind, visible })
            })
            .collect()
    }
}

fn kind_label(kind: Option<DataType>) -> &'static str {
    kind.map_or("不明", DataType::label)
}

fn visibility_label(visible: bool) -> &'static str {
    if visible { "表示" } else { "非表示" }
}

fn visibility_filter_label(visible: Option<bool>) -> &'static str {
    visible.map_or("すべて", visibility_label)
}

fn row_label(row: Row, name: &str) -> String {
    // The virtual list requires a fixed row height, even for pasted line breaks.
    let name = if name.is_empty() {
        "（名称なし）".to_owned()
    } else {
        name.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };
    format!(
        "#{} · {} · {} · {}",
        row.id.0,
        kind_label(row.kind),
        visibility_label(row.visible),
        name
    )
}

fn edit_object(
    ui: &mut egui::Ui,
    project: &mut Project,
    paths: &[String],
    id: ObjectId,
) -> Option<String> {
    let object = project.cad_scene.get(id)?;
    let mut metadata = object.metadata().clone();
    let mut local = object.presentation().clone();
    let before = (metadata.clone(), local.clone());
    ui.label("名前");
    ui.text_edit_singleline(&mut metadata.name);
    egui::ComboBox::from_id_salt("object_layer")
        .selected_text(&metadata.layer)
        .show_ui(ui, |ui| {
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show_rows(ui, height, paths.len(), |ui, range| {
                    for path in &paths[range] {
                        ui.selectable_value(&mut metadata.layer, path.clone(), path);
                    }
                });
        });
    let _ = flags(ui, &mut local.visible, &mut local.locked);
    ui.checkbox(&mut local.use_layer_color, "レイヤー色を使用");
    rgba(ui, &mut metadata.color);
    line_type(ui, &mut local.line_type);
    attributes(ui, &mut metadata.attributes);
    if let Some(effective) = project.cad_scene.cad_effective_presentation(id) {
        ui.label(format!(
            "実効: {} / {}",
            visibility_label(effective.visible),
            if effective.locked { "ロック" } else { "解除" }
        ));
    }
    if before != (metadata.clone(), local.clone()) {
        project.cad_set_object_properties(id, metadata, local).err()
    } else {
        None
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    project: &mut Project,
    paths: &[String],
    state: &mut ObjectList,
) -> Option<String> {
    state.reconcile_selection(&project.cad_scene);
    ui.set_min_width(280.0);
    ui.label("名前・種類・実効表示状態で絞り込み");
    let before = (state.query.clone(), state.kind, state.visible);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.query)
                .hint_text("オブジェクト名")
                .desired_width(165.0),
        );
        if ui.button("絞り込み解除").clicked() {
            state.clear_filters();
        }
    });
    ui.horizontal(|ui| {
        ui.label("種類");
        egui::ComboBox::from_id_salt("cad_object_kind")
            .selected_text(state.kind.map_or("すべて", DataType::label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.kind, None, "すべて");
                for kind in KINDS {
                    ui.selectable_value(&mut state.kind, Some(kind), kind.label());
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label("表示状態");
        egui::ComboBox::from_id_salt("cad_object_visible")
            .selected_text(visibility_filter_label(state.visible))
            .show_ui(ui, |ui| {
                for visible in [None, Some(true), Some(false)] {
                    ui.selectable_value(
                        &mut state.visible,
                        visible,
                        visibility_filter_label(visible),
                    );
                }
            });
    });
    let filter_changed = before != (state.query.clone(), state.kind, state.visible);
    let rows = state.rows(&project.cad_scene);
    let total = project.cad_scene.objects().len();
    ui.label(format!("{} / {} 件", rows.len(), total));
    if total == 0 {
        ui.label("CAD オブジェクトがありません。");
    } else if rows.is_empty() {
        ui.label("一致するオブジェクトがありません。");
    } else {
        let height = ui.spacing().interact_size.y;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("cad_object_filtered_rows")
            .max_height(300.0);
        if filter_changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_rows(ui, height, rows.len(), |ui, range| {
            for row in &rows[range] {
                let Some(object) = project.cad_scene.get(row.id) else {
                    continue;
                };
                let label = row_label(*row, &object.metadata().name);
                let response = ui
                    .push_id(row.id.0, |ui| {
                        ui.add(
                            egui::Button::new(&label)
                                .selected(state.selected == Some(row.id))
                                .truncate()
                                .min_size(egui::vec2(ui.available_width(), height)),
                        )
                    })
                    .inner
                    .on_hover_text(format!("{label}\n名前: {}", object.metadata().name));
                if response.clicked() {
                    state.selected = Some(row.id);
                }
            }
        });
    }

    let mut error = None;
    if let Some(id) = state.selected {
        let outside = !rows.iter().any(|row| row.id == id);
        ui.separator();
        ui.label(format!(
            "一覧の選択: #{}{}",
            id.0,
            if outside { "（絞り込み対象外）" } else { "" }
        ));
        if let Some(object) = project.cad_scene.get(id) {
            ui.label(&object.metadata().name);
        }
        // Keep editing the same ID even if an in-progress rename or visibility
        // edit excludes it from the current query. No implicit selection change.
        ui.push_id(id.0, |ui| {
            ui.menu_button("選択オブジェクトの属性編集", |ui| {
                error = edit_object(ui, project, paths, id);
            });
        });
        if ui.button("選択解除").clicked() {
            state.selected = None;
        }
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::{CadLayerStyle, CadMetadata, CadObjectPresentation, MAX_CAD_OBJECTS};
    use nodes::model::{Graph, Mesh, Value};
    use std::sync::Arc;
    use std::time::Instant;

    fn insert(project: &mut Project, name: &str, layer: &str, value: Value) -> ObjectId {
        project
            .cad_insert(
                &value,
                CadMetadata {
                    name: name.into(),
                    layer: layer.into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap()
    }

    fn mesh() -> Value {
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        }))
    }

    fn ids(rows: &[Row]) -> Vec<ObjectId> {
        rows.iter().map(|row| row.id).collect()
    }

    #[test]
    fn object_list_filters_follow_live_metadata_and_keep_selection() {
        let mut project = Project::new("fixture", Graph::default());
        let a = insert(&mut project, "部品 Alpha", "製品/子", Value::Point([0.; 3]));
        let b = insert(&mut project, "部品 ALPHA", "Default", mesh());
        let c = insert(&mut project, "", "Default", Value::Point([1.; 3]));
        project
            .cad_set_layer_style(
                "製品",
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

        let before = project.clone();
        let mut state = ObjectList {
            query: "  部品 alpha ".into(),
            selected: Some(a),
            ..Default::default()
        };
        assert_eq!(ids(&state.rows(&project.cad_scene)), [a, b]);
        state.kind = Some(DataType::Mesh);
        assert_eq!(ids(&state.rows(&project.cad_scene)), [b]);
        state.visible = Some(false);
        assert!(state.rows(&project.cad_scene).is_empty());
        state.reconcile_selection(&project.cad_scene);
        assert_eq!(state.selected, Some(a));
        assert_eq!(project, before);

        state.kind = Some(DataType::Point);
        assert_eq!(ids(&state.rows(&project.cad_scene)), [a]);
        let mut renamed = project.cad_scene.get(a).unwrap().metadata().clone();
        let revision = project.cad_scene.get(a).unwrap().revision();
        renamed.name = "改名済み".into();
        project.cad_set_metadata(a, renamed).unwrap();
        assert_eq!(project.cad_scene.get(a).unwrap().revision(), revision);
        assert!(state.rows(&project.cad_scene).is_empty());
        state.query = "改名".into();
        assert_eq!(ids(&state.rows(&project.cad_scene)), [a]);
        state.clear_filters();
        assert_eq!(state.selected, Some(a));
        assert_eq!(ids(&state.rows(&project.cad_scene)), [a, b, c]);
        state.visible = Some(false);
        assert_eq!(ids(&state.rows(&project.cad_scene)), [a, c]);
        state.visible = Some(true);
        assert_eq!(ids(&state.rows(&project.cad_scene)), [b]);
        project.cad_remove(a).unwrap();
        state.reconcile_selection(&project.cad_scene);
        assert_eq!(state.selected, None);
        assert!(state.rows(&CadScene::default()).is_empty());
    }

    #[test]
    fn object_list_kind_tags_match_real_values() {
        use nodes::curve_geometry::CurveGeometry;
        use nodes::kernel_bridge;
        use nodes::subd::Cage;
        use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};

        let curve = kernel_bridge::curve_value(
            CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 3.).unwrap(),
            &|| false,
        )
        .unwrap();
        let surface = Surface::from_exact_form(ExactSurface::Nurbs {
            nu: 2,
            nv: 2,
            pu: 1,
            pv: 1,
            ku: vec![0., 0., 1., 1.],
            kv: vec![0., 0., 1., 1.],
            points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., 1.]],
            weights: vec![1.; 4],
        })
        .unwrap();
        let values = [
            Value::Point([0.; 3]),
            Value::Curve(Arc::new(curve)),
            Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap())),
            Value::Brep(Arc::new(
                kernel_bridge::box_solid(2., 3., 4., &|| false).unwrap(),
            )),
            mesh(),
            Value::Cage(Arc::new(Cage::box_cage(3., 4., 5., &|| false).unwrap())),
        ];
        let mut project = Project::new("kinds", Graph::default());
        for value in values {
            let kind = value.kind();
            let id = insert(&mut project, kind.label(), "Default", value);
            let object = project.cad_scene.get(id).unwrap();
            assert_eq!(object.geometry_kind(), Some(kind));
            assert_eq!(object.local_value(&|| false).unwrap().kind(), kind);
        }
        for kind in KINDS {
            let state = ObjectList {
                kind: Some(kind),
                ..Default::default()
            };
            let rows = state.rows(&project.cad_scene);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].kind, Some(kind));
        }
    }

    #[test]
    fn object_list_max_size_filter_timings() {
        let mut project = Project::new("large", Graph::default());
        insert(&mut project, "template", "Default", Value::Point([0.; 3]));
        insert(&mut project, "template", "Default", mesh());

        // Build the bounded, ordered fixture from real encoded shapes in one
        // pass. Repeated transactional cad_insert would measure the codec,
        // not the list. This is fixture generation only, not product ID logic.
        let mut scene = serde_json::to_value(&project.cad_scene).unwrap();
        let templates = scene["objects"].as_array().unwrap().clone();
        let objects: Vec<_> = (0..MAX_CAD_OBJECTS)
            .map(|i| {
                let mut object = templates[i % 2].clone();
                object["id"] = serde_json::json!(i);
                object["metadata"]["name"] = serde_json::json!(format!("部品 Part-{i:04}"));
                object["presentation"] = serde_json::to_value(CadObjectPresentation {
                    visible: i % 4 != 0,
                    ..Default::default()
                })
                .unwrap();
                object
            })
            .collect();
        scene["objects"] = serde_json::json!(objects);
        scene["next_id"] = serde_json::json!(MAX_CAD_OBJECTS);
        project.cad_scene = serde_json::from_value(scene).unwrap();
        let encoded = nodes::persistence::encode_normal_copy(&project).unwrap();
        let project = nodes::persistence::decode_project(&encoded).unwrap();
        let mut state = ObjectList::default();
        assert_eq!(state.rows(&project.cad_scene).len(), MAX_CAD_OBJECTS);
        state.query = "PART-".into();
        state.kind = Some(DataType::Point);
        state.visible = Some(false);
        let expected = (0..MAX_CAD_OBJECTS).filter(|i| i % 4 == 0).count();
        let start = Instant::now();
        for _ in 0..200 {
            let rows = std::hint::black_box(state.rows(&project.cad_scene));
            assert_eq!(rows.len(), expected);
            assert!(rows.windows(2).all(|pair| pair[0].id < pair[1].id));
        }
        eprintln!(
            "CAD object filter: {} objects, 200 passes, {:.3} ms/pass",
            MAX_CAD_OBJECTS,
            start.elapsed().as_secs_f64() * 5.0
        );
        // Informational timings, not a flaky runner-dependent latency gate.
        state.query = "not-present".into();
        assert!(state.rows(&project.cad_scene).is_empty());
    }

    fn frame(
        ctx: &egui::Context,
        project: &mut Project,
        state: &mut ObjectList,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(680.0, 540.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(show(ui, project, &[], state).is_none());
                });
            },
        )
    }

    fn text_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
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
    fn object_list_display_fixture_retains_pointer_selection_after_empty_result() {
        let ctx = egui::Context::default();
        let mut project = Project::new("UI", Graph::default());
        let a = insert(&mut project, "Alpha", "Default", Value::Point([0.; 3]));
        let before = project.clone();
        let mut state = ObjectList::default();
        let label = row_label(state.rows(&project.cad_scene)[0], "Alpha");
        let output = frame(&ctx, &mut project, &mut state, vec![]);
        let pos = text_position(&output, &label).expect("object row is rendered");
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &ctx,
            &mut project,
            &mut state,
            vec![egui::Event::PointerMoved(pos), event(true)],
        );
        frame(&ctx, &mut project, &mut state, vec![event(false)]);
        assert_eq!(state.selected, Some(a));
        state.query = "missing".into();
        let output = frame(&ctx, &mut project, &mut state, vec![]);
        assert!(text_position(&output, "0 / 1 件").is_some());
        assert!(text_position(&output, "一致するオブジェクトがありません。").is_some());
        assert!(text_position(&output, &label).is_none());
        assert!(
            text_position(&output, &format!("一覧の選択: #{}（絞り込み対象外）", a.0)).is_some()
        );
        state.clear_filters();
        let output = frame(&ctx, &mut project, &mut state, vec![]);
        assert!(text_position(&output, &label).is_some());
        assert_eq!(state.selected, Some(a));
        assert_eq!(project, before);
    }
}
