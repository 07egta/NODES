//! Small modal frontend for the shared CAD command runner. The normal document
//! edit tracker records the single confirmed graph change; previews run off-thread.
use crate::viewport::{PreviewItem, Viewport};
use eframe::egui;
use nodes::cad_command::{
    Arg, ArgType, CommandKind, CommandRunner, Invocation, Prepared, PreviewRequest, Step,
};
use nodes::engine::Evaluation;
use nodes::model::{Graph, NodeId};
use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::Duration;

struct Job {
    ticket: u64,
    cancelled: Arc<AtomicBool>,
    receiver: Receiver<Result<Prepared, String>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

const HISTORY_LIMIT: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryOutcome {
    Success,
    Failure,
    Cancelled,
}

impl HistoryOutcome {
    fn label(self) -> &'static str {
        match self {
            Self::Success => "成功",
            Self::Failure => "失敗",
            Self::Cancelled => "取消",
        }
    }
}

/// A UI operation result, not an Undo entry or a diagnostic record.
/// Do not retain argument values, object IDs, geometry or error payloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HistoryEntry {
    kind: Option<CommandKind>,
    outcome: HistoryOutcome,
    phase: &'static str,
}

impl HistoryEntry {
    fn label(self) -> String {
        format!(
            "{}: {} ({})",
            self.outcome.label(),
            self.kind.map_or("コマンド未特定", CommandKind::label),
            self.phase
        )
    }
}

#[derive(Default)]
pub(super) struct CommandUi {
    open: bool,
    runner: CommandRunner,
    outcomes: VecDeque<HistoryEntry>,
    entry: String,
    numeric_unit: NumericUnit,
    focus_entry: bool,
    ime_composing: bool,
    message: Option<String>,
    job: Option<Job>,
    preview: Option<Arc<Vec<PreviewItem>>>,
    preview_presented: bool,
    viewport: Viewport,
}

// The existing numeric parser treats bare values as mm. These choices only
// supply a suffix for bare numbers in the UI; explicitly typed suffixes win.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum NumericUnit {
    #[default]
    Millimeter,
    Centimeter,
    Meter,
    Inch,
    Foot,
}

impl NumericUnit {
    const ALL: [Self; 5] = [
        Self::Millimeter,
        Self::Centimeter,
        Self::Meter,
        Self::Inch,
        Self::Foot,
    ];

    fn suffix(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Centimeter => "cm",
            Self::Meter => "m",
            Self::Inch => "in",
            Self::Foot => "ft",
        }
    }
}

fn parse_panel_numeric(
    step: Step,
    input: &str,
    unit: NumericUnit,
    graph: &Graph,
) -> Result<Arg, String> {
    if input.trim().is_empty() {
        return Err("必須入力です。数値の既定値はありません。".into());
    }
    if input.len() > 256 {
        return Err("入力が長すぎます。".into());
    }
    let add_suffix = |part: &str| {
        let part = part.trim();
        if part.parse::<f64>().is_ok() {
            format!("{part}{}", unit.suffix())
        } else {
            part.to_owned()
        }
    };
    let normalized;
    let text = if unit == NumericUnit::Millimeter {
        input
    } else {
        normalized = match step.arg_type {
            ArgType::Point if input.contains(',') => input
                .split(',')
                .map(add_suffix)
                .collect::<Vec<_>>()
                .join(","),
            ArgType::Point => input
                .split_whitespace()
                .map(add_suffix)
                .collect::<Vec<_>>()
                .join(" "),
            ArgType::Length | ArgType::BrepNode => add_suffix(input),
        };
        &normalized
    };
    let arg = Arg::parse_numeric(step.arg_type, text)?;
    step.validate_arg(arg, graph)?;
    Ok(arg)
}

/// Reopening a submitted numeric step uses canonical mm and shortest
/// round-trippable float text, including signed zero and tiny coordinates.
fn numeric_entry(arg: Arg) -> Option<String> {
    match arg {
        Arg::Point([x, y, z]) => Some(format!("{x:?}, {y:?}, {z:?}")),
        Arg::Length(value) => Some(format!("{value:?}")),
        Arg::BrepNode(_) => None,
    }
}

enum Action {
    None,
    Start(CommandKind),
    StartNamed(Invocation),
    Repeat,
    Submit(Arg),
    Invalid(String),
    Back,
    Preview,
    Confirm,
    Cancel,
}

/// Capture only unmodified Enter presses; a held key must not advance
/// from input to preview to confirmation automatically.
fn plain_enter(events: &[egui::Event], repeated: bool) -> bool {
    events.iter().any(|event| {
        matches!(event, egui::Event::Key {
            key: egui::Key::Enter,
            pressed: true,
            repeat,
            modifiers,
            ..
        } if *modifiers == egui::Modifiers::NONE && *repeat == repeated)
    })
}

/// Reject modified or repeated Enter even when a focused egui button would
/// otherwise translate the key into a click.
fn blocked_enter(events: &[egui::Event]) -> bool {
    events.iter().any(|event| {
        matches!(event, egui::Event::Key {
            key: egui::Key::Enter,
            pressed: true,
            repeat,
            modifiers,
            ..
        } if *repeat || *modifiers != egui::Modifiers::NONE)
    })
}

// The command body can be shorter than its buttons. Reveal only a newly
// focused control so a user can still scroll away from it afterwards.
fn reveal_focused_body_control(ui: &egui::Ui, response: &egui::Response) {
    if response.gained_focus() && !ui.clip_rect().contains_rect(response.rect) {
        response.scroll_to_me(None);
    }
}

fn eligible_shape_arg(
    runner: &CommandRunner,
    selected: Option<NodeId>,
    graph: &Graph,
) -> Option<Arg> {
    selected.map(Arg::BrepNode).filter(|arg| {
        runner.next_step().is_some_and(|step| {
            step.selection_requirement().is_some() && step.validate_arg(*arg, graph).is_ok()
        })
    })
}

fn unavailable_reason(
    kind: CommandKind,
    graph: &Graph,
    selected: Option<NodeId>,
) -> Option<&'static str> {
    let step = kind.steps().first()?;
    step.selection_requirement()?;
    if selected.is_some_and(|id| step.validate_arg(Arg::BrepNode(id), graph).is_ok()) {
        None
    } else {
        Some("有効な B-rep ノードを1つ選択してください。")
    }
}

/// Text requests must not silently target a different object than the GUI
/// preselection. The headless host instead uses the explicit numeric ID.
fn start_named(
    runner: &mut CommandRunner,
    invocation: &Invocation,
    graph: &Graph,
    revision: u64,
    selected: Option<NodeId>,
    at: [f32; 2],
) -> Result<(), String> {
    let kind = CommandKind::from_name(&invocation.command).ok_or("未知のコマンドです。")?;
    if let Some(reason) = unavailable_reason(kind, graph, selected) {
        return Err(reason.into());
    }
    if kind == CommandKind::MoveBrep
        && invocation.args.first() != selected.map(Arg::BrepNode).as_ref()
    {
        return Err("source と現在の選択が一致しません。".into());
    }
    runner.start_with_args(kind, &invocation.args, graph, revision, at)
}

impl CommandUi {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn needs_current_evaluation(&self) -> bool {
        self.runner.kind() == Some(CommandKind::MoveBrep)
            && self.runner.next_step().is_none()
            && !self.runner.pending()
            && self.preview.is_none()
    }

    pub(super) fn open(&mut self) {
        self.open = true;
        self.focus_entry = true;
        self.ime_composing = false;
        self.message = None;
    }

    fn stop_job(&self) {
        if let Some(job) = &self.job {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    fn record_outcome(
        &mut self,
        kind: Option<CommandKind>,
        outcome: HistoryOutcome,
        phase: &'static str,
    ) {
        if self.outcomes.len() >= HISTORY_LIMIT {
            let _ = self.outcomes.pop_front();
        }
        self.outcomes.push_back(HistoryEntry {
            kind,
            outcome,
            phase,
        });
    }

    /// The active entry is derived, never appended on each repaint. A rejected
    /// input can therefore appear as a failure while the command awaits retry.
    fn active_history_label(&self) -> Option<String> {
        let kind = self.runner.kind()?;
        let stage = if let Some(step) = self.runner.next_step() {
            format!("入力待ち: {}", step.label)
        } else if self.runner.pending() {
            "計算中".into()
        } else if self.preview.is_some() {
            "確定待ち".into()
        } else {
            "プレビュー待ち".into()
        };
        Some(format!("{} — {}", kind.label(), stage))
    }

    fn show_history(&self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label("コマンド実行履歴");
        if let Some(active) = self.active_history_label() {
            ui.label(active);
        }
        if self.outcomes.is_empty() {
            ui.label("完了・失敗・取消の記録はありません。");
        } else {
            ui.small("新しい順 / このアプリの起動中のみ");
            egui::ScrollArea::vertical()
                .max_height(108.)
                .show(ui, |ui| {
                    for entry in self.outcomes.iter().rev() {
                        ui.label(entry.label());
                    }
                });
        }
    }

    pub(super) fn cancel(&mut self) {
        self.close_with(HistoryOutcome::Cancelled, "操作");
    }

    fn close_with(&mut self, outcome: HistoryOutcome, phase: &'static str) {
        if let Some(kind) = self.runner.kind() {
            self.record_outcome(Some(kind), outcome, phase);
        }
        self.stop_job();
        self.runner.cancel();
        self.open = false;
        self.entry.clear();
        self.numeric_unit = NumericUnit::default();
        self.focus_entry = false;
        self.ime_composing = false;
        self.message = None;
        self.clear_preview();
    }

    fn clear_preview(&mut self) {
        self.preview_presented = false;
        if self.preview.take().is_some() {
            // Viewport caches also own the geometry; do not retain it after cancel.
            self.viewport = Viewport::default();
        }
    }

    fn rewind_input(&mut self) {
        self.stop_job();
        let previous = self.runner.back();
        self.clear_preview();
        self.entry = previous.and_then(numeric_entry).unwrap_or_default();
        self.numeric_unit = NumericUnit::default();
        self.focus_entry = self.runner.next_step().is_some();
        self.message = None;
    }

    fn spawn(&mut self, request: PreviewRequest) -> Result<(), String> {
        let ticket = request.ticket();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let (sender, receiver) = mpsc::channel();
        let launched = std::thread::Builder::new()
            .name("nodes-cad-preview".into())
            .spawn(move || {
                let result = request.run(&|| flag.load(Ordering::Relaxed));
                let _ = sender.send(result);
            });
        if let Err(error) = launched {
            self.runner.reject_preview(ticket);
            return Err(format!("プレビューを開始できませんでした: {error}"));
        }
        self.job = Some(Job {
            ticket,
            cancelled,
            receiver,
        });
        Ok(())
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else {
            return;
        };
        let ticket = job.ticket;
        let reply = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(30));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("プレビュー処理が終了しました。".into()),
        };
        self.job = None;
        match reply {
            Ok(prepared) => {
                if self.runner.accept_preview(prepared)
                    && let Some(tree) = self.runner.preview()
                {
                    self.preview = Some(Arc::new(vec![PreviewItem {
                        node_id: 0,
                        tree: tree.clone(),
                        selected: true,
                    }]));
                    self.preview_presented = false;
                    self.viewport = Viewport::default();
                    self.message = None;
                }
            }
            Err(error) => {
                if self.runner.reject_preview(ticket) {
                    let kind = self.runner.kind();
                    self.record_outcome(kind, HistoryOutcome::Failure, "プレビュー");
                    self.message = Some(error);
                }
            }
        }
    }

    fn non_text_enter_action(&self, selection: Option<Arg>) -> Option<Action> {
        self.runner.kind()?;
        match self.runner.next_step() {
            Some(step) if step.selection_requirement().is_some() => selection.map(Action::Submit),
            Some(_) => None,
            None if self.preview.is_some() && self.preview_presented => Some(Action::Confirm),
            None if self.preview.is_none() && !self.runner.pending() && self.job.is_none() => {
                Some(Action::Preview)
            }
            None => None,
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        graph: &mut Graph,
        revision: u64,
        evaluation: Option<&Evaluation>,
        selected: Option<NodeId>,
        at: [f32; 2],
    ) -> Option<Result<NodeId, String>> {
        if !self.open {
            return None;
        }
        // Revision checks are constant-time here. Preview and confirmation
        // also compare the full graph snapshot, including non-evaluation edits.
        if !self.runner.is_revision_current(revision) {
            self.close_with(HistoryOutcome::Failure, "作品変更");
            self.cancel();
            return Some(Err(
                "作品が変更されました。コマンドを開始し直してください。".into(),
            ));
        }
        // IME owns Enter/Esc during preedit and on commit frames.
        let mut ime_event = false;
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Ime(event) = event {
                    ime_event = true;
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
        let composing = ime_event || self.ime_composing;
        let idle = self.runner.kind().is_none();
        let (fresh_enter, blocked_enter) = ctx.input(|input| {
            (
                plain_enter(&input.events, false),
                blocked_enter(&input.events),
            )
        });
        let selected_arg = eligible_shape_arg(&self.runner, selected, graph);
        let stage_enter = self.non_text_enter_action(selected_arg);
        // Capture Escape before the focused TextEdit can consume it.
        let escape_requested = ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(event, egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    modifiers,
                    ..
                } if *modifiers == egui::Modifiers::NONE)
            })
        });
        let show_body = |ui: &mut egui::Ui| {
            ui.heading("直接モデリング");
            let mut action = Action::None;
            if let Some(kind) = self.runner.kind() {
                ui.label(kind.label());
                ui.label(format!(
                    "入力 {}/{}",
                    self.runner.args().len(),
                    kind.steps().len()
                ));
                for (step, arg) in kind.steps().iter().zip(self.runner.args()) {
                    ui.label(format!("{}: {arg:?}", step.label));
                }
                if let Some(step) = self.runner.next_step() {
                    ui.separator();
                    ui.label(step.label);
                    if step.selection_requirement().is_some() {
                        ui.label("開始前に、3D またはノード画面で B-rep を1つ選択してください。");
                        if let Some(Arg::BrepNode(id)) = selected_arg {
                            ui.label(format!("現在の選択: B-rep ノード #{id}"));
                        } else {
                            ui.label("必須: 有効な B-rep ノードが選択されていません。");
                        }
                        if ui
                            .add_enabled(
                                selected_arg.is_some(),
                                egui::Button::new("現在の選択を指定 (Enter)"),
                            )
                            .clicked()
                            && let Some(arg) = selected_arg
                        {
                            action = Action::Submit(arg);
                        }
                    } else {
                        ui.label("必須入力（数値の既定値なし）");
                        ui.horizontal_wrapped(|ui| {
                            ui.label("入力単位（既定: mm）");
                            for unit in NumericUnit::ALL {
                                ui.selectable_value(&mut self.numeric_unit, unit, unit.suffix());
                            }
                        });
                        ui.label("単位を直接入力した数値は、その単位を優先します。");
                        let hint = match step.arg_type {
                            ArgType::Point => "例: 1cm, 20mm, 0.03m",
                            _ => "例: 25 / 2.5cm / 1in",
                        };
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.entry)
                                .hint_text(hint)
                                .desired_width(280.)
                                .char_limit(256),
                        );
                        #[cfg(test)]
                        ui.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::new("test_direct_cad_numeric_editor"),
                                response.id,
                            );
                        });
                        if self.focus_entry {
                            response.request_focus();
                            self.focus_entry = false;
                        }
                        reveal_focused_body_control(ui, &response);
                        // The text widget handles Enter; ignore an IME event in the
                        // same frame so a composition commit isn't a command submit.
                        if composing && response.lost_focus() {
                            self.focus_entry = true;
                        }
                        let parsed =
                            parse_panel_numeric(step, &self.entry, self.numeric_unit, graph);
                        if let Err(error) = &parsed {
                            ui.label(error);
                        }
                        let enter = response.lost_focus() && !composing && fresh_enter;
                        let clicked = ui
                            .add_enabled(!composing && parsed.is_ok(), egui::Button::new("次へ"))
                            .clicked();
                        if !composing && (clicked || enter) {
                            action = match parsed {
                                Ok(arg) => Action::Submit(arg),
                                Err(error) => Action::Invalid(error),
                            };
                        }
                    }
                } else if let Some(items) = &self.preview {
                    ui.label("確定前のプレビュー（元の作品は変更していません）");
                    let size = egui::vec2(ui.available_width().max(100.), 210.);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        let _ = self.viewport.show_shared_owning_wheel(ui, items);
                    });
                    let confirm =
                        ui.add_enabled(self.preview_presented, egui::Button::new("確定 (Enter)"));
                    #[cfg(test)]
                    ui.data_mut(|data| {
                        data.insert_temp(
                            egui::Id::new("test_direct_cad_confirm_button"),
                            confirm.id,
                        );
                    });
                    reveal_focused_body_control(ui, &confirm);
                    if confirm.clicked() {
                        action = Action::Confirm;
                    }
                } else if self.runner.pending() {
                    ui.spinner();
                    ui.label("プレビュー計算中。いつでも取消できます。");
                } else {
                    if ui
                        .add_enabled(self.job.is_none(), egui::Button::new("プレビュー (Enter)"))
                        .clicked()
                    {
                        action = Action::Preview;
                    }
                    if self.job.is_some() {
                        ui.label("前の計算の終了を待っています。");
                    }
                }
                let back = ui.add_enabled(
                    !self.runner.args().is_empty(),
                    egui::Button::new("一つ戻る"),
                );
                #[cfg(test)]
                ui.data_mut(|data| {
                    data.insert_temp(egui::Id::new("test_direct_cad_back_button"), back.id);
                });
                reveal_focused_body_control(ui, &back);
                if back.clicked() {
                    action = Action::Back;
                }
            } else {
                ui.label("コマンド名を入力 / Enter で開始");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.entry)
                        .hint_text("Line / Box / Move / 直線 / 移動")
                        .desired_width(280.)
                        .char_limit(1024),
                );
                if self.focus_entry {
                    response.request_focus();
                    self.focus_entry = false;
                }
                if composing && response.lost_focus() {
                    self.focus_entry = true;
                }
                let enter = response.lost_focus() && !composing && fresh_enter;
                if !composing && (ui.button("実行").clicked() || enter) {
                    action = if self.entry.trim().is_empty() && self.runner.last().is_some() {
                        Action::Repeat
                    } else if self.entry.contains(';') {
                        match Invocation::from_named_text(&self.entry) {
                            Ok(invocation) => Action::StartNamed(invocation),
                            Err(error) => Action::Invalid(error),
                        }
                    } else {
                        match CommandKind::from_name(&self.entry) {
                            Some(kind) => Action::Start(kind),
                            None => Action::Invalid("未知のコマンド名です。".into()),
                        }
                    };
                }
                // A named request is never replaced by a bare command click.
                // Show the exact registry keys as guidance while typing it.
                ui.label("一括指定: Box; origin=0,0,0; width=10; depth=20; height=30");
                let candidates = if let Some((name, _)) = self.entry.split_once(';') {
                    if let Some(kind) = CommandKind::from_name(name) {
                        ui.label(format!("必須: {}", kind.option_keys().join(", ")));
                    }
                    Vec::new()
                } else {
                    CommandKind::search(&self.entry)
                };
                if candidates.is_empty() && !self.entry.contains(';') {
                    ui.label("該当するコマンドがありません。");
                }
                for kind in candidates {
                    let reason = unavailable_reason(kind, graph, selected);
                    if ui
                        .add_enabled(reason.is_none(), egui::Button::new(kind.label()))
                        .clicked()
                    {
                        action = Action::Start(kind);
                    }
                    if let Some(reason) = reason {
                        ui.label(reason);
                    }
                }
                if let Some(last) = self.runner.last() {
                    let reason = unavailable_reason(last, graph, selected);
                    if ui
                        .add_enabled(
                            reason.is_none(),
                            egui::Button::new(format!("前回を再実行: {} (Enter)", last.label())),
                        )
                        .clicked()
                    {
                        action = Action::Repeat;
                    }
                    if let Some(reason) = reason {
                        ui.label(reason);
                    }
                }
            }
            if let Some(message) = &self.message {
                ui.label(message);
            }
            self.show_history(ui);
            action
        };
        let modal = egui::Modal::new(egui::Id::new("direct_cad_command")).show(ctx, |ui| {
            ui.set_width(420.);
            let spacing = ui.spacing();
            let button_height = spacing.interact_size.y.max(
                ui.text_style_height(&egui::TextStyle::Button) + 2. * spacing.button_padding.y,
            );
            let margins = egui::Frame::popup(ui.style()).total_margin();
            // Reserve the frame, separator, and last button. The command
            // body can scroll on short screens; Cancel remains in view and
            // keeps its place after the body's keyboard-focusable controls.
            let chrome =
                margins.top + margins.bottom + button_height + 3. * spacing.item_spacing.y + 6.;
            let body_height = (ctx.content_rect().height() - chrome).max(1.);
            let command_body = egui::ScrollArea::vertical()
                .id_salt("direct_cad_command_body")
                .max_height(body_height)
                .min_scrolled_height(0.)
                .auto_shrink([false, true])
                .scroll_source(egui::scroll_area::ScrollSource {
                    drag: false,
                    ..Default::default()
                })
                .show(ui, show_body);
            #[cfg(test)]
            ui.data_mut(|data| {
                data.insert_temp(
                    egui::Id::new("test_direct_cad_body_scroll_y"),
                    command_body.state.offset.y,
                );
            });
            let mut action = command_body.inner;
            ui.separator();
            let cancel = ui.button("終了 / 取消 (Esc)");
            #[cfg(test)]
            ui.data_mut(|data| {
                data.insert_temp(egui::Id::new("test_direct_cad_cancel_button"), cancel.id);
            });
            if cancel.clicked() {
                action = Action::Cancel;
            }
            action
        });
        let escape = !composing && modal.is_top_modal && !modal.any_popup_open && escape_requested;
        if escape {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        // A completed worker can arrive on the same frame as Enter. Require
        // at least one earlier rendered preview frame before accepting confirmation.
        if self.preview.is_some() && modal.is_top_modal {
            self.preview_presented = true;
        }
        let action = if escape {
            Action::Cancel
        } else if blocked_enter
            || (composing
                && matches!(
                    modal.inner,
                    Action::Start(_)
                        | Action::StartNamed(_)
                        | Action::Repeat
                        | Action::Submit(_)
                        | Action::Preview
                        | Action::Confirm
                ))
        {
            Action::None
        } else if fresh_enter
            && !composing
            && modal.is_top_modal
            && !modal.any_popup_open
            && matches!(modal.inner, Action::None)
            && let Some(action) = stage_enter
        {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            action
        } else if idle
            && fresh_enter
            && !composing
            && self.entry.trim().is_empty()
            && matches!(modal.inner, Action::None)
            && self.runner.last().is_some()
            && modal.is_top_modal
            && !modal.any_popup_open
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            Action::Repeat
        } else {
            modal.inner
        };
        if matches!(action, Action::None) {
            return None;
        }
        let outcome = self.apply_action(action, graph, revision, evaluation, selected, at);
        ctx.request_repaint();
        outcome
    }

    /// Shared by the modal's existing input dispatch and deterministic tests.
    fn apply_action(
        &mut self,
        action: Action,
        graph: &mut Graph,
        revision: u64,
        evaluation: Option<&Evaluation>,
        selected: Option<NodeId>,
        at: [f32; 2],
    ) -> Option<Result<NodeId, String>> {
        let command_kind = match &action {
            Action::Start(kind) => Some(*kind),
            Action::Repeat => self.runner.last(),
            _ => self.runner.kind(),
        };
        let phase = match &action {
            Action::Start(_) | Action::StartNamed(_) | Action::Repeat => "開始",
            Action::Invalid(_) if command_kind.is_none() => "開始",
            Action::Submit(_) | Action::Invalid(_) => "入力",
            Action::Preview => "プレビュー",
            Action::Confirm => "確定",
            _ => "操作",
        };
        let result = match action {
            Action::None => return None,
            Action::Cancel => {
                self.cancel();
                return None;
            }
            Action::Start(kind) => {
                if let Some(reason) = unavailable_reason(kind, graph, selected) {
                    Err(reason.into())
                } else {
                    self.runner.start(kind, graph, revision, at)
                }
            }
            Action::StartNamed(invocation) => {
                start_named(&mut self.runner, &invocation, graph, revision, selected, at)
            }
            Action::Repeat => {
                if let Some(reason) = self
                    .runner
                    .last()
                    .and_then(|kind| unavailable_reason(kind, graph, selected))
                {
                    Err(reason.into())
                } else {
                    self.runner.repeat(graph, revision, at)
                }
            }
            Action::Submit(arg) => self.runner.submit(arg),
            Action::Invalid(error) => Err(error),
            Action::Back => {
                // The caller requests the repaint after every handled action.
                self.rewind_input();
                return None;
            }
            Action::Preview => {
                if self.job.is_some() {
                    return None;
                }
                self.runner
                    .request_preview(graph, revision, evaluation)
                    .and_then(|request| self.spawn(request))
            }
            Action::Confirm => match self.runner.confirm(graph, revision) {
                Ok(id) => {
                    self.record_outcome(command_kind, HistoryOutcome::Success, phase);
                    self.clear_preview();
                    self.entry.clear();
                    self.numeric_unit = NumericUnit::default();
                    self.focus_entry = false;
                    self.message =
                        Some("確定しました。Enter で前回のコマンドを開始できます。".into());
                    return Some(Ok(id));
                }
                Err(error) => Err(error),
            },
        };
        match result {
            Ok(()) => {
                self.entry.clear();
                self.numeric_unit = NumericUnit::default();
                self.focus_entry = self.runner.next_step().is_some();
                self.message = None;
            }
            Err(error) => {
                self.record_outcome(command_kind, HistoryOutcome::Failure, phase);
                self.message = Some(error);
                self.focus_entry =
                    self.runner.kind().is_none() || self.runner.next_step().is_some();
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        modal: &mut CommandUi,
        graph: &mut Graph,
        revision: u64,
        events: Vec<egui::Event>,
    ) -> Option<Result<NodeId, String>> {
        frame_with_selection(ctx, modal, graph, revision, None, events)
    }

    fn frame_with_selection(
        ctx: &egui::Context,
        modal: &mut CommandUi,
        graph: &mut Graph,
        revision: u64,
        selected: Option<NodeId>,
        events: Vec<egui::Event>,
    ) -> Option<Result<NodeId, String>> {
        let mut outcome = None;
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 700.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                modal.poll(ctx);
                outcome = modal.show(ctx, graph, revision, None, selected, [0., 0.]);
            },
        );
        outcome
    }

    fn escape() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat: false,
        }
    }

    fn dispatch(
        modal: &mut CommandUi,
        graph: &mut Graph,
        action: Action,
    ) -> Option<Result<NodeId, String>> {
        modal.apply_action(action, graph, 1, None, None, [0.; 2])
    }

    fn dispatch_nonterminal(modal: &mut CommandUi, graph: &mut Graph, action: Action) {
        assert!(dispatch(modal, graph, action).is_none());
    }

    #[test]
    fn command_outcome_history_wait_failure_success_repeat_and_cancel() {
        let ctx = egui::Context::default();
        let mut modal = CommandUi::default();
        let mut graph = Graph::default();
        let before = graph.clone();
        modal.open();
        assert!(modal.active_history_label().is_none());
        assert!(modal.outcomes.is_empty());

        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::Line));
        let waiting = modal.active_history_label().unwrap();
        assert!(waiting.contains("入力待ち"));
        assert!(waiting.contains(CommandKind::Line.label()));
        for _ in 0..2 {
            assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![]).is_none());
        }
        assert!(modal.outcomes.is_empty());
        assert_eq!(modal.active_history_label().unwrap(), waiting);

        dispatch_nonterminal(
            &mut modal,
            &mut graph,
            Action::Invalid("invalid numeric input".into()),
        );
        assert_eq!(
            modal.outcomes.back().unwrap(),
            &HistoryEntry {
                kind: Some(CommandKind::Line),
                outcome: HistoryOutcome::Failure,
                phase: "入力",
            }
        );
        assert_eq!(modal.active_history_label().unwrap(), waiting);
        dispatch_nonterminal(&mut modal, &mut graph, Action::Submit(Arg::Point([0.; 3])));
        dispatch_nonterminal(&mut modal, &mut graph, Action::Submit(Arg::Point([0.; 3])));
        assert_eq!(modal.outcomes.len(), 2);
        assert_eq!(modal.runner.args().len(), 1);
        assert_eq!(graph, before);

        dispatch_nonterminal(
            &mut modal,
            &mut graph,
            Action::Submit(Arg::Point([1., 0., 0.])),
        );
        assert!(
            modal
                .active_history_label()
                .unwrap()
                .contains("プレビュー待ち")
        );
        let request = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.active_history_label().unwrap().contains("計算中"));
        assert!(modal.runner.accept_preview(request.run(&|| false).unwrap()));
        modal.preview = Some(Arc::new(Vec::new()));
        modal.preview_presented = true;
        assert!(modal.active_history_label().unwrap().contains("確定待ち"));
        assert!(matches!(
            dispatch(&mut modal, &mut graph, Action::Confirm),
            Some(Ok(_))
        ));
        assert_eq!(
            modal.outcomes.back().unwrap().outcome,
            HistoryOutcome::Success
        );
        assert!(modal.active_history_label().is_none());
        assert_ne!(graph, before);
        assert_eq!(modal.runner.last(), Some(CommandKind::Line));
        assert_eq!(modal.runner.history().len(), 1);

        dispatch_nonterminal(&mut modal, &mut graph, Action::Repeat);
        assert!(modal.active_history_label().unwrap().contains("入力待ち"));
        let committed = graph.clone();
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![escape()]).is_none());
        assert_eq!(
            modal.outcomes.back().unwrap().outcome,
            HistoryOutcome::Cancelled
        );
        assert_eq!(modal.outcomes.len(), 4);
        assert_eq!(graph, committed);
        modal.cancel();
        modal.open();
        assert_eq!(modal.outcomes.len(), 4);
        assert_eq!(modal.runner.history().len(), 1);
    }

    #[test]
    fn command_outcome_history_rejects_late_worker_errors_after_back() {
        let ctx = egui::Context::default();
        let mut modal = CommandUi::default();
        let mut graph = Graph::default();
        modal.open();
        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::Line));
        dispatch_nonterminal(&mut modal, &mut graph, Action::Submit(Arg::Point([0.; 3])));
        dispatch_nonterminal(
            &mut modal,
            &mut graph,
            Action::Submit(Arg::Point([1., 0., 0.])),
        );
        for stale in [false, true] {
            let request = modal.runner.request_preview(&graph, 1, None).unwrap();
            let (sender, receiver) = mpsc::channel();
            modal.job = Some(Job {
                ticket: request.ticket(),
                cancelled: Arc::new(AtomicBool::new(false)),
                receiver,
            });
            if stale {
                dispatch_nonterminal(&mut modal, &mut graph, Action::Back);
            }
            sender.send(Err("fixture failure".into())).unwrap();
            modal.poll(&ctx);
            assert_eq!(modal.outcomes.len(), 1);
            assert_eq!(modal.outcomes[0].outcome, HistoryOutcome::Failure);
            assert_eq!(modal.outcomes[0].phase, "プレビュー");
        }
        assert!(modal.active_history_label().unwrap().contains("入力待ち"));
        assert!(graph.nodes.is_empty());
        assert!(modal.runner.history().is_empty());
    }

    #[test]
    fn command_outcome_history_bounds_and_unknown_start() {
        let mut modal = CommandUi::default();
        let mut graph = Graph::default();
        modal.open();
        for _ in 0..HISTORY_LIMIT {
            dispatch_nonterminal(
                &mut modal,
                &mut graph,
                Action::Invalid("unknown command".into()),
            );
        }
        assert_eq!(modal.outcomes.len(), HISTORY_LIMIT);
        assert_eq!(modal.outcomes[0].label(), "失敗: コマンド未特定 (開始)");
        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::Line));
        modal.cancel();
        assert_eq!(modal.outcomes.len(), HISTORY_LIMIT);
        assert_eq!(
            modal.outcomes.back().unwrap().outcome,
            HistoryOutcome::Cancelled
        );
        assert!(modal.active_history_label().is_none());
    }

    #[test]
    fn command_outcome_history_stale_document_is_failure_once() {
        let ctx = egui::Context::default();
        let mut modal = CommandUi::default();
        let mut graph = Graph::default();
        modal.open();
        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::Line));
        assert!(matches!(
            frame(&ctx, &mut modal, &mut graph, 2, vec![]),
            Some(Err(_))
        ));
        assert_eq!(modal.outcomes.len(), 1);
        assert_eq!(modal.outcomes[0].outcome, HistoryOutcome::Failure);
        assert_eq!(modal.outcomes[0].phase, "作品変更");
        modal.cancel();
        assert_eq!(modal.outcomes.len(), 1);
        assert!(modal.active_history_label().is_none());
    }

    #[test]
    fn command_outcome_history_rejected_start_confirm_and_cancelled_worker() {
        let ctx = egui::Context::default();
        let mut modal = CommandUi::default();
        let mut graph = Graph::default();
        let before = graph.clone();
        modal.open();
        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::MoveBrep));
        assert_eq!(
            modal.outcomes[0],
            HistoryEntry {
                kind: Some(CommandKind::MoveBrep),
                outcome: HistoryOutcome::Failure,
                phase: "開始",
            }
        );
        assert!(modal.active_history_label().is_none());
        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::Line));
        dispatch_nonterminal(&mut modal, &mut graph, Action::Confirm);
        assert_eq!(modal.outcomes[1].outcome, HistoryOutcome::Failure);
        assert_eq!(modal.outcomes[1].phase, "確定");
        dispatch_nonterminal(&mut modal, &mut graph, Action::Submit(Arg::Point([0.; 3])));
        dispatch_nonterminal(
            &mut modal,
            &mut graph,
            Action::Submit(Arg::Point([1., 0., 0.])),
        );
        let request = modal.runner.request_preview(&graph, 1, None).unwrap();
        let (sender, receiver) = mpsc::channel();
        modal.job = Some(Job {
            ticket: request.ticket(),
            cancelled: Arc::new(AtomicBool::new(false)),
            receiver,
        });
        modal.cancel();
        assert_eq!(modal.outcomes[2].outcome, HistoryOutcome::Cancelled);
        modal.open();
        dispatch_nonterminal(&mut modal, &mut graph, Action::Start(CommandKind::Line));
        sender.send(Ok(request.run(&|| false).unwrap())).unwrap();
        modal.poll(&ctx);
        assert_eq!(modal.outcomes.len(), 3);
        assert!(modal.preview.is_none());
        assert!(modal.runner.preview().is_none());
        assert_eq!(graph, before);
    }

    #[test]
    fn short_direct_cad_preview_keeps_pointer_cancel_available() {
        fn text_position(
            output: &egui::FullOutput,
            screen: egui::Rect,
            label: &str,
        ) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let bounds = text.visual_bounding_rect();
                        clip.contains_rect(bounds).then_some(bounds.center())
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, clip, label)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, s.clip_rect.intersect(screen), label))
        }

        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let unchanged = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0.; 2])
            .unwrap();
        modal.runner.submit(Arg::Point([0.; 3])).unwrap();
        modal.runner.submit(Arg::Point([20., 0., 0.])).unwrap();
        let preview = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.runner.accept_preview(preview.run(&|| false).unwrap()));
        let tree = modal.runner.preview().expect("genuine CAD line preview");
        modal.preview = Some(Arc::new(vec![PreviewItem {
            node_id: 0,
            tree: tree.clone(),
            selected: true,
        }]));
        let mut draw = |screen, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(
                        modal
                            .show(ctx, &mut graph, 1, None, None, [0., 0.])
                            .is_none(),
                        "a layout or Cancel event must never commit the preview"
                    );
                },
            )
        };
        let rect = |height| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., height));
        let tall = rect(730.);
        let short = rect(260.);
        let cancel = "終了 / 取消 (Esc)";
        draw(tall, vec![]);
        let tall_frame = draw(tall, vec![]);
        assert!(text_position(&tall_frame, tall, cancel).is_some());
        assert!(text_position(&tall_frame, tall, "確定 (Enter)").is_some());

        draw(short, vec![]);
        let short_frame = draw(short, vec![]);
        let Some(position) = text_position(&short_frame, short, cancel) else {
            assert!(modal.is_open() && modal.preview_presented && modal.runner.preview().is_some());
            assert_eq!(graph, unchanged);
            panic!("short CAD preview clipped the actual pointer Cancel control");
        };
        draw(short, vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            draw(
                short,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(!modal.is_open(), "visible Cancel must accept a real click");
        assert!(modal.runner.preview().is_none());
        assert!(modal.runner.history().is_empty());
        assert_eq!(graph, unchanged);
    }

    #[test]
    fn short_direct_cad_preview_wheel_does_not_scroll_the_command_body() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 260.));
        let mut graph = Graph::default();
        let unchanged = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0.; 2])
            .unwrap();
        modal.runner.submit(Arg::Point([0.; 3])).unwrap();
        modal.runner.submit(Arg::Point([20., 0., 0.])).unwrap();
        let preview = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.runner.accept_preview(preview.run(&|| false).unwrap()));
        modal.preview = Some(Arc::new(vec![PreviewItem {
            node_id: 0,
            tree: modal.runner.preview().unwrap().clone(),
            selected: true,
        }]));

        let draw = |modal: &mut CommandUi, graph: &mut Graph, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(modal.show(ctx, graph, 1, None, None, [0., 0.]).is_none());
                },
            )
        };
        let body_y = || {
            ctx.data(|data| data.get_temp::<f32>(egui::Id::new("test_direct_cad_body_scroll_y")))
                .expect("actual command body measured")
        };
        let camera_points = |modal: &CommandUi| {
            let rect = modal
                .viewport
                .test_viewport_rect()
                .expect("viewport rectangle");
            [
                modal.viewport.test_project([0., 0., 0.]).unwrap() - rect.min,
                modal.viewport.test_project([20., 0., 0.]).unwrap() - rect.min,
            ]
        };
        let wheel = || egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., -96.),
            modifiers: egui::Modifiers::NONE,
        };

        draw(&mut modal, &mut graph, vec![]);
        draw(&mut modal, &mut graph, vec![]);
        let preview = modal.viewport.test_viewport_rect().unwrap();
        assert!(preview.height() > 180.);
        let over_preview = egui::pos2(preview.center().x, preview.top() + 22.);
        assert!(screen.shrink(24.).contains(over_preview));
        draw(
            &mut modal,
            &mut graph,
            vec![egui::Event::PointerMoved(over_preview)],
        );
        assert_eq!(body_y(), 0.0, "start at top of the real scroll body");
        let before_camera = camera_points(&modal);
        draw(&mut modal, &mut graph, vec![wheel()]);
        let after_preview_body_y = body_y();
        let after_camera = camera_points(&modal);
        assert!(
            before_camera
                .iter()
                .zip(after_camera)
                .any(|(a, b)| (*a - b).length() > 0.1),
            "the actual preview must consume the wheel as camera movement"
        );
        assert!(modal.is_open() && modal.runner.preview().is_some());
        assert_eq!(graph, unchanged);
        if after_preview_body_y > 0.5 {
            panic!("one preview wheel event moved both CAD camera and command body");
        }
        assert_eq!(after_preview_body_y, 0.0);

        // The preview occupies a lower portion of this tall body; a wheel over
        // its visible heading above the preview can still scroll the outer UI.
        let over_heading = egui::pos2(preview.center().x, preview.top() - 24.);
        assert!(screen.contains(over_heading) && !preview.contains(over_heading));
        let before_heading_camera = camera_points(&modal);
        draw(
            &mut modal,
            &mut graph,
            vec![egui::Event::PointerMoved(over_heading), wheel()],
        );
        assert!(
            body_y() > 0.5,
            "wheel outside the preview must still scroll the genuinely overflowing body"
        );
        assert_eq!(before_heading_camera, camera_points(&modal));
        assert_eq!(graph, unchanged);
    }

    #[test]
    fn short_direct_cad_focused_cancel_owns_enter_over_the_preview() {
        fn shape_text(shape: &egui::Shape, clip: egui::Rect, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(shape) if shape.galley.text() == text => {
                    let rect = shape.visual_bounding_rect();
                    clip.contains_rect(rect).then_some(rect.center())
                }
                egui::Shape::Vec(shapes) => shapes
                    .iter()
                    .find_map(|shape| shape_text(shape, clip, text)),
                _ => None,
            }
        }
        fn visible(
            output: &egui::FullOutput,
            screen: egui::Rect,
            text: &str,
        ) -> Option<egui::Pos2> {
            output
                .shapes
                .iter()
                .find_map(|s| shape_text(&s.shape, s.clip_rect.intersect(screen), text))
        }
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 260.));
        let mut graph = Graph::default();
        let unchanged = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0.; 2])
            .unwrap();
        modal.runner.submit(Arg::Point([0.; 3])).unwrap();
        modal.runner.submit(Arg::Point([20., 0., 0.])).unwrap();
        let preview = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.runner.accept_preview(preview.run(&|| false).unwrap()));
        modal.preview = Some(Arc::new(vec![PreviewItem {
            node_id: 0,
            tree: modal.runner.preview().unwrap().clone(),
            selected: true,
        }]));
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(
                        modal
                            .show(ctx, &mut graph, 1, None, None, [0., 0.])
                            .is_none(),
                        "Enter on actual focused Cancel must not confirm the active preview"
                    );
                },
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            modifiers: egui::Modifiers::NONE,
            repeat: false,
        };
        draw(vec![]);
        let start = draw(vec![]);
        assert!(
            visible(&start, screen, "確定 (Enter)").is_none(),
            "fixture must have a Confirm clipped inside the short preview body"
        );
        let cancel = visible(&start, screen, "終了 / 取消 (Esc)")
            .expect("pinned actual Cancel button must be visible");
        let cancel_id = ctx
            .data(|data| data.get_temp::<egui::Id>(egui::Id::new("test_direct_cad_cancel_button")))
            .expect("exact normal Cancel button ID");
        let observe = |attempt, pressed, frame: &egui::FullOutput| {
            let focused = ctx.memory(|memory| memory.focused());
            let fresh_cancel_id = ctx.data(|data| {
                data.get_temp::<egui::Id>(egui::Id::new("test_direct_cad_cancel_button"))
            });
            let freshly_painted = visible(frame, screen, "終了 / 取消 (Esc)");
            let actual = fresh_cancel_id.and_then(|id| ctx.read_response(id));
            let on_exact_cancel = focused.is_some() && focused == fresh_cancel_id;
            eprintln!(
                "Tab {attempt} pressed={pressed}: focus={focused:?} initial_cancel={cancel_id:?}                  current_cancel={fresh_cancel_id:?} initial_label={cancel:?}                  current_label={freshly_painted:?} current_rect={:?} current_hit_rect={:?}                  focused_rect={:?}",
                actual.as_ref().map(|r| r.rect),
                actual.as_ref().map(|r| r.interact_rect),
                focused.and_then(|id| ctx.read_response(id)).map(|r| r.rect)
            );
            on_exact_cancel
                && freshly_painted.is_some_and(|center| {
                    actual.is_some_and(|r| {
                        r.enabled() && r.sense.senses_click() && r.interact_rect.contains(center)
                    })
                })
        };
        let mut reached = observe(0, false, &start);
        for attempt in 1..=16 {
            if reached {
                break;
            }
            let pressed = draw(vec![key(egui::Key::Tab, true)]);
            let focused_on_press = observe(attempt, true, &pressed);
            let released = draw(vec![key(egui::Key::Tab, false)]);
            reached = observe(attempt, false, &released);
            if focused_on_press && !reached {
                eprintln!("Tab {attempt}: visible Cancel took focus then lost it on release");
            }
        }
        assert!(
            reached,
            "ordinary Tab must focus the currently painted pinned Cancel"
        );
        draw(vec![key(egui::Key::Enter, true)]);
        assert!(!modal.is_open());
        assert!(modal.runner.preview().is_none());
        assert!(modal.runner.history().is_empty());
        assert_eq!(graph, unchanged);
    }

    #[test]
    fn short_direct_cad_tab_reveals_confirm_and_back_before_cancel() {
        fn shape_text(shape: &egui::Shape, clip: egui::Rect, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(shape) if shape.galley.text() == text => {
                    let rect = shape.visual_bounding_rect();
                    clip.contains_rect(rect).then_some(rect.center())
                }
                egui::Shape::Vec(shapes) => shapes
                    .iter()
                    .find_map(|shape| shape_text(shape, clip, text)),
                _ => None,
            }
        }
        fn visible(
            output: &egui::FullOutput,
            screen: egui::Rect,
            text: &str,
        ) -> Option<egui::Pos2> {
            output
                .shapes
                .iter()
                .find_map(|s| shape_text(&s.shape, s.clip_rect.intersect(screen), text))
        }
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 260.));
        let mut graph = Graph::default();
        let unchanged = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0.; 2])
            .unwrap();
        modal.runner.submit(Arg::Point([0.; 3])).unwrap();
        modal.runner.submit(Arg::Point([20., 0., 0.])).unwrap();
        let preview = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.runner.accept_preview(preview.run(&|| false).unwrap()));
        modal.preview = Some(Arc::new(vec![PreviewItem {
            node_id: 0,
            tree: modal.runner.preview().unwrap().clone(),
            selected: true,
        }]));
        let mut time = 0.0;
        let mut draw = |events| {
            time += 1.0 / 60.0;
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(
                        modal
                            .show(ctx, &mut graph, 1, None, None, [0., 0.])
                            .is_none(),
                        "Enter on actual focused Cancel must not confirm the active preview"
                    );
                },
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            modifiers: egui::Modifiers::NONE,
            repeat: false,
        };
        draw(vec![]);
        let start = draw(vec![]);
        assert!(
            visible(&start, screen, "確定 (Enter)").is_none(),
            "fixture must have a Confirm clipped inside the short preview body"
        );
        assert!(
            visible(&start, screen, "終了 / 取消 (Esc)").is_some(),
            "pinned actual Cancel button must be visible"
        );
        let cancel_id = ctx
            .data(|data| data.get_temp::<egui::Id>(egui::Id::new("test_direct_cad_cancel_button")))
            .expect("exact normal Cancel button ID");
        let lookup_id = |name| {
            ctx.data(|data| data.get_temp::<egui::Id>(egui::Id::new(name)))
                .expect("exact rendered command response")
        };
        let confirm_id = lookup_id("test_direct_cad_confirm_button");
        let back_id = lookup_id("test_direct_cad_back_button");
        let buttons = [(confirm_id, "確定 (Enter)"), (back_id, "一つ戻る")];
        let focused = || ctx.memory(|memory| memory.focused());
        let fits = |frame: &egui::FullOutput, id, label| {
            let Some(center) = visible(frame, screen, label) else {
                return false;
            };
            ctx.read_response(id).is_some_and(|response| {
                response.enabled()
                    && response.rect.is_positive()
                    && response.interact_rect.contains_rect(response.rect)
                    && response.interact_rect.contains(center)
            })
        };
        let mut seen = [false; 2];
        let mut reached_cancel = false;
        for _ in 0..16 {
            draw(vec![key(egui::Key::Tab, true)]);
            let mut frame = draw(vec![key(egui::Key::Tab, false)]);
            if focused() == Some(cancel_id) {
                reached_cancel = fits(&frame, cancel_id, "終了 / 取消 (Esc)");
                if reached_cancel {
                    break;
                }
            }
            if let Some((index, (id, label))) = buttons
                .iter()
                .enumerate()
                .find(|(_, (id, _))| focused() == Some(*id))
            {
                for _ in 0..60 {
                    if fits(&frame, *id, label) {
                        break;
                    }
                    frame = draw(vec![]);
                }
                assert_eq!(
                    focused(),
                    Some(*id),
                    "Tab focus was lost while revealing {label}"
                );
                assert!(
                    fits(&frame, *id, label),
                    "ordinary Tab focused {label} but left it clipped in the CAD command body"
                );
                seen[index] = true;
            }
        }
        assert_eq!(
            seen,
            [true, true],
            "both real body actions must remain reachable"
        );
        assert!(
            reached_cancel,
            "ordinary Tab must reach the real pinned Cancel"
        );
        draw(vec![key(egui::Key::Enter, true)]);
        assert!(!modal.is_open());
        assert!(modal.runner.preview().is_none());
        assert!(modal.runner.history().is_empty());
        assert_eq!(graph, unchanged);
    }

    #[test]
    fn advanced_box_numeric_field_remains_visible_when_short_view_takes_focus() {
        let ctx = egui::Context::default();
        let tall = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 730.));
        let short = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 195.));
        let mut graph = Graph::default();
        let unchanged = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Box, &graph, 1, [0.; 2])
            .unwrap();
        let origin = Arg::Point([0.; 3]);
        let width = Arg::Length(20.);
        modal.runner.submit(origin).unwrap();
        modal.runner.submit(width).unwrap();
        modal.entry = "30".into();
        let mut time = 0.0;
        let draw = |modal: &mut CommandUi,
                    graph: &mut Graph,
                    time: &mut f64,
                    screen: egui::Rect,
                    events| {
            *time += 1. / 60.;
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(screen),
                    time: Some(*time),
                    events,
                    ..Default::default()
                },
                |ctx| assert!(modal.show(ctx, graph, 1, None, None, [0., 0.]).is_none()),
            );
        };
        let editor = || {
            let id = ctx
                .data(|d| d.get_temp::<egui::Id>(egui::Id::new("test_direct_cad_numeric_editor")))
                .expect("real direct CAD numeric field ID");
            let response = ctx.read_response(id).expect("real numeric response");
            (id, response)
        };
        let fully_visible = |response: &egui::Response, viewport: egui::Rect| {
            response.rect.is_positive()
                && viewport.contains_rect(response.rect)
                && response.interact_rect.contains_rect(response.rect)
        };
        draw(&mut modal, &mut graph, &mut time, tall, vec![]);
        draw(&mut modal, &mut graph, &mut time, tall, vec![]);
        let (before, previous_response) = editor();
        assert_eq!(ctx.memory(|m| m.focused()), Some(before));
        assert!(fully_visible(&previous_response, tall));
        assert_eq!(modal.runner.args(), &[origin, width]);
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            modifiers: egui::Modifiers::NONE,
            repeat: false,
        };
        draw(&mut modal, &mut graph, &mut time, tall, vec![enter(true)]);
        assert_eq!(modal.runner.args(), &[origin, width, Arg::Length(30.)]);
        assert!(modal.runner.next_step().is_some());
        assert!(modal.entry.is_empty());
        draw(&mut modal, &mut graph, &mut time, short, vec![enter(false)]);
        let mut is_visible = false;
        for _ in 0..60 {
            let (id, response) = editor();
            assert_eq!(ctx.memory(|m| m.focused()), Some(id));
            if fully_visible(&response, short) {
                is_visible = true;
                break;
            }
            draw(&mut modal, &mut graph, &mut time, short, vec![]);
        }
        assert!(
            is_visible,
            "real Box height input took keyboard focus but remained clipped in the short modal"
        );
        assert_eq!(modal.runner.args(), &[origin, width, Arg::Length(30.)]);
        assert_eq!(graph, unchanged);
    }

    #[test]
    fn enter_does_not_advance_until_preview_has_been_presented() {
        let graph = Graph::default();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0.; 2])
            .unwrap();
        assert!(modal.non_text_enter_action(None).is_none());
        modal.runner.submit(Arg::Point([0.; 3])).unwrap();
        modal.runner.submit(Arg::Point([1., 0., 0.])).unwrap();
        assert!(matches!(
            modal.non_text_enter_action(None),
            Some(Action::Preview)
        ));
        let request = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.non_text_enter_action(None).is_none());
        assert!(modal.runner.accept_preview(request.run(&|| false).unwrap()));
        modal.preview = Some(Arc::new(Vec::new()));
        assert!(modal.non_text_enter_action(None).is_none());
        modal.preview_presented = true;
        assert!(matches!(
            modal.non_text_enter_action(None),
            Some(Action::Confirm)
        ));
        modal.cancel();
        assert!(!modal.preview_presented);
        assert!(modal.non_text_enter_action(None).is_none());
        assert!(graph.nodes.is_empty());
    }

    #[test]
    fn repeated_or_modified_enter_is_not_a_fresh_plain_press() {
        let event = |repeat, modifiers| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            modifiers,
            pressed: true,
            repeat,
        };
        assert!(plain_enter(&[event(false, egui::Modifiers::NONE)], false));
        assert!(!plain_enter(&[event(true, egui::Modifiers::NONE)], false));
        assert!(plain_enter(&[event(true, egui::Modifiers::NONE)], true));
        assert!(!plain_enter(&[event(false, egui::Modifiers::SHIFT)], false));
        assert!(!blocked_enter(&[event(false, egui::Modifiers::NONE)]));
        assert!(blocked_enter(&[event(true, egui::Modifiers::NONE)]));
        assert!(blocked_enter(&[event(false, egui::Modifiers::SHIFT)]));
        assert!(blocked_enter(&[
            event(false, egui::Modifiers::NONE),
            event(true, egui::Modifiers::NONE),
        ]));
    }

    #[test]
    fn move_candidates_require_an_eligible_preselection() {
        use nodes::model::NodeKind;

        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let brep = graph.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        assert!(unavailable_reason(CommandKind::Line, &graph, None).is_none());
        assert!(unavailable_reason(CommandKind::MoveBrep, &graph, None).is_some());
        assert!(unavailable_reason(CommandKind::MoveBrep, &graph, Some(point)).is_some());
        assert!(unavailable_reason(CommandKind::MoveBrep, &graph, Some(brep)).is_none());
        graph.node_mut(brep).unwrap().off = true;
        assert!(unavailable_reason(CommandKind::MoveBrep, &graph, Some(brep)).is_some());
    }

    #[test]
    fn named_move_cannot_override_gui_preselection() {
        use nodes::model::NodeKind;

        let mut graph = Graph::default();
        let first = graph.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        let second = graph.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        let invocation =
            Invocation::from_named_text(&format!("Move; source={first}; delta=1,0,0")).unwrap();
        let mut runner = CommandRunner::default();
        assert!(start_named(&mut runner, &invocation, &graph, 1, Some(second), [0.; 2]).is_err());
        assert!(runner.kind().is_none());
        assert!(start_named(&mut runner, &invocation, &graph, 1, Some(first), [0.; 2]).is_ok());
        assert!(runner.next_step().is_none());
        runner.cancel();
        assert!(runner.history().is_empty());
    }

    #[test]
    fn escape_cancels_active_modal_without_mutating_document() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let before = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0., 0.])
            .unwrap();
        modal.runner.submit(Arg::Point([0., 0., 0.])).unwrap();
        modal.focus_entry = true;
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![]).is_none());
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![escape()]).is_none());
        assert!(!modal.is_open());
        assert!(modal.runner.kind().is_none());
        assert_eq!(graph, before);
    }

    #[test]
    fn ime_preedit_owns_escape_until_composition_ends() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let before = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        let _ = frame(&ctx, &mut modal, &mut graph, 1, vec![]);
        let _ = frame(
            &ctx,
            &mut modal,
            &mut graph,
            1,
            vec![
                egui::Event::Ime(egui::ImeEvent::Preedit("ちょく".into())),
                escape(),
            ],
        );
        assert!(modal.is_open());
        assert!(modal.runner.kind().is_none());
        let _ = frame(
            &ctx,
            &mut modal,
            &mut graph,
            1,
            vec![egui::Event::Ime(egui::ImeEvent::Disabled)],
        );
        let _ = frame(&ctx, &mut modal, &mut graph, 1, vec![escape()]);
        assert!(!modal.is_open());
        assert_eq!(graph, before);
    }

    #[test]
    fn panel_shape_step_rejects_absent_wrong_and_disabled_selection() {
        use nodes::model::NodeKind;

        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let brep = graph.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        let disabled = graph.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        graph.node_mut(disabled).unwrap().off = true;
        let before = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::MoveBrep, &graph, 1, [0.; 2])
            .unwrap();
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat: false,
        };
        for selected in [None, Some(point), Some(disabled), Some(brep)] {
            let arg = eligible_shape_arg(&modal.runner, selected, &graph);
            assert!(
                frame_with_selection(&ctx, &mut modal, &mut graph, 1, selected, vec![]).is_none()
            );
            assert_eq!(graph, before);
            if selected != Some(brep) {
                assert!(arg.is_none());
                assert!(modal.non_text_enter_action(arg).is_none());
                assert!(modal.runner.args().is_empty());
            } else {
                assert!(
                    frame_with_selection(&ctx, &mut modal, &mut graph, 1, selected, vec![enter()],)
                        .is_none()
                );
                assert_eq!(modal.runner.args(), &[Arg::BrepNode(brep)]);
            }
        }
        assert!(
            frame_with_selection(&ctx, &mut modal, &mut graph, 1, Some(brep), vec![escape()],)
                .is_none()
        );
        assert!(!modal.is_open());
        assert_eq!(graph, before);
    }

    #[test]
    fn panel_numeric_choices_use_existing_units_without_implicit_values() {
        let graph = Graph::default();
        let length = CommandKind::Box.steps()[1];
        let point = CommandKind::Line.steps()[0];
        assert_eq!(NumericUnit::default(), NumericUnit::Millimeter);
        for (unit, expected) in [
            (NumericUnit::Millimeter, 1.),
            (NumericUnit::Centimeter, 10.),
            (NumericUnit::Meter, 1000.),
            (NumericUnit::Inch, 25.4),
            (NumericUnit::Foot, 304.8),
        ] {
            assert_eq!(
                parse_panel_numeric(length, "1", unit, &graph).unwrap(),
                Arg::Length(expected)
            );
            assert!(parse_panel_numeric(length, "", unit, &graph).is_err());
            assert_eq!(
                parse_panel_numeric(length, "1mm", unit, &graph).unwrap(),
                Arg::Length(1.)
            );
        }
        assert_eq!(
            parse_panel_numeric(point, "-2, 3mm, 1e-1", NumericUnit::Centimeter, &graph).unwrap(),
            Arg::Point([-20., 3., 1.])
        );
        assert_eq!(
            parse_panel_numeric(point, "1 2 3", NumericUnit::Centimeter, &graph).unwrap(),
            Arg::Point([10., 20., 30.])
        );
        for input in [" ", "0", "-1", "NaN", "inf", "1e999", "100001mm", "x"] {
            assert!(parse_panel_numeric(length, input, NumericUnit::default(), &graph).is_err());
        }
        for input in ["1,2", "1,,3", "1,2,3,4", "NaN,0,0", "100001,0,0"] {
            assert!(parse_panel_numeric(point, input, NumericUnit::default(), &graph).is_err());
        }
        assert!(
            parse_panel_numeric(length, &"1".repeat(257), NumericUnit::default(), &graph).is_err()
        );
        let shape = CommandKind::MoveBrep.steps()[0];
        assert!(parse_panel_numeric(shape, "1", NumericUnit::default(), &graph).is_err());
    }

    #[test]
    fn panel_rewind_preserves_submitted_value_and_cancel_preserves_graph() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let before = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Box, &graph, 1, [0.; 2])
            .unwrap();
        let point = Arg::Point([-0., 1e-200, -1.]);
        modal.runner.submit(point).unwrap();
        modal.runner.submit(Arg::Length(25.4)).unwrap();
        modal.numeric_unit = NumericUnit::Inch;
        modal.entry = "unsubmitted".into();
        modal.rewind_input();
        assert_eq!(modal.runner.args(), &[point]);
        assert_eq!(modal.numeric_unit, NumericUnit::default());
        assert_eq!(
            parse_panel_numeric(
                modal.runner.next_step().unwrap(),
                &modal.entry,
                modal.numeric_unit,
                &graph
            )
            .unwrap(),
            Arg::Length(25.4)
        );
        modal.rewind_input();
        assert!(modal.runner.args().is_empty());
        let restored = parse_panel_numeric(
            modal.runner.next_step().unwrap(),
            &modal.entry,
            modal.numeric_unit,
            &graph,
        )
        .unwrap();
        let Arg::Point(restored) = restored else {
            panic!("expected restored point");
        };
        assert_eq!(
            restored.map(f64::to_bits),
            [-0_f64, 1e-200, -1.].map(f64::to_bits)
        );
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![]).is_none());
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![escape()]).is_none());
        assert!(!modal.is_open());
        assert!(modal.entry.is_empty());
        assert_eq!(modal.numeric_unit, NumericUnit::default());
        assert!(modal.runner.history().is_empty());
        assert_eq!(graph, before);
    }

    #[test]
    fn changed_revision_closes_modal_and_preserves_new_document() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0., 0.])
            .unwrap();
        graph.add(nodes::model::NodeKind::Point, [0., 0.]).unwrap();
        let changed = graph.clone();
        assert!(matches!(
            frame(&ctx, &mut modal, &mut graph, 2, vec![]),
            Some(Err(_))
        ));
        assert!(!modal.is_open());
        assert_eq!(graph, changed);
    }
}
