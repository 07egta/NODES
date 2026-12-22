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
                    if ui.small_button("透視").clicked() {
                        self.viewport.set_view("iso");
                        self.viewport.orthographic = false;
                    }
                    for (label, view) in AUX_VIEWS {
                        if ui.small_button(label).clicked() {
                            self.viewport.set_view(view);
                            self.viewport.orthographic = true;
                        }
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
                                        if ui
                                            .small_button(label)
                                            .on_hover_text("既定方向に戻す")
                                            .clicked()
                                        {
                                            let viewport =
                                                &mut self.cad_workspace.auxiliary[index - 1];
                                            viewport.set_view(view);
                                            viewport.orthographic = true;
                                        }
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
        let context_selection = viewport.take_context_selection();
        let context_action = viewport.take_context_action();
        if current && let Some(selection) = selection {
            self.apply_box_selection(selection);
        }
        if current
            && let Some(id) = picked
                .filter(|id| self.layers.selectable(*id) && self.project.graph.node(*id).is_some())
        {
            self.canvas.select_only(id);
        }
        self.apply_viewport_context(current, Some(items), context_selection, context_action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn cad_pick_fixture(ctx: &egui::Context) -> (NodesApp, eframe::Frame, u64) {
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-cad-pick.png")));
        let id = app.project.graph.add(NodeKind::Point, [0., 0.]).unwrap();
        app.edits = EditTracker::new(&app.project);
        app.evaluation = Some(Evaluator::default().evaluate(&app.project.graph, &|| false));
        app.result_revision = app.revision;
        app.pending_compute = false;
        app.switch_workspace(WorkspaceMode::Cad);
        app.cad_workspace.quad = true;
        (app, eframe::Frame::_new_kittest(), id)
    }

    fn cad_frame(
        ctx: &egui::Context,
        app: &mut NodesApp,
        frame: &mut eframe::Frame,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 1000.),
                )),
                events,
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, frame),
        )
    }

    fn cad_pointer(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn cad_click(
        ctx: &egui::Context,
        app: &mut NodesApp,
        frame: &mut eframe::Frame,
        pos: egui::Pos2,
    ) {
        cad_frame(ctx, app, frame, vec![egui::Event::PointerMoved(pos)]);
        cad_frame(
            ctx,
            app,
            frame,
            vec![cad_pointer(pos, egui::PointerButton::Primary, true)],
        );
        cad_frame(
            ctx,
            app,
            frame,
            vec![cad_pointer(pos, egui::PointerButton::Primary, false)],
        );
    }

    #[test]
    fn auxiliary_pick_honors_layer_lock_like_primary_and_box_selection() {
        let ctx = egui::Context::default();
        let (mut app, mut frame, id) = cad_pick_fixture(&ctx);
        cad_frame(&ctx, &mut app, &mut frame, vec![]);
        let aux_pos = app.cad_workspace.auxiliary[0]
            .test_project([0., 0., 0.])
            .unwrap();
        let aux_rect = app.cad_workspace.auxiliary[0].test_viewport_rect().unwrap();
        let primary_pos = app.viewport.test_project([0., 0., 0.]).unwrap();
        let primary_rect = app.viewport.test_viewport_rect().unwrap();
        assert!(aux_rect.contains(aux_pos));
        assert!(primary_rect.contains(primary_pos));
        assert!(!primary_rect.contains(aux_pos));

        cad_click(&ctx, &mut app, &mut frame, aux_pos);
        assert_eq!(app.canvas.selected, BTreeSet::from([id]));

        app.canvas.selected.clear();
        app.layers.set_locked_for_test(true);
        cad_frame(&ctx, &mut app, &mut frame, vec![]);
        cad_click(&ctx, &mut app, &mut frame, aux_pos);
        assert!(app.canvas.selected.is_empty());
        cad_click(&ctx, &mut app, &mut frame, primary_pos);
        assert!(app.canvas.selected.is_empty());
        app.apply_box_selection(crate::viewport::BoxSelection {
            nodes: BTreeSet::from([id]),
            mode: crate::viewport::BoxSelectMode::Replace,
        });
        assert!(app.canvas.selected.is_empty());

        app.layers.set_locked_for_test(false);
        cad_frame(&ctx, &mut app, &mut frame, vec![]);
        cad_click(&ctx, &mut app, &mut frame, primary_pos);
        assert_eq!(app.canvas.selected, BTreeSet::from([id]));
        app.canvas.selected.clear();
        app.apply_box_selection(crate::viewport::BoxSelection {
            nodes: BTreeSet::from([id]),
            mode: crate::viewport::BoxSelectMode::Replace,
        });
        assert_eq!(app.canvas.selected, BTreeSet::from([id]));
        app.canvas.selected.clear();
        cad_click(&ctx, &mut app, &mut frame, aux_pos);
        assert_eq!(app.canvas.selected, BTreeSet::from([id]));
    }

    #[test]
    fn auxiliary_context_menu_routes_selection_and_actions() {
        let ctx = egui::Context::default();
        let (mut app, mut frame, id) = cad_pick_fixture(&ctx);
        app.canvas.selected.clear();
        app.show_inspector = false;
        app.show_workspace = false;
        cad_frame(&ctx, &mut app, &mut frame, vec![]);
        let pos = app.cad_workspace.auxiliary[0]
            .test_project([0., 0., 0.])
            .unwrap();
        assert!(
            app.cad_workspace.auxiliary[0]
                .test_viewport_rect()
                .unwrap()
                .contains(pos)
        );
        cad_frame(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerMoved(pos)],
        );
        cad_frame(
            &ctx,
            &mut app,
            &mut frame,
            vec![cad_pointer(pos, egui::PointerButton::Secondary, true)],
        );
        let mut output = cad_frame(
            &ctx,
            &mut app,
            &mut frame,
            vec![cad_pointer(pos, egui::PointerButton::Secondary, false)],
        );
        assert_eq!(app.canvas.selected, BTreeSet::from([id]));
        let label = "元ノードの属性を表示";
        let mut button = output
            .shapes
            .iter()
            .find_map(|shape| text_point(&shape.shape, label));
        if button.is_none() {
            output = cad_frame(&ctx, &mut app, &mut frame, vec![]);
            button = output
                .shapes
                .iter()
                .find_map(|shape| text_point(&shape.shape, label));
        }
        cad_click(&ctx, &mut app, &mut frame, button.expect("aux menu action"));
        assert!(app.show_inspector);
        assert!(app.show_workspace);

        app.show_inspector = false;
        app.show_workspace = false;
        app.canvas.selected.clear();
        app.layers.set_locked_for_test(true);
        cad_frame(&ctx, &mut app, &mut frame, vec![]);
        cad_frame(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerMoved(pos)],
        );
        cad_frame(
            &ctx,
            &mut app,
            &mut frame,
            vec![cad_pointer(pos, egui::PointerButton::Secondary, true)],
        );
        cad_frame(
            &ctx,
            &mut app,
            &mut frame,
            vec![cad_pointer(pos, egui::PointerButton::Secondary, false)],
        );
        output = cad_frame(&ctx, &mut app, &mut frame, vec![]);
        assert!(app.canvas.selected.is_empty());
        let locked_button = output
            .shapes
            .iter()
            .find_map(|shape| text_point(&shape.shape, label));
        if let Some(pos) = locked_button {
            cad_click(&ctx, &mut app, &mut frame, pos);
        }
        assert!(!app.show_inspector);
        assert!(!app.show_workspace);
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
