//! Keyboard-first search for application operations.
//!
//! This palette deliberately does not know about node kinds: the existing node
//! search (Tab / Ctrl+K) keeps that job. Here the registry, ranking and
//! keyboard state are pure so they can be tested without an event loop, while
//! `show` paints one centered egui window.

use crate::theme;
use crate::ui_polish::{CommandSearchIndex, normalize};
use eframe::egui::{self, Align2, Color32, FontId, Sense};
use std::cell::RefCell;
use std::sync::OnceLock;

/// State of the application that decides which operations are available.
///
/// The palette only reads this snapshot, so an action never executes against
/// half-updated UI state.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppCommandContext {
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    pub stale: bool,
    pub step_export_ready: bool,
}

/// What the application should do after the palette closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandAction {
    NewProject,
    OpenProject,
    SaveProject,
    SaveProjectAs,
    SaveProjectCopy,
    ExportStl,
    ExportStep,
    Export3dm,
    Templates,
    Undo,
    Redo,
    Duplicate,
    Delete,
    DirectCad,
    FitAll,
    FitSelection,
    ToggleCanvasGrid,
    ToggleViewportGrid,
    ToggleWireframe,
    ToggleSnap,
    ViewTop,
    ViewFront,
    ViewRight,
    ViewIso,
    ToggleMinimap,
    ToggleLibrary,
    ToggleWorkspacePanel,
    ToggleInspector,
    ToggleFocusMode,
    ResetPanelLayout,
    PresentationMode,
    CycleTheme,
    Diagnostics,
    ControlPanel,
    ValuesWindow,
    HelpDictionary,
    HelpGettingStarted,
    Shortcuts,
    Tutorial,
}

/// One searchable operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Stable identifier; never serialized and safe for UI ids.
    pub id: &'static str,
    pub label_ja: &'static str,
    /// English names, Japanese readings and common aliases.
    pub keywords_en: &'static str,
    pub shortcut: Option<&'static str>,
    pub enabled: bool,
    /// Japanese explanation shown when `enabled` is false.
    pub disabled_reason: Option<&'static str>,
    pub action: CommandAction,
}

fn command(
    id: &'static str,
    label_ja: &'static str,
    keywords_en: &'static str,
    shortcut: Option<&'static str>,
    action: CommandAction,
) -> Command {
    Command {
        id,
        label_ja,
        keywords_en,
        shortcut,
        enabled: true,
        disabled_reason: None,
        action,
    }
}

fn disabled(mut item: Command, reason: &'static str) -> Command {
    item.enabled = false;
    item.disabled_reason = Some(reason);
    item
}

/// The curated registry order is also the empty-query order.
pub fn commands(context: &AppCommandContext) -> Vec<Command> {
    let export_reason = context.stale.then_some("形状の更新中は書き出せません");
    let step_reason = if context.stale {
        export_reason
    } else if context.step_export_ready {
        None
    } else {
        Some("STEP 書き出しノードを1つ選んでください")
    };
    let no_selection = (!context.has_selection).then_some("ノードを選んでください");
    let no_undo = (!context.can_undo).then_some("元に戻す操作はありません");
    let no_redo = (!context.can_redo).then_some("やり直す操作はありません");

    let mut list = vec![
        command(
            "project.new",
            "新規作品",
            "new project しんき あたらしい 作成",
            None,
            CommandAction::NewProject,
        ),
        command(
            "project.open",
            "作品を開く",
            "open load ひらく よみこみ 読み込み",
            Some("Ctrl+O"),
            CommandAction::OpenProject,
        ),
        command(
            "project.save",
            "保存",
            "save ほぞん きろく",
            Some("Ctrl+S"),
            CommandAction::SaveProject,
        ),
        command(
            "project.save_as",
            "名前を付けて保存",
            "save as saveas べつめい 別名保存",
            Some("Ctrl+Shift+S"),
            CommandAction::SaveProjectAs,
        ),
        command(
            "project.save_copy",
            "作品コピーを保存",
            "save copy savecopy コピー保存",
            None,
            CommandAction::SaveProjectCopy,
        ),
        command(
            "export.stl",
            "STL / OBJ / 3MF を書き出す",
            "export stl obj 3mf mesh 書き出し かきだし",
            None,
            CommandAction::ExportStl,
        ),
        command(
            "export.step",
            "STEP を書き出す",
            "export step 書き出し かきだし",
            None,
            CommandAction::ExportStep,
        ),
        command(
            "export.3dm",
            "3DM を書き出す",
            "export 3dm rhino 書き出し かきだし",
            None,
            CommandAction::Export3dm,
        ),
        command(
            "templates.open",
            "作品例からはじめる",
            "template example sample 作品例 テンプレート さくひんれい",
            None,
            CommandAction::Templates,
        ),
        command(
            "edit.undo",
            "元に戻す",
            "undo もどす",
            Some("Ctrl+Z"),
            CommandAction::Undo,
        ),
        command(
            "edit.redo",
            "やり直す",
            "redo やりなおす",
            Some("Ctrl+Y"),
            CommandAction::Redo,
        ),
        command(
            "edit.duplicate",
            "選択ノードを複製",
            "duplicate copy 複製 ふくせい",
            Some("Ctrl+D"),
            CommandAction::Duplicate,
        ),
        command(
            "edit.delete",
            "選択ノードを削除",
            "delete remove 削除 さくじょ",
            Some("Delete"),
            CommandAction::Delete,
        ),
        command(
            "cad.commands",
            "直接モデリング",
            "cad command direct modeling ちょくせつ モデリング コマンド",
            None,
            CommandAction::DirectCad,
        ),
        command(
            "view.fit",
            "全体表示",
            "fit zoom all 全体 ずーむ 画面",
            Some("F"),
            CommandAction::FitAll,
        ),
        command(
            "view.fit_selection",
            "選択範囲を表示",
            "fit selection zoom 選択 せんたく ずーむ",
            Some("Shift+F"),
            CommandAction::FitSelection,
        ),
        command(
            "view.canvas_grid",
            "キャンバスのグリッドを切り替える",
            "grid dot 格子 こうし グリッド 背景",
            None,
            CommandAction::ToggleCanvasGrid,
        ),
        command(
            "view.viewport_grid",
            "3D グリッドを切り替える",
            "3d grid floor グリッド 床 表示",
            None,
            CommandAction::ToggleViewportGrid,
        ),
        command(
            "view.wireframe",
            "ワイヤーフレーム表示を切り替える",
            "wireframe wire ワイヤー 線 表示",
            None,
            CommandAction::ToggleWireframe,
        ),
        command(
            "view.snap",
            "グリッドスナップを切り替える",
            "snap grid 吸着 すいちゃく スナップ",
            Some("Ctrl+Shift+G"),
            CommandAction::ToggleSnap,
        ),
        command(
            "view.top",
            "3D を上から見る",
            "top view plan 上面 平面 うえ 視点",
            None,
            CommandAction::ViewTop,
        ),
        command(
            "view.front",
            "3D を正面から見る",
            "front view 正面 しょうめん 視点",
            None,
            CommandAction::ViewFront,
        ),
        command(
            "view.right",
            "3D を右から見る",
            "right view side 右 みぎ 側面 視点",
            None,
            CommandAction::ViewRight,
        ),
        command(
            "view.iso",
            "3D を斜めから見る",
            "iso isometric perspective 斜め ななめ 等角 視点",
            None,
            CommandAction::ViewIso,
        ),
        command(
            "view.minimap",
            "ミニマップを切り替える",
            "minimap map 地図 ミニマップ",
            None,
            CommandAction::ToggleMinimap,
        ),
        command(
            "view.library",
            "ノードライブラリを切り替える",
            "library ライブラリ 一覧 表示",
            None,
            CommandAction::ToggleLibrary,
        ),
        command(
            "view.workspace",
            "3D と設定パネルを切り替える",
            "3d preview settings workspace 設定 プレビュー 表示",
            None,
            CommandAction::ToggleWorkspacePanel,
        ),
        command(
            "view.inspector",
            "詳細設定を切り替える",
            "inspector details 詳細 設定 表示",
            None,
            CommandAction::ToggleInspector,
        ),
        command(
            "view.focus",
            "ノード編集に集中",
            "focus 集中 しゅうちゅう 集中モード",
            None,
            CommandAction::ToggleFocusMode,
        ),
        command(
            "view.reset_panel_layout",
            "配置を初期化",
            "reset panel layout restore default パネル レイアウト 初期化 はいち",
            None,
            CommandAction::ResetPanelLayout,
        ),
        command(
            "view.presentation",
            "プレゼンテーション表示",
            "presentation プレゼン 発表 表示",
            None,
            CommandAction::PresentationMode,
        ),
        command(
            "view.theme",
            "テーマを切り替える",
            "theme light dark テーマ 色 ライト ダーク",
            None,
            CommandAction::CycleTheme,
        ),
        command(
            "window.diagnostics",
            "診断と処理時間",
            "diagnostics errors 診断 エラー 処理時間",
            None,
            CommandAction::Diagnostics,
        ),
        command(
            "window.control_panel",
            "操作盤",
            "control panel 操作盤 そうさばん パネル",
            None,
            CommandAction::ControlPanel,
        ),
        command(
            "window.values",
            "値を見る",
            "values data 値 あたい データ",
            None,
            CommandAction::ValuesWindow,
        ),
        command(
            "help.dictionary",
            "ノード辞典",
            "help dictionary f1 辞典 ヘルプ",
            Some("F1"),
            CommandAction::HelpDictionary,
        ),
        command(
            "help.getting_started",
            "はじめての使い方",
            "help guide 使い方 つかいかた はじめに",
            None,
            CommandAction::HelpGettingStarted,
        ),
        command(
            "help.shortcuts",
            "キーボードショートカット",
            "shortcuts keyboard ショートカット キー",
            Some("?"),
            CommandAction::Shortcuts,
        ),
        command(
            "help.tutorial",
            "5ステップで覚える",
            "tutorial learn 5 steps チュートリアル 練習 初心者",
            None,
            CommandAction::Tutorial,
        ),
    ];

    if let Some(reason) = export_reason {
        for id in ["export.stl", "export.3dm"] {
            if let Some(index) = list.iter().position(|item| item.id == id)
                && let Some(item) = list.get_mut(index)
            {
                *item = disabled(item.clone(), reason);
            }
        }
    }
    if let Some(reason) = step_reason
        && let Some(item) = list.iter_mut().find(|item| item.id == "export.step")
    {
        *item = disabled(item.clone(), reason);
    }
    for (id, reason) in [
        ("edit.undo", no_undo),
        ("edit.redo", no_redo),
        ("edit.duplicate", no_selection),
        ("edit.delete", no_selection),
        ("view.fit_selection", no_selection),
        ("window.values", no_selection),
    ] {
        if let Some(reason) = reason
            && let Some(item) = list.iter_mut().find(|item| item.id == id)
        {
            *item = disabled(item.clone(), reason);
        }
    }
    list
}

/// Score: exact label > label prefix > label substring > keyword > multi-token.
/// Higher is better; ties keep the registry order.
#[cfg(test)]
fn score(query: &str, item: &Command) -> Option<i32> {
    let label = normalize(item.label_ja);
    let keywords = normalize(item.keywords_en);
    let query = normalize(query);
    let query = query.trim();
    if query.is_empty() {
        return Some(0);
    }
    if label == query {
        return Some(500);
    }
    if label.starts_with(query) {
        return Some(400);
    }
    if label.contains(query) {
        return Some(300);
    }
    if keywords.split_whitespace().any(|word| word == query) {
        return Some(250);
    }
    if keywords.contains(query) {
        return Some(150);
    }
    let tokens: Vec<&str> = query.split_whitespace().collect();
    if tokens.len() > 1
        && tokens
            .iter()
            .all(|token| label.contains(token) || keywords.contains(token))
    {
        return Some(100);
    }
    None
}

const MAX_CACHED_COMMAND_QUERY_BYTES: usize = 512;

thread_local! {
    // One bounded entry per UI thread. Store row indices, never enabled flags.
    static LAST_COMMAND_QUERY: RefCell<Option<(String, Vec<usize>)>> = const { RefCell::new(None) };
}

fn indexed_results(query: &str, all: &[Command]) -> Vec<Command> {
    static INDEX: OnceLock<CommandSearchIndex> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        CommandSearchIndex::new(all.iter().map(|item| (item.label_ja, item.keywords_en)))
    });
    let collect = |rows: &[usize]| rows.iter().map(|&row| all[row].clone()).collect();
    if query.len() > MAX_CACHED_COMMAND_QUERY_BYTES {
        return collect(&index.rank_desktop(normalize(query).trim()));
    }
    LAST_COMMAND_QUERY.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((previous, rows)) = cache.as_ref()
            && previous == query
        {
            return collect(rows);
        }
        let rows = index.rank_desktop(normalize(query).trim());
        let results = collect(&rows);
        *cache = Some((query.to_owned(), rows));
        results
    })
}

/// The palette state. `cursor` indexes the currently filtered result list.
#[derive(Clone, Debug, Default)]
pub struct CommandPalette {
    pub open: bool,
    pub query: String,
    pub cursor: usize,
    /// True while an IME preedit is active; Enter then commits text, not a row.
    pub ime_composing: bool,
    /// Set by `request_open` so the text field takes focus on the next frame.
    pub focus_requested: bool,
}

/// A deterministic keyboard result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteOutcome {
    None,
    Moved,
    Closed,
    Execute(CommandAction),
}

/// Keyboard keys the palette owns while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteKey {
    Up,
    Down,
    Enter,
    Escape,
}

impl CommandPalette {
    pub fn request_open(&mut self) {
        self.open = true;
        self.query.clear();
        self.cursor = 0;
        self.ime_composing = false;
        self.focus_requested = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.ime_composing = false;
    }

    /// Filter and rank the registry. The empty query returns the curated order.
    pub fn results(&self, context: &AppCommandContext) -> Vec<Command> {
        let all = commands(context);
        if self.query.trim().is_empty() {
            return all;
        }
        indexed_results(&self.query, &all)
    }

    /// Wrap the cursor inside `count` rows.
    pub fn move_cursor(&mut self, delta: isize, count: usize) {
        if count == 0 {
            self.cursor = 0;
            return;
        }
        let count = count as isize;
        let next = (self.cursor as isize + delta).rem_euclid(count);
        self.cursor = next as usize;
    }

    /// Apply one key without touching egui. Called by `show` after IME tracking.
    pub fn handle_key(&mut self, key: PaletteKey, results: &[Command]) -> PaletteOutcome {
        if self.ime_composing {
            // The IME owns Enter (and candidate selection) during composition.
            return PaletteOutcome::None;
        }
        match key {
            PaletteKey::Escape => {
                self.close();
                PaletteOutcome::Closed
            }
            PaletteKey::Down => {
                self.move_cursor(1, results.len());
                PaletteOutcome::Moved
            }
            PaletteKey::Up => {
                self.move_cursor(-1, results.len());
                PaletteOutcome::Moved
            }
            PaletteKey::Enter => {
                let Some(item) = results.get(self.cursor) else {
                    return PaletteOutcome::None;
                };
                if !item.enabled {
                    return PaletteOutcome::None;
                }
                self.close();
                PaletteOutcome::Execute(item.action)
            }
        }
    }

    fn track_ime(&mut self, ctx: &egui::Context) -> bool {
        let mut seen = false;
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Ime(event) = event {
                    seen = true;
                    match event {
                        egui::ImeEvent::Preedit(text) => self.ime_composing = !text.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                            self.ime_composing = false;
                        }
                        egui::ImeEvent::Enabled => {}
                    }
                }
            }
        });
        seen
    }

    /// Paint the window and return an action chosen by Enter or a click.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        context: &AppCommandContext,
    ) -> Option<CommandAction> {
        if !self.open {
            self.ime_composing = false;
            return None;
        }
        let ime_event = self.track_ime(ctx);
        let composing = ime_event || self.ime_composing;
        let escape = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let down = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
        let up = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        let enter =
            !composing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));

        let mut open = true;
        let mut chosen = None;
        let width = (ctx.content_rect().width() - 80.0).clamp(180.0, 560.0);
        let list_height = (ctx.content_rect().height() * 0.5).clamp(140.0, 400.0);
        let mut scroll_to_cursor = self.focus_requested;
        egui::Window::new("コマンド検索")
            .id(egui::Id::new("command_palette_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(width)
            .max_width(width)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, -24.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(theme::toolbar_bg())
                    .corner_radius(10)
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.label(theme::small(
                    "操作を検索します。ノードの追加は Tab / Ctrl+K の検索を使います。",
                ));
                ui.add_space(4.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(egui::Id::new("command_palette_query"))
                        .hint_text("例: 保存 / 書き出し / 3dm / 診断")
                        .char_limit(120)
                        .desired_width(f32::INFINITY),
                );
                if self.focus_requested {
                    response.request_focus();
                    self.focus_requested = false;
                }
                // Filter after the text edit so the visible rows never describe the
                // previous query. Do not activate any row on a query-changing frame.
                let query_changed = response.changed();
                let results = self.results(context);
                if query_changed {
                    self.cursor = 0;
                    scroll_to_cursor = true;
                } else {
                    if escape {
                        self.handle_key(PaletteKey::Escape, &results);
                    }
                    if down {
                        self.handle_key(PaletteKey::Down, &results);
                        scroll_to_cursor = true;
                    }
                    if up {
                        self.handle_key(PaletteKey::Up, &results);
                        scroll_to_cursor = true;
                    }
                    if enter
                        && let PaletteOutcome::Execute(action) =
                            self.handle_key(PaletteKey::Enter, &results)
                    {
                        chosen = Some(action);
                    }
                }
                self.cursor = self.cursor.min(results.len().saturating_sub(1));
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::small(format!(
                        "{} 件 · ↑↓ で選択 / Enter で実行 / Esc で閉じる",
                        results.len()
                    )));
                    ui.label(theme::small("Ctrl+Shift+P"));
                });
                ui.separator();
                let reduced_motion = theme::reduce_motion(ctx);
                // egui retains prior scroll animation targets by ID even when
                // animated(false) is set later. Do not import them after a
                // preference switch.
                let rows_id = if reduced_motion {
                    "command_palette_rows_reduced_motion"
                } else {
                    "command_palette_rows"
                };
                egui::ScrollArea::vertical()
                    .id_salt(rows_id)
                    .animated(!reduced_motion)
                    .max_height(list_height)
                    .show(ui, |ui| {
                        for (index, item) in results.iter().enumerate() {
                            // Stable command IDs prevent a pointer gesture on one row
                            // from being reused by another row after filtering.
                            let row = ui
                                .push_id(item.id, |ui| command_row(ui, item, index == self.cursor))
                                .inner;
                            if index == self.cursor && scroll_to_cursor {
                                row.scroll_to_me(Some(egui::Align::Center));
                            }
                            if row.clicked() && item.enabled && !query_changed && !composing {
                                chosen = Some(item.action);
                            }
                        }
                        if results.is_empty() {
                            ui.add_space(8.0);
                            ui.colored_label(theme::muted(), "一致する操作がありません");
                            ui.label(theme::small(
                                "短い言葉で試してください。例: 保存、書き出し、3dm、診断",
                            ));
                        }
                    });
            });

        if let Some(action) = chosen {
            self.close();
            return Some(action);
        }
        if !open || escape {
            self.close();
        }
        None
    }
}

/// Shortcut gate shared with `app.rs`: text fields and other modals win.
pub fn shortcut_allowed(app_focused: bool, wants_keyboard_input: bool, modal_open: bool) -> bool {
    app_focused && !wants_keyboard_input && !modal_open
}

fn command_row(ui: &mut egui::Ui, item: &Command, selected: bool) -> egui::Response {
    let has_reason = item.disabled_reason.is_some();
    let height = if has_reason { 42.0 } else { 30.0 };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    if ui.is_rect_visible(rect) {
        let background = if selected {
            theme::BTN_ON
        } else if response.hovered() && item.enabled {
            theme::MELT_HOVER
        } else {
            Color32::TRANSPARENT
        };
        if background != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 6, background);
        }
        let color = if item.enabled {
            theme::ink()
        } else {
            theme::muted()
        };
        let label_y = if has_reason {
            rect.top() + 14.0
        } else {
            rect.center().y
        };
        // A narrow or high-DPI viewport must not draw a keyboard shortcut
        // over the operation name. Clip the text to the row and show the
        // shortcut in the tooltip when the two labels cannot fit together.
        let content = rect.shrink2(egui::vec2(9.0, 0.0));
        let painter = ui.painter().with_clip_rect(content);
        let label_font = FontId::proportional(13.0);
        let label_width = painter
            .layout_no_wrap(item.label_ja.to_owned(), label_font.clone(), color)
            .size()
            .x;
        painter.text(
            egui::pos2(content.left(), label_y),
            Align2::LEFT_CENTER,
            item.label_ja,
            label_font,
            color,
        );
        if let Some(shortcut) = item.shortcut {
            let font = FontId::monospace(10.5);
            let shortcut_width = painter
                .layout_no_wrap(shortcut.to_owned(), font.clone(), theme::muted())
                .size()
                .x;
            if shortcut_fits(content.width(), label_width, shortcut_width) {
                painter.text(
                    egui::pos2(content.right(), label_y),
                    Align2::RIGHT_CENTER,
                    shortcut,
                    font,
                    theme::muted(),
                );
            }
        }
        if let Some(reason) = item.disabled_reason {
            painter.text(
                egui::pos2(rect.left() + 9.0, rect.top() + 30.0),
                Align2::LEFT_CENTER,
                reason,
                FontId::proportional(10.5),
                theme::muted(),
            );
        }
    }
    let response = response.on_hover_cursor(if item.enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::NotAllowed
    });
    let mut tooltip = item.label_ja.to_owned();
    if let Some(shortcut) = item.shortcut {
        tooltip.push('\n');
        tooltip.push_str(shortcut);
    }
    if let Some(reason) = item.disabled_reason {
        tooltip.push('\n');
        tooltip.push_str(reason);
    }
    response.on_hover_text(tooltip)
}

fn shortcut_fits(width: f32, label_width: f32, shortcut_width: f32) -> bool {
    label_width + shortcut_width + 12.0 <= width
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_context() -> AppCommandContext {
        AppCommandContext {
            can_undo: true,
            can_redo: true,
            has_selection: true,
            step_export_ready: true,
            ..AppCommandContext::default()
        }
    }

    fn ids(items: &[Command]) -> Vec<&'static str> {
        items.iter().map(|item| item.id).collect()
    }

    fn legacy_results(query: &str, context: &AppCommandContext) -> Vec<Command> {
        let all = commands(context);
        if query.trim().is_empty() {
            return all;
        }
        let mut scored: Vec<_> = all
            .into_iter()
            .enumerate()
            .filter_map(|(index, item)| score(query, &item).map(|value| (value, index, item)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, item)| item).collect()
    }

    #[test]
    fn command_index_preserves_full_results_and_live_context() {
        let queries = [
            "",
            "　",
            "保存",
            "ＳＡＶＥ",
            "sa",
            "ほぞん",
            "グリッド",
            "ぐりっど",
            "export stl",
            "3dm",
            "書き出し step",
            "fit selection",
            "診断",
            "undo",
            "redo",
            "delete",
            "値",
            "not-found",
            "savve",
        ];
        // Every possible combination of the existing availability flags.
        for mask in 0..32 {
            let context = AppCommandContext {
                can_undo: mask & 1 != 0,
                can_redo: mask & 2 != 0,
                has_selection: mask & 4 != 0,
                stale: mask & 8 != 0,
                step_export_ready: mask & 16 != 0,
            };
            for query in queries {
                let palette = CommandPalette {
                    query: query.into(),
                    ..CommandPalette::default()
                };
                let expected = legacy_results(query, &context);
                assert_eq!(palette.results(&context), expected, "{query}: {mask}");
                assert_eq!(
                    palette.results(&context),
                    expected,
                    "cached {query}: {mask}"
                );
            }
        }
        let palette = CommandPalette {
            query: "undo".into(),
            ..CommandPalette::default()
        };
        assert!(palette.results(&sample_context())[0].enabled);
        assert!(!palette.results(&AppCommandContext::default())[0].enabled);
    }

    #[test]
    fn command_index_preserves_partial_matches_and_bounds_cache() {
        let context = sample_context();
        for command in commands(&context) {
            for field in [command.label_ja, command.keywords_en] {
                let normalized = normalize(field);
                for token in normalized.split_whitespace() {
                    for (offset, _) in token.char_indices() {
                        let query = &token[offset..];
                        let palette = CommandPalette {
                            query: query.into(),
                            ..CommandPalette::default()
                        };
                        assert_eq!(
                            palette.results(&context),
                            legacy_results(query, &context),
                            "{query}",
                        );
                        if offset > 0 {
                            let query = &token[..offset];
                            let palette = CommandPalette {
                                query: query.into(),
                                ..CommandPalette::default()
                            };
                            assert_eq!(palette.results(&context), legacy_results(query, &context));
                        }
                    }
                }
            }
        }
        let palette = CommandPalette {
            query: "x".repeat(MAX_CACHED_COMMAND_QUERY_BYTES + 1),
            ..CommandPalette::default()
        };
        assert_eq!(
            palette.results(&context),
            legacy_results(&palette.query, &context)
        );
        LAST_COMMAND_QUERY.with(|cache| {
            assert!(
                cache
                    .borrow()
                    .as_ref()
                    .is_none_or(|(query, _)| query.len() <= MAX_CACHED_COMMAND_QUERY_BYTES)
            );
        });
    }

    #[test]
    #[ignore = "informational timing; run with --release --ignored --nocapture"]
    fn desktop_command_search_benchmark() {
        use crate::ui_polish::command_search_timing_summary;
        use std::hint::black_box;
        use std::time::Instant;
        let context = sample_context();
        let queries = [
            "s",
            "sa",
            "save",
            "保存",
            "ほぞん",
            "ＳＴＬ",
            "書き出し step",
            "Grid",
            "診断",
            "zzz",
        ];
        let mut palette = CommandPalette {
            query: "save".into(),
            ..CommandPalette::default()
        };
        let init = Instant::now();
        let _ = black_box(palette.results(&context));
        println!("desktop first lookup: {}ns", init.elapsed().as_nanos());
        let mut old = Vec::new();
        let mut indexed = Vec::new();
        let mut cached = Vec::new();
        for _ in 0..200 {
            for query in queries {
                palette.query = query.into();
                let start = Instant::now();
                let expected = black_box(legacy_results(black_box(query), &context));
                old.push(start.elapsed().as_nanos());
                let start = Instant::now();
                let actual = black_box(palette.results(black_box(&context)));
                indexed.push(start.elapsed().as_nanos());
                let start = Instant::now();
                let hit = black_box(palette.results(black_box(&context)));
                cached.push(start.elapsed().as_nanos());
                assert_eq!(actual, expected);
                assert_eq!(hit, expected);
            }
        }
        command_search_timing_summary("desktop full scan", &mut old);
        command_search_timing_summary("desktop changed query", &mut indexed);
        command_search_timing_summary("desktop same query", &mut cached);
    }

    #[test]
    fn ids_and_labels_are_unique_and_actions_are_stable() {
        let items = commands(&sample_context());
        let mut seen_ids = std::collections::BTreeSet::new();
        let mut seen_labels = std::collections::BTreeSet::new();
        for item in &items {
            assert!(seen_ids.insert(item.id), "duplicate id: {}", item.id);
            assert!(
                seen_labels.insert(item.label_ja),
                "duplicate label: {}",
                item.label_ja
            );
        }
        let again = commands(&sample_context());
        assert_eq!(ids(&items), ids(&again));
        assert!(items.iter().all(|item| !item.label_ja.is_empty()));
    }

    #[test]
    fn japanese_and_english_queries_rank_the_expected_operation_first() {
        let context = sample_context();
        for (query, expected) in [
            ("保存", "project.save"),
            ("save", "project.save"),
            ("名前を付けて保存", "project.save_as"),
            ("コピー保存", "project.save_copy"),
            ("save copy", "project.save_copy"),
            ("書き出し", "export.stl"),
            ("export", "export.stl"),
            ("3dm", "export.3dm"),
            ("診断", "window.diagnostics"),
            ("テーマ", "view.theme"),
            ("配置を初期化", "view.reset_panel_layout"),
            ("reset panel layout", "view.reset_panel_layout"),
            ("Grid", "view.canvas_grid"),
            ("上から", "view.top"),
            ("front", "view.front"),
            ("iso", "view.iso"),
        ] {
            let palette = CommandPalette {
                query: query.into(),
                ..CommandPalette::default()
            };
            let results = palette.results(&context);
            assert_eq!(
                results.first().map(|item| item.id),
                Some(expected),
                "query {query}"
            );
        }
    }

    #[test]
    fn prefix_ranks_above_substring_and_ties_keep_registry_order() {
        let context = sample_context();
        let palette = CommandPalette {
            query: "作品".into(),
            ..CommandPalette::default()
        };
        let results = palette.results(&context);
        assert_eq!(results.first().map(|item| item.id), Some("project.open"));
        let open = results
            .iter()
            .position(|item| item.id == "project.open")
            .unwrap_or(usize::MAX);
        let new = results
            .iter()
            .position(|item| item.id == "project.new")
            .unwrap_or(usize::MAX);
        assert!(open < new, "prefix match must beat substring match");
    }

    #[test]
    fn empty_query_returns_the_curated_order_and_stays_stable() {
        let context = sample_context();
        let palette = CommandPalette::default();
        let first = palette.results(&context);
        let second = palette.results(&context);
        assert_eq!(ids(&first), ids(&second));
        assert_eq!(first.first().map(|item| item.id), Some("project.new"));
        assert_eq!(first.last().map(|item| item.id), Some("help.tutorial"));
    }

    #[test]
    fn disabled_operations_carry_a_japanese_reason() {
        let context = AppCommandContext::default();
        let items = commands(&context);
        let undo = items
            .iter()
            .find(|item| item.id == "edit.undo")
            .expect("undo exists");
        assert!(!undo.enabled);
        assert_eq!(undo.disabled_reason, Some("元に戻す操作はありません"));
        let step = items
            .iter()
            .find(|item| item.id == "export.step")
            .expect("step export exists");
        assert!(!step.enabled);
        assert_eq!(
            step.disabled_reason,
            Some("STEP 書き出しノードを1つ選んでください")
        );
        let values = items
            .iter()
            .find(|item| item.id == "window.values")
            .expect("values exists");
        assert!(!values.enabled);
        assert_eq!(values.disabled_reason, Some("ノードを選んでください"));
    }

    #[test]
    fn stale_exports_are_disabled_with_a_reason() {
        let context = AppCommandContext {
            stale: true,
            ..sample_context()
        };
        let items = commands(&context);
        for id in ["export.stl", "export.step", "export.3dm"] {
            let item = items
                .iter()
                .find(|item| item.id == id)
                .expect("export exists");
            assert!(!item.enabled, "{id} must stay disabled while stale");
            assert_eq!(item.disabled_reason, Some("形状の更新中は書き出せません"));
        }
    }

    #[test]
    fn keyboard_moves_wrap_and_enter_executes_the_selected_action() {
        let context = sample_context();
        let items = commands(&context);
        let mut palette = CommandPalette::default();
        palette.request_open();
        assert_eq!(
            palette.handle_key(PaletteKey::Down, &items),
            PaletteOutcome::Moved
        );
        assert_eq!(palette.cursor, 1);
        assert_eq!(
            palette.handle_key(PaletteKey::Up, &items),
            PaletteOutcome::Moved
        );
        assert_eq!(palette.cursor, 0);
        assert_eq!(
            palette.handle_key(PaletteKey::Up, &items),
            PaletteOutcome::Moved
        );
        assert_eq!(palette.cursor, items.len() - 1);
        assert_eq!(
            palette.handle_key(PaletteKey::Enter, &items),
            PaletteOutcome::Execute(CommandAction::Tutorial)
        );
        assert!(!palette.open);
    }

    #[test]
    fn escape_closes_and_ime_enter_never_executes() {
        let context = sample_context();
        let items = commands(&context);
        let mut palette = CommandPalette::default();
        palette.request_open();
        palette.ime_composing = true;
        assert_eq!(
            palette.handle_key(PaletteKey::Enter, &items),
            PaletteOutcome::None
        );
        assert!(palette.open, "IME composition must not close the palette");
        palette.ime_composing = false;
        assert_eq!(
            palette.handle_key(PaletteKey::Escape, &items),
            PaletteOutcome::Closed
        );
        assert!(!palette.open);
    }

    #[test]
    fn disabled_rows_do_not_execute_and_cursor_stays_in_range() {
        let context = AppCommandContext::default();
        let items = commands(&context);
        let mut palette = CommandPalette::default();
        palette.request_open();
        if let Some(index) = items.iter().position(|item| item.id == "edit.undo") {
            palette.cursor = index;
            assert_eq!(
                palette.handle_key(PaletteKey::Enter, &items),
                PaletteOutcome::None
            );
            assert!(palette.open);
        }
        palette.cursor = items.len().saturating_sub(1);
        palette.move_cursor(1, items.len());
        assert_eq!(palette.cursor, 0);
        palette.move_cursor(1, 0);
        assert_eq!(palette.cursor, 0);
    }

    #[test]
    fn shortcut_gate_rejects_text_fields_and_modals() {
        assert!(shortcut_allowed(true, false, false));
        assert!(!shortcut_allowed(true, true, false));
        assert!(!shortcut_allowed(true, false, true));
        assert!(!shortcut_allowed(false, false, false));
    }

    fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_text(shape, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn headless_palette_renders_matching_rows() {
        theme::set_mode(theme::Mode::Melt);
        let ctx = egui::Context::default();
        let mut palette = CommandPalette {
            open: true,
            query: "保存".into(),
            focus_requested: true,
            ..CommandPalette::default()
        };
        let context = sample_context();
        let frame = |palette: &mut CommandPalette| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    palette.show(ctx, &context);
                },
            )
        };
        let first = frame(&mut palette);
        let mut texts = Vec::new();
        for clipped in &first.shapes {
            collect_text(&clipped.shape, &mut texts);
        }
        if !texts.iter().any(|text| text.contains("保存")) {
            let second = frame(&mut palette);
            for clipped in &second.shapes {
                collect_text(&clipped.shape, &mut texts);
            }
        }
        assert!(
            texts.iter().any(|text| text == "保存"),
            "the save row must be visible: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text.contains("名前を付けて保存")),
            "the save-as row must be visible: {texts:?}"
        );
        assert!(!texts.iter().any(|text| text.contains("一致する")));
    }

    #[test]
    fn reduced_motion_reveals_wrapped_keyboard_selection_without_scroll_tween() {
        fn visible(output: &egui::FullOutput, expected: &str) -> bool {
            fn contains(clip: egui::Rect, shape: &egui::Shape, expected: &str) -> bool {
                match shape {
                    egui::Shape::Text(text) => {
                        text.galley.text() == expected
                            && clip.contains(text.pos + text.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().any(|shape| contains(clip, shape, expected))
                    }
                    _ => false,
                }
            }
            output
                .shapes
                .iter()
                .any(|shape| contains(shape.clip_rect, &shape.shape, expected))
        }
        fn probe(enabled: bool) -> (bool, bool) {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            theme::set_reduce_motion(&ctx, enabled);
            let context = sample_context();
            let mut palette = CommandPalette::default();
            palette.request_open();
            let items = palette.results(&context);
            let last = items
                .last()
                .expect("palette must contain commands")
                .label_ja;
            let frame = |palette: &mut CommandPalette, time, events| {
                ctx.run(
                    egui::RawInput {
                        time: Some(time),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(530., 320.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| assert_eq!(palette.show(ctx, &context), None),
                )
            };
            for time in [0., 0.01, 0.02] {
                assert!(!visible(&frame(&mut palette, time, vec![]), last));
            }
            let key = |pressed| egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: Some(egui::Key::ArrowUp),
                modifiers: egui::Modifiers::NONE,
                pressed,
                repeat: false,
            };
            frame(&mut palette, 0.03, vec![key(true)]);
            assert_eq!(palette.cursor, items.len() - 1);
            // Both branches redraw on the next frame. 1 ms is far earlier than
            // egui's default scroll rendezvous, not a wall-clock estimate.
            let immediate = visible(&frame(&mut palette, 0.031, vec![key(false)]), last);
            let _ = frame(&mut palette, 0.499, vec![]);
            let settled = visible(&frame(&mut palette, 0.5, vec![]), last);
            (immediate, settled)
        }
        assert_eq!(
            probe(false),
            (false, true),
            "default smooth scroll must stay"
        );
        assert_eq!(
            probe(true),
            (true, true),
            "reduced motion should reveal at next draw"
        );
    }

    #[test]
    fn closing_and_reopening_after_switch_does_not_keep_old_smooth_scroll_target() {
        fn visible(output: &egui::FullOutput, expected: &str) -> bool {
            fn contains(clip: egui::Rect, shape: &egui::Shape, expected: &str) -> bool {
                match shape {
                    egui::Shape::Text(text) => {
                        text.galley.text() == expected
                            && clip.contains(text.pos + text.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().any(|shape| contains(clip, shape, expected))
                    }
                    _ => false,
                }
            }
            output
                .shapes
                .iter()
                .any(|shape| contains(shape.clip_rect, &shape.shape, expected))
        }
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        theme::set_reduce_motion(&ctx, false);
        let context = sample_context();
        let mut palette = CommandPalette::default();
        palette.request_open();
        let items = palette.results(&context);
        let first = items[0].label_ja;
        let last = items.last().unwrap().label_ja;
        let frame = |palette: &mut CommandPalette, time, events| {
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(530., 320.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| assert_eq!(palette.show(ctx, &context), None),
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for time in [0., 0.01, 0.02] {
            frame(&mut palette, time, vec![]);
        }
        frame(&mut palette, 0.03, vec![key(egui::Key::ArrowUp, true)]);
        assert_eq!(palette.cursor, items.len() - 1);
        frame(
            &mut palette,
            0.031,
            vec![key(egui::Key::ArrowUp, false), key(egui::Key::Escape, true)],
        );
        assert!(!palette.open);
        frame(&mut palette, 0.032, vec![key(egui::Key::Escape, false)]);
        // Match the Getting Started setting write's in-memory effect without
        // touching real user settings. Keep the same egui context and layout.
        theme::set_reduce_motion(&ctx, true);
        palette.request_open();
        frame(&mut palette, 0.04, vec![]);
        let early = frame(&mut palette, 0.045, vec![]);
        frame(&mut palette, 0.5, vec![]);
        let late = frame(&mut palette, 0.51, vec![]);
        assert_eq!(palette.cursor, 0);
        assert_eq!(
            (
                visible(&early, first),
                visible(&late, first),
                visible(&late, last)
            ),
            (true, true, false),
            "a reopened reduced-motion palette must retain the first row, not the old target",
        );

        frame(&mut palette, 0.52, vec![key(egui::Key::ArrowUp, true)]);
        let reduced_last = frame(&mut palette, 0.521, vec![key(egui::Key::ArrowUp, false)]);
        assert_eq!(palette.cursor, items.len() - 1);
        assert!(visible(&reduced_last, last));

        frame(&mut palette, 0.53, vec![key(egui::Key::Escape, true)]);
        assert!(!palette.open);
        frame(&mut palette, 0.531, vec![key(egui::Key::Escape, false)]);
        theme::set_reduce_motion(&ctx, false);
        palette.request_open();
        frame(&mut palette, 0.54, vec![]);
        frame(&mut palette, 0.9, vec![]);
        let settled_default = frame(&mut palette, 0.91, vec![]);
        assert_eq!(palette.cursor, 0);
        assert!(visible(&settled_default, first));
        assert!(!visible(&settled_default, last));

        frame(&mut palette, 0.92, vec![key(egui::Key::ArrowUp, true)]);
        let default_early = frame(&mut palette, 0.921, vec![key(egui::Key::ArrowUp, false)]);
        assert_eq!(palette.cursor, items.len() - 1);
        assert!(
            !visible(&default_early, last),
            "turning motion back on should retain the tween"
        );
        frame(&mut palette, 1.3, vec![]);
        let default_late = frame(&mut palette, 1.31, vec![]);
        assert!(visible(&default_late, last));
    }

    #[test]
    fn shortcut_never_overlaps_the_command_name() {
        assert!(shortcut_fits(200.0, 90.0, 70.0));
        assert!(!shortcut_fits(160.0, 90.0, 70.0));
        assert!(shortcut_fits(172.0, 90.0, 70.0));
        assert!(!shortcut_fits(40.0, 90.0, 70.0));
    }

    #[test]
    fn headless_palette_filters_during_the_text_input_frame() {
        let ctx = egui::Context::default();
        let mut palette = CommandPalette::default();
        palette.request_open();
        let context = sample_context();
        let input = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 560.0),
            )),
            events,
            ..Default::default()
        };
        for _ in 0..2 {
            let _ = ctx.run(input(vec![]), |ctx| {
                assert!(palette.show(ctx, &context).is_none());
            });
        }
        let output = ctx.run(input(vec![egui::Event::Text("保存".into())]), |ctx| {
            assert!(palette.show(ctx, &context).is_none());
        });
        assert_eq!(palette.query, "保存");
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|text| text == "名前を付けて保存"),
            "new results must appear immediately: {texts:?}"
        );
        assert_eq!(palette.cursor, 0);
        assert!(palette.open);
    }

    #[test]
    fn headless_palette_shows_the_empty_state() {
        theme::set_mode(theme::Mode::Melt);
        let ctx = egui::Context::default();
        let mut palette = CommandPalette {
            open: true,
            query: "zzzzz".into(),
            focus_requested: true,
            ..CommandPalette::default()
        };
        let context = sample_context();
        let frame = |palette: &mut CommandPalette| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    palette.show(ctx, &context);
                },
            )
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = frame(&mut palette);
            for clipped in &output.shapes {
                collect_text(&clipped.shape, &mut texts);
            }
            if texts.iter().any(|text| text == "一致する操作がありません") {
                break;
            }
        }
        assert!(
            texts.iter().any(|text| text == "一致する操作がありません"),
            "empty state must be visible: {texts:?}"
        );
    }
}
