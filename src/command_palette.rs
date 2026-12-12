//! Keyboard-first search for application operations.
//!
//! This palette deliberately does not know about node kinds: the existing node
//! search (Tab / Ctrl+K) keeps that job. Here the registry, ranking and
//! keyboard state are pure so they can be tested without an event loop, while
//! `show` paints one centered egui window.

use crate::theme;
use crate::ui_polish::normalize;
use eframe::egui::{self, Align2, Color32, FontId, Sense};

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
    ExportStl,
    ExportStep,
    Export3dm,
    Templates,
    Undo,
    Redo,
    Duplicate,
    Delete,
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
            "view.fit",
            "全体表示",
            "fit zoom all 全体 ずーむ 画面",
            Some("F"),
            CommandAction::FitAll,
        ),
        command(
            "view.fit_selection",
            "選択にズーム",
            "fit selection zoom 選択 せんたく ずーむ",
            Some("Shift+F"),
            CommandAction::FitSelection,
        ),
        command(
            "view.canvas_grid",
            "キャンバスの格子を切り替える",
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
            "ワイヤー表示を切り替える",
            "wireframe wire ワイヤー 線 表示",
            None,
            CommandAction::ToggleWireframe,
        ),
        command(
            "view.snap",
            "格子に吸着を切り替える",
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
    /// Widget that owned keyboard focus before the search field opened.
    previous_focus: Option<egui::Id>,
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
        self.previous_focus = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.ime_composing = false;
        self.focus_requested = false;
    }

    /// Filter and rank the registry. The empty query returns the curated order.
    pub fn results(&self, context: &AppCommandContext) -> Vec<Command> {
        let all = commands(context);
        if self.query.trim().is_empty() {
            return all;
        }
        let mut scored: Vec<(i32, usize, Command)> = all
            .into_iter()
            .enumerate()
            .filter_map(|(index, item)| score(&self.query, &item).map(|value| (value, index, item)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, item)| item).collect()
    }

    /// Wrap the cursor inside `count` rows.
    pub fn move_cursor(&mut self, delta: isize, count: usize) {
        if count == 0 {
            self.cursor = 0;
            return;
        }
        // A previous filter may have shortened the list before navigation.
        self.cursor %= count;
        let count = count as isize;
        let next = (self.cursor as isize + delta).rem_euclid(count);
        self.cursor = next as usize;
    }

    /// Apply one key without touching egui. Called by `show` after IME tracking.
    pub fn handle_key(&mut self, key: PaletteKey, results: &[Command]) -> PaletteOutcome {
        if !self.open || self.ime_composing {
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
                self.cursor = self.cursor.min(results.len().saturating_sub(1));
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
        if self.focus_requested {
            self.previous_focus = ctx.memory(|memory| memory.focused());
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
        let width = (ctx.content_rect().width() - 80.0).clamp(320.0, 560.0);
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
                // The text edit must finish before filtering and handling Enter.
                // Otherwise Enter can execute a row from the previous query.
                let query_changed = response.changed();
                let results = self.results(context);
                if query_changed {
                    self.cursor = 0;
                    scroll_to_cursor = true;
                }
                if escape {
                    self.handle_key(PaletteKey::Escape, &results);
                } else if !query_changed {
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
                ui.horizontal(|ui| {
                    ui.label(theme::small(format!(
                        "{} 件 · ↑↓ で選択 / Enter で実行 / Esc で閉じる",
                        results.len()
                    )));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(theme::small("Ctrl+Shift+P"));
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("command_palette_rows")
                    .max_height(list_height)
                    .show(ui, |ui| {
                        for (index, item) in results.iter().enumerate() {
                            let row = command_row(ui, item, index == self.cursor);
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

        if chosen.is_some() || !open || escape {
            self.close();
            // Return focus to the previous widget, or release the search field
            // so normal application shortcuts work again after Escape.
            let previous = self.previous_focus.take();
            ctx.memory_mut(|memory| {
                if let Some(id) = previous {
                    memory.request_focus(id);
                } else {
                    memory.surrender_focus(egui::Id::new("command_palette_query"));
                }
            });
        }
        chosen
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
        ui.painter().text(
            egui::pos2(rect.left() + 9.0, label_y),
            Align2::LEFT_CENTER,
            item.label_ja,
            FontId::proportional(13.0),
            color,
        );
        if let Some(shortcut) = item.shortcut {
            ui.painter().text(
                egui::pos2(rect.right() - 9.0, label_y),
                Align2::RIGHT_CENTER,
                shortcut,
                FontId::monospace(10.5),
                theme::muted(),
            );
        }
        if let Some(reason) = item.disabled_reason {
            ui.painter().text(
                egui::pos2(rect.left() + 9.0, rect.top() + 30.0),
                Align2::LEFT_CENTER,
                reason,
                FontId::proportional(10.5),
                theme::muted(),
            );
        }
    }
    response.on_hover_cursor(if item.enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::NotAllowed
    })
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
            ("書き出し", "export.stl"),
            ("export", "export.stl"),
            ("3dm", "export.3dm"),
            ("診断", "window.diagnostics"),
            ("テーマ", "view.theme"),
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
    fn keyboard_fixture_wrapping_and_stale_cursor() {
        let items = commands(&sample_context());
        let mut palette = CommandPalette::default();
        palette.request_open();
        palette.cursor = items.len() + 5;
        assert_eq!(
            palette.handle_key(PaletteKey::Down, &items),
            PaletteOutcome::Moved
        );
        assert_eq!(palette.cursor, 6);
        assert_eq!(
            palette.handle_key(PaletteKey::Up, &items),
            PaletteOutcome::Moved
        );
        assert_eq!(palette.cursor, 5);
        palette.cursor = usize::MAX;
        assert_eq!(
            palette.handle_key(PaletteKey::Enter, &items),
            PaletteOutcome::Execute(CommandAction::Tutorial)
        );
        assert!(!palette.open);
        assert_eq!(
            palette.handle_key(PaletteKey::Down, &items),
            PaletteOutcome::None
        );
    }

    #[test]
    fn keyboard_fixture_empty_disabled_and_reopen() {
        let mut palette = CommandPalette::default();
        palette.request_open();
        palette.query = "unmatched-query".into();
        let empty = palette.results(&sample_context());
        assert!(empty.is_empty());
        assert_eq!(
            palette.handle_key(PaletteKey::Down, &empty),
            PaletteOutcome::Moved
        );
        assert_eq!(palette.cursor, 0);
        assert_eq!(
            palette.handle_key(PaletteKey::Enter, &empty),
            PaletteOutcome::None
        );
        assert!(palette.open);
        let disabled = commands(&AppCommandContext::default());
        palette.cursor = disabled
            .iter()
            .position(|item| item.id == "edit.undo")
            .unwrap();
        assert_eq!(
            palette.handle_key(PaletteKey::Enter, &disabled),
            PaletteOutcome::None
        );
        assert!(palette.open);
        assert_eq!(
            palette.handle_key(PaletteKey::Escape, &disabled),
            PaletteOutcome::Closed
        );
        palette.request_open();
        assert!(palette.open);
        assert_eq!(palette.cursor, 0);
        assert!(palette.query.is_empty());
        assert!(palette.focus_requested);
    }

    #[test]
    fn keyboard_fixture_ime_preedit_does_not_navigate_or_close() {
        let mut palette = CommandPalette::default();
        palette.request_open();
        let items = commands(&sample_context());
        palette.ime_composing = true;
        for key in [
            PaletteKey::Up,
            PaletteKey::Down,
            PaletteKey::Enter,
            PaletteKey::Escape,
        ] {
            assert_eq!(palette.handle_key(key, &items), PaletteOutcome::None);
            assert_eq!(palette.cursor, 0);
            assert!(palette.open);
        }
        palette.ime_composing = false;
        assert_eq!(
            palette.handle_key(PaletteKey::Escape, &items),
            PaletteOutcome::Closed
        );
    }

    #[test]
    fn keyboard_fixture_restores_previous_widget_focus() {
        let ctx = egui::Context::default();
        let previous_id = egui::Id::new("keyboard_fixture_previous_input");
        let mut previous_text = String::new();
        let mut palette = CommandPalette::default();
        let context = sample_context();
        let input = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut previous_text).id(previous_id))
                    .request_focus();
            });
        });
        palette.request_open();
        let _ = ctx.run(input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut previous_text).id(previous_id));
            });
            assert!(palette.show(ctx, &context).is_none());
        });
        assert_eq!(palette.previous_focus, Some(previous_id));
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = ctx.run(input(vec![escape]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut previous_text).id(previous_id));
            });
            assert!(palette.show(ctx, &context).is_none());
        });
        assert!(!palette.open);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(previous_id));
    }

    #[test]
    fn keyboard_fixture_headless_escape_releases_query_focus() {
        let ctx = egui::Context::default();
        let mut palette = CommandPalette::default();
        palette.request_open();
        let context = sample_context();
        let input = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        for _ in 0..2 {
            let _ = ctx.run(input(vec![]), |ctx| {
                assert!(palette.show(ctx, &context).is_none());
            });
        }
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = ctx.run(input(vec![escape]), |ctx| {
            assert!(palette.show(ctx, &context).is_none());
        });
        assert!(!palette.open);
        assert!(!palette.focus_requested);
        assert_ne!(
            ctx.memory(|memory| memory.focused()),
            Some(egui::Id::new("command_palette_query"))
        );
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
