//! Application chrome. Panel geometry is in logical points, independent of monitor DPI.
use super::*;
use eframe::egui::{Button, Color32, Rect, StrokeKind, Ui, Vec2, pos2, vec2};

#[derive(Default)]
pub(super) struct Studio {
    pub(super) shelf: bool,
    pub(super) solo_view: bool,
    pub(super) diagnostics: bool,
    pub(super) view_options: bool,
}

const CONTROL: f32 = 28.;
const GAP: f32 = 4.;

pub(super) fn bar(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.spacing_mut().item_spacing.y = 0.;
    egui::Frame::new()
        .fill(theme::toolbar_bg())
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                ui.set_height(CONTROL);
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                ui.spacing_mut().button_padding = vec2(7., 3.);
                ui.spacing_mut().interact_size = Vec2::splat(CONTROL);
                contents(ui);
            });
        });
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Maximize,
    Split,
    Inspector,
    Shading,
    Search,
    Options,
}

fn glyph(ui: &Ui, area: Rect, icon: Icon, color: Color32) {
    let p = ui.painter();
    let stroke = Stroke::new(1.5_f32, color);
    let at = |x, y| area.center() + vec2(x, y);
    let line = |x, y, a, b| {
        p.line_segment([at(x, y), at(a, b)], stroke);
    };
    let frame = || {
        p.rect_stroke(
            Rect::from_center_size(area.center(), vec2(16., 14.)),
            2,
            stroke,
            StrokeKind::Middle,
        );
    };
    match icon {
        Icon::Search => {
            p.circle_stroke(at(-2., -2.), 5.5, stroke);
            line(2., 2., 7., 7.);
        }
        Icon::Maximize => {
            frame();
            line(-7., -3., 7., -3.);
        }
        Icon::Split => {
            frame();
            line(0., -7., 0., 7.);
        }
        Icon::Inspector => {
            for (y, x) in [(-5., 3.), (0., -3.), (5., 1.)] {
                line(-8., y, 8., y);
                p.circle_filled(at(x, y), 2.3, color);
            }
        }
        Icon::Shading => {
            p.circle_stroke(area.center(), 7., stroke);
            for x in 0..6 {
                let x = x as f32;
                let h = (36. - x * x).sqrt();
                line(x, -h, x, h);
            }
        }
        Icon::Options => {
            for x in [-6., 0., 6.] {
                p.circle_filled(at(x, 0.), 1.65, color);
            }
        }
    }
}

pub(super) fn icon(ui: &mut Ui, image: Icon, active: bool, tip: &str) -> egui::Response {
    let r = ui.add_sized(
        Vec2::splat(CONTROL),
        Button::new("").frame(false).selected(active),
    );
    glyph(
        ui,
        r.rect,
        image,
        if active { theme::teal() } else { theme::ink() },
    );
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect,
            4,
            Stroke::new(1.5_f32, theme::focus_ring()),
            StrokeKind::Inside,
        );
    }
    r.on_hover_text(tip)
}

impl NodesApp {
    pub(super) fn topbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                bar(ui, |ui| {
                    let width = ui.available_width();
                    let cad = self.workspace_mode.is_cad();
                    if width >= 740. {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(22., 22.), Sense::hover());
                        let a = r.left_bottom() + egui::vec2(3., -4.);
                        let b = r.center_top() + egui::vec2(0., 4.);
                        let c = r.right_bottom() - egui::vec2(3., 4.);
                        for pair in [[a, b], [b, c], [a, c]] {
                            ui.painter()
                                .line_segment(pair, Stroke::new(1.8_f32, theme::teal()));
                        }
                        for p in [a, b, c] {
                            ui.painter().circle_filled(p, 2.6, theme::teal());
                        }
                        ui.label(
                            RichText::new("NODES")
                                .strong()
                                .size(18.)
                                .color(theme::ink()),
                        );
                        ui.separator();
                    }
                    if width >= 970. {
                        self.studio_menus(ui, ctx);
                    } else {
                        ui.menu_button("メニュー", |ui| self.studio_menus(ui, ctx));
                    }
                    if width >= 1080. {
                        for (tool, tip, action) in [
                            (melt::Tool::Open, "開く  Ctrl+O", 0),
                            (melt::Tool::Save, "保存  Ctrl+S", 1),
                            (melt::Tool::Export, "書き出し  STL・OBJ・3MF", 2),
                        ] {
                            if melt::tool_button(ui, tool, "", tip, false, false).clicked() {
                                match action {
                                    0 => self.open_dialog(ctx),
                                    1 => {
                                        self.save(false);
                                    }
                                    _ => self.stl_export.open_dialog(),
                                }
                            }
                        }
                    }
                    if width >= 1400. {
                        ui.separator();
                        self.workspace_switcher(ui);
                    }
                    if width >= 1800. {
                        let name_width = 170.;
                        // Edit a draft and accept it only when the exact
                        // byte limit enforced by Project::validate holds.
                        // The sentinel character lets an oversized paste be
                        // rejected instead of silently truncated.
                        let mut draft = self.project.name.clone();
                        let edit = ui
                            .add(
                                egui::TextEdit::singleline(&mut draft)
                                    .desired_width(name_width)
                                    .frame(false)
                                    .char_limit(persistence::MAX_PROJECT_NAME_BYTES + 1),
                            )
                            .on_hover_text("作品名を編集（1024バイトまで）");
                        if edit.changed() {
                            if persistence::valid_project_name(&draft) {
                                self.project.name = draft;
                            } else {
                                self.notify(
                                    "作品名は1024バイトまでです。変更前の名前を保持しました。",
                                    true,
                                );
                            }
                        }
                        unsaved_presentation::project_indicator(
                            ui,
                            &self.project.name,
                            self.dirty,
                            self.file_path.as_deref(),
                        );
                    }
                    ui.separator();
                    if !cad {
                        let w = if width >= 1080. {
                            184.
                        } else if width >= 710. {
                            136.
                        } else {
                            CONTROL
                        };
                        let r = ui.add_sized(
                            [w, CONTROL],
                            Button::new("")
                                .fill(theme::canvas_bg())
                                .stroke(Stroke::new(1.0_f32, theme::card_border())),
                        );
                        glyph(
                            ui,
                            Rect::from_center_size(
                                pos2(r.rect.left() + 15., r.rect.center().y),
                                Vec2::splat(18.),
                            ),
                            Icon::Search,
                            theme::teal(),
                        );
                        if w > CONTROL {
                            ui.painter().text(
                                r.rect.left_center() + vec2(30., 0.),
                                egui::Align2::LEFT_CENTER,
                                "ノードを追加",
                                FontId::proportional(13.),
                                theme::ink(),
                            );
                            if w > 150. {
                                ui.painter().text(
                                    r.rect.right_center() - vec2(10., 0.),
                                    egui::Align2::RIGHT_CENTER,
                                    "Tab",
                                    FontId::proportional(12.),
                                    theme::muted(),
                                );
                            }
                        }
                        if r.on_hover_text(
                            "検索して追加  Tab / Ctrl+K ・ キャンバスをダブルクリック",
                        )
                        .clicked()
                        {
                            self.studio.solo_view = false;
                            self.open_palette(self.canvas.center_for_add(&self.project), None);
                        }
                    } else if ui.button("CAD コマンド").clicked() {
                        self.execute_command(CommandAction::DirectCad, ctx);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.solidcraft_strip(ui, ctx, width >= 740.);
                        if !cad && width >= 540. {
                            ui.separator();
                            if icon(
                                ui,
                                Icon::Inspector,
                                self.show_inspector && !self.focus_mode,
                                "詳細設定",
                            )
                            .clicked()
                            {
                                self.focus_mode = false;
                                self.show_inspector = !self.show_inspector;
                            }
                            if melt::tool_button(
                                ui,
                                melt::Tool::Diag,
                                "診断",
                                "診断と評価時間",
                                self.studio.diagnostics,
                                false,
                            )
                            .clicked()
                            {
                                self.studio.diagnostics = !self.studio.diagnostics;
                            }
                            if melt::tool_button(
                                ui,
                                melt::Tool::Cube,
                                "3D",
                                "3D プレビュー",
                                self.show_workspace && !self.focus_mode,
                                false,
                            )
                            .clicked()
                            {
                                self.studio.solo_view = false;
                                self.execute_command(CommandAction::ToggleWorkspacePanel, ctx);
                            }
                            if melt::tool_button(
                                ui,
                                melt::Tool::Library,
                                "ライブラリ",
                                "ノードライブラリ",
                                self.show_library && !self.focus_mode,
                                false,
                            )
                            .clicked()
                            {
                                self.execute_command(CommandAction::ToggleLibrary, ctx);
                                if self.show_library && ctx.available_rect().width() < 850. {
                                    self.show_workspace = false;
                                }
                            }
                        }
                    });
                });
            });
    }

    pub(super) fn canvas_header(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        bar(ui, |ui| {
            let width = ui.available_width();
            if width >= 330. {
                ui.label(RichText::new("キャンバス").strong());
            }
            if width >= 235. {
                ui.label(theme::small(format!("{:.0}%", self.project.zoom * 100.)));
            }
            if width >= 465. {
                use undo_redo_display::{Direction, HistoryActionDisplay};
                let undo =
                    HistoryActionDisplay::from_availability(self.can_undo_edit(), Direction::Undo);
                let redo =
                    HistoryActionDisplay::from_availability(self.can_redo_edit(), Direction::Redo);
                if ui
                    .add_enabled(undo.enabled, egui::Button::new("↩"))
                    .on_disabled_hover_text(&undo.tooltip)
                    .on_hover_text(&undo.tooltip)
                    .clicked()
                {
                    self.undo(ctx);
                }
                if ui
                    .add_enabled(redo.enabled, egui::Button::new("↪"))
                    .on_disabled_hover_text(&redo.tooltip)
                    .on_hover_text(&redo.tooltip)
                    .clicked()
                {
                    self.redo(ctx);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let split = self.show_workspace && !self.focus_mode;
                if icon(
                    ui,
                    if split { Icon::Maximize } else { Icon::Split },
                    false,
                    if split {
                        "キャンバスを最大化"
                    } else {
                        "3D と分割表示"
                    },
                )
                .clicked()
                {
                    self.focus_mode = false;
                    self.show_workspace = !split;
                    self.studio.solo_view = false;
                    self.canvas.fit_requested = true;
                }
                if melt::tool_button(
                    ui,
                    melt::Tool::Fit,
                    "全体",
                    "すべてのノードを画面に収める  Home",
                    false,
                    false,
                )
                .clicked()
                {
                    self.canvas.fit_requested = true;
                }
                ui.menu_button("操作", |ui| {
                    ui.set_min_width(170.);
                    self.canvas_actions(ui, ctx);
                });
                if width >= 380.
                    && melt::tool_button(
                        ui,
                        melt::Tool::Grid,
                        "格子",
                        "背景の格子",
                        !self.canvas.hide_grid,
                        false,
                    )
                    .clicked()
                {
                    self.toggle_canvas_grid();
                }
                if width >= 520.
                    && melt::tool_button(
                        ui,
                        melt::Tool::Map,
                        "地図",
                        "ミニマップ（10 ノード以上）",
                        !self.canvas.hide_minimap,
                        false,
                    )
                    .clicked()
                {
                    self.canvas.hide_minimap = !self.canvas.hide_minimap;
                }
            });
        });
    }

    fn canvas_actions(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if ui.button("ノードを検索  Tab").clicked() {
            self.open_palette(self.canvas.center_for_add(&self.project), None);
            ui.close();
        }
        if ui.button("全体を表示  F").clicked() {
            self.canvas.fit_requested = true;
            self.fit_preview();
            ui.close();
        }
        ui.checkbox(&mut self.studio.shelf, "カテゴリーとおすすめ");
        ui.checkbox(&mut self.canvas.show_times, "評価時間を表示");
        if self.coordinate_popup_allowed()
            && !self.command_palette.open
            && !self.values_open
            && !self.diagnostics_window.open
            && self.canvas.selected.len() == 1
            && let Some(&id) = self.canvas.selected.iter().next()
            && self
                .project
                .graph
                .node(id)
                .is_some_and(|node| node.kind == NodeKind::Cluster)
            && ui.compact_button("部品の中へ").clicked()
        {
            match self.cluster_editor.enter(&self.project.graph, id) {
                Ok(()) => {
                    self.canvas.restore_graph(&self.project.graph);
                    ctx.request_repaint();
                }
                Err(error) => self.notify(error, true),
            }
        }
        if self.workspace_mode == WorkspaceMode::Easy {
            if ui.compact_button("作品例を開く").clicked() {
                self.template_open = true;
            }
            if ui.compact_button("5ステップで覚える").clicked() {
                self.tutorial.start();
            }
            let can_connect = self.connection_source().is_some();
            if ui
                .add_enabled(can_connect, egui::Button::new("つないで追加"))
                .on_hover_text(if can_connect {
                    "選んだノードにつながる処理を検索 · Ctrl+Shift+K"
                } else {
                    "有効なノードを1つ選んでください"
                })
                .clicked()
            {
                self.open_connected_palette();
            }
        } else if self.workspace_mode == WorkspaceMode::Expert {
            if ui.compact_button("値の一覧").clicked() {
                self.values_open = true;
            }
            if ui.compact_button("診断").clicked() {
                self.diagnostics_window.open = true;
            }
        }
        if ui
            .add_enabled(
                self.last_added_kind.is_some() && self.canvas.connecting.is_none(),
                egui::Button::new("再追加"),
            )
            .on_hover_text("直前に追加した種類を未接続で再配置 · Ctrl+R")
            .clicked()
        {
            self.repeat_last_add();
        }
        if ui
            .add_enabled(
                !self.canvas.selected.is_empty(),
                crate::theme::compact("選択"),
            )
            .on_hover_text("選んだノードにズーム · Shift+F")
            .clicked()
        {
            self.canvas.fit_selection_requested = true;
        }
        ui.menu_button("整列ほか", |ui| {
            if ui.button("全体を自動整列").clicked() {
                self.canvas.auto_arrange(&mut self.project);
                ui.close();
            }
            ui.separator();
            let n = self.canvas.selected.len();
            if ui
                .add_enabled(n >= 2, egui::Button::new("選択：自動整列"))
                .clicked()
            {
                if let Err(reason) = self.canvas.auto_arrange_selected(&mut self.project) {
                    self.notify(reason, true);
                }
                ui.close();
            }
            if ui
                .add_enabled(n >= 2, egui::Button::new("選択：左端を揃える"))
                .clicked()
            {
                self.canvas.align_selected(&mut self.project, 0);
                ui.close();
            }
            if ui
                .add_enabled(n >= 2, egui::Button::new("選択：上端を揃える"))
                .clicked()
            {
                self.canvas.align_selected(&mut self.project, 1);
                ui.close();
            }
            for (label, axis, edge) in [
                ("選択：右端を揃える", 0, 2),
                ("選択：左右の中央を揃える", 0, 1),
                ("選択：下端を揃える", 1, 2),
                ("選択：上下の中央を揃える", 1, 1),
            ] {
                if ui.add_enabled(n >= 2, egui::Button::new(label)).clicked() {
                    self.canvas
                        .align_selected_edge(&mut self.project, axis, edge);
                    ui.close();
                }
            }
            if ui
                .add_enabled(n >= 3, egui::Button::new("選択：横方向の均等間隔"))
                .clicked()
            {
                self.canvas.distribute_selected(&mut self.project, 0);
                ui.close();
            }
            if ui
                .add_enabled(n >= 3, egui::Button::new("選択：縦方向の均等間隔"))
                .clicked()
            {
                self.canvas.distribute_selected(&mut self.project, 1);
                ui.close();
            }
            if ui
                .add_enabled(
                    self.canvas.can_grid_arrange_selection(&self.project),
                    egui::Button::new("選択：格子状に配置"),
                )
                .clicked()
            {
                self.canvas.grid_arrange_selected(&mut self.project);
                ui.close();
            }
            ui.separator();
            let mut minimap = !self.canvas.hide_minimap;
            if ui
                .checkbox(&mut minimap, "ミニマップ（10ノード以上）")
                .changed()
            {
                self.canvas.hide_minimap = !minimap;
            }
            if ui.button("メモを追加").clicked() {
                let at = self.canvas.center_for_add(&self.project);
                self.add_note(at);
                ui.close();
            }
            if ui.button("値の一覧").clicked() {
                self.values_open = !self.values_open;
                ui.close();
            }
        });
    }

    pub(super) fn diagnostic_dock(&mut self, ctx: &egui::Context) {
        if !self.studio.diagnostics {
            return;
        }
        egui::TopBottomPanel::bottom("studio_diagnostics")
            .resizable(true)
            .default_height(122.)
            .height_range(80.0..=260.)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("診断");
                    if ui.button("詳しく見る").clicked() {
                        self.diagnostics_window.open = true;
                    }
                    ui.checkbox(&mut self.canvas.show_times, "カードに評価時間を表示");
                    if ui.button("閉じる").clicked() {
                        self.studio.diagnostics = false;
                    }
                });
                if self.stale() {
                    ui.label("結果を更新しています…");
                    return;
                }
                let Some(e) = &self.evaluation else {
                    return;
                };
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut count = 0;
                    for (id, message) in e
                        .outputs
                        .iter()
                        .filter_map(|(id, v)| v.as_ref().err().map(|m| (id, m)))
                        .chain(&e.warnings)
                    {
                        let Some(node) = self.project.graph.node(*id) else {
                            continue;
                        };
                        count += 1;
                        ui.horizontal(|ui| {
                            if ui.button("場所を表示").clicked() {
                                self.canvas.select_only(*id);
                                self.canvas.fit_selection_requested = true;
                                self.studio.solo_view = false;
                            }
                            ui.colored_label(
                                if e.warnings.contains_key(id) {
                                    theme::warning()
                                } else {
                                    theme::error()
                                },
                                &node.name,
                            );
                            ui.add(egui::Label::new(message).truncate())
                                .on_hover_text(message);
                        });
                    }
                    if count == 0 {
                        ui.label(theme::small("ノードのエラーと警告はありません。"));
                    }
                });
            });
    }
}
