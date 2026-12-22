//! Work-plane UI and the existing Point node command boundary.
use super::*;
use nodes::kernel_bridge::BrepValue;
use nodes::model::Value;
use nodes::surface_kernel::Surface;
use nodes::work_plane::{CoordinateInput, MAX_NAME_BYTES, Point, WorkPlane, WorkPlanes, parse_xyz};

#[cfg(test)]
#[path = "work_plane_point_key_tests.rs"]
mod point_key_tests;

// Matches the existing viewport's supported coordinate magnitude. The core
// conversion API is not restricted to previewable positions.
const PREVIEW_LIMIT: f64 = 1e14;

pub(super) struct Panel {
    planes: WorkPlanes,
    definition: [String; 3],
    directions: bool,
    uv: [f64; 2],
    face_index: usize,
    name: String,
    selected_name: String,
    input: String,
    reference: Option<Point>,
    message: String,
    pending: Option<Point>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            planes: WorkPlanes::default(),
            definition: ["0,0,0".into(), "1,0,0".into(), "0,1,0".into()],
            directions: false,
            uv: [0.5, 0.5],
            face_index: 0,
            name: String::new(),
            selected_name: String::new(),
            input: "0,0,0".into(),
            reference: None,
            message: String::new(),
            pending: None,
        }
    }
}

fn xyz(p: Point) -> String {
    format!("{},{},{}", p[0], p[1], p[2])
}

fn previewable(point: Point) -> bool {
    point
        .into_iter()
        .all(|v| v.is_finite() && v.abs() <= PREVIEW_LIMIT)
}

fn insert_point(graph: &mut Graph, at: [f32; 2], point: Point) -> Result<NodeId, String> {
    if !previewable(point) {
        return Err("点が3Dプレビューの座標範囲（±1e14 mm）外です。".into());
    }
    let id = graph.add(NodeKind::Point, at)?;
    // Graph::add appends the new, unconnected node with its existing XYZ keys.
    let node = graph.node_mut(id).ok_or("追加した点が見つかりません。")?;
    for (key, value) in ["x", "y", "z"].into_iter().zip(point) {
        node.params.insert(key.into(), value);
    }
    Ok(id)
}

fn single_value(tree: &Tree) -> Option<&Value> {
    let mut items = tree.branches.values().flatten();
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

impl Panel {
    pub(super) fn clear_pending(&mut self) {
        self.pending = None;
    }

    fn accept_plane(&mut self, result: Result<WorkPlane, String>) {
        match result {
            Ok(plane) => {
                self.planes.set(plane);
                self.message = "作業平面を更新しました。".into();
            }
            Err(error) => self.message = error,
        }
    }

    fn define(&self) -> Result<WorkPlane, String> {
        let [a, b, c] = &self.definition;
        let (a, b, c) = (parse_xyz(a)?, parse_xyz(b)?, parse_xyz(c)?);
        if self.directions {
            WorkPlane::from_axes(a, b, c)
        } else {
            WorkPlane::from_three_points(a, b, c)
        }
    }

    fn resolve(&self) -> Result<Point, String> {
        self.planes
            .active()
            .resolve(CoordinateInput::parse(&self.input)?, self.reference)
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        surface: Option<&Surface>,
        brep: Option<&BrepValue>,
        point: Option<Point>,
        can_create: bool,
    ) {
        ui.label("座標系（mm）・変更は形状に影響しません");
        ui.horizontal_wrapped(|ui| {
            for (name, label) in [("XY", "XY 上面"), ("XZ", "XZ 正面"), ("YZ", "YZ 右面")] {
                if ui.small_button(label).clicked()
                    && let Some(plane) = WorkPlane::world(name)
                {
                    self.accept_plane(Ok(plane));
                }
            }
        });
        let frame = self.planes.active().plane();
        ui.label(format!(
            "原点 W: {}",
            xyz([frame.origin.x, frame.origin.y, frame.origin.z])
        ));
        ui.label(format!("X: {}", xyz([frame.x.x, frame.x.y, frame.x.z])));
        ui.label(format!("Y: {}", xyz([frame.y.x, frame.y.y, frame.y.z])));
        egui::CollapsingHeader::new("任意作業平面").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.directions, false, "3点");
                ui.selectable_value(&mut self.directions, true, "原点＋方向");
            });
            let labels = if self.directions {
                ["原点 W", "X方向 W", "Y方向 W"]
            } else {
                ["原点 W", "X上の点 W", "Y側の点 W"]
            };
            for (i, label) in labels.into_iter().enumerate() {
                ui.label(label);
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.definition[i]).char_limit(256));
                    if (!self.directions || i == 0)
                        && ui
                            .add_enabled(point.is_some(), egui::Button::new("選択点"))
                            .clicked()
                        && let Some(p) = point
                    {
                        self.definition[i] = xyz(p);
                    }
                });
            }
            if ui.button("平面を設定").clicked() {
                let result = self.define();
                self.accept_plane(result);
            }
            ui.separator();
            ui.label("選択した数学曲面の接平面（正規化UV）");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.uv[0])
                        .range(0.0..=1.0)
                        .speed(0.01)
                        .prefix("U "),
                );
                ui.add(
                    egui::DragValue::new(&mut self.uv[1])
                        .range(0.0..=1.0)
                        .speed(0.01)
                        .prefix("V "),
                );
            });
            if ui
                .add_enabled(surface.is_some(), egui::Button::new("曲面に合わせる"))
                .clicked()
                && let Some(surface) = surface
            {
                self.accept_plane(WorkPlane::from_surface(surface, self.uv[0], self.uv[1]));
            }
            if surface.is_none() {
                ui.label("最新評価の数学曲面1個を選択してください。");
            }
            ui.separator();
            ui.label("選択した厳密B-repの平面（現在の面番号、0始まり）");
            if let Some(body) = brep {
                ui.label(format!("面数: {}", body.face_count()));
                ui.add(
                    egui::DragValue::new(&mut self.face_index)
                        .range(0..=body.face_count().saturating_sub(1)),
                );
                if ui.button("指定面に合わせる").clicked() {
                    self.accept_plane(WorkPlane::from_brep_planar_face(
                        body.body(),
                        self.face_index,
                    ));
                }
            } else {
                ui.label("最新評価の厳密B-rep1個を選択してください。");
            }
        });

        egui::CollapsingHeader::new("名前付き作業平面（編集中のみ）").show(ui, |ui| {
            let _name_editor = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .char_limit(MAX_NAME_BYTES * 2)
                    .hint_text("名前"),
            );
            let trimmed = self.name.trim();
            let validation = WorkPlanes::validate_name(trimmed);
            ui.label(format!(
                "名前: {}/{MAX_NAME_BYTES} バイト（前後の空白を除く）",
                trimmed.len()
            ));
            if !trimmed.is_empty()
                && let Err(error) = validation
            {
                ui.label(error);
            }
            let register = ui.add_enabled(
                validation.is_ok(),
                egui::Button::new("現在の平面を登録").small(),
            );
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("test-work-plane-name-controls"),
                    (_name_editor.rect, register.rect, register.enabled()),
                );
            });
            if register.clicked() {
                self.message = match self.planes.save(&self.name) {
                    Ok(()) => {
                        self.selected_name = self.name.trim().to_owned();
                        "登録しました。".into()
                    }
                    Err(error) => error,
                };
            }
            egui::ComboBox::from_id_salt("named_work_plane")
                .selected_text(if self.selected_name.is_empty() {
                    "登録済み平面"
                } else {
                    &self.selected_name
                })
                .show_ui(ui, |ui| {
                    for name in self.planes.names() {
                        ui.selectable_value(&mut self.selected_name, name.to_owned(), name);
                    }
                });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.selected_name.is_empty(),
                        egui::Button::new("呼び出す"),
                    )
                    .clicked()
                {
                    self.message = match self.planes.recall(&self.selected_name) {
                        Ok(()) => "作業平面を呼び出しました。".into(),
                        Err(error) => error,
                    };
                }
                if ui
                    .add_enabled(
                        !self.selected_name.is_empty(),
                        egui::Button::new("登録解除"),
                    )
                    .clicked()
                    && self.planes.remove(&self.selected_name)
                {
                    self.selected_name.clear();
                    self.message = "登録を解除しました。現在の平面は維持します。".into();
                }
            });
        });

        ui.separator();
        ui.label("座標: X,Y[,Z] / w世界 / rまたは@相対 / rw世界相対");
        ui.add(egui::TextEdit::singleline(&mut self.input).char_limit(256));
        ui.label(match self.reference {
            Some(p) => format!("相対基準 W: {}", xyz(p)),
            None => "相対基準: 未設定".into(),
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(point.is_some(), egui::Button::new("選択点を基準"))
                .clicked()
            {
                self.reference = point;
            }
            if ui.small_button("基準解除").clicked() {
                self.reference = None;
            }
        });
        match self.resolve() {
            Ok(world) => {
                ui.label(format!("世界 W: {}", xyz(world)));
                match self.planes.active().world_to_local(world) {
                    Ok(local) => {
                        ui.label(format!("ローカル: {}", xyz(local)));
                    }
                    Err(error) => {
                        ui.label(error);
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("世界座標をコピー").clicked() {
                        ui.ctx().copy_text(xyz(world));
                    }
                    if ui.small_button("この座標を基準に").clicked() {
                        self.reference = Some(world);
                    }
                });
                let create = ui.add_enabled(
                    can_create && previewable(world),
                    egui::Button::new("点ノードを作成"),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("test-work-plane-create-point"), create.id)
                });
                // Holding a key should not repeatedly create nodes or move
                // the anchor for the next relative point.
                if create.clicked()
                    && (create.clicked_by(egui::PointerButton::Primary)
                        || !ui.input(|input| {
                            let mut repeated = false;
                            let mut fresh = false;
                            for event in &input.events {
                                if let egui::Event::Key {
                                    key: egui::Key::Enter | egui::Key::Space,
                                    pressed: true,
                                    repeat,
                                    ..
                                } = event
                                {
                                    repeated |= *repeat;
                                    fresh |= !*repeat;
                                }
                            }
                            repeated && !fresh
                        }))
                {
                    self.pending = Some(world);
                }
                if !previewable(world) {
                    ui.label("この座標は変換専用です（3D表示範囲外）。");
                }
            }
            Err(error) => {
                ui.label(error);
            }
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
}

impl NodesApp {
    pub(super) fn work_plane_panel(&mut self, ui: &mut egui::Ui) {
        // A stale evaluator result is never a valid plane/anchor source.
        let single = if self.canvas.selected.len() == 1
            && !self.stale()
            && same_calculation(&self.edits.previous.graph, &self.project.graph)
        {
            self.canvas.selected.iter().next().and_then(|id| {
                self.project.graph.node(*id)?;
                self.evaluation
                    .as_ref()?
                    .outputs
                    .get(id)?
                    .as_ref()
                    .ok()
                    .and_then(single_value)
            })
        } else {
            None
        };
        let surface = match single {
            Some(Value::Surface(s)) => Some(s.geometry()),
            _ => None,
        };
        let brep = match single {
            Some(Value::Brep(b)) => Some(b.as_ref()),
            _ => None,
        };
        let point = match single {
            Some(Value::Point(p)) if previewable(*p) => Some(*p),
            _ => None,
        };
        let can_create = self.coordinate_popup_allowed()
            && !self.command_palette.open
            && self.canvas.connecting.is_none()
            && self.wire_source.is_none();
        self.work_plane.show(ui, surface, brep, point, can_create);
    }

    pub(super) fn finish_work_plane_point(&mut self, ctx: &egui::Context, allowed: bool) {
        let Some(point) = self.work_plane.pending.take() else {
            return;
        };
        // Follow the existing coordinate-intent boundary, after document
        // replacement, native close, modal dialogs and canvas edits.
        if !allowed
            || self.command_palette.open
            || self.replaced_document_this_frame
            || self.canvas.connecting.is_some()
            || self.wire_source.is_some()
            || document_changed(&self.edits.previous, &self.project)
            || !ctx.input(|i| i.raw.focused && !i.pointer.any_down())
        {
            self.work_plane.message = "点の作成を取り消しました。".into();
            return;
        }
        let at = self.canvas.center_for_add(&self.project);
        match insert_point(&mut self.project.graph, at, point) {
            Ok(id) => {
                self.canvas.select_only(id);
                self.work_plane.reference = Some(point);
                self.work_plane.message = "世界座標で点ノードを作成しました。".into();
            }
            Err(error) => self.work_plane.message = error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::engine::Evaluator;

    #[test]
    fn rotated_input_creates_real_unconnected_world_point() {
        let mut panel = Panel {
            definition: ["10,20,30".into(), "10,21,30".into(), "10,20,31".into()],
            ..Panel::default()
        };
        let result = panel.define();
        panel.accept_plane(result);
        panel.input = "2,3,4".into();
        let mut graph = Graph::default();
        let id = insert_point(&mut graph, [0., 0.], panel.resolve().unwrap()).unwrap();
        assert!(graph.node(id).unwrap().inputs.is_empty());
        graph.validate().unwrap();
        let evaluated = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            single_value(evaluated.outputs[&id].as_ref().unwrap()),
            Some(&Value::Point([14., 22., 33.]))
        );
    }

    #[test]
    fn actual_name_panel_marks_the_utf8_limit_before_registration() {
        fn find(shape: &egui::epaint::Shape, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(value) if value.galley.text() == text => {
                    Some(value.pos + value.galley.rect.center().to_vec2())
                }
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| find(shape, text))
                }
                _ => None,
            }
        }
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.);
        let mut panel = Panel::default();
        let run = |panel: &mut Panel, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 580.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| panel.show(ui, None, None, None, false));
                },
            )
        };
        let click = |panel: &mut Panel, point| {
            let event = |pressed| egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run(panel, vec![egui::Event::PointerMoved(point), event(true)]);
            let _ = run(panel, vec![event(false)]);
        };
        let read = || {
            ctx.data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect, bool)>(egui::Id::new(
                    "test-work-plane-name-controls",
                ))
            })
            .expect("actual open panel")
        };
        let ready = run(&mut panel, vec![]);
        let header = ready
            .shapes
            .iter()
            .find_map(|clip| {
                find(&clip.shape, "名前付き作業平面（編集中のみ）")
                    .filter(|point| clip.clip_rect.contains(*point))
            })
            .unwrap();
        click(&mut panel, header);
        let _ = run(&mut panel, vec![]);
        click(&mut panel, read().0.center());
        let over = "桜".repeat(43);
        let over_frame = run(&mut panel, vec![egui::Event::Paste(over.clone())]);
        assert_eq!(panel.name, over);
        let (edit, register, enabled) = read();
        assert!(!enabled, "129-byte Japanese name looked registerable");
        assert!(
            over_frame.shapes.iter().any(|shape| find(
                &shape.shape,
                "名前: 129/128 バイト（前後の空白を除く）"
            )
            .is_some()),
            "visible count must use committed UTF-8 bytes"
        );
        click(&mut panel, register.center());
        assert!(panel.planes.names().next().is_none());
        assert!(panel.message.is_empty(), "disabled button submitted");
        assert_eq!(panel.name, over);

        click(&mut panel, edit.center());
        let wanted = format!("{}ab", "桜".repeat(42));
        let padded = format!("　{wanted}　");
        assert_eq!(wanted.len(), 128);
        let modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let _ = run(
            &mut panel,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
                egui::Event::Paste(padded.clone()),
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: false,
                    repeat: false,
                    modifiers,
                },
            ],
        );
        assert_eq!(panel.name, padded);
        assert!(read().2, "exactly 128 trimmed UTF-8 bytes must register");
        let at_limit = run(&mut panel, vec![]);
        assert!(
            at_limit.shapes.iter().any(|shape| find(
                &shape.shape,
                "名前: 128/128 バイト（前後の空白を除く）"
            )
            .is_some())
        );
        click(&mut panel, read().1.center());
        assert_eq!(panel.planes.names().collect::<Vec<_>>(), [wanted.as_str()]);
        assert_eq!(panel.selected_name, wanted);
        // A full ASCII name plus surrounding spaces would exceed a raw
        // 128-character widget cap, but must survive trimmed validation.
        click(&mut panel, read().0.center());
        let ascii = "a".repeat(128);
        let padded = format!(" {ascii} ");
        let _ = run(
            &mut panel,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
                egui::Event::Paste(padded.clone()),
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: false,
                    repeat: false,
                    modifiers,
                },
            ],
        );
        assert_eq!(panel.name, padded);
        assert!(read().2);
        click(&mut panel, read().1.center());
        assert_eq!(panel.selected_name, ascii);
    }

    #[test]
    fn failed_definition_and_failed_point_leave_state_unchanged() {
        let mut panel = Panel::default();
        let before = panel.planes.active();
        panel.definition[1] = "0,0,0".into();
        let result = panel.define();
        panel.accept_plane(result);
        assert_eq!(panel.planes.active(), before);
        let mut graph = Graph::default();
        let before = graph.clone();
        assert!(insert_point(&mut graph, [0., 0.], [f64::NAN, 0., 0.]).is_err());
        assert!(insert_point(&mut graph, [0., 0.], [1e15, 0., 0.]).is_err());
        assert_eq!(graph, before);
        graph.next_id = NodeId::MAX;
        let before = graph.clone();
        assert!(insert_point(&mut graph, [0., 0.], [0.; 3]).is_err());
        assert_eq!(graph, before);
    }

    #[test]
    fn ambiguous_output_is_not_a_surface_or_point_source() {
        let mut tree = Tree::single(Value::Point([1., 2., 3.]));
        assert_eq!(single_value(&tree), Some(&Value::Point([1., 2., 3.])));
        tree.branches
            .insert(vec![1], vec![Value::Point([4., 5., 6.])]);
        assert!(single_value(&tree).is_none());
    }
}
