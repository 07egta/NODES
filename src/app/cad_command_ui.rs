//! Small modal frontend for the shared CAD command runner. The normal document
//! edit tracker records the single confirmed graph change; previews run off-thread.
use crate::viewport::{PreviewItem, Viewport};
use eframe::egui;
use nodes::cad_command::{
    Arg, ArgType, CommandKind, CommandRunner, Invocation, Prepared, PreviewRequest, Step,
};
use nodes::engine::Evaluation;
use nodes::model::{Graph, NodeId};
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

#[derive(Default)]
pub(super) struct CommandUi {
    open: bool,
    runner: CommandRunner,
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

    pub(super) fn cancel(&mut self) {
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
        let modal = egui::Modal::new(egui::Id::new("direct_cad_command")).show(ctx, |ui| {
            ui.set_width(420.);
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
                        if self.focus_entry {
                            response.request_focus();
                            self.focus_entry = false;
                        }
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
                        let _ = self.viewport.show_shared(ui, items);
                    });
                    if ui
                        .add_enabled(self.preview_presented, egui::Button::new("確定 (Enter)"))
                        .clicked()
                    {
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
                if ui
                    .add_enabled(
                        !self.runner.args().is_empty(),
                        egui::Button::new("一つ戻る"),
                    )
                    .clicked()
                {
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
                if !self.runner.history().is_empty() {
                    ui.label("確定履歴（直近5件）");
                    for kind in self.runner.history().iter().rev().take(5) {
                        ui.label(kind.label());
                    }
                }
            }
            if let Some(message) = &self.message {
                ui.label(message);
            }
            ui.separator();
            if ui.button("終了 / 取消 (Esc)").clicked() {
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
        } else if blocked_enter {
            Action::None
        } else if composing
            && matches!(
                modal.inner,
                Action::Start(_)
                    | Action::StartNamed(_)
                    | Action::Repeat
                    | Action::Submit(_)
                    | Action::Preview
                    | Action::Confirm
            )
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
                self.rewind_input();
                ctx.request_repaint();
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
                    self.clear_preview();
                    self.entry.clear();
                    self.numeric_unit = NumericUnit::default();
                    self.focus_entry = true;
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
                self.message = Some(error);
                self.focus_entry =
                    self.runner.kind().is_none() || self.runner.next_step().is_some();
            }
        }
        ctx.request_repaint();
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

    // The fixture uses real runner/egui cancellation paths, but controls
    // worker delivery with a channel instead of timing sleeps.
    fn assert_cancelled_modal(modal: &CommandUi) {
        assert!(!modal.is_open());
        assert!(modal.runner.kind().is_none());
        assert!(modal.runner.args().is_empty());
        assert!(modal.runner.next_step().is_none());
        assert!(!modal.runner.pending());
        assert!(modal.runner.preview().is_none());
        assert!(modal.preview.is_none());
        assert!(!modal.preview_presented);
        assert!(modal.entry.is_empty());
        assert_eq!(modal.numeric_unit, NumericUnit::default());
        assert!(!modal.focus_entry);
        assert!(!modal.ime_composing);
        assert!(modal.message.is_none());
    }

    #[test]
    fn cancel_fixture_all_drawing_input_prefixes_keep_document_and_repeat() {
        use nodes::model::NodeKind;
        use nodes::persistence::Project;

        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [17., -4.]).unwrap();
        let mut project = Project::new("取消 fixture", graph);
        project.controls.push(number);
        project.pan = [-20., 15.];
        let mut modal = CommandUi::default();
        let line = [Arg::Point([1., 2., 3.]), Arg::Point([4., 5., 6.])];
        let box_args = [
            Arg::Point([8., -3., 2.]),
            Arg::Length(2.),
            Arg::Length(3.),
            Arg::Length(4.),
        ];
        modal
            .runner
            .start_with_args(CommandKind::Line, &line, &project.graph, 1, [0.; 2])
            .unwrap();
        let request = modal
            .runner
            .request_preview(&project.graph, 1, None)
            .unwrap();
        assert!(modal.runner.accept_preview(request.run(&|| false).unwrap()));
        modal.runner.confirm(&mut project.graph, 1).unwrap();
        let before = project.clone();
        let bytes = serde_json::to_vec(&project).unwrap();
        let history = modal.runner.history().clone();

        for (kind, args) in [
            (CommandKind::Line, line.as_slice()),
            (CommandKind::Box, box_args.as_slice()),
        ] {
            for prefix in 0..=args.len() {
                let ctx = egui::Context::default();
                modal.open();
                modal
                    .runner
                    .start(kind, &project.graph, 2, [0.; 2])
                    .unwrap();
                for &arg in &args[..prefix] {
                    modal.runner.submit(arg).unwrap();
                }
                modal.entry = "123".into();
                modal.numeric_unit = NumericUnit::Inch;
                modal.message = Some("fixture draft".into());
                let outcome = frame(&ctx, &mut modal, &mut project.graph, 2, vec![]);
                assert!(outcome.is_none());
                let outcome = frame(&ctx, &mut modal, &mut project.graph, 2, vec![escape()]);
                assert!(outcome.is_none());
                assert_cancelled_modal(&modal);
                assert_eq!(project, before);
                assert_eq!(serde_json::to_vec(&project).unwrap(), bytes);
                assert_eq!(modal.runner.history(), &history);
                assert_eq!(modal.runner.last(), Some(CommandKind::Line));
                assert!(modal.runner.confirm(&mut project.graph, 2).is_err());

                modal.open();
                modal.runner.repeat(&project.graph, 2, [0.; 2]).unwrap();
                assert_eq!(modal.runner.kind(), Some(CommandKind::Line));
                assert!(modal.runner.args().is_empty());
                assert!(modal.entry.is_empty());
                assert_eq!(modal.numeric_unit, NumericUnit::default());
                assert!(modal.runner.preview().is_none());
                modal.cancel();
            }
        }
    }

    #[test]
    fn cancel_fixture_late_worker_replies_do_not_contaminate_next_command() {
        for success in [true, false] {
            let ctx = egui::Context::default();
            let mut graph = Graph::default();
            graph.add(nodes::model::NodeKind::Point, [3., 4.]).unwrap();
            let before = graph.clone();
            let mut modal = CommandUi::default();
            modal.open();
            let line = [Arg::Point([1., 2., 3.]), Arg::Point([4., 5., 6.])];
            modal
                .runner
                .start_with_args(CommandKind::Line, &line, &graph, 1, [0.; 2])
                .unwrap();
            let request = modal.runner.request_preview(&graph, 1, None).unwrap();
            let ticket = request.ticket();
            let prepared = request.run(&|| false).unwrap();
            let (sender, receiver) = mpsc::channel();
            let cancelled = Arc::new(AtomicBool::new(false));
            modal.job = Some(Job {
                ticket,
                cancelled: Arc::clone(&cancelled),
                receiver,
            });
            assert!(modal.runner.pending());
            assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![]).is_none());
            assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![escape()]).is_none());
            assert_cancelled_modal(&modal);
            assert!(cancelled.load(Ordering::Relaxed));
            assert_eq!(graph, before);

            // The old job occupies the existing single-worker slot until
            // its reply is drained. The next command can still collect input.
            modal.open();
            modal
                .runner
                .start(CommandKind::Box, &graph, 1, [0.; 2])
                .unwrap();
            let new_point = Arg::Point([-7., 8., 9.]);
            modal.runner.submit(new_point).unwrap();
            let reply = if success {
                Ok(prepared)
            } else {
                Err("late cancelled worker".into())
            };
            assert!(sender.send(reply).is_ok());
            assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![]).is_none());
            assert!(modal.is_open());
            assert!(modal.job.is_none());
            assert_eq!(modal.runner.kind(), Some(CommandKind::Box));
            assert_eq!(modal.runner.args(), &[new_point]);
            assert!(!modal.runner.pending());
            assert!(modal.runner.preview().is_none());
            assert!(modal.preview.is_none());
            assert!(!modal.preview_presented);
            assert!(modal.message.is_none());
            assert!(modal.runner.history().is_empty());
            assert_eq!(graph, before);
        }
    }

    #[test]
    fn cancel_fixture_rendered_preview_is_discarded_then_fresh_line_confirms() {
        use nodes::engine::Evaluator;
        use nodes::model::Value;

        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        graph.add(nodes::model::NodeKind::Point, [3., 4.]).unwrap();
        let before = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        let args = [
            Arg::Point([2., 3., 4.]),
            Arg::Length(2.),
            Arg::Length(3.),
            Arg::Length(4.),
        ];
        modal
            .runner
            .start_with_args(CommandKind::Box, &args, &graph, 1, [0.; 2])
            .unwrap();
        let request = modal.runner.request_preview(&graph, 1, None).unwrap();
        let ticket = request.ticket();
        let prepared = request.run(&|| false).unwrap();
        let (sender, receiver) = mpsc::channel();
        modal.job = Some(Job {
            ticket,
            cancelled: Arc::new(AtomicBool::new(false)),
            receiver,
        });
        assert!(sender.send(Ok(prepared)).is_ok());
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![]).is_none());
        let items = modal.preview.as_ref().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(&items[0].tree, modal.runner.preview().unwrap());
        let cached_items = Arc::downgrade(items);
        assert!(modal.preview_presented);
        assert_eq!(graph, before);
        assert!(frame(&ctx, &mut modal, &mut graph, 1, vec![escape()]).is_none());
        assert_cancelled_modal(&modal);
        assert!(cached_items.upgrade().is_none());
        assert!(modal.job.is_none());
        assert!(modal.runner.confirm(&mut graph, 1).is_err());
        assert!(modal.runner.history().is_empty());
        assert_eq!(graph, before);

        modal.open();
        modal
            .runner
            .start(CommandKind::Line, &graph, 1, [0.; 2])
            .unwrap();
        assert!(modal.runner.args().is_empty());
        assert!(modal.preview.is_none());
        let start = [-12., 7., 3.];
        let end = [-6., 7., 3.];
        modal.runner.submit(Arg::Point(start)).unwrap();
        modal.runner.submit(Arg::Point(end)).unwrap();
        let request = modal.runner.request_preview(&graph, 1, None).unwrap();
        assert!(modal.runner.accept_preview(request.run(&|| false).unwrap()));
        let expected = modal.runner.preview().unwrap().clone();
        let output = modal.runner.confirm(&mut graph, 1).unwrap();
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let tree = result.outputs[&output].as_ref().unwrap();
        assert_eq!(tree, &expected);
        let Value::Curve(curve) = tree.branches.values().flatten().next().unwrap() else {
            panic!("expected line");
        };
        assert_eq!(curve.points.first(), Some(&start));
        assert_eq!(curve.points.last(), Some(&end));
        assert_eq!(graph.nodes.len(), before.nodes.len() + 3);
        assert_eq!(modal.runner.history().len(), 1);
        assert_eq!(modal.runner.last(), Some(CommandKind::Line));
    }

    #[test]
    fn cancel_fixture_selection_argument_must_be_explicitly_resubmitted() {
        use nodes::model::NodeKind;

        let mut graph = Graph::default();
        let first = graph.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        let second = graph.add(NodeKind::ExactBox, [12., 0.]).unwrap();
        let before = graph.clone();
        let mut modal = CommandUi::default();
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat: false,
        };
        for selected in [first, second] {
            let ctx = egui::Context::default();
            modal.open();
            modal
                .runner
                .start(CommandKind::MoveBrep, &graph, 1, [0.; 2])
                .unwrap();
            assert!(modal.runner.args().is_empty());
            assert!(eligible_shape_arg(&modal.runner, None, &graph).is_none());
            let outcome =
                frame_with_selection(&ctx, &mut modal, &mut graph, 1, Some(selected), vec![]);
            assert!(outcome.is_none());
            assert!(modal.runner.args().is_empty());
            let outcome = frame_with_selection(
                &ctx,
                &mut modal,
                &mut graph,
                1,
                Some(selected),
                vec![enter()],
            );
            assert!(outcome.is_none());
            assert_eq!(modal.runner.args(), &[Arg::BrepNode(selected)]);
            modal.entry = "10, 0, 0".into();
            let outcome = frame_with_selection(
                &ctx,
                &mut modal,
                &mut graph,
                1,
                Some(selected),
                vec![escape()],
            );
            // The app only changes its selection on Some(Ok(id)).
            assert!(outcome.is_none());
            assert_cancelled_modal(&modal);
            assert_eq!(graph, before);
        }
    }

    #[test]
    fn cancel_fixture_click_visible_cancel_button_discards_draft() {
        fn find_button(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == "終了 / 取消 (Esc)" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(find_button),
                _ => None,
            }
        }

        fn draw(
            ctx: &egui::Context,
            modal: &mut CommandUi,
            graph: &mut Graph,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            ctx.run(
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
                    assert!(modal.show(ctx, graph, 1, None, None, [0.; 2]).is_none());
                },
            )
        }

        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        graph.add(nodes::model::NodeKind::Point, [3., 4.]).unwrap();
        let before = graph.clone();
        let mut modal = CommandUi::default();
        modal.open();
        modal
            .runner
            .start(CommandKind::Box, &graph, 1, [0.; 2])
            .unwrap();
        modal.runner.submit(Arg::Point([1., 2., 3.])).unwrap();
        modal.entry = "27".into();
        modal.numeric_unit = NumericUnit::Centimeter;
        let _ = draw(&ctx, &mut modal, &mut graph, vec![]);
        let output = draw(&ctx, &mut modal, &mut graph, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| find_button(&shape.shape))
            .expect("cancel button must be visible");
        let _ = draw(
            &ctx,
            &mut modal,
            &mut graph,
            vec![egui::Event::PointerMoved(pos)],
        );
        for pressed in [true, false] {
            let _ = draw(
                &ctx,
                &mut modal,
                &mut graph,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_cancelled_modal(&modal);
        assert!(modal.runner.history().is_empty());
        assert_eq!(graph, before);
    }
}
