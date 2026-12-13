//! Small modal frontend for the shared CAD command runner. The normal document
//! edit tracker records the single confirmed graph change; previews run off-thread.
use crate::viewport::{PreviewItem, Viewport};
use eframe::egui;
use nodes::cad_command::{
    Arg, ArgType, CommandKind, CommandRunner, Invocation, Prepared, PreviewRequest,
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
    focus_entry: bool,
    ime_composing: bool,
    message: Option<String>,
    job: Option<Job>,
    preview: Option<Arc<Vec<PreviewItem>>>,
    preview_presented: bool,
    viewport: Viewport,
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
        let selected_arg = selected.map(Arg::BrepNode).filter(|arg| {
            self.runner.next_step().is_some_and(|step| {
                step.selection_requirement().is_some() && step.validate_arg(*arg, graph).is_ok()
            })
        });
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
                        if selected_arg.is_none() {
                            ui.label("有効な B-rep ノードが選択されていません。");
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
                        let enter = response.lost_focus() && !composing && fresh_enter;
                        if !composing && (ui.button("次へ").clicked() || enter) {
                            action = match Arg::parse_numeric(step.arg_type, &self.entry) {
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
                self.stop_job();
                let _ = self.runner.back();
                self.clear_preview();
                Ok(())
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
                    self.focus_entry = true;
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
                outcome = modal.show(ctx, graph, revision, None, None, [0., 0.]);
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
