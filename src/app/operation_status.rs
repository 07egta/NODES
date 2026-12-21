//! Read-only operation context for the bottom status area.
//! Evaluation, diagnostics and numerical selection counts belong to the
//! existing status bar; this strip has no independent command state.

use super::NodesApp;
use crate::theme;
use eframe::egui;

#[derive(Debug, PartialEq, Eq)]
struct OperationStatus {
    mode: &'static str,
    focus: bool,
    selection: &'static str,
    operation: &'static str,
    hint: &'static str,
}

impl OperationStatus {
    fn text(&self) -> String {
        let focus = if self.focus { "（集中）" } else { "" };
        // Put the current operation first: it remains useful even if a small
        // window elides the tail. Hover reveals the entire same-frame snapshot.
        format!(
            "操作: {}  ·  モード: {}{}  ·  {}  ·  ヒント: {}",
            self.operation, self.mode, focus, self.selection, self.hint
        )
    }

    fn paint(&self, ui: &mut egui::Ui) -> egui::Response {
        let text = self.text();
        ui.add(egui::Label::new(theme::small(text.as_str())).truncate())
            .on_hover_text(text)
    }
}

impl NodesApp {
    fn operation_status(&self, typing: bool) -> OperationStatus {
        let selection = match self.canvas.selected.len() {
            0 => "ノード未選択",
            1 => "ノード単一選択",
            _ => "ノード複数選択",
        };
        // Modal and picker states take precedence over background tools.
        // Opening a search is not the same as executing a command.
        let (operation, hint) = if let Some(picker) = &self.file_picker {
            (
                picker.task.title(),
                "ダイアログでファイルを選択、またはキャンセル",
            )
        } else if self.confirm_action.is_some() {
            ("未保存の変更を確認中", "保存・保存せず進む・戻るを選択")
        } else if !self.recovery.is_empty() {
            ("作品の復旧を確認中", "復旧ダイアログを確認")
        } else if self.external_open_failure.is_some() {
            ("読込結果を確認中", "表示されたダイアログを確認")
        } else if self.stl_export.is_open() {
            ("STL 書き出し設定", "書き出しダイアログを確認")
        } else if self.gcode.is_open() {
            ("G-code 書き出し設定", "書き出しダイアログを確認")
        } else if self.palette_open && self.wire_source.is_some() {
            ("接続先検索", "ノードを選んで追加、Esc で中止")
        } else if self.palette_open {
            ("ノード検索", "名前で検索して追加、Esc で閉じる")
        } else if self.command_palette.open {
            ("コマンド検索（選択待ち）", "操作を選択、Esc で閉じる")
        } else if self.template_open {
            ("作品例を選択中", "作品例のダイアログを確認")
        } else if self.find_open {
            ("作品内検索", "ノード名を検索、Esc で閉じる")
        } else if self.help_open || self.help_window.open || self.shortcuts_open {
            ("ヘルプ表示中", "ヘルプを確認")
        } else if self.canvas.connecting.is_some() {
            ("配線接続中", "入力へ接続、Esc で中止")
        } else if typing {
            ("入力中", "入力欄の編集を完了してから操作")
        } else if self.canvas.selected.is_empty() {
            ("待機", "Tab / Ctrl+K でノードを追加")
        } else {
            ("待機", "Shift+F で選択範囲を表示")
        };
        OperationStatus {
            mode: self.workspace_mode.label(),
            focus: self.focus_mode,
            selection,
            operation,
            hint,
        }
    }

    pub(super) fn operation_statusbar(&self, ctx: &egui::Context) {
        let status = self.operation_status(ctx.wants_keyboard_input());
        // Separate the interaction guidance from calculation and diagnostic
        // controls, which retain their existing panel and priority.
        egui::TopBottomPanel::bottom("operation_status")
            .exact_height(26.)
            .frame(
                egui::Frame::new()
                    .fill(theme::status_bg())
                    .inner_margin(egui::Margin::symmetric(14, 3)),
            )
            .show(ctx, |ui| {
                status.paint(ui);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{PendingAction, WorkspaceMode};
    use crate::file_picker::{FilePicker, FileTask};
    use std::path::PathBuf;

    fn app(ctx: &egui::Context) -> NodesApp {
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")))
    }

    #[test]
    fn operation_status_modes_and_selection_follow_existing_state() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        app.canvas.selected.clear();
        for mode in WorkspaceMode::ALL {
            app.workspace_mode = mode;
            for focus in [false, true] {
                app.focus_mode = focus;
                let status = app.operation_status(false);
                assert_eq!(status.mode, mode.label());
                assert_eq!(status.focus, focus);
                assert_eq!(status.selection, "ノード未選択");
                assert_eq!(status.operation, "待機");
                assert!(status.hint.contains("Ctrl+K"));
                assert_eq!(status.text().contains("（集中）"), focus);
            }
        }
        let ids: Vec<_> = app
            .project
            .graph
            .nodes
            .iter()
            .take(2)
            .map(|n| n.id)
            .collect();
        assert_eq!(ids.len(), 2);
        app.canvas.select_only(ids[0]);
        assert_eq!(app.operation_status(false).selection, "ノード単一選択");
        app.canvas.selected.insert(ids[1]);
        let status = app.operation_status(false);
        assert_eq!(status.selection, "ノード複数選択");
        assert!(status.hint.contains("Shift+F"));
        assert_eq!(app.operation_status(true).operation, "入力中");
        assert!(!app.operation_status(true).hint.contains("Shift+F"));
        app.canvas.selected.clear();
        assert_eq!(app.operation_status(false).selection, "ノード未選択");
    }

    #[test]
    fn operation_status_priority_and_cancellation_use_live_flags() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        let id = app.project.graph.nodes[0].id;
        app.canvas.connecting = Some(id);
        assert_eq!(app.operation_status(false).operation, "配線接続中");
        app.command_palette.request_open();
        assert_eq!(
            app.operation_status(false).operation,
            "コマンド検索（選択待ち）"
        );
        app.command_palette.close();
        app.palette_open = true;
        app.wire_source = Some(id);
        assert_eq!(app.operation_status(false).operation, "接続先検索");
        app.confirm_action = Some(PendingAction::New);
        assert_eq!(
            app.operation_status(false).operation,
            "未保存の変更を確認中"
        );
        app.confirm_action = None;
        app.file_picker = Some(FilePicker::new(
            FileTask::Save,
            std::env::temp_dir(),
            String::new(),
        ));
        assert_eq!(
            app.operation_status(false).operation,
            FileTask::Save.title()
        );
        app.file_picker = None;
        assert_eq!(app.operation_status(false).operation, "接続先検索");
        app.wire_source = None;
        assert_eq!(app.operation_status(false).operation, "ノード検索");
        app.palette_open = false;
        assert_eq!(app.operation_status(false).operation, "配線接続中");
        app.canvas.connecting = None;
        assert_eq!(app.operation_status(false).operation, "待機");
        app.stl_export.open_dialog();
        assert_eq!(app.operation_status(false).operation, "STL 書き出し設定");
    }

    #[test]
    fn operation_status_label_stays_in_width_and_keeps_snapshot() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        app.workspace_mode = WorkspaceMode::Parametric;
        app.command_palette.request_open();
        let status = app.operation_status(false);
        let full = status.text();
        for width in [320., 800., 1400.] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 400.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let available = ui.available_rect_before_wrap();
                        let response = status.paint(ui);
                        assert!(response.rect.right() <= available.right() + 1.);
                    });
                },
            );
        }
        assert_eq!(app.operation_status(false).text(), full);
        assert!(full.contains("コマンド検索（選択待ち）"));
        assert!(full.contains("パラメトリック設計"));
        assert!(app.command_palette.open);
    }
}
