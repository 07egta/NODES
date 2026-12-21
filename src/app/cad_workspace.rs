//! Presentation-only CAD workspace. No scene, command or geometry ownership.
use super::*;

const AUX_VIEWS: [(&str, &str); 3] = [("上面", "top"), ("正面", "front"), ("側面", "right")];

pub(super) struct CadWorkspace {
    pub(super) quad: bool,
    show_layers: bool,
    compact_dock: bool,
    auxiliary: [Viewport; 3],
}

impl Default for CadWorkspace {
    fn default() -> Self {
        Self {
            quad: false,
            show_layers: true,
            compact_dock: false,
            auxiliary: auxiliary_views(),
        }
    }
}

fn cad_preset_button(
    ui: &mut egui::Ui,
    viewport: &mut Viewport,
    label: &str,
    view: &str,
    orthographic: bool,
) -> egui::Response {
    let response = ui.small_button(label);
    if response.clicked() {
        viewport.set_view_and_projection(view, orthographic);
    }
    response
}

fn auxiliary_views() -> [Viewport; 3] {
    std::array::from_fn(|index| {
        let mut viewport = Viewport::default();
        viewport.set_view(AUX_VIEWS[index].1);
        viewport
    })
}

impl CadWorkspace {
    pub(super) fn reset_views(&mut self) {
        self.auxiliary = auxiliary_views();
    }

    pub(super) fn fit(&mut self, items: &[PreviewItem]) {
        for viewport in &mut self.auxiliary {
            viewport.fit(items);
        }
    }
}

/// Four non-overlapping cells. A tiny window temporarily falls back to one
/// viewport, without changing the selected layout.
fn quad_rects(rect: egui::Rect, requested: bool) -> Option<[egui::Rect; 4]> {
    if !requested || rect.width() < 480. || rect.height() < 300. {
        return None;
    }
    let gap = 4.;
    let size = (rect.size() - egui::vec2(gap, gap)) * 0.5;
    Some(std::array::from_fn(|index| {
        let offset = egui::vec2(
            (index % 2) as f32 * (size.x + gap),
            (index / 2) as f32 * (size.y + gap),
        );
        egui::Rect::from_min_size(rect.min + offset, size)
    }))
}

impl NodesApp {
    pub(super) fn workspace_switcher(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("workspace-switcher")
            .frame(egui::Frame::new().fill(theme::toolbar_bg()).inner_margin(4))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for mode in [
                        WorkspaceMode::Cad,
                        WorkspaceMode::Nodes,
                        WorkspaceMode::Mixed,
                    ] {
                        let selected = self.workspace_mode == mode;
                        if ui.selectable_label(selected, mode.label()).clicked() {
                            self.switch_workspace(mode);
                        }
                    }
                    if !matches!(
                        self.workspace_mode,
                        WorkspaceMode::Cad | WorkspaceMode::Nodes | WorkspaceMode::Mixed
                    ) {
                        ui.label(self.workspace_mode.label());
                    }
                });
            });
    }

    fn cad_dock_contents(&mut self, ui: &mut egui::Ui) {
        if self.cad_workspace.show_layers {
            ui.heading("レイヤー");
            // Reuse the existing session layer manager rather than a second system.
            ui.label(
                "表示・ロックはセッションレイヤーで管理します。独立シーンは #1062 の統合待ちです。",
            );
            if ui.button("レイヤー管理を開く").clicked() {
                self.layers.open = true;
            }
            ui.separator();
        }
        if self.show_inspector {
            ui.heading("プロパティ");
            ui.label(format!("選択: {} 件", self.canvas.selected.len()));
            if self.canvas.selected.is_empty() {
                ui.label("3D ビューで形状を選択してください。");
            } else {
                egui::CollapsingHeader::new("生成元ノードの設定（既存作品）")
                    .show(ui, |ui| self.inspector(ui));
            }
            egui::CollapsingHeader::new("主ビュー設定").show(ui, |ui| self.viewport.controls(ui));
        }
        if !self.show_inspector && !self.cad_workspace.show_layers {
            ui.label("表示するパネルを選んでください。");
        }
    }

    fn cad_dock_toggles(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.show_inspector, "プロパティ");
        ui.checkbox(&mut self.cad_workspace.show_layers, "レイヤー");
    }

    pub(super) fn cad_panels(&mut self, ctx: &egui::Context) {
        // On narrow displays the same dock remains accessible as a separate
        // central page. Resizing never rewrites panel or camera choices.
        let width = ctx.available_rect().width();
        let compact = width < 620.;
        if !compact && (self.show_inspector || self.cad_workspace.show_layers) {
            egui::SidePanel::right("cad-property-dock")
                .default_width(240.)
                .min_width(180.)
                .max_width((width * 0.38).max(180.))
                .resizable(true)
                .frame(
                    egui::Frame::new()
                        .fill(theme::workspace_bg())
                        .inner_margin(8),
                )
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.cad_dock_contents(ui));
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::workspace_bg())
                    .inner_margin(6),
            )
            .show(ctx, |ui| {
                if compact {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(
                            &mut self.cad_workspace.compact_dock,
                            false,
                            "3D ビュー",
                        );
                        ui.selectable_value(
                            &mut self.cad_workspace.compact_dock,
                            true,
                            "プロパティ・レイヤー",
                        );
                    });
                    if self.cad_workspace.compact_dock {
                        ui.horizontal_wrapped(|ui| self.cad_dock_toggles(ui));
                        egui::ScrollArea::vertical().show(ui, |ui| self.cad_dock_contents(ui));
                        return;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("CAD ビュー").strong());
                    ui.selectable_value(&mut self.cad_workspace.quad, false, "単一");
                    ui.selectable_value(&mut self.cad_workspace.quad, true, "4 ビュー");
                    if ui.small_button("全体").clicked() {
                        self.fit_preview();
                    }
                    cad_preset_button(ui, &mut self.viewport, "透視", "iso", false);
                    for (label, view) in AUX_VIEWS {
                        cad_preset_button(ui, &mut self.viewport, label, view, true);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("コマンド検索").clicked() {
                        self.command_palette.request_open();
                    }
                    if ui
                        .add_enabled(self.can_undo_edit(), egui::Button::new("元に戻す"))
                        .clicked()
                    {
                        self.undo(ctx);
                    }
                    if ui
                        .add_enabled(self.can_redo_edit(), egui::Button::new("やり直す"))
                        .clicked()
                    {
                        self.redo(ctx);
                    }
                    self.cad_dock_toggles(ui);
                    ui.add_enabled(false, egui::Button::new("形状作成・編集"))
                        .on_disabled_hover_text(
                            "独立シーンと共通CADコマンド (#1062 / #1063) の統合待ち",
                        );
                });
                let items = self.previews();
                let mut current = interactions_are_current(
                    self.stale()
                        || !same_calculation(&self.edits.previous.graph, &self.project.graph),
                );
                if items.is_none() {
                    self.discard_outdated_preview();
                }
                let rect = ui.available_rect_before_wrap();
                if rect.width() < 2. || rect.height() < 2. {
                    return;
                }
                let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
                if let Some(cells) = quad_rects(rect, self.cad_workspace.quad) {
                    for (index, cell) in cells.into_iter().enumerate() {
                        ui.push_id(("cad-view", index), |ui| {
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(cell)
                                    .layout(Layout::top_down(Align::Min)),
                                |ui| {
                                    ui.set_clip_rect(ui.clip_rect().intersect(cell));
                                    if index == 0 {
                                        ui.label("主ビュー");
                                    } else {
                                        let (label, view) = AUX_VIEWS[index - 1];
                                        cad_preset_button(
                                            ui,
                                            &mut self.cad_workspace.auxiliary[index - 1],
                                            label,
                                            view,
                                            true,
                                        )
                                        .on_hover_text("既定方向に戻す");
                                    }
                                    let rect = ui.available_rect_before_wrap();
                                    if index == 0 {
                                        self.refresh_cage_overlay(current);
                                        self.show_primary_preview(ui, rect, &items, current, false);
                                        current = current
                                            && same_calculation(
                                                &self.edits.previous.graph,
                                                &self.project.graph,
                                            );
                                    } else {
                                        self.cad_aux_view(ui, index - 1, &items, current);
                                    }
                                },
                            );
                        });
                    }
                } else {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(rect));
                        self.refresh_cage_overlay(current);
                        self.show_primary_preview(ui, rect, &items, current, false);
                    });
                }
            });
    }

    fn cad_aux_view(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        items: &Option<Arc<Vec<PreviewItem>>>,
        current: bool,
    ) {
        let viewport = &mut self.cad_workspace.auxiliary[index];
        viewport.box_select_enabled = current;
        // Auxiliary caches may have missed a document revision while hidden.
        // Never display or pick their previous result if there is no adopted
        // snapshot. Only the primary view owns the existing cage interaction.
        let Some(items) = items else {
            ui.label("更新中");
            return;
        };
        let picked = viewport.show_shared(ui, items);
        let selection = viewport.take_box_selection();
        if current {
            if let Some(selection) = selection {
                self.apply_box_selection(selection);
            }
            if let Some(id) = picked.filter(|id| self.project.graph.node(*id).is_some()) {
                self.canvas.select_only(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CadPresetHarness {
        ctx: egui::Context,
        time: std::cell::Cell<f64>,
        corners: Vec<[f64; 3]>,
        items: [PreviewItem; 1],
    }

    impl CadPresetHarness {
        const DEFAULT_SIZE: egui::Vec2 = egui::vec2(650.0, 450.0);

        fn new() -> Self {
            let corners: Vec<[f64; 3]> = [-30.0, 30.0]
                .into_iter()
                .flat_map(|x| {
                    [-20.0, 20.0]
                        .into_iter()
                        .flat_map(move |y| [-10.0, 10.0].into_iter().map(move |z| [x, y, z]))
                })
                .collect();
            let items = [PreviewItem {
                node_id: 1,
                tree: Tree {
                    branches: [(
                        vec![0],
                        corners
                            .iter()
                            .copied()
                            .map(nodes::model::Value::Point)
                            .collect(),
                    )]
                    .into(),
                },
                selected: false,
            }];
            Self {
                ctx: egui::Context::default(),
                time: std::cell::Cell::new(0.0),
                corners,
                items,
            }
        }

        fn frame(&self, viewport: &mut Viewport, events: Vec<egui::Event>) -> egui::FullOutput {
            self.frame_at(Self::DEFAULT_SIZE, viewport, events)
        }

        /// Render one frame at `size` through the same `screen_rect` path a
        /// resized window takes; the viewport derives its rect and aspect from it.
        fn frame_at(
            &self,
            size: egui::Vec2,
            viewport: &mut Viewport,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            self.time.set(self.time.get() + 0.2);
            self.ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    time: Some(self.time.get()),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            cad_preset_button(ui, viewport, "透視", "iso", false);
                            for (label, view) in AUX_VIEWS {
                                cad_preset_button(ui, viewport, label, view, true);
                            }
                        });
                        viewport.show(ui, &self.items);
                    });
                },
            )
        }

        fn click_preset(&self, viewport: &mut Viewport, label: &str) {
            self.click_preset_at(Self::DEFAULT_SIZE, viewport, label);
        }

        fn click_preset_at(&self, size: egui::Vec2, viewport: &mut Viewport, label: &str) {
            let output = self.frame_at(size, viewport, vec![]);
            let button = output
                .shapes
                .iter()
                .find_map(|shape| {
                    text_point(&shape.shape, label).filter(|&pos| shape.clip_rect.contains(pos))
                })
                .unwrap_or_else(|| panic!("preset button {label} is drawn"));
            let _ = self.frame_at(size, viewport, vec![egui::Event::PointerMoved(button)]);
            for pressed in [true, false] {
                let _ = self.frame_at(
                    size,
                    viewport,
                    vec![egui::Event::PointerButton {
                        pos: button,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            let _ = self.frame_at(size, viewport, vec![]);
        }

        fn assert_visible(&self, viewport: &Viewport, marker: &str) {
            self.assert_visible_within(viewport, 0.0, marker);
        }

        /// Every model corner stays inside the rendered viewport inset by `margin`.
        fn assert_visible_within(&self, viewport: &Viewport, margin: f32, marker: &str) {
            let rect = viewport.test_viewport_rect().unwrap().shrink(margin);
            for &corner in &self.corners {
                let position = viewport.test_project(corner).unwrap();
                assert!(
                    rect.contains(position),
                    "{marker}: {corner:?} -> {position:?} outside {rect:?}"
                );
            }
        }
    }

    /// The framing target is camera state: no preset click or aspect change moves it.
    fn assert_target_unchanged(viewport: &Viewport, framed: &[f64; 6], marker: &str) {
        let camera = viewport.test_cache_state().camera;
        for (axis, (actual, expected)) in camera[3..].iter().zip(&framed[3..]).enumerate() {
            assert!(
                (*actual - *expected).abs() < 1.0e-12,
                "{marker}: target axis {axis} changed from {expected} to {actual}"
            );
        }
    }

    #[test]
    fn perspective_preset_keeps_the_previously_framed_model_visible() {
        let harness = CadPresetHarness::new();
        let mut viewport = Viewport::default();
        viewport.set_view("iso");
        viewport.show_grid = false;
        let _ = harness.frame(&mut viewport, vec![]);
        let shift = 80.0 / 3.0_f64.sqrt();
        // Offset the target backward along the unchanged isometric eye axis.
        // Such a target is still centered in ortho but perspective depth matters.
        assert!(viewport.frame_selected_bounds([(
            [-30.0 - shift, -20.0 + shift, -10.0 - shift],
            [30.0 - shift, 20.0 + shift, 10.0 - shift],
        )]));
        let _ = harness.frame(&mut viewport, vec![]);
        assert!(viewport.orthographic);
        harness.assert_visible(&viewport, "orthographic setup was not framed");

        harness.click_preset(&mut viewport, "透視");
        assert!(
            !viewport.orthographic,
            "real click did not change projection"
        );
        harness.assert_visible(&viewport, "perspective preset clipped a framed model");
    }

    #[test]
    fn preset_round_trip_keeps_orientation_target_and_framed_model_visible() {
        let harness = CadPresetHarness::new();
        let mut viewport = Viewport::default();
        viewport.set_view("front");
        viewport.show_grid = false;
        let _ = harness.frame(&mut viewport, vec![]);
        let depth_shift = 12.0;
        assert!(viewport.frame_selected_bounds([(
            [-30.0, -20.0 + depth_shift, -10.0],
            [30.0, 20.0 + depth_shift, 10.0],
        )]));
        let _ = harness.frame(&mut viewport, vec![]);

        let front_yaw = -std::f64::consts::FRAC_PI_2;
        let iso_yaw = -std::f64::consts::FRAC_PI_4;
        let iso_pitch = 1.0_f64.atan2(2.0_f64.sqrt());
        let expected_target = [0.0, depth_shift, 0.0];
        let assert_state =
            |viewport: &Viewport, orthographic: bool, yaw: f64, pitch: f64, marker: &str| {
                let camera = viewport.test_cache_state().camera;
                assert_eq!(viewport.orthographic, orthographic, "{marker}: projection");
                assert!(
                    (camera[0] - yaw).abs() < 1.0e-12,
                    "{marker}: yaw was {}",
                    camera[0]
                );
                assert!(
                    (camera[1] - pitch).abs() < 1.0e-12,
                    "{marker}: pitch was {}",
                    camera[1]
                );
                for (axis, (actual, expected)) in
                    camera[3..].iter().zip(expected_target).enumerate()
                {
                    assert!(
                        (*actual - expected).abs() < 1.0e-12,
                        "{marker}: target axis {axis} was {actual}, expected {expected}"
                    );
                }
                harness.assert_visible(viewport, marker);
            };

        assert_state(&viewport, true, front_yaw, 0.0, "front orthographic setup");
        harness.click_preset(&mut viewport, "透視");
        assert_state(
            &viewport,
            false,
            iso_yaw,
            iso_pitch,
            "iso perspective preset",
        );
        // Returning to orthographic keeps the expanded framing; no span shrink is required.
        harness.click_preset(&mut viewport, "正面");
        assert_state(&viewport, true, front_yaw, 0.0, "front orthographic return");
    }

    #[test]
    fn aspect_change_after_perspective_preset_keeps_the_framed_model_visible() {
        let harness = CadPresetHarness::new();
        let wide = egui::vec2(900.0, 300.0);
        let tall = egui::vec2(450.0, 900.0);
        let mut viewport = Viewport::default();
        viewport.set_view("front");
        viewport.show_grid = false;
        let _ = harness.frame_at(wide, &mut viewport, vec![]);
        let depth_shift = 12.0;
        assert!(viewport.frame_selected_bounds([(
            [-30.0, -20.0 + depth_shift, -10.0],
            [30.0, 20.0 + depth_shift, 10.0],
        )]));
        let _ = harness.frame_at(wide, &mut viewport, vec![]);
        let framed = viewport.test_cache_state().camera;
        let expected_target = [0.0, depth_shift, 0.0];
        for (axis, (actual, expected)) in framed[3..].iter().zip(expected_target).enumerate() {
            assert!(
                (*actual - expected).abs() < 1.0e-12,
                "framed target axis {axis} was {actual}, expected {expected}"
            );
        }
        assert!(viewport.orthographic);
        harness.assert_visible_within(&viewport, 8.0, "wide framing");

        harness.click_preset_at(wide, &mut viewport, "透視");
        assert!(
            !viewport.orthographic,
            "real click did not change projection"
        );
        assert_target_unchanged(&viewport, &framed, "perspective preset");
        harness.assert_visible_within(&viewport, 8.0, "perspective preset at the wide viewport");
        let perspective_span = viewport.test_cache_state().camera[2];

        // Wide to tall increases the span required to keep the framed bounds
        // visible, so this resize must expand the preserved framing. Without
        // that expansion the old wide span remains; the generous fit margin
        // means visibility alone would not catch the regression.
        let _ = harness.frame_at(tall, &mut viewport, vec![]);
        assert!(
            !viewport.orthographic,
            "aspect change changed the projection"
        );
        assert_target_unchanged(&viewport, &framed, "tall viewport after the aspect change");
        let tall_span = viewport.test_cache_state().camera[2];
        assert!(
            tall_span > perspective_span,
            "resizing wide to tall must expand the framed span: before {perspective_span}, after {tall_span}"
        );
        harness.assert_visible_within(&viewport, 8.0, "tall viewport after the aspect change");
    }

    #[test]
    fn quad_layout_is_bounded_and_temporarily_collapses() {
        for (width, height) in [(480., 300.), (1200., 800.), (3840., 2160.)] {
            let rect = egui::Rect::from_min_size(egui::pos2(17., 25.), egui::vec2(width, height));
            let cells = quad_rects(rect, true).unwrap();
            for (i, cell) in cells.iter().enumerate() {
                assert!(rect.contains(cell.min) && rect.contains(cell.max));
                assert!(cell.width() > 0. && cell.height() > 0.);
                for other in &cells[..i] {
                    assert!(!cell.intersects(*other));
                }
            }
            assert!(quad_rects(rect, false).is_none());
        }
        let tiny = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(479., 800.));
        assert!(quad_rects(tiny, true).is_none());
        let short = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 299.));
        assert!(quad_rects(short, true).is_none());
    }

    #[test]
    fn cad_hidden_graph_shortcuts_and_commands_leave_the_document_intact() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-cad-keys.png")));
        let id = app.project.graph.add(NodeKind::Box, [0., 0.]).unwrap();
        app.canvas.select_only(id);
        app.switch_workspace(WorkspaceMode::Cad);
        let before = app.project.clone();
        let selected = app.canvas.selected.clone();
        for (key, modifiers) in [
            (egui::Key::Delete, egui::Modifiers::NONE),
            (egui::Key::D, egui::Modifiers::COMMAND),
            (egui::Key::R, egui::Modifiers::COMMAND),
            (egui::Key::E, egui::Modifiers::COMMAND),
            (egui::Key::Q, egui::Modifiers::COMMAND),
            (egui::Key::G, egui::Modifiers::COMMAND),
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        modifiers,
                        pressed: true,
                        repeat: false,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    let _ = app.keyboard(ctx);
                },
            );
            assert!(!document_changed(&before, &app.project));
            assert_eq!(app.canvas.selected, selected);
        }
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.execute_command(CommandAction::Duplicate, ctx);
            app.execute_command(CommandAction::Delete, ctx);
        });
        assert!(!document_changed(&before, &app.project));
        assert_eq!(app.canvas.selected, selected);
        app.switch_workspace(WorkspaceMode::Mixed);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.execute_command(CommandAction::Delete, ctx);
        });
        assert!(app.project.graph.node(id).is_none());
    }

    fn text_point(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(shape) if shape.galley.text() == text => {
                Some(shape.pos + shape.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_point(shape, text)),
            _ => None,
        }
    }

    fn has_text(shape: &egui::Shape, text: &str) -> bool {
        text_point(shape, text).is_some()
    }

    #[test]
    fn workspace_buttons_and_compact_dock_preserve_document_state() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-cad-dock.png")));
        let mut frame = eframe::Frame::_new_kittest();
        app.history.checkpoint(&app.project);
        let id = app.project.graph.add(NodeKind::Box, [0., 0.]).unwrap();
        app.canvas.select_only(id);
        app.edits = EditTracker::new(&app.project);
        app.switch_workspace(WorkspaceMode::Cad);
        app.cad_workspace.quad = true;
        let before = app.project.clone();
        let selected = app.canvas.selected.clone();
        let run = |app: &mut NodesApp, frame: &mut eframe::Frame, width, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, frame),
            )
        };
        let click = |app: &mut NodesApp, frame: &mut eframe::Frame, width, label| {
            let output = run(app, frame, width, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| text_point(&shape.shape, label))
                .expect("workspace control must be visible");
            run(app, frame, width, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                run(
                    app,
                    frame,
                    width,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        for (label, mode) in [
            ("ノード", WorkspaceMode::Nodes),
            ("混合", WorkspaceMode::Mixed),
            ("通常CAD", WorkspaceMode::Cad),
        ] {
            click(&mut app, &mut frame, 1600., label);
            assert_eq!(app.workspace_mode, mode);
            assert!(!document_changed(&before, &app.project));
            assert_eq!(app.canvas.selected, selected);
            assert!(app.history.can_undo());
        }

        click(&mut app, &mut frame, 450., "プロパティ・レイヤー");
        assert!(app.cad_workspace.compact_dock);
        let output = run(&mut app, &mut frame, 450., vec![]);
        let contains = |text| output.shapes.iter().any(|s| has_text(&s.shape, text));
        assert!(contains("選択: 1 件"));
        assert!(!contains("CAD ビュー"));
        assert!(!contains("主ビュー"));

        // Wide layout automatically shows both dock and viewport without
        // overwriting the compact page or four-view preference.
        let output = run(&mut app, &mut frame, 1600., vec![]);
        let contains = |text| output.shapes.iter().any(|s| has_text(&s.shape, text));
        assert!(contains("選択: 1 件"));
        assert!(contains("主ビュー"));
        assert!(app.cad_workspace.compact_dock);
        assert!(app.cad_workspace.quad);

        click(&mut app, &mut frame, 450., "3D ビュー");
        assert!(!app.cad_workspace.compact_dock);
        let output = run(&mut app, &mut frame, 450., vec![]);
        assert!(
            output
                .shapes
                .iter()
                .any(|s| has_text(&s.shape, "CAD ビュー"))
        );
        assert!(app.cad_workspace.quad);
        assert!(!document_changed(&before, &app.project));
        assert_eq!(app.canvas.selected, selected);
        assert!(app.history.can_undo());
    }

    #[test]
    fn workspace_round_trip_retains_session_layout_and_redo_branch() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // Screenshot context deliberately does not read or write user preferences.
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-layout.png")));
        let original = app.project.clone();
        app.history.checkpoint(&original);
        let id = app.project.graph.add(NodeKind::Box, [0., 0.]).unwrap();
        app.canvas.select_only(id);
        app.dirty = true;
        let edited = app.project.clone();
        app.switch_workspace(WorkspaceMode::Cad);
        app.show_inspector = false;
        app.cad_workspace.quad = true;
        app.viewport.orthographic = false;
        app.switch_workspace(WorkspaceMode::Nodes);
        app.show_library = false;
        app.focus_mode = true;
        app.switch_workspace(WorkspaceMode::Nodes);
        assert!(app.focus_mode);
        app.switch_workspace(WorkspaceMode::Mixed);
        app.show_inspector = false;
        app.switch_workspace(WorkspaceMode::Cad);
        assert!(!app.show_inspector);
        assert!(app.cad_workspace.quad);
        assert!(!app.viewport.orthographic);
        assert!(!app.focus_mode);
        assert!(app.dirty);
        assert!(app.canvas.selected.contains(&id));
        assert!(!document_changed(&edited, &app.project));

        let _ = ctx.run(egui::RawInput::default(), |ctx| app.undo(ctx));
        assert!(!document_changed(&original, &app.project));
        assert!(app.history.can_redo());
        app.switch_workspace(WorkspaceMode::Nodes);
        assert!(!app.show_library);
        app.switch_workspace(WorkspaceMode::Mixed);
        assert!(!app.show_inspector);
        app.switch_workspace(WorkspaceMode::Cad);
        assert!(!app.show_inspector);
        assert!(app.history.can_redo());
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.redo(ctx));
        assert!(!document_changed(&edited, &app.project));
    }

    #[test]
    fn screen_modes_share_document_selection_and_history() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-cad-screen.png")));
        let mut frame = eframe::Frame::_new_kittest();
        let original = app.project.clone();
        app.history.checkpoint(&original);
        let id = app.project.graph.add(NodeKind::Box, [0., 0.]).unwrap();
        app.canvas.select_only(id);
        // This fixture edit predates the mode transitions and must not be
        // recorded as a new edit by the first UI frame.
        app.edits = EditTracker::new(&app.project);
        let before = app.project.clone();
        let selected = app.canvas.selected.clone();
        let run = |app: &mut NodesApp, frame: &mut eframe::Frame, width, height| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, frame),
            )
        };
        for mode in [
            WorkspaceMode::Cad,
            WorkspaceMode::Nodes,
            WorkspaceMode::Mixed,
            WorkspaceMode::Cad,
        ] {
            app.switch_workspace(mode);
            let output = run(&mut app, &mut frame, 1600., 900.);
            let contains = |text| output.shapes.iter().any(|s| has_text(&s.shape, text));
            assert_eq!(contains("CAD ビュー"), mode.is_cad());
            assert_eq!(contains("キャンバス"), !mode.is_cad());
            assert!(!document_changed(&before, &app.project));
            assert_eq!(app.canvas.selected, selected);
            assert!(app.history.can_undo());
        }
        app.cad_workspace.quad = true;
        let output = run(&mut app, &mut frame, 1600., 1000.);
        assert!(output.shapes.iter().any(|s| has_text(&s.shape, "主ビュー")));
        let output = run(&mut app, &mut frame, 450., 700.);
        assert!(!output.shapes.iter().any(|s| has_text(&s.shape, "主ビュー")));
        assert!(app.cad_workspace.quad);
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.undo(ctx));
        assert!(!document_changed(&original, &app.project));
        assert!(app.history.can_redo());
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.redo(ctx));
        assert!(!document_changed(&before, &app.project));
    }
}
