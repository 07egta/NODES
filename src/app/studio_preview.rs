//! Nodes workspace split. The inspector and readouts never take space inside the camera rect.
use super::studio::{self, Icon, icon};
use super::*;

impl NodesApp {
    pub(super) fn inspector_dock(&mut self, ctx: &egui::Context) {
        if !self.show_inspector || self.focus_mode {
            return;
        }
        let available = ctx.available_rect().width();
        let max = (available - 350.).clamp(230., 520.);
        egui::SidePanel::right("node_details")
            .width_range(230.0..=max)
            .default_width(308_f32.min(max))
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::panel_bg()).inner_margin(8))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("詳細設定");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("閉じる").clicked() {
                            self.show_inspector = false;
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new().inner_margin(8).show(ui, |ui| {
                            let before = self.viewport.view_cube_enabled();
                            egui::CollapsingHeader::new("ビュー設定")
                                .default_open(false)
                                .show(ui, |ui| self.viewport.controls(ui));
                            let shown = self.viewport.view_cube_enabled();
                            if shown != before
                                && self.screenshot.is_none()
                                && let Err(error) = ui_polish::save_view_cube(shown)
                            {
                                self.notify(error, true);
                            }
                            egui::CollapsingHeader::new("作業平面")
                                .show(ui, |ui| self.work_plane_panel(ui));
                            ui.separator();
                            self.inspector(ui);
                        });
                    });
            });
    }

    pub(super) fn right_panel(&mut self, ctx: &egui::Context) {
        let mut bounds = sidebar_width::workspace(ctx.available_rect().width());
        let alone = self.studio.solo_view;
        if alone {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::workspace_bg()))
                .show(ctx, |ui| self.studio_preview(ctx, ui));
            return;
        }
        // Leave room for each pane's controls, even after dragging to an edge.
        bounds.max = bounds
            .max
            .min((ctx.available_rect().width() - 180.).max(0.));
        bounds.min = bounds.max.min(225.);
        bounds.initial = bounds.initial.clamp(bounds.min, bounds.max);
        self.sidebar_widths.prepare(ctx, "workspace", bounds);
        egui::SidePanel::right("workspace")
            .default_width(bounds.initial)
            .width_range(bounds.range())
            .show_separator_line(true)
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::workspace_bg()))
            .show(ctx, |ui| self.studio_preview(ctx, ui));
    }

    fn studio_preview(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        // Earlier input in this frame may have changed the graph, before
        // finish_document_edits advances the compute revision. Paint the
        // adopted geometry, but don't interact with it in that interval.
        let result_current = interactions_are_current(self.stale())
            && same_calculation(&self.edits.previous.graph, &self.project.graph);
        studio::bar(ui, |ui| {
            let width = ui.available_width();
            if width >= 300. {
                ui.strong("3D");
            }
            let mode = match self.preview_mode {
                1 => "選択ノード",
                2 => "表示中",
                _ => "完成形",
            };
            ui.menu_button(if width >= 270. { mode } else { "表示" }, |ui| {
                ui.label(theme::small("表示する形状"));
                for (id, label) in [(0, "完成形"), (1, "選択ノード"), (2, "表示中")] {
                    if ui
                        .selectable_value(&mut self.preview_mode, id, label)
                        .clicked()
                    {
                        ui.close();
                    }
                }
                ui.separator();
                self.viewport.gumball.toggle(ui);
                self.viewport
                    .selected_camera_controls(ui, &self.canvas.selected, result_current);
                if ui.button("詳細設定").clicked() {
                    self.show_inspector = true;
                    ui.close();
                }
                ui.checkbox(&mut self.studio.view_options, "表示ツールを展開");
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let solo = self.studio.solo_view;
                if icon(
                    ui,
                    if solo { Icon::Split } else { Icon::Maximize },
                    false,
                    if solo {
                        "キャンバスと分割表示"
                    } else {
                        "3D を最大化"
                    },
                )
                .clicked()
                {
                    self.studio.solo_view = !solo;
                    self.canvas.fit_requested = true;
                }
                if melt::tool_button(
                    ui,
                    melt::Tool::Fit,
                    "全体",
                    "形状を画面に収める  F",
                    false,
                    false,
                )
                .clicked()
                {
                    self.fit_preview();
                }
                if width >= 275.
                    && icon(
                        ui,
                        Icon::Shading,
                        self.viewport.wireframe,
                        "シェード / ワイヤー表示",
                    )
                    .clicked()
                {
                    self.viewport.wireframe = !self.viewport.wireframe;
                }
                if width >= 350.
                    && melt::tool_button(
                        ui,
                        melt::Tool::Grid,
                        "格子",
                        "3D グリッド",
                        self.viewport.show_grid,
                        false,
                    )
                    .clicked()
                {
                    self.viewport.show_grid = !self.viewport.show_grid;
                }
                if width >= 310.
                    && icon(
                        ui,
                        Icon::Options,
                        self.studio.view_options,
                        "表示とカメラの操作を展開",
                    )
                    .clicked()
                {
                    self.studio.view_options = !self.studio.view_options;
                }
            });
        });
        if self.studio.view_options {
            egui::Frame::new().inner_margin(6).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.horizontal_wrapped(|ui| {
                    self.viewport.gumball.toggle(ui);
                    // Node preview flags affect the "表示中" filter, not the
                    // explicit selected-node or final-output inspection modes.
                    // Reuse the same Ctrl+Q action for mixed multi-selection.
                    if self.preview_mode == 2 {
                        let show_selected = self.canvas.selected.iter().any(|id| {
                            self.project
                                .graph
                                .node(*id)
                                .is_some_and(|node| !node.preview)
                        });
                        let label = if self.canvas.selected.is_empty() {
                            "ノードを選択"
                        } else if show_selected {
                            "選択を表示"
                        } else {
                            "選択を隠す"
                        };
                        if ui
                            .add_enabled(!self.canvas.selected.is_empty(), egui::Button::new(label))
                            .on_hover_text(
                                "選択した各ノードの表示だけを変更 · 計算結果と配線は保持",
                            )
                            .clicked()
                        {
                            self.toggle_preview_selected();
                        }
                    }
                    if ui
                        .small_button("全体")
                        .on_hover_text("形を画面に収める · F")
                        .clicked()
                    {
                        self.fit_preview();
                    }
                    let current = result_current;
                    self.viewport
                        .selected_camera_controls(ui, &self.canvas.selected, current);
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .compact_button("表示切替")
                        .on_hover_text("シェーディングと従来のワイヤー表示を切り替えます")
                        .clicked()
                    {
                        self.viewport.wireframe = !self.viewport.wireframe;
                    }
                    let current = if self.viewport.wireframe {
                        "現在: ワイヤー（面＋辺）"
                    } else {
                        "現在: シェーディング"
                    };
                    ui.label(theme::small(current))
                        .on_hover_text("ワイヤーは半透明面とメッシュ辺の表示です");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.viewport.wireframe, false, "シェード")
                        .on_hover_text("面をシェーディング表示します");
                    ui.selectable_value(&mut self.viewport.wireframe, true, "ワイヤー")
                        .on_hover_text("従来の半透明面とメッシュの辺を表示します");
                    ui.label(theme::small(if self.viewport.wireframe {
                        "現在：ワイヤー"
                    } else {
                        "現在：シェード"
                    }));
                });
            });
        }
        // Read-only, current geometry only. Never change Node.preview,
        // selection or the ordinary preview cache for a held key.
        let hovered =
            if self.coordinate_popup_allowed() && !self.command_palette.open && result_current {
                self.canvas.temporary_preview_target(ctx, &self.project)
            } else {
                None
            };
        let temporary = hovered.filter(|id| {
            self.evaluation
                .as_ref()
                .and_then(|e| e.outputs.get(id))
                .and_then(|result| result.as_ref().ok())
                .is_some_and(crate::diagnostics_ui::temporary_preview_tree_fits)
        });
        // Read the mode after its controls so a completed snapshot uses
        // the current selection/filter immediately.
        let items = self.previews_for(temporary);
        let result_label = if items.is_none() && self.preview_revision.is_some() {
            "更新中 · 前回の形状".to_owned()
        } else if let Some(id) = temporary {
            format!("一時表示 #{id} · P を離して戻る")
        } else if hovered.is_some() {
            "一時表示できる形状がないか、表示上限を超えています。".to_owned()
        } else {
            preview_result_label(
                !result_current,
                self.worker_failed,
                self.evaluation.as_ref(),
                self.preview_cache
                    .as_ref()
                    .map(|cache| cache.key.as_slice())
                    .unwrap_or(&[]),
            )
            .to_string()
        };
        // Rendering follows the last adopted result even while a newer
        // revision is pending; interaction and picking stay on the
        // latest revision only.
        let current = temporary.is_none() && result_current;
        if items.is_none() {
            self.discard_outdated_preview();
        }
        self.refresh_cage_overlay(current);
        let gumball_current = current
            && self.viewport.gumball.enabled()
            && self.viewport.cage_overlay.is_none()
            && !self.suppress_history
            && !self.replaced_document_this_frame
            && self.coordinate_popup_allowed()
            && !self.command_palette.open;
        let gumball_selected = crate::viewport::gumball::single_selected(&self.canvas.selected);
        let candidate = if gumball_current {
            gumball_selected.and_then(|id| {
                items
                    .as_ref()?
                    .iter()
                    .find(|item| item.node_id == id)
                    .map(|item| {
                        (
                            crate::viewport::gumball::Key {
                                id,
                                revision: self.revision,
                            },
                            &self.project.graph,
                            &item.tree,
                        )
                    })
            })
        } else {
            None
        };
        self.viewport.gumball.sync(candidate);
        self.viewport.gumball.controls(ui);
        let size = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(size.x.max(1.), (size.y - 29.).max(1.)),
            Sense::hover(),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect)
                .ui_stack_info(egui::UiStackInfo::default().with_tag("studio_camera")),
            |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.y = 4.;
                self.show_primary_preview(ui, rect, &items, current, gumball_current);
            },
        );
        let (strip, _) = ui.allocate_exact_size(egui::vec2(size.x.max(1.), 28.), Sense::hover());
        let dimensions = self.viewport.model_box().map(|(a, b)| {
            format!(
                "X {:.1}   Y {:.1}   Z {:.1}",
                b[0] - a[0],
                b[1] - a[1],
                b[2] - a[2]
            )
        });
        let info = dimensions
            .as_deref()
            .unwrap_or(if self.viewport.orthographic {
                "正投影"
            } else {
                "透視"
            });
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(strip.shrink2(egui::vec2(10., 0.)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.set_clip_rect(strip.intersect(ui.clip_rect()));
        if strip.width() > 345. {
            row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::Label::new(theme::small(&result_label)).truncate())
                    .on_hover_text(&result_label);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    self.measurement_label(ui, info);
                    ui.label(theme::small("mm / °"));
                });
            });
        } else {
            self.measurement_label(&mut row, info);
        }
    }

    fn measurement_label(&self, ui: &mut egui::Ui, info: &str) {
        ui.add(egui::Label::new(theme::small(info)).truncate())
            .on_hover_ui(|ui| {
                ui.label(info);
                ui.label("ドラッグで回転 ・ Shift で移動 ・ Alt で矩形選択");
                if self.viewport.model_box().is_some() {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(360., 175.), Sense::hover());
                    self.viewport.paint_print_info(
                        ui.painter(),
                        rect,
                        theme::is_dark(),
                        theme::ink(),
                        theme::muted(),
                    );
                }
            });
    }
}
