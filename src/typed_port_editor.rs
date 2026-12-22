//! Opt-in typed wire beta. Never changes the ordinary desktop save pipeline.
mod copy;
#[cfg(test)]
mod fold_tests;
pub(crate) use copy::publish_manual_backup;

use eframe::egui;
use nodes::model::{Node, NodeId, NodeKind};
use nodes::multi_port::session::{PortEditLease, PortSession, WireGesture};
use nodes::multi_port::{
    PRIMARY_PORT, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT, declared_outputs,
    is_copyable_xyz_source,
};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

mod output_declarations;

const SHOWN_LIMIT: usize = 256;
// One conservative UTF-8 leaf limit for copies shared between filesystems.
const PORTABLE_COPY_FILENAME_BYTES: usize = 255;
const AXES: [(u32, &str); 3] = [(X_PORT, "X"), (Y_PORT, "Y"), (Z_PORT, "Z")];

/// One node's wrapped rows. An expanded node's title row is only as tall as the
/// title (like the former standalone title label), so folding controls do not
/// push compact layouts down; the port controls keep the themed size.
fn node_rows<R>(ui: &mut egui::Ui, folded: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let interact = ui.spacing().interact_size;
    ui.scope(|ui| {
        if !folded {
            ui.spacing_mut().interact_size.y = 0.0;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size = interact;
            add(ui)
        })
        .inner
    })
    .inner
}

fn source_caption(source_kinds: &HashMap<NodeId, NodeKind>, endpoint: PortRef) -> String {
    // Port IDs are scoped to a kind; Dispatch A (port 1) is not Point X.
    if let Some(&kind) = source_kinds.get(&endpoint.node)
        && let Some(output) = declared_outputs(kind)
            .into_iter()
            .find(|output| output.id == endpoint.port)
    {
        return format!("#{} 出力 {}", endpoint.node, output.label);
    }
    // Preserve the numeric identity when no declaration can be resolved.
    format!("#{} 出力ポート {}", endpoint.node, endpoint.port)
}

// Accept only ASCII/full-width decimal digits in explicit node IDs; do not
// normalize arbitrary authored names or silently treat an overflow as a prefix.
fn exact_node_number(text: &str) -> Option<NodeId> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    text.chars().try_fold(0_u64, |id, c| {
        let digit = match c {
            '0'..='9' => c as u64 - '0' as u64,
            '０'..='９' => c as u64 - '０' as u64,
            _ => return None,
        };
        id.checked_mul(10)?.checked_add(digit)
    })
}

fn node_caption(node: &Node, kind: &str) -> String {
    let name = node.name.lines().next().unwrap_or_default().trim();
    if name.is_empty() || name == node.kind.spec().label || name == kind {
        format!("#{} {kind}", node.id)
    } else {
        format!("#{} {kind}：{name}", node.id)
    }
}

// UI-only context for a failed normal export; the encoder still owns every
// acceptance/refusal and runs before this helper. Use declared labels, not
// numeric aliases shared by distinct kinds (Dispatch A is never Point X).
fn normal_copy_encode_notice(document: &PortProject, detail: &str) -> String {
    let nodes: HashMap<_, _> = document
        .project
        .graph
        .nodes
        .iter()
        .map(|n| (n.id, n))
        .collect();
    let route = document.wires.iter().find_map(|wire| {
        if wire.from.port == PRIMARY_PORT {
            return None;
        }
        let source = nodes.get(&wire.from.node)?;
        if is_copyable_xyz_source(source.kind)
            && AXES.iter().any(|(port, _)| *port == wire.from.port)
        {
            return None;
        }
        let output = declared_outputs(source.kind)
            .into_iter()
            .find(|p| p.id == wire.from.port)?;
        let target = nodes.get(&wire.to)?;
        let input = target
            .kind
            .spec()
            .inputs
            .iter()
            .find(|p| p.key == wire.input)?;
        let input = if input.label == "入力" {
            "入力".into()
        } else {
            format!("入力 {}", input.label)
        };
        Some(format!(
            "通常形式に変換できない配線があります。{} 出力 {} → {} {input}。",
            node_caption(source, source.kind.spec().label),
            output.label,
            node_caption(target, target.kind.spec().label),
        ))
    });
    let reason = route.unwrap_or_else(|| format!("通常形式のコピーを作成できません。{detail}"));
    format!(
        "{reason} 元の作品と配線は変更していません。配線を残すには「試験形式のコピーを保存」を選んでください。"
    )
}

#[derive(Clone, Copy)]
enum CopyFormat {
    Typed,
    Normal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImeChange {
    None,
    Preview,
    Commit,
    Cancel,
}

// Read before TextEdit, which may consume the frame's IME events.
fn filename_or_filter_ime_event(ui: &egui::Ui, id: egui::Id, composing: bool) -> ImeChange {
    use ImeChange::*;
    if !ui.memory(|memory| memory.has_focus(id)) {
        return None;
    }
    ui.input(|input| {
        input.events.iter().fold(None, |change, event| match event {
            egui::Event::Ime(egui::ImeEvent::Preedit(mark)) if mark.is_empty() => Cancel,
            egui::Event::Ime(egui::ImeEvent::Preedit(_)) => Preview,
            egui::Event::Ime(egui::ImeEvent::Commit(text)) if !text.is_empty() => Commit,
            egui::Event::Ime(egui::ImeEvent::Commit(_)) => Cancel,
            egui::Event::Ime(egui::ImeEvent::Disabled)
                if change != Commit && (composing || change == Preview) =>
            {
                Cancel
            }
            _ => change,
        })
    })
}

#[derive(Default)]
struct CopyIme {
    checkpoint: Option<String>,
    suppress_click: bool,
    wait_for_pointer_release: bool,
}

#[derive(Default)]
struct NodeFilter {
    draft: String,
    applied: String,
    composing: bool,
    ignore_held_enter: bool,
    block_target_until_primary_release: bool,
}

impl NodeFilter {
    fn show(&mut self, ui: &mut egui::Ui, id: egui::Id) -> bool {
        let change = filename_or_filter_ime_event(ui, id, self.composing);
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut self.draft)
                    .id(id)
                    .hint_text("ノード名または #番号")
                    .desired_width(ui.available_width().clamp(120., 190.))
                    .char_limit(96),
            )
            .on_hover_text("Ctrl+F / ⌘F で検索。番号は全角でも入力できます。↓で候補、Enterで選択・接続します。");
        if change == ImeChange::Cancel
            || (change != ImeChange::Commit
                && (self.composing || change == ImeChange::Preview)
                && !response.has_focus())
        {
            self.draft.clone_from(&self.applied);
            self.composing = false;
            ui.ctx().request_repaint();
            return false;
        }
        match change {
            ImeChange::Preview => self.composing = true,
            ImeChange::Commit => self.composing = false,
            ImeChange::None | ImeChange::Cancel => {}
        }
        if !self.composing && self.applied != self.draft {
            self.applied.clone_from(&self.draft);
            true
        } else {
            false
        }
    }
}

struct Editor {
    source: PathBuf,
    session: PortSession,
    pending: Option<(PortRef, WireGesture)>,
    filename: String,
    copy_ime: CopyIme,
    node_filter: NodeFilter,
    // View-only state: a new editor starts expanded, even for reused node IDs.
    folded_nodes: HashSet<NodeId>,
    notice: String,
    last_copy: Option<PathBuf>,
    close: CloseState,
}

#[derive(Default)]
struct CloseState {
    opened: Vec<Wire>,
    tagged_copy: Option<TaggedCopy>,
    verifying: Option<CopyCloseCheck>,
    retired_check: Option<mpsc::Receiver<bool>>,
    copy_not_verified: bool,
    confirming: bool,
    closing: bool,
}

struct TaggedCopy {
    path: PathBuf,
    wires: Vec<Wire>,
    fingerprint: copy::Fingerprint,
}

struct CopyCloseCheck {
    ready: mpsc::Receiver<bool>,
    deadline: Instant,
}

const COPY_CLOSE_CHECK_LIMIT: Duration = Duration::from_secs(2);

fn windows_reserved_copy_filename(name: &str) -> bool {
    if name.contains(['<', '>', '"', '|', '?', '*']) || name.chars().any(|c| c <= '\u{1f}') {
        return true;
    }
    // Windows device names stay reserved even with more than one extension.
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    stem.strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            let mut chars = suffix.chars();
            matches!(chars.next(), Some('1'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
}

impl Editor {
    #[cfg(test)]
    fn open(source: PathBuf) -> Result<Self, String> {
        Self::open_with_cancel(source, &|| false)
    }

    fn open_with_cancel(source: PathBuf, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        let session = PortSession::load_tagged_with_cancel(&source, stop)?;
        let close = CloseState {
            opened: Self::canonical_wires(session.document()),
            ..Default::default()
        };
        Ok(Self {
            source,
            session,
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close,
        })
    }

    fn canonical_wires(document: &PortProject) -> Vec<Wire> {
        let mut wires = document.wires.clone();
        wires.sort_unstable_by(|a, b| {
            a.to.cmp(&b.to)
                .then_with(|| a.input.cmp(&b.input))
                .then_with(|| a.from.cmp(&b.from))
        });
        wires
    }

    /// Native close takes precedence over editor events in the same input pass.
    fn close_frame(&mut self, ctx: &egui::Context) -> bool {
        let requested = ctx.input(|input| input.viewport().close_requested());
        if self.close.closing {
            return true;
        }
        if self
            .close
            .retired_check
            .as_ref()
            .is_some_and(|ready| !matches!(ready.try_recv(), Err(mpsc::TryRecvError::Empty)))
        {
            self.close.retired_check = None;
        }
        let mut failed_check = false;
        if let Some(check) = &self.close.verifying {
            if requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            let (back, held) = egui::Modal::new(egui::Id::new("typed-port-check-saved-copy"))
                .show(ctx, |ui| {
                    ui.heading("保存した配線コピーを確認中");
                    ui.spinner();
                    let back = ui.button("確認を中止して編集に戻る");
                    (back.clicked(), back.is_pointer_button_down_on())
                })
                .inner;
            // A user can cancel even when the worker has just finished.
            // Defer committing Close during an in-progress Back click.
            let escape = ctx.input(|input| {
                !input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Ime(_)))
                    && input.events.iter().any(|event| {
                        matches!(event,
                        egui::Event::Key { key: egui::Key::Escape, pressed: true,
                            repeat: false, modifiers, .. } if *modifiers == egui::Modifiers::NONE)
                    })
            });
            if back || escape {
                self.close.retired_check = self.close.verifying.take().map(|check| check.ready);
                ctx.request_repaint();
                return true;
            }
            if held {
                return true;
            }
            match check.ready.try_recv() {
                Ok(true) if Instant::now() <= check.deadline => {
                    self.close.verifying = None;
                    self.close.closing = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) if Instant::now() < check.deadline => {
                    // Do not permit edits while a close check owns this frame.
                    // The OS may not interrupt a slow share read, so wait only
                    // on this finite UI-side deadline, never join the worker.
                    ctx.request_repaint_after(
                        check.deadline.saturating_duration_since(Instant::now()),
                    );
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    // The OS may leave the checked path blocked. Retire that
                    // attempt and never start a second reader while it drains.
                    self.close.retired_check = self.close.verifying.take().map(|check| check.ready);
                    failed_check = true;
                }
                Ok(_) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.close.verifying = None;
                    failed_check = true;
                }
            }
        }
        if (requested || failed_check) && !self.close.confirming {
            let current = Self::canonical_wires(self.session.document());
            if current == self.close.opened {
                return true;
            }
            if !failed_check
                && self.close.retired_check.is_none()
                && let Some(saved) = &self.close.tagged_copy
                && saved.wires == current
            {
                let (tx, ready) = mpsc::channel();
                let path = saved.path.clone();
                let fingerprint = saved.fingerprint;
                let context = ctx.clone();
                if std::thread::Builder::new()
                    .name("nodes-port-copy-check".into())
                    .spawn(move || {
                        if tx.send(fingerprint.still_matches(&path)).is_ok() {
                            context.request_repaint();
                        }
                    })
                    .is_ok()
                {
                    let deadline = Instant::now() + COPY_CLOSE_CHECK_LIMIT;
                    self.close.verifying = Some(CopyCloseCheck { ready, deadline });
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ctx.request_repaint();
                    return true;
                }
                failed_check = true;
            }
            self.close.copy_not_verified = failed_check;
            if failed_check {
                // A timed-out thread can no longer close this window. Do not
                // start an unbounded series of checks for that same receipt.
                self.close.tagged_copy = None;
                self.notice =
                    "保存した配線コピーを確認できませんでした。別の名前で保存し直してください。"
                        .into();
            }
            self.close.confirming = true;
            // A text edit is not shown behind a modal. Reset only uncommitted
            // preedit, not the applied filter, filename or pending wire.
            if self.node_filter.composing {
                self.node_filter.draft.clone_from(&self.node_filter.applied);
                self.node_filter.composing = false;
            }
            if let Some(committed) = self.copy_ime.checkpoint.take() {
                self.filename = committed;
            }
            self.copy_ime.suppress_click = false;
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
        }
        if !self.close.confirming {
            return false;
        }
        if requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let (escape, block_actions) = ctx.input(|input| {
            let ime = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(_)));
            let escape = !ime
                && input.events.iter().any(|event| {
                    matches!(event, egui::Event::Key {
                        key: egui::Key::Escape, pressed: true, repeat: false, modifiers, ..
                    } if *modifiers == egui::Modifiers::NONE)
                });
            let navigation = input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        pressed: true,
                        ..
                    }
                )
            });
            let activation = input.events.iter().any(|event| {
                matches!(event, egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Space, pressed: true, repeat, ..
                } if *repeat || navigation || escape)
            });
            (escape, requested || failed_check || ime || activation)
        });
        if block_actions {
            // Disabled widgets surrender egui focus. Filter only activation
            // presses instead, leaving Tab navigation and key-up state intact.
            ctx.input_mut(|input| {
                input.events.retain(|event| {
                    !matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Enter | egui::Key::Space,
                            pressed: true,
                            ..
                        }
                    )
                });
            });
        }
        let modal = egui::Modal::new(egui::Id::new("typed-port-unsaved-close")).show(ctx, |ui| {
            ui.heading("未保存の配線があります");
            if self.close.copy_not_verified {
                ui.label("前回の試験形式のコピーを確認できませんでした。");
            }
            ui.label("直接配線を残すには、編集に戻って試験形式のコピーを保存してください。通常形式のコピーでは直接配線を開き直せません。");
            if self.pending.is_some() {
                ui.label("出力を選択中です。編集に戻り、接続先を選ぶか「選択を取り消す」を押してから保存してください。");
            }
            ui.horizontal(|ui| {
                let keep = ui.button("編集に戻る");
                let discard = ui.button("保存せず閉じる");
                (keep.clicked(), discard.clicked())
            })
            .inner
        });
        if !block_actions {
            let (keep, discard) = modal.inner;
            if discard {
                self.close.confirming = false;
                self.close.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if keep || (escape && modal.is_top_modal && !modal.any_popup_open) {
                self.close.confirming = false;
            }
        }
        true
    }

    fn save_copy(&mut self, format: CopyFormat) {
        let name = self.filename.trim();
        let path = Path::new(name);
        let mut parts = path.components();
        if !matches!(parts.next(), Some(Component::Normal(_)))
            || parts.next().is_some()
            || name.contains(['/', '\\', ':'])
            || path.extension().and_then(|x| x.to_str()) != Some("morph")
        {
            self.notice = "同じフォルダーに保存する新しい .morph の名前を入力してください。".into();
            return;
        }
        if name.len() > PORTABLE_COPY_FILENAME_BYTES {
            self.notice = format!(
                "ファイル名が長すぎます。.morph を含めて {PORTABLE_COPY_FILENAME_BYTES}バイト以内にしてください（現在 {}バイト）。元の作品は変更していません。",
                name.len()
            );
            return;
        }
        if windows_reserved_copy_filename(name) {
            self.notice = "Windowsで使えない文字または予約されたファイル名です。別の名前を入力してください。元の作品は変更していません。".into();
            return;
        }
        let destination = self.source.with_file_name(name);
        let (result, completion) = match format {
            CopyFormat::Typed => (
                copy::publish_copy(self.session.document(), &destination, |_| Ok(())).map(Some),
                "試験形式でコピーを保存しました",
            ),
            CopyFormat::Normal => (
                copy::publish_normal_copy(self.session.document(), &destination, |_| Ok(()))
                    .map(|()| None),
                "通常形式でコピーを保存しました",
            ),
        };
        match result {
            Ok(fingerprint) => {
                self.notice = format!("{completion}: {name}");
                if let Some(fingerprint) = fingerprint {
                    self.close.tagged_copy = Some(TaggedCopy {
                        path: destination.clone(),
                        wires: Self::canonical_wires(self.session.document()),
                        fingerprint,
                    });
                }
                self.last_copy = Some(destination);
            }
            Err(copy::CopyError::Encode(detail)) if matches!(format, CopyFormat::Normal) => {
                self.notice = normal_copy_encode_notice(self.session.document(), &detail);
            }
            Err(error) => self.notice = error.notice(),
        }
    }

    fn copy_filename(&mut self, ui: &mut egui::Ui, id: egui::Id, full_width: bool) {
        let composing = self.copy_ime.checkpoint.is_some();
        let change = filename_or_filter_ime_event(ui, id, composing);
        self.copy_ime.suppress_click = composing || change != ImeChange::None;
        if change == ImeChange::Preview && !composing {
            self.copy_ime.checkpoint = Some(self.filename.clone());
        }
        let edit = egui::TextEdit::singleline(&mut self.filename)
            .id(id)
            .hint_text("作品-配線.morph")
            .char_limit(180);
        let response = if full_width {
            ui.add_sized([ui.available_width(), ui.spacing().interact_size.y], edit)
        } else {
            ui.add(edit)
        };
        if change == ImeChange::Commit {
            self.copy_ime.checkpoint = None;
        } else if (change == ImeChange::Cancel || !response.has_focus())
            && let Some(committed) = self.copy_ime.checkpoint.take()
        {
            self.filename = committed;
            ui.ctx().request_repaint();
        }
        if !self.filename.trim().is_empty() {
            response.on_hover_text(&self.filename);
        }
    }

    fn copy_buttons(&mut self, ui: &mut egui::Ui) {
        // A press can be captured by egui on the IME commit frame and
        // reported as a click on a later release. Suppress the whole gesture,
        // without disabling a fresh press after a keyboard-only commit.
        let pointer_down = ui.input(|input| input.pointer.primary_down());
        let blocked = self.copy_ime.suppress_click || self.copy_ime.wait_for_pointer_release;
        self.copy_ime.wait_for_pointer_release = blocked && pointer_down;
        let enabled = self.copy_ime.checkpoint.is_none()
            && !self.filename.trim().is_empty()
            && self.pending.is_none();
        if ui
            .add_enabled(enabled, egui::Button::new("試験形式のコピーを保存"))
            .on_hover_text("試験版だけで開ける別ファイルを作ります。元の作品は変更されません。")
            .clicked()
            && !blocked
        {
            self.save_copy(CopyFormat::Typed);
        }
        if ui
            .add_enabled(enabled, egui::Button::new("通常形式のコピーを保存"))
            .on_hover_text("通常版で開けるコピーを作ります。点・ベクトルの X・Y・Z は成分を取り出すノードに置き換わります。元の作品は変更しません。")
            .clicked()
            && !blocked
        {
            self.save_copy(CopyFormat::Normal);
        }
    }

    fn show_notice(&self, ui: &mut egui::Ui) {
        if self.notice.is_empty() {
            return;
        }
        if self.notice.chars().nth(60).is_none() && !self.notice.contains('\n') {
            ui.add(egui::Label::new(&self.notice).wrap());
            return;
        }
        // An authored name can be hundreds of bytes. Keep the result visible
        // without letting it consume the viewport or closing its detail.
        ui.add(egui::Label::new(&self.notice).truncate());
        egui::CollapsingHeader::new("操作結果の詳細")
            .id_salt("typed-port-copy-notice")
            .show(ui, |ui| {
                if ui.button("詳細をコピー").clicked() {
                    ui.ctx().copy_text(self.notice.clone());
                }
                egui::ScrollArea::vertical()
                    .id_salt("typed-port-copy-notice-text")
                    .max_height(90.)
                    .show(ui, |ui| ui.add(egui::Label::new(&self.notice).wrap()));
            });
    }

    fn history(&mut self, undo: bool) {
        self.pending = None;
        let changed = if undo {
            self.session.undo()
        } else {
            self.session.redo()
        };
        match changed {
            Ok(true) => {
                self.notice = if undo {
                    "配線を元に戻しました。"
                } else {
                    "配線をやり直しました。"
                }
                .into()
            }
            Ok(false) => {}
            Err(e) => self.notice = e,
        }
    }

    /// Only the presentation changes: neither the session lease nor the pending
    /// endpoint is touched. Keep title controls out of the existing port Tab order.
    fn fold_header(&mut self, ui: &mut egui::Ui, id: NodeId, title: &str, folded: bool) {
        let hint = if folded {
            "展開する"
        } else {
            "折りたたむ"
        };
        let (icon, arrow) = ui.allocate_exact_size(egui::vec2(14., 14.), egui::Sense::CLICK);
        let c = icon.center();
        let points = if folded {
            [
                c + egui::vec2(-2., -4.),
                c + egui::vec2(2., 0.),
                c + egui::vec2(-2., 4.),
            ]
        } else {
            [
                c + egui::vec2(-4., -2.),
                c + egui::vec2(0., 2.),
                c + egui::vec2(4., -2.),
            ]
        };
        ui.painter().add(egui::Shape::line(
            points.to_vec(),
            egui::Stroke::new(1.5_f32, crate::theme::muted()),
        ));
        let arrow = arrow.on_hover_text(hint);
        let title = ui
            .add(egui::Label::new(title).truncate().sense(egui::Sense::CLICK))
            .on_hover_text(format!("{title}\nクリックまたは右クリックで{hint}"));
        if arrow.clicked()
            || arrow.secondary_clicked()
            || title.clicked()
            || title.secondary_clicked()
        {
            if folded {
                self.folded_nodes.remove(&id);
            } else {
                self.folded_nodes.insert(id);
            }
            // Finish the current frame using one consistent layout snapshot.
            ui.ctx().request_repaint();
        }
    }

    fn input_source(&self, to: NodeId, key: &str) -> Option<PortRef> {
        self.session
            .document()
            .wires
            .iter()
            .find(|wire| wire.to == to && wire.input == key)
            .map(|wire| wire.from)
    }

    fn disconnect(&mut self, to: NodeId, key: &str, name: &str, expected: PortRef) {
        let lease = self.session.lease();
        self.notice = match self
            .session
            .replace_input_wire(&lease, Some(expected), None, to, key)
        {
            Ok(true) => format!("配線を外しました: #{to} / {name}"),
            Ok(false) => "外す配線がありません。".into(),
            Err(e) => format!("配線を外せません。{e}"),
        };
    }

    fn output_disconnect_menu(&mut self, output: &egui::Response, endpoint: PortRef, cancel: bool) {
        // A menu is an intent for a particular endpoint and session generation,
        // not permission to delete whatever happens to be connected later.
        let key = egui::Id::new("typed-output-disconnect-intent");
        if output.secondary_clicked() {
            output
                .ctx
                .data_mut(|data| data.insert_temp(key, (endpoint, self.session.lease())));
        }
        output.context_menu(|ui| {
            let intent = ui
                .ctx()
                .data(|data| data.get_temp::<(PortRef, PortEditLease)>(key));
            let count = self
                .session
                .document()
                .wires
                .iter()
                .filter(|wire| wire.from == endpoint)
                .count();
            let enabled = !cancel
                && self.pending.is_none()
                && count != 0
                && intent.as_ref().is_some_and(|(from, lease)| {
                    *from == endpoint && self.session.lease_is_current(lease)
                });
            let remove = ui.add_enabled(
                enabled,
                egui::Button::new(format!("この出力の配線をすべて外す（{count} 本）")),
            );
            if enabled && remove.clicked() {
                if let Some((_, lease)) = intent {
                    self.notice = match self.session.disconnect_output(&lease, endpoint) {
                        Ok(n) => format!("出力の配線を {n} 本外しました。"),
                        Err(e) => format!("配線を外せません。{e}"),
                    };
                }
                ui.close();
            }
            if cancel || ui.button("出力解除をキャンセル").clicked() {
                ui.close();
            }
        });
        // Closing by Escape, an outside click or a menu action discards the
        // captured intent. An unrelated output must not clear an open menu.
        if !output.context_menu_opened() {
            output.ctx.data_mut(|data| {
                if data
                    .get_temp::<(PortRef, PortEditLease)>(key)
                    .is_some_and(|(from, _)| from == endpoint)
                {
                    data.remove::<(PortRef, PortEditLease)>(key);
                }
            });
        }
    }

    fn arm_input_move(&mut self, to: NodeId, key: &str, from: PortRef) {
        match self.session.begin_input_wire_move(to, key, from) {
            Ok(gesture) => self.pending = Some((from, gesture)),
            Err(error) => self.notice = format!("配線を移動できません。{error}"),
        }
    }

    fn input_move_menu(
        &mut self,
        row: &egui::Response,
        to: NodeId,
        key: &str,
        from: PortRef,
        repeat_activation: bool,
    ) {
        // Caption labels do not consistently acquire keyboard focus on a
        // pointer release. This row is an explicit keyboard target: give
        // it focus on its own primary click, without mutating the document.
        let hit = row.interact_rect;
        let visible = hit.width() >= 6. && hit.height() >= 6.;
        if visible && row.clicked_by(egui::PointerButton::Primary) {
            row.request_focus();
        }
        #[cfg(test)]
        row.ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new(("typed-move-test-caption", to, key)),
                (row.id, visible, row.rect, row.interact_rect),
            );
        });
        let can_start_by_key = self.pending.is_none()
            && !self.node_filter.composing
            && self.copy_ime.checkpoint.is_none()
            && row.has_focus()
            && visible
            && !egui::Popup::is_any_open(&row.ctx)
            && !repeat_activation
            && row.ctx.input_mut(|input| {
                let competing_input = input.events.iter().any(|event| matches!(event,
                    egui::Event::Ime(_) | egui::Event::Key { key: egui::Key::Tab | egui::Key::Escape, pressed: true, .. } | egui::Event::PointerButton { .. }
                ));
                if competing_input || !input.focused {
                    return false;
                }
                let press = input.events.iter().position(|event| matches!(
                    event, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, modifiers, .. }
                    if *modifiers == egui::Modifiers::NONE
                ));
                press.is_some_and(|idx| { input.events.remove(idx); true })
            });
        if can_start_by_key {
            self.arm_input_move(to, key, from);
            return;
        }
        let intent_id = row.id.with("move-wire-intent");
        if row.secondary_clicked() {
            row.ctx.data_mut(|data| {
                data.insert_temp(intent_id, (from, self.session.lease()));
            });
        }
        row.context_menu(|ui| {
            let intent = ui
                .ctx()
                .data(|data| data.get_temp::<(PortRef, PortEditLease)>(intent_id));
            let enabled = self.pending.is_none()
                && intent.as_ref().is_some_and(|(endpoint, lease)| {
                    *endpoint == from && self.session.lease_is_current(lease)
                });
            let action = ui.add_enabled(enabled, egui::Button::new("この配線を移動"));
            if action.clicked()
                && (!repeat_activation || action.clicked_by(egui::PointerButton::Primary))
            {
                self.arm_input_move(to, key, from);
                ui.close();
            }
        });
        if !row.context_menu_opened() {
            row.ctx
                .data_mut(|data| data.remove::<(PortRef, PortEditLease)>(intent_id));
        }
    }

    fn target(&mut self, to: NodeId, key: &str, name: &str, replacing: bool) {
        if let Some((from, gesture)) = self.pending.take() {
            let moved = gesture.is_move();
            let (result, retry) = self.session.finish_wire_with_retry(gesture, to, key);
            self.pending = retry.map(|gesture| (from, gesture));
            self.notice = match result {
                Ok(true) if moved => format!("配線を移動しました: #{to} / {name}"),
                Ok(true) if replacing => format!("配線を差し替えました: #{to} / {name}"),
                Ok(true) => format!("配線しました: #{to} / {name}"),
                Ok(false) => "配線はすでに同じです。".into(),
                Err(e) => format!("配線できません。{e}"),
            };
        }
    }
}

fn escape_without_ime(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        input.key_pressed(egui::Key::Escape)
            && !input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(_)))
    })
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.close_frame(ctx) {
            return;
        }
        let (fresh_activation, repeat_activation) = ctx.input(|input| {
            let mut repeated = false;
            let mut fresh = false;
            for event in &input.events {
                if let egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Space,
                    pressed: true,
                    repeat,
                    ..
                } = event
                {
                    repeated |= *repeat;
                    fresh |= !*repeat;
                }
            }
            (fresh, repeated && !fresh)
        });
        let wire_click = |response: &egui::Response| {
            if !response.clicked() {
                return false;
            }
            if response.clicked_by(egui::PointerButton::Primary) {
                return true;
            }
            if repeat_activation {
                return false;
            }
            // egui can synthesize a primary click for keyboard focus even when
            // the button is entirely clipped. Reveal it before editing the wire.
            if !response.interact_rect.is_positive() {
                if fresh_activation {
                    // A hidden keyboard activation takes precedence over the
                    // remaining smooth wheel movement for this frame.
                    response
                        .ctx
                        .input_mut(|input| input.smooth_scroll_delta.y = 0.);
                }
                response.scroll_to_me_animation(
                    Some(egui::Align::Center),
                    egui::style::ScrollAnimation::none(),
                );
                response.ctx.request_repaint();
                return false;
            }
            true
        };
        let filename_id = egui::Id::new("typed-port-copy-name");
        let filter_id = egui::Id::new("typed-port-node-filter");
        let filter_owns_ime = ctx
            .memory(|memory| memory.has_focus(filter_id) || memory.had_focus_last_frame(filter_id));
        let (primary_pressed, primary_down, filter_ime_event) = ctx.input(|input| {
            let primary = egui::PointerButton::Primary;
            let filter_ime_event = filter_owns_ime
                && input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Ime(egui::ImeEvent::Preedit(_) | egui::ImeEvent::Commit(_))
                    )
                });
            (
                input.pointer.button_pressed(primary),
                input.pointer.button_down(primary),
                filter_ime_event,
            )
        });
        // Search may keep old destinations visible during preedit. Reject an
        // input click that started on those rows, even if focus/IME clears on
        // release. A new gesture after composition can use the committed query.
        let block_target_pointer = self.node_filter.block_target_until_primary_release
            || (self.pending.is_some()
                && primary_pressed
                && (self.node_filter.composing || filter_ime_event));
        self.node_filter.block_target_until_primary_release = block_target_pointer && primary_down;
        let focus_query = !self.node_filter.composing
            && self.copy_ime.checkpoint.is_none()
            && ctx.input_mut(|input| {
                !input.key_pressed(egui::Key::Escape)
                    && !input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Ime(_)))
                    && input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
            });
        if focus_query {
            ctx.memory_mut(|memory| memory.request_focus(filter_id));
        }
        let move_to_match = !focus_query
            && !self.node_filter.composing
            && !self.node_filter.applied.trim().is_empty()
            && ctx.memory(|memory| memory.has_focus(filter_id))
            && ctx.input_mut(|input| {
                let down = input.events.iter().any(|event| {
                    matches!(event, egui::Event::Key {
                        key: egui::Key::ArrowDown, pressed: true, repeat: false, modifiers, ..
                    } if *modifiers == egui::Modifiers::NONE)
                });
                if !down
                    || input.key_pressed(egui::Key::Escape)
                    || input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Ime(_)))
                {
                    return false;
                }
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                true
            });
        if (focus_query || move_to_match) && ctx.input(|input| input.key_down(egui::Key::Enter)) {
            self.node_filter.ignore_held_enter = true;
        }
        if self.node_filter.ignore_held_enter {
            self.node_filter.ignore_held_enter = ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                input.key_down(egui::Key::Enter)
            });
        }
        let cancel = escape_without_ime(ctx); // Preserve context-menu dismissal.
        let fresh_wire_cancel = ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(event, egui::Event::Key {
                    key: egui::Key::Escape, pressed: true, repeat: false, modifiers, ..
                } if *modifiers == egui::Modifiers::NONE)
            }) && !input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(_)))
        });
        if fresh_wire_cancel
            && !self.node_filter.composing
            && self.copy_ime.checkpoint.is_none()
            && !ctx.memory(|memory| {
                // egui may surrender text focus at the start of the Escape frame.
                [filename_id, filter_id]
                    .into_iter()
                    .any(|id| memory.has_focus(id) || memory.had_focus_last_frame(id))
            })
        {
            self.pending = None;
        }
        let source_kinds: HashMap<_, _> = self
            .session
            .document()
            .project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node.kind))
            .collect();
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut filter_changed = ui.horizontal_wrapped(|ui| {
                ui.heading("複数出力の配線（試験版）");
                self.node_filter.show(ui, filter_id)
            }).inner;
            ui.label("点・ベクトルの出力 X・Y・Z を選び、足し算・直方体・円柱・球の入力を選んで接続します。元の作品は上書きしません。");
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.session.can_undo(), egui::Button::new("元に戻す")).clicked() {
                    self.history(true);
                }
                if ui.add_enabled(self.session.can_redo(), egui::Button::new("やり直す")).clicked() {
                    self.history(false);
                }
                if ui.add_enabled(self.pending.is_some(), egui::Button::new("選択を取り消す")).clicked() {
                    self.pending = None;
                }
                if let Some((selected, gesture)) = self.pending.as_ref() {
                    let caption = source_caption(&source_kinds, *selected);
                    if gesture.is_move() {
                        ui.label(format!("移動中: {caption}。空いている入力を選んでください。"));
                    } else {
                        ui.label(format!("選択中: {caption}"));
                    }
                }
            });
            if ui.available_width() < 580. {
                ui.label("コピーのファイル名");
                self.copy_filename(ui, filename_id, true);
                ui.horizontal_wrapped(|ui| self.copy_buttons(ui));
            } else {
                ui.horizontal_wrapped(|ui| {
                    self.copy_filename(ui, filename_id, false);
                    self.copy_buttons(ui);
                });
            }
            self.show_notice(ui);
            let query = self.node_filter.applied.trim().to_lowercase();
            let number = query.strip_prefix(['#', '＃']).map(exact_node_number);
            let matches_filter = |node: &Node| match number {
                Some(id) => id == Some(node.id),
                None => query.is_empty()
                    || node.name.to_lowercase().contains(&query)
                    || node.kind.spec().label.to_lowercase().contains(&query),
            };
            let model = &self.session.document().project.graph;
            let sources: Vec<_> = model
                .nodes
                .iter()
                .filter(|n| is_copyable_xyz_source(n.kind) && matches_filter(n))
                .take(SHOWN_LIMIT)
                .map(|n| {
                    let kind = match (n.kind == NodeKind::ConstructVector, n.baked.is_some()) {
                        (true, true) => "ベクトル（値として固定）",
                        (true, false) => "ベクトル",
                        (false, true) => "点（値として固定）",
                        (false, false) => "点",
                    };
                    (n.id, n.kind, node_caption(n, kind))
                })
                .collect();
            const ADD: &[(&str, &str)] = &[("a", "A"), ("b", "B")];
            const BOX: &[(&str, &str)] = &[("width", "幅"), ("depth", "奥行き"), ("height", "高さ")];
            const CYLINDER: &[(&str, &str)] = &[("radius", "半径"), ("height", "高さ")];
            const SPHERE: &[(&str, &str)] = &[("radius", "半径")];
            const REROUTE: &[(&str, &str)] = &[("value", "値")];
            let moving = self.pending.as_ref().is_some_and(|(_, gesture)| gesture.is_move());
            let wired_targets: HashSet<_> = self.session.document().wires.iter().map(|wire| wire.to).collect();
            let targets: Vec<_> = model
                .nodes
                .iter()
                .filter(|n| n.baked.is_none() && matches_filter(n))
                .filter_map(|n| match &n.kind {
                    NodeKind::Add => Some((n.id, node_caption(n, "足し算"), ADD)),
                    NodeKind::ExactBox => Some((n.id, node_caption(n, "直方体"), BOX)),
                    NodeKind::ExactCylinder => Some((n.id, node_caption(n, "円柱"), CYLINDER)),
                    NodeKind::ExactSphere => Some((n.id, node_caption(n, "厳密球"), SPHERE)),
                    NodeKind::Reroute if moving || wired_targets.contains(&n.id) => {
                        Some((n.id, node_caption(n, "中継"), REROUTE))
                    }
                    _ => None,
                })
                .take(SHOWN_LIMIT)
                .collect();

            let empty_target_missing = moving && !targets.iter().any(|(id, _, inputs)| {
                inputs.iter().any(|(key, _)| self.input_source(*id, key).is_none())
            });
            if self.pending.is_some() && !query.is_empty() && (targets.is_empty() || empty_target_missing) {
                ui.label(if moving {
                    "絞り込みで空いている接続先が見つかりません。移動中の配線はそのままです。"
                } else {
                    "絞り込みで接続先が見つかりません。選択中の出力はそのままです。"
                });
                let can_clear = !self.node_filter.composing
                    && !ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))));
                if ui.add_enabled(can_clear, egui::Button::new("接続先の絞り込みを解除")).clicked() {
                    self.node_filter.draft.clear();
                    self.node_filter.applied.clear();
                    filter_changed = true;
                    ui.ctx().request_repaint();
                }
            }

            // An explicit key reveal must be applied before the next fresh
            // key activation; ordinary wheel and search scroll stay animated.
            let mut scroll = egui::ScrollArea::vertical().animated(!fresh_activation);
            if filter_changed {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show(ui, |ui| {
                if !query.is_empty() && sources.is_empty() && targets.is_empty() {
                    ui.label("該当する出力元や接続先がありません。");
                    output_declarations::show(ui, self.session.document(), &matches_filter);
                    return;
                }
                let mut first_output = None;
                let mut first_input = None;
                ui.heading("点・ベクトルの出力");
                for (id, kind, title) in sources {
                    let folded = self.folded_nodes.contains(&id);
                    node_rows(ui, folded, |ui| {
                        self.fold_header(ui, id, &title, folded);
                        if !folded {
                            ui.end_row();
                        }
                        // Both modes use the same output buttons and endpoint IDs.
                        for (port, axis) in AXES {
                            let endpoint = PortRef { node: id, port };
                            let selected = self.pending.as_ref().is_some_and(|(p, _)| *p == endpoint);
                            let output = ui.push_id(("source", id, port), |ui| {
                                ui.add_enabled(!moving, egui::Button::new(format!("#{id} 出力 {axis}")).selected(selected))
                            }).inner
                              .on_disabled_hover_text("配線を移動中です。別の出力を選ぶには、先に移動を取り消してください。");
                            let output = output.on_hover_ui(|ui| {
                                ui.label(crate::output_port_metadata::tooltip(kind, port));
                            });
                            if wire_click(&output) {
                                output.request_focus();
                                match self.session.begin_wire(endpoint) {
                                    Ok(gesture) => self.pending = Some((endpoint, gesture)),
                                    Err(err) => self.notice = err,
                                }
                            }
                            self.output_disconnect_menu(&output, endpoint, cancel);
                            if move_to_match && first_output.is_none() && output.enabled() {
                                first_output = Some(output);
                            }
                        }
                    });
                }
                ui.heading("接続先の入力");
                for (id, title, inputs) in targets {
                    let folded = self.folded_nodes.contains(&id);
                    node_rows(ui, folded, |ui| {
                        self.fold_header(ui, id, &title, folded);
                        for &(key, name) in inputs {
                            if !folded {
                                ui.end_row();
                            }
                            // Fold only row breaks; input actions, captions and removal remain.
                            let old = self.input_source(id, key);
                            let selection = self.pending.as_ref().map(|(endpoint, _)| *endpoint);
                            let moving = self.pending.as_ref().is_some_and(|(_, gesture)| gesture.is_move());
                            let replacing = !moving && matches!((old, selection), (Some(old), Some(next)) if old != next);
                            let action = if replacing {
                                format!("#{id} {name}を差し替え")
                            } else if let (Some(old), Some(next)) = (old, selection)
                                && old == next
                            {
                                format!("#{id} 入力 {name}（接続済み）")
                            } else {
                                format!("#{id} 入力 {name}")
                            };
                            let input = ui.push_id(("target", id, key), |ui| {
                                ui.add_enabled(selection.is_some() && (!moving || old.is_none()), egui::Button::new(action))
                            }).inner;
                            if !(block_target_pointer && input.clicked_by(egui::PointerButton::Primary))
                                && wire_click(&input)
                            {
                                self.target(id, key, name, replacing);
                            }
                            if move_to_match && first_input.is_none() && input.enabled() {
                                first_input = Some(input);
                            }

                            if let Some(source) = self.input_source(id, key) {
                                let caption = ui.push_id(("input-source", id, key), |ui| {
                                    ui.add(egui::Label::new(format!("← {}", source_caption(&source_kinds, source))).selectable(false).sense(egui::Sense::click()))
                                }).inner.on_hover_ui(|ui| {
                                        ui.label("右クリック、またはフォーカスして Enter で配線を移動");
                                        if let Some(&kind) = source_kinds.get(&source.node) {
                                            ui.label(crate::output_port_metadata::tooltip(kind, source.port));
                                        } else {
                                            ui.label("出力元の宣言なし / Source declaration unavailable");
                                        }
                                    });
                                self.input_move_menu(&caption, id, key, source, repeat_activation);
                                let remove = ui.push_id(("disconnect", id, key), |ui|
                                    ui.add_enabled(self.pending.is_none(), egui::Button::new(format!("#{id} 入力 {name} の配線を外す")))
                                ).inner;
                                if wire_click(&remove) {
                                    self.disconnect(id, key, name, source);
                                }
                            }
                        }
                    });
                }
                ui.label("絞り込み後、出力元と接続先はそれぞれ最大256ノードまで表示します。");
                // Focus only after both lists handle their events. A coincident
                // key must not activate a control that did not yet have focus.
                // During a move, an output is not an alternate destination.
                // Leave search focused if nothing here can accept the wire.
                if let Some(next) = first_input.or(if moving { None } else { first_output }) {
                    next.request_focus();
                    next.scroll_to_me(None);
                }
                output_declarations::show(ui, self.session.document(), &matches_filter);
            });
        });
    }
}

struct EditorWatch {
    stop: Arc<AtomicBool>,
    deadline: Instant,
}
impl solidcraft_kernel::watch::Watch for EditorWatch {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }
    fn progress(&self, _: &'static str, _: usize, _: usize) {}
}
struct OpenTask {
    stop: Arc<AtomicBool>,
    ready: mpsc::Receiver<Result<Editor, String>>,
}
impl Drop for OpenTask {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct OpeningEditor {
    label: String,
    task: Option<OpenTask>,
    editor: Option<Editor>,
    notice: String,
}
impl OpeningEditor {
    fn start(path: PathBuf, ctx: &egui::Context) -> Self {
        use solidcraft_kernel::watch::{Watch, watching};
        let label: String = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let (tx, ready) = mpsc::sync_channel(1);
        let context = ctx.clone();
        let started = std::thread::Builder::new()
            .name("nodes-port-editor-open".into())
            .spawn(move || {
                let watch = Arc::new(EditorWatch {
                    stop: signal.clone(),
                    deadline: Instant::now() + Duration::from_secs(30),
                });
                let result = watching(watch.clone(), || {
                    Editor::open_with_cancel(path, &|| watch.cancelled())
                });
                let result = if watch.cancelled() {
                    Err("作品の読み込みを停止しました。".into())
                } else {
                    result
                };
                if !signal.load(Ordering::Relaxed) {
                    let _ = tx.send(result);
                    context.request_repaint();
                }
            });
        if started.is_ok() {
            Self {
                label,
                task: Some(OpenTask { stop, ready }),
                editor: None,
                notice: String::new(),
            }
        } else {
            Self {
                label,
                task: None,
                editor: None,
                notice: "読み込みを開始できませんでした。".into(),
            }
        }
    }

    fn finish_loading(&mut self, ctx: &egui::Context, result: Result<Editor, String>) {
        self.task.take(); // The worker belongs to this loading state.
        // Keystrokes aimed at Stop or the previous document must not carry
        // their focus into a new or reactivated document.
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        match result {
            Ok(editor) => {
                self.notice.clear();
                self.editor = Some(editor);
            }
            Err(error) => {
                if let Some(previous) = &mut self.editor {
                    // Keep content, file name, unsaved copy name and history,
                    // but require a fresh pick for any panel command.
                    previous.pending = None;
                    previous.notice = error.clone();
                }
                self.notice = error;
            }
        }
        ctx.request_repaint();
    }
}

impl eframe::App for OpeningEditor {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.task.is_none()
            && let Some(editor) = &mut self.editor
        {
            editor.update(ctx, frame);
            return;
        }
        let mut clicked = false;
        let mut held = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.task.is_some() {
                ui.heading("読み込み中");
                ui.label(&self.label);
                ui.spinner();
                let button = ui.button("読み込みを中止");
                clicked = button.clicked();
                held = button.is_pointer_button_down_on();
                ui.label("Escでも中止できます。");
            } else {
                ui.label(&self.notice);
            }
        });
        if let Some(task) = &self.task {
            // Cancel outranks even a completion already in the channel.
            let result = if clicked || escape_without_ime(ctx) {
                Err("作品の読み込みを停止しました。".into())
            } else if held {
                return; // A worker repaint cannot remove a held Stop button.
            } else {
                match task.ready.try_recv() {
                    Ok(result) => result,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Err("作品を読み込めませんでした。".into())
                    }
                    Err(mpsc::TryRecvError::Empty) => return,
                }
            };
            self.finish_loading(ctx, result);
        }
    }
}

pub(crate) fn launch(path: &Path, icon: egui::IconData) -> eframe::Result<()> {
    let path = path.to_owned();
    eframe::run_native(
        "NODES · 複数出力の配線",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([760., 620.])
                .with_icon(icon),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |cc| {
            crate::theme::configure(&cc.egui_ctx, crate::theme::Mode::Dark);
            Ok(Box::new(OpeningEditor::start(path, &cc.egui_ctx)))
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn bulky_copy_refusal_does_not_hide_the_canvas_and_remains_copyable() {
        use nodes::multi_port::DISPATCH_A_PORT;
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let source = graph.add(NodeKind::SetDispatch, [100., 0.]).unwrap();
        let sink = graph.add(NodeKind::Reroute, [150., 0.]).unwrap();
        graph.node_mut(source).unwrap().name = "送り元".repeat(51);
        graph.node_mut(sink).unwrap().name = "宛て先".repeat(51);
        let mut doc = PortProject::from_legacy(Project::new("test", graph)).unwrap();
        doc.connect(
            PortRef {
                node: source,
                port: DISPATCH_A_PORT,
            },
            sink,
            "value",
        )
        .unwrap();
        let before = doc.encode().unwrap();
        let mut e = Editor {
            source: PathBuf::from("do-not-create-a-copy.json"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: "未変換.morph".into(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        e.save_copy(CopyFormat::Normal);
        let notice = e.notice.clone();
        assert!(
            notice.contains("通常形式に変換できない配線") && notice.contains(&"宛て先".repeat(51))
        );
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 440.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let find_visible = |f: &egui::FullOutput, t: &str| {
            f.shapes
                .iter()
                .find_map(|s| find(&s.shape, t).filter(|p| s.clip_rect.contains(*p)))
        };
        let _ = paint(&mut e, vec![]);
        let f = paint(&mut e, vec![]);
        assert!(
            find_visible(&f, &format!("#{point} 出力 X")).is_some(),
            "long status pushed the next output out of view"
        );
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let detail = find_visible(&f, "操作結果の詳細").unwrap();
        let _ = paint(
            &mut e,
            vec![egui::Event::PointerMoved(detail), pointer(detail, true)],
        );
        let _ = paint(&mut e, vec![pointer(detail, false)]);
        let f = paint(&mut e, vec![]);
        let copy = find_visible(&f, "詳細をコピー").unwrap();
        let _ = paint(
            &mut e,
            vec![egui::Event::PointerMoved(copy), pointer(copy, true)],
        );
        let f = paint(&mut e, vec![pointer(copy, false)]);
        assert!(
            f.platform_output
                .commands
                .iter()
                .any(|c| matches!(c,egui::OutputCommand::CopyText(t) if t==&notice))
        );
        assert_eq!(e.session.encoded(), before);
        assert!(e.last_copy.is_none() && !e.session.can_undo());
    }

    use super::*;
    use nodes::{
        model::{Graph, Value},
        multi_port::{PortEvaluator, PortProject},
        persistence::Project,
    };
    use std::fs;

    fn find(shape: &egui::Shape, exact: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == exact => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, exact)),
            _ => None,
        }
    }

    #[test]
    fn held_stop_beats_editor_worker_completion_without_file_actions() {
        let staged = PortProject::from_legacy(Project::new("late", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        let (tx, ready) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mut opening = OpeningEditor {
            label: "試作.morph".into(),
            task: Some(OpenTask {
                stop: stop.clone(),
                ready,
            }),
            editor: None,
            notice: String::new(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |v: &mut OpeningEditor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |g| eframe::App::update(v, g, &mut frame),
            )
        };
        let first = draw(&mut opening, vec![]);
        let contains =
            |f: &egui::FullOutput, name: &str| f.shapes.iter().find_map(|s| find(&s.shape, name));
        let at = contains(&first, "読み込みを中止").unwrap();
        assert!(contains(&first, "試験形式のコピーを保存").is_none());
        let event = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(
            &mut opening,
            vec![egui::Event::PointerMoved(at), event(true)],
        );
        tx.send(Ok(Editor {
            source: PathBuf::from("never-saved.morph"),
            session: PortSession::open_tagged(&staged).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        }))
        .unwrap();
        let held = draw(&mut opening, vec![]);
        assert!(contains(&held, "読み込みを中止").is_some() && opening.editor.is_none());
        let _ = draw(&mut opening, vec![event(false)]);
        let last = draw(&mut opening, vec![]);
        assert!(stop.load(Ordering::Relaxed) && opening.task.is_none() && opening.editor.is_none());
        assert!(contains(&last, "作品の読み込みを停止しました。").is_some());
        assert!(contains(&last, "試験形式のコピーを保存").is_none());
    }

    #[test]
    fn real_editor_worker_opens_only_tagged_projects_without_writing() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-port-open-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let path = dir.0.join("tagged.morph");
        let legacy = dir.0.join("ordinary.morph");
        let project = Project::new("loaded", Graph::default());
        let old = serde_json::to_vec(&project).unwrap();
        let tagged = PortProject::from_legacy(project).unwrap().encode().unwrap();
        fs::write(&path, &tagged).unwrap();
        fs::write(&legacy, &old).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |open: &mut OpeningEditor| {
            let _ = ctx.run(egui::RawInput::default(), |g| {
                eframe::App::update(open, g, &mut frame)
            });
        };
        for (p, expected) in [(&path, Some(&tagged)), (&legacy, None)] {
            let mut open = OpeningEditor::start(p.clone(), &ctx);
            let end = Instant::now() + Duration::from_secs(2);
            while open.task.is_some() {
                assert!(Instant::now() < end);
                paint(&mut open);
                std::thread::sleep(Duration::from_millis(2));
            }
            match (open.editor, expected) {
                (Some(e), Some(bytes)) => {
                    assert_eq!(e.session.encoded(), bytes);
                    assert!(!e.session.can_undo() && !e.session.can_redo());
                    assert!(e.pending.is_none() && e.last_copy.is_none());
                }
                (None, None) => assert!(!open.notice.is_empty()),
                _ => panic!("strict tagged opening mismatch"),
            }
        }
        assert_eq!(fs::read(&path).unwrap(), tagged);
        assert_eq!(fs::read(&legacy).unwrap(), old);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn output_context_menu_cancel_fanout_and_history() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let a = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let b = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("output menu", graph)).unwrap();
        doc.connect(z, a, "a").unwrap();
        doc.connect(x, a, "b").unwrap();
        doc.connect(z, b, "a").unwrap();
        let mut e = Editor {
            source: PathBuf::from("not-written.morph"),
            session: PortSession::open_tagged(&doc.encode().unwrap()).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let before = e.session.encoded().to_vec();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let mut click = |e: &mut Editor, label: &str, button| {
            let _ = draw(e, vec![]);
            let at = draw(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label))
                .unwrap_or_else(|| panic!("missing control: {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = draw(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = draw(e, vec![event(false)]);
        };
        let label = format!("#{point} 出力 Z");
        click(&mut e, &label, egui::PointerButton::Secondary);
        click(&mut e, "出力解除をキャンセル", egui::PointerButton::Primary);
        assert_eq!(e.session.encoded(), before);
        assert!(!e.session.can_undo());
        assert!(e.pending.is_none());

        click(&mut e, &label, egui::PointerButton::Secondary);
        click(
            &mut e,
            "この出力の配線をすべて外す（2 本）",
            egui::PointerButton::Primary,
        );
        assert_eq!(e.session.document().wires.len(), 1);
        assert_eq!(e.input_source(a, "b"), Some(x));
        assert_eq!(e.input_source(a, "a"), None);
        assert_eq!(e.input_source(b, "a"), None);
        assert!(e.pending.is_none());
        let after = e.session.encoded().to_vec();
        click(&mut e, "元に戻す", egui::PointerButton::Primary);
        assert_eq!(e.session.encoded(), before);
        assert!(!e.session.can_undo());
        click(&mut e, "やり直す", egui::PointerButton::Primary);
        assert_eq!(e.session.encoded(), after);

        // Escape from a real open menu must leave both the routes and the
        // existing Redo entry intact, not create another history checkpoint.
        click(&mut e, "元に戻す", egui::PointerButton::Primary);
        click(&mut e, &label, egui::PointerButton::Secondary);
        let menu = draw(&mut e, vec![]);
        assert!(menu.shapes.iter().any(|s| {
            find(&s.shape, "この出力の配線をすべて外す（2 本）").is_some()
        }));
        let escape = |pressed| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(&mut e, vec![escape(true)]);
        let _ = draw(&mut e, vec![escape(false)]);
        let closed = draw(&mut e, vec![]);
        assert!(
            closed
                .shapes
                .iter()
                .all(|s| find(&s.shape, "出力解除をキャンセル").is_none())
        );
        assert_eq!(e.session.encoded(), before);
        assert!(!e.session.can_undo());
        assert!(e.session.can_redo());
        assert!(e.pending.is_none());
    }

    #[test]
    fn real_typed_editor_moves_dispatch_b_once_and_reopens_a_safe_copy() {
        exercise_real_dispatch_wire_move(1060., false);
    }

    #[test]
    fn narrow_typed_editor_preserves_named_wire_move_across_actual_search() {
        exercise_real_dispatch_wire_move(320., true);
    }

    #[test]
    fn actual_tab_to_caption_and_arrow_to_destination_move_only_the_named_wire() {
        exercise_keyboard_move_with_optional_filter_miss(false, false, false, false, false, false);
    }

    #[test]
    fn keyboard_filter_miss_does_not_replace_an_armed_move_with_another_output() {
        exercise_keyboard_move_with_optional_filter_miss(true, false, false, false, false, false);
    }

    #[test]
    fn keyboard_move_cycle_rejection_retains_the_arm_for_a_different_empty_input() {
        exercise_keyboard_move_with_optional_filter_miss(false, true, false, false, false, false);
    }

    #[test]
    fn clicking_other_output_does_not_change_the_armed_exact_move() {
        exercise_keyboard_move_with_optional_filter_miss(false, false, true, false, false, false);
    }

    #[test]
    fn clearing_deep_destination_filter_reveals_top_without_disarming_wire() {
        exercise_keyboard_move_with_optional_filter_miss(false, false, false, true, false, false);
    }

    #[test]
    fn hidden_focused_destination_must_be_revealed_before_enter_moves_a_wire() {
        exercise_keyboard_move_with_optional_filter_miss(false, false, false, false, true, false);
    }

    #[test]
    fn escape_leaves_destination_text_before_it_cancels_the_armed_wire() {
        exercise_keyboard_move_with_optional_filter_miss(false, false, false, false, false, true);
    }

    fn exercise_keyboard_move_with_optional_filter_miss(
        probe_filter_miss: bool,
        probe_cycle: bool,
        probe_mouse_output: bool,
        probe_clear_scroll: bool,
        probe_hidden_activation: bool,
        probe_filter_escape: bool,
    ) {
        use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, Y_PORT};
        let mut graph = Graph::default();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let old = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let keep_a = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let keep_y = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let new = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let cycle = probe_cycle.then(|| graph.add(NodeKind::Reroute, [0.; 2]).unwrap());
        const SCROLL_FILTER: &str = "typed-scroll-witness";
        if probe_clear_scroll {
            graph.node_mut(point).unwrap().name = SCROLL_FILTER.into();
            for _ in 0..28 {
                let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
                graph.node_mut(id).unwrap().name = SCROLL_FILTER.into();
            }
        }
        const DESTINATION_FILTER: &str = "typed-hidden-destination-witness";
        if probe_hidden_activation {
            graph.node_mut(new).unwrap().name = DESTINATION_FILTER.into();
            for _ in 0..28 {
                let id = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
                graph.node_mut(id).unwrap().name = DESTINATION_FILTER.into();
            }
        }
        let b = PortRef {
            node: dispatch,
            port: DISPATCH_B_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("keyboard move", graph)).unwrap();
        doc.connect(b, old, "value").unwrap();
        doc.connect(
            PortRef {
                node: dispatch,
                port: DISPATCH_A_PORT,
            },
            keep_a,
            "value",
        )
        .unwrap();
        doc.connect(
            PortRef {
                node: point,
                port: Y_PORT,
            },
            keep_y,
            "value",
        )
        .unwrap();
        if let Some(cycle) = cycle {
            doc.connect(PortRef::primary(cycle), dispatch, "list")
                .unwrap();
        }
        assert_eq!(b.port, Y_PORT);
        let before = doc.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.morph"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut window = eframe::Frame::_new_kittest();
        let mut draw = |editor: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(
                            if probe_clear_scroll || probe_hidden_activation {
                                420.
                            } else {
                                320.
                            },
                            830.,
                        ),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(editor, ctx, &mut window),
            )
        };
        let raw = |key, pressed, modifiers| egui::Event::Key {
            key,
            pressed,
            physical_key: Some(key),
            repeat: false,
            modifiers,
        };
        let plain = egui::Modifiers::NONE;
        let command = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let tap = |draw: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                   editor: &mut Editor,
                   key,
                   mods| {
            let _ = draw(editor, vec![raw(key, true, mods)]);
            draw(editor, vec![raw(key, false, mods)])
        };
        let filter = |draw: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                      editor: &mut Editor,
                      target| {
            let _ = tap(draw, editor, egui::Key::F, command);
            let _ = draw(
                editor,
                vec![
                    raw(egui::Key::A, true, command),
                    egui::Event::Text(format!("#{target}")),
                    raw(egui::Key::A, false, command),
                ],
            );
            assert_eq!(editor.node_filter.applied, format!("#{target}"));
            assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter"))));
        };
        let arm = |draw: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                   editor: &mut Editor| {
            filter(draw, editor, old);
            let caption = ctx
                .data(|d| {
                    d.get_temp::<(egui::Id, bool, egui::Rect, egui::Rect)>(egui::Id::new((
                        "typed-move-test-caption",
                        old,
                        "value",
                    )))
                })
                .unwrap();
            assert!(caption.1);
            for _ in 0..24 {
                if ctx.memory(|m| m.has_focus(caption.0)) {
                    break;
                }
                let _ = tap(draw, editor, egui::Key::Tab, plain);
            }
            assert!(
                ctx.memory(|m| m.has_focus(caption.0)),
                "Tab never reached the source caption"
            );
            let _ = tap(draw, editor, egui::Key::Enter, plain);
            assert!(
                editor
                    .pending
                    .as_ref()
                    .is_some_and(|(from, g)| *from == b && g.is_move())
            );
            assert_eq!(editor.session.encoded(), before);
        };
        let _ = draw(&mut editor, vec![]);
        arm(&mut draw, &mut editor);
        let _ = tap(&mut draw, &mut editor, egui::Key::Escape, plain);
        assert!(editor.pending.is_none());
        assert!(!editor.session.can_undo());
        arm(&mut draw, &mut editor);
        if probe_filter_escape {
            filter(&mut draw, &mut editor, new);
            let field = egui::Id::new("typed-port-node-filter");
            let filtered_destination = format!("#{new}");
            let lease = editor.session.lease();
            let unchanged = |editor: &Editor| {
                assert_eq!(editor.node_filter.applied, filtered_destination);
                assert_eq!(editor.node_filter.draft, filtered_destination);
                assert_eq!(editor.session.encoded(), before);
                assert!(editor.session.lease_is_current(&lease));
                assert!(!editor.session.can_undo() && !editor.session.can_redo());
            };
            let move_is_armed = |editor: &Editor| {
                editor
                    .pending
                    .as_ref()
                    .is_some_and(|(from, gesture)| *from == b && gesture.is_move())
            };
            assert!(ctx.memory(|memory| memory.has_focus(field)));
            assert!(move_is_armed(&editor));
            unchanged(&editor);

            let _ = draw(&mut editor, vec![raw(egui::Key::Escape, true, plain)]);
            assert!(ctx.input(|input| input.key_down(egui::Key::Escape)));
            assert!(
                !ctx.memory(|memory| memory.has_focus(field)),
                "Escape must leave the actual filter field"
            );
            unchanged(&editor);
            assert!(
                move_is_armed(&editor),
                "leaving the destination text canceled the armed Dispatch B move"
            );

            // Egui derives repeat from the still-held key, not the raw flag.
            let _ = draw(&mut editor, vec![raw(egui::Key::Escape, true, plain)]);
            unchanged(&editor);
            assert!(
                move_is_armed(&editor),
                "held Escape canceled the armed move after the filter lost focus"
            );
            let _ = draw(&mut editor, vec![raw(egui::Key::Escape, false, plain)]);
            assert!(!ctx.input(|input| input.key_down(egui::Key::Escape)));
            unchanged(&editor);
            assert!(move_is_armed(&editor));

            let _ = tap(&mut draw, &mut editor, egui::Key::Escape, plain);
            unchanged(&editor);
            assert!(
                editor.pending.is_none(),
                "a later fresh Escape outside text must cancel the armed move"
            );
            return;
        }
        if probe_filter_miss {
            for unavailable in [point, keep_a] {
                filter(&mut draw, &mut editor, unavailable);
                let layout = tap(&mut draw, &mut editor, egui::Key::ArrowDown, plain);
                let still_in_search =
                    ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter")));
                let _ = tap(&mut draw, &mut editor, egui::Key::Enter, plain);
                assert!(
                    editor
                        .pending
                        .as_ref()
                        .is_some_and(|(from, gesture)| *from == b && gesture.is_move()),
                    "destination filter miss replaced the armed Dispatch B move"
                );
                assert_eq!(editor.session.encoded(), before);
                assert!(!editor.session.can_undo());
                // Enter may dismiss a single-line field. ArrowDown must not focus an output first.
                assert!(still_in_search);
                let label =
                    "絞り込みで空いている接続先が見つかりません。移動中の配線はそのままです。";
                assert!(
                    layout
                        .shapes
                        .iter()
                        .any(|shape| find(&shape.shape, label).is_some()),
                    "filter miss needs a visible explanation"
                );
            }
        }
        if probe_mouse_output {
            filter(&mut draw, &mut editor, point);
            let layout = draw(&mut editor, vec![]);
            let text = format!("#{point} 出力 Y");
            let pos = layout
                .shapes
                .iter()
                .find_map(|shape| {
                    find(&shape.shape, &text).filter(|&p| shape.clip_rect.contains(p))
                })
                .expect("Point.Y must be painted at the clicked point");
            let pointer = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = draw(&mut editor, vec![egui::Event::PointerMoved(pos)]);
            let _ = draw(&mut editor, vec![pointer(true)]);
            let _ = draw(&mut editor, vec![pointer(false)]);
            assert!(
                editor
                    .pending
                    .as_ref()
                    .is_some_and(|(from, gesture)| *from == b && gesture.is_move()),
                "a Point output click replaced the armed Dispatch B move"
            );
            assert_eq!(editor.session.encoded(), before);
            assert!(!editor.session.can_undo());
        }
        if probe_clear_scroll {
            let visible = |output: &egui::FullOutput, label: &str| {
                output.shapes.iter().find_map(|shape| {
                    find(&shape.shape, label).filter(|&p| shape.clip_rect.contains(p))
                })
            };
            let _ = tap(&mut draw, &mut editor, egui::Key::F, command);
            let _ = draw(
                &mut editor,
                vec![
                    raw(egui::Key::A, true, command),
                    egui::Event::Text(SCROLL_FILTER.into()),
                    raw(egui::Key::A, false, command),
                ],
            );
            assert_eq!(editor.node_filter.applied, SCROLL_FILTER);
            let first = format!("#{point} 出力 X");
            let clear = "接続先の絞り込みを解除";
            let top = draw(&mut editor, vec![]);
            assert!(
                visible(&top, &first).is_some(),
                "first filtered row was never visible"
            );
            assert!(visible(&top, clear).is_some());
            let lease = editor.session.lease();
            let _ = draw(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(egui::pos2(200., 670.)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., -680.),
                        modifiers: plain,
                    },
                ],
            );
            for _ in 0..36 {
                let _ = draw(&mut editor, vec![]);
            }
            let scrolled = draw(&mut editor, vec![]);
            assert!(
                visible(&scrolled, &first).is_none(),
                "wheel never hid the initial filtered row"
            );
            let pos = visible(&scrolled, clear).expect("clear action outside the scrolled list");
            let click = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: plain,
            };
            let _ = draw(
                &mut editor,
                vec![egui::Event::PointerMoved(pos), click(true)],
            );
            let _ = draw(&mut editor, vec![click(false)]);
            let unfiltered = draw(&mut editor, vec![]);
            assert!(editor.node_filter.draft.is_empty() && editor.node_filter.applied.is_empty());
            assert!(
                visible(&unfiltered, &first).is_some(),
                "clearing the filter kept the old scroll offset"
            );
            assert!(
                editor
                    .pending
                    .as_ref()
                    .is_some_and(|(from, g)| *from == b && g.is_move())
            );
            assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());
            assert_eq!(editor.session.encoded(), before);
        }
        if let Some(cycle) = cycle {
            filter(&mut draw, &mut editor, cycle);
            let layout = tap(&mut draw, &mut editor, egui::Key::ArrowDown, plain);
            let text = format!("#{cycle} 入力 値");
            let pos = layout
                .shapes
                .iter()
                .find_map(|shape| {
                    find(&shape.shape, &text).filter(|&p| shape.clip_rect.contains(p))
                })
                .expect("the cyclic destination must actually be visible as an empty input");
            assert!(
                ctx.memory(|m| m.focused())
                    .and_then(|id| ctx.read_response(id))
                    .is_some_and(|r| r.enabled() && r.interact_rect.contains(pos))
            );
            let _ = tap(&mut draw, &mut editor, egui::Key::Enter, plain);
            assert!(
                editor.notice.contains("cycle"),
                "destination must actually reject a cycle: {}",
                editor.notice
            );
            assert_eq!(editor.session.encoded(), before);
            assert!(!editor.session.can_undo());
            assert!(
                editor
                    .pending
                    .as_ref()
                    .is_some_and(|(from, gesture)| *from == b && gesture.is_move()),
                "the cyclic destination disarmed an otherwise valid named wire move"
            );
        }
        if probe_hidden_activation {
            let _ = tap(&mut draw, &mut editor, egui::Key::F, command);
            let _ = draw(
                &mut editor,
                vec![
                    raw(egui::Key::A, true, command),
                    egui::Event::Text(DESTINATION_FILTER.into()),
                    raw(egui::Key::A, false, command),
                ],
            );
            assert_eq!(editor.node_filter.applied, DESTINATION_FILTER);
            assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter"))));
        } else {
            filter(&mut draw, &mut editor, new);
        }
        let layout = tap(&mut draw, &mut editor, egui::Key::ArrowDown, plain);
        let text = format!("#{new} 入力 値");
        let pos = layout
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, &text).filter(|&p| shape.clip_rect.contains(p)))
            .expect("destination must be visible with ArrowDown");
        assert!(
            ctx.memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|r| r.enabled() && r.interact_rect.contains(pos)),
            "ArrowDown must focus the exact empty destination"
        );
        if probe_hidden_activation {
            let focused = ctx.memory(|m| m.focused()).unwrap();
            let lease = editor.session.lease();
            let unchanged = |editor: &Editor| {
                assert_eq!(
                    editor.session.encoded(),
                    before,
                    "hidden destination changed the wire"
                );
                assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());
                assert!(
                    editor
                        .pending
                        .as_ref()
                        .is_some_and(|(from, gesture)| *from == b && gesture.is_move())
                );
            };
            let row_rendered = |output: &egui::FullOutput| {
                output.shapes.iter().any(|shape| {
                    find(&shape.shape, &text).is_some_and(|p| shape.clip_rect.contains(p))
                })
            };
            let _ = draw(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(egui::pos2(200., 670.)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., -680.),
                        modifiers: plain,
                    },
                ],
            );
            for _ in 0..36 {
                let _ = draw(&mut editor, vec![]);
            }
            let hidden = draw(&mut editor, vec![]);
            assert!(
                !row_rendered(&hidden),
                "wheel never hid the focused destination"
            );
            assert!(ctx.memory(|m| m.has_focus(focused)));
            assert!(
                ctx.read_response(focused).is_some_and(
                    |response| response.enabled() && !response.interact_rect.is_positive()
                ),
                "the exact focused destination must have no interactive area"
            );
            unchanged(&editor);
            let _ = draw(&mut editor, vec![raw(egui::Key::Enter, true, plain)]);
            unchanged(&editor);
            let revealed = draw(&mut editor, vec![]);
            assert!(
                row_rendered(&revealed),
                "first Enter did not reveal the exact destination"
            );
            assert!(ctx.memory(|m| m.has_focus(focused)));
            let _ = draw(&mut editor, vec![raw(egui::Key::Enter, true, plain)]);
            unchanged(&editor);
            let _ = draw(&mut editor, vec![raw(egui::Key::Enter, false, plain)]);
        }
        let _ = tap(&mut draw, &mut editor, egui::Key::Enter, plain);
        assert!(editor.pending.is_none());
        let mut expected = doc.wires.clone();
        expected[0].to = new;
        assert_eq!(editor.session.document().wires, expected);
        assert!(editor.session.can_undo());
        if probe_cycle || probe_mouse_output || probe_clear_scroll || probe_hidden_activation {
            assert!(editor.session.undo().unwrap());
            assert_eq!(editor.session.encoded(), before);
            assert!(!editor.session.can_undo());
        }
    }

    fn exercise_real_dispatch_wire_move(width: f32, filter_needed: bool) {
        use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, Y_PORT};

        let dir = std::env::temp_dir().join(format!(
            "nodes-wire-move-window-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("元の配線.morph");
        let dest = dir.0.join("移動した配線.morph");
        let mut graph = Graph::default();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let old_b = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let keep_a = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let keep_y = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let new_b = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let endpoint = |node, port| PortRef { node, port };
        let b = endpoint(dispatch, DISPATCH_B_PORT);
        let y = endpoint(point, Y_PORT);
        assert_eq!(b.port, y.port);
        let mut initial = PortProject::from_legacy(Project::new("配線の移動", graph)).unwrap();
        initial.connect(b, old_b, "value").unwrap();
        initial
            .connect(endpoint(dispatch, DISPATCH_A_PORT), keep_a, "value")
            .unwrap();
        initial.connect(y, keep_y, "value").unwrap();
        let before = initial.encode().unwrap();
        fs::write(&origin, &before).unwrap();

        let mut editor = Editor::open(origin.clone()).unwrap();
        editor.filename = dest.file_name().unwrap().to_str().unwrap().into();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut window = eframe::Frame::_new_kittest();
        let received_repeat = std::cell::Cell::new(None);
        let mut run = |editor: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 830.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| {
                    received_repeat.set(c.input(|i| {
                        i.events.iter().find_map(|e| match e {
                            egui::Event::Key {
                                key: egui::Key::Enter,
                                pressed: true,
                                repeat,
                                ..
                            } => Some(*repeat),
                            _ => None,
                        })
                    }));
                    eframe::App::update(editor, c, &mut window);
                },
            )
        };
        let press = |run: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     editor: &mut Editor,
                     label: &str,
                     button: egui::PointerButton| {
            let layout = run(editor, vec![]);
            let at = layout
                .shapes
                .iter()
                .find_map(|clipped| {
                    find(&clipped.shape, label).filter(|&pos| clipped.clip_rect.contains(pos))
                })
                .unwrap_or_else(|| panic!("not painted: {label:?}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run(editor, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = run(editor, vec![event(false)]);
        };
        let caption = format!("← #{dispatch} 出力 B");
        let left = egui::PointerButton::Primary;
        let right = egui::PointerButton::Secondary;
        let search = |run: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                      editor: &mut Editor,
                      id: NodeId| {
            if !filter_needed {
                return;
            }
            // Ctrl+F focuses the actual search box without needing a placeholder
            // (a nonempty query no longer paints the placeholder).
            let cmd = egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            };
            let key = |key, pressed| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: cmd,
            };
            let _ = run(
                editor,
                vec![key(egui::Key::F, true), key(egui::Key::F, false)],
            );
            let _ = run(
                editor,
                vec![
                    key(egui::Key::A, true),
                    egui::Event::Text(format!("#{id}")),
                    key(egui::Key::A, false),
                ],
            );
            assert_eq!(editor.node_filter.applied, format!("#{id}"));
        };
        search(&mut run, &mut editor, old_b);
        press(&mut run, &mut editor, &caption, right);
        press(&mut run, &mut editor, "この配線を移動", left);
        assert!(
            editor
                .pending
                .as_ref()
                .is_some_and(|(from, gesture)| *from == b && gesture.is_move())
        );
        assert_eq!(editor.session.encoded(), before);
        // Occupied A is visible but disabled while a move is pending.
        search(&mut run, &mut editor, keep_a);
        press(&mut run, &mut editor, &format!("#{keep_a} 入力 値"), left);
        assert_eq!(editor.session.encoded(), before);
        assert!(editor.pending.is_some());
        press(&mut run, &mut editor, "選択を取り消す", left);
        assert!(editor.pending.is_none());
        assert!(!editor.session.can_undo());
        // Primary focus alone does not arm an existing wire. A held Enter must
        // not work either; one fresh focused Enter starts the move.
        search(&mut run, &mut editor, old_b);
        let enter = |pressed, repeat| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        };
        // A primary release can focus the caption. A coincident fresh
        // Enter must not arm the newly focused input in the same frame.
        let caption_frame = run(&mut editor, vec![]);
        let at = caption_frame
            .shapes
            .iter()
            .find_map(|clipped| {
                find(&clipped.shape, &caption).filter(|&point| clipped.clip_rect.contains(point))
            })
            .expect("caption is painted");
        let pointer = |pressed| egui::Event::PointerButton {
            pos: at,
            button: left,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = run(
            &mut editor,
            vec![egui::Event::PointerMoved(at), pointer(true)],
        );
        let _ = run(&mut editor, vec![pointer(false), enter(true, false)]);
        assert_eq!(received_repeat.get(), Some(false));
        assert!(
            editor.pending.is_none(),
            "same-frame mouse release and Enter armed a newly focused caption"
        );
        let _ = run(&mut editor, vec![enter(false, false)]);

        // Egui computes repeat from its key-down latch, not the input flag.
        // Prime the latch with no focused action before focusing the caption.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let _ = run(&mut editor, vec![enter(true, false)]);
        assert_eq!(received_repeat.get(), Some(false));
        assert!(ctx.input(|i| i.key_down(egui::Key::Enter)));
        assert!(editor.pending.is_none());
        press(&mut run, &mut editor, &caption, left);
        let (id, visible, rect, hit) = ctx
            .data(|data| {
                data.get_temp::<(egui::Id, bool, egui::Rect, egui::Rect)>(egui::Id::new((
                    "typed-move-test-caption",
                    old_b,
                    "value",
                )))
            })
            .unwrap();
        assert!(
            visible && ctx.memory(|m| m.has_focus(id)),
            "actual caption must receive focus: widget={id:?}, actual={:?}, visible={visible}, rect={rect:?}, interact={hit:?}",
            ctx.memory(|m| m.focused())
        );
        assert!(ctx.input(|i| i.key_down(egui::Key::Enter)));
        let _ = run(&mut editor, vec![enter(true, true)]);
        assert_eq!(received_repeat.get(), Some(true));
        assert!(editor.pending.is_none());
        let _ = run(&mut editor, vec![enter(false, false)]);
        let _ = run(&mut editor, vec![enter(true, false)]);
        assert!(
            editor
                .pending
                .as_ref()
                .is_some_and(|(from, gesture)| *from == b && gesture.is_move())
        );
        let _ = run(&mut editor, vec![enter(false, false)]);
        search(&mut run, &mut editor, new_b);
        assert!(
            editor
                .pending
                .as_ref()
                .is_some_and(|(from, gesture)| *from == b && gesture.is_move())
        );
        press(&mut run, &mut editor, &format!("#{new_b} 入力 値"), left);
        assert!(editor.pending.is_none());
        assert!(editor.notice.contains("配線を移動しました"));
        assert_eq!(editor.input_source(old_b, "value"), None);
        assert_eq!(editor.input_source(new_b, "value"), Some(b));
        let mut wanted = initial.wires.clone();
        wanted[0].to = new_b;
        assert_eq!(editor.session.document().wires, wanted);

        press(&mut run, &mut editor, "元に戻す", left);
        assert_eq!(editor.session.encoded(), before);
        assert!(!editor.session.can_undo());
        press(&mut run, &mut editor, "やり直す", left);
        assert_eq!(editor.session.document().wires, wanted);
        press(&mut run, &mut editor, "試験形式のコピーを保存", left);
        assert_eq!(editor.last_copy.as_ref(), Some(&dest));
        assert_eq!(fs::read(&origin).unwrap(), before);
        let reopened = Editor::open(dest).unwrap();
        assert_eq!(reopened.session.document().wires, wanted);
        assert_eq!(reopened.input_source(keep_y, "value"), Some(y));
        assert!(!reopened.session.can_undo());
    }

    #[test]
    fn reopened_wire_can_be_disconnected_without_touching_a_different_input() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-wire-unlink-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("original.morph");
        let dest = dir.0.join("別名.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let one = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let two = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        graph.node_mut(point).unwrap().params.insert("x".into(), 2.);
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("z".into(), 19.);
        graph.node_mut(one).unwrap().params.insert("b".into(), 100.);
        graph.node_mut(two).unwrap().params.insert("b".into(), 100.);
        let mut before = PortProject::from_legacy(Project::new("loaded wiring", graph)).unwrap();
        before
            .connect(
                PortRef {
                    node: point,
                    port: Z_PORT,
                },
                one,
                "a",
            )
            .unwrap();
        before
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                two,
                "a",
            )
            .unwrap();
        let before = before.encode().unwrap();
        fs::write(&origin, &before).unwrap();
        let mut e = Editor::open(origin.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut window = eframe::Frame::_new_kittest();
        let mut run = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 630.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut window),
            )
        };
        let mut click = |e: &mut Editor, key: &str| {
            let s = run(e, vec![]);
            let at = s.shapes.iter().find_map(|s| find(&s.shape, key)).unwrap();
            let evt = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run(e, vec![egui::Event::PointerMoved(at), evt(true)]);
            let _ = run(e, vec![evt(false)]);
        };
        assert!(!e.session.can_undo());
        click(&mut e, &format!("#{one} 入力 A の配線を外す"));
        let removed = e.session.encoded().to_vec();
        assert!(e.session.document().wires.iter().all(|w| w.to != one));
        assert_eq!(e.session.document().wires.len(), 1);
        assert!(e.session.document().wires.iter().any(|w| w.to == two
            && w.from
                == PortRef {
                    node: point,
                    port: X_PORT
                }));
        click(&mut e, "元に戻す");
        assert_eq!(e.session.encoded(), before);
        click(&mut e, "やり直す");
        assert_eq!(e.session.encoded(), removed);
        e.filename = "別名.morph".into();
        click(&mut e, "試験形式のコピーを保存");
        assert_eq!(fs::read(&origin).unwrap(), before);
        let reopened = PortProject::load_tagged(&dest).unwrap();
        let refs = [PortRef::primary(one), PortRef::primary(two)];
        let v = PortEvaluator::default()
            .evaluate(&reopened, &refs, &|| false)
            .unwrap();
        for (id, expected) in refs.into_iter().zip([100., 102.]) {
            assert!(
                matches!(v.outputs[&id].as_ref().unwrap().branches.values().next().unwrap().as_slice(),[Value::Number(n)] if *n==expected)
            );
        }
    }

    #[test]
    fn compact_source_captions_distinguish_point_axis_and_other_port_identity() {
        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let dispatch = g.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let number = g.add(NodeKind::Number, [0.; 2]).unwrap();
        let a = g.add(NodeKind::Add, [0.; 2]).unwrap();
        let b = g.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("試験", g)).unwrap();
        doc.connect(
            PortRef {
                node: point,
                port: Z_PORT,
            },
            a,
            "a",
        )
        .unwrap();
        doc.connect(
            PortRef {
                node: dispatch,
                port: 1,
            },
            a,
            "b",
        )
        .unwrap();
        doc.connect(PortRef::primary(number), b, "a").unwrap();
        let before = doc.encode().unwrap();

        fn visible(frame: &egui::FullOutput, exact: &str) -> Option<egui::Pos2> {
            fn text(shape: &egui::Shape, clip: egui::Rect, exact: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t)
                        if t.galley.text() == exact
                            && !t.galley.elided
                            && clip.contains(t.pos)
                            && clip.contains(t.pos + t.galley.size()) =>
                    {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| text(s, clip, exact)),
                    _ => None,
                }
            }
            frame
                .shapes
                .iter()
                .find_map(|s| text(&s.shape, s.clip_rect, exact))
        }

        for [w, h] in [[360., 500.], [560., 400.]] {
            let mut editor = Editor {
                source: PathBuf::from("unwritten.morph"),
                session: PortSession::open_tagged(&before).unwrap(),
                pending: None,
                filename: String::new(),
                copy_ime: CopyIme::default(),
                node_filter: NodeFilter::default(),
                folded_nodes: HashSet::new(),
                notice: String::new(),
                last_copy: None,
                close: CloseState::default(),
            };
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut paint = |e: &mut Editor, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        events,
                        ..Default::default()
                    },
                    |c| eframe::App::update(e, c, &mut frame),
                )
            };
            let _ = paint(&mut editor, vec![]);
            let f = paint(&mut editor, vec![]);
            let z_caption = format!("← #{point} 出力 Z");
            for expected in [z_caption.clone(), format!("← #{dispatch} 出力 A")] {
                assert!(visible(&f, &expected).is_some(), "{w}×{h}: {expected}");
            }
            assert!(visible(&f, &format!("← #{dispatch} 出力 X")).is_none());
            assert!(visible(&f, &format!("← #{point} / 3")).is_none());
            let axes =
                ["X", "Y", "Z"].map(|axis| visible(&f, &format!("#{point} 出力 {axis}")).unwrap());
            for pair in axes.windows(2) {
                assert!(
                    pair[0].y + 1. < pair[1].y
                        || ((pair[0].y - pair[1].y).abs() <= 1. && pair[0].x < pair[1].x),
                    "{w}×{h}: XYZ display order {axes:?}"
                );
            }
            let at = axes[2];
            let pointer = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(at), pointer(true)],
            );
            let _ = paint(&mut editor, vec![pointer(false)]);
            let f = paint(&mut editor, vec![]);
            assert!(visible(&f, &format!("選択中: #{point} 出力 Z")).is_some());
            assert!(visible(&f, &z_caption).is_some());
            assert!(editor.pending.is_some() && !editor.session.can_undo());
            let ordinary = format!("← #{number} 出力 Result");
            if visible(&f, &ordinary).is_none() {
                let _ = paint(
                    &mut editor,
                    vec![
                        egui::Event::PointerMoved(egui::pos2(w * 0.6, h * 0.8)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0., -180.),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let mut complete = false;
                for _ in 0..12 {
                    let f = paint(&mut editor, vec![]);
                    if visible(&f, &ordinary).is_some() {
                        complete = true;
                        break;
                    }
                }
                assert!(complete, "{w}×{h}: {ordinary} not visible after scrolling");
            }
            assert_eq!(editor.session.encoded(), before);
        }
    }

    #[test]
    fn output_display_order_and_exact_target_rows_match_declarations() {
        use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT};

        for kind in [NodeKind::Point, NodeKind::ConstructVector] {
            let mut graph = Graph::default();
            let xyz = graph.add(kind, [0.; 2]).unwrap();
            let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
            let first = graph.add(NodeKind::Add, [0.; 2]).unwrap();
            let second = graph.add(NodeKind::Add, [0.; 2]).unwrap();
            let mut document =
                PortProject::from_legacy(Project::new("display fixture", graph)).unwrap();
            let routes = [
                (xyz, Y_PORT, first, "a", "A", "Y"),
                (xyz, X_PORT, first, "b", "B", "X"),
                (dispatch, DISPATCH_B_PORT, second, "a", "A", "B"),
                (dispatch, DISPATCH_A_PORT, second, "b", "B", "A"),
            ];
            // Connect in reverse declaration order, with the same local IDs
            // used by two different kinds. Leave Z visible but unwired.
            for (node, port, to, key, _, _) in routes {
                document.connect(PortRef { node, port }, to, key).unwrap();
            }
            let before = document.encode().unwrap();
            let mut editor = Editor {
                source: PathBuf::from("unwritten.morph"),
                session: PortSession::open_tagged(&before).unwrap(),
                pending: None,
                filename: String::new(),
                copy_ime: CopyIme::default(),
                node_filter: NodeFilter::default(),
                folded_nodes: HashSet::new(),
                notice: String::new(),
                last_copy: None,
                close: CloseState::default(),
            };
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut paint = |editor: &mut Editor| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1000., 900.),
                        )),
                        ..Default::default()
                    },
                    |c| eframe::App::update(editor, c, &mut frame),
                )
            };
            let _ = paint(&mut editor);
            let f = paint(&mut editor);
            let visible = |label: &str| {
                f.shapes
                    .iter()
                    .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
            };
            let declared = declared_outputs(kind);
            assert_eq!(
                declared.iter().map(|p| p.label).collect::<Vec<_>>(),
                ["Result", "X", "Y", "Z"]
            );
            let axes = ["X", "Y", "Z"].map(|axis| visible(&format!("#{xyz} 出力 {axis}")).unwrap());
            for pair in axes.windows(2) {
                assert!((pair[0].y - pair[1].y).abs() <= 1.);
                assert!(pair[0].x < pair[1].x);
            }
            for (node, port, to, key, input_label, output_label) in routes {
                let declared_kind = if node == xyz {
                    kind
                } else {
                    NodeKind::SetDispatch
                };
                assert_eq!(
                    declared_outputs(declared_kind)
                        .into_iter()
                        .find(|p| p.id == port)
                        .unwrap()
                        .label,
                    output_label
                );
                let input = visible(&format!("#{to} 入力 {input_label}")).unwrap();
                let caption = visible(&format!("← #{node} 出力 {output_label}")).unwrap();
                assert!(caption.x > input.x, "caption must follow its own input");
                assert!((caption.y - input.y).abs() < 12., "caption on wrong row");
                assert_eq!(editor.input_source(to, key), Some(PortRef { node, port }));
            }
            assert!(visible(&format!("← #{xyz} 出力 Z")).is_none());
            assert!(visible(&format!("← #{dispatch} 出力 X")).is_none());
            assert!(visible(&format!("← #{dispatch} 出力 Y")).is_none());
            // The experimental editor does not offer Dispatch A/B as
            // editable output buttons. Captions are not new editing support.
            assert!(visible(&format!("#{dispatch} 出力 A")).is_none());
            assert!(visible(&format!("#{dispatch} 出力 B")).is_none());
            assert_eq!(editor.session.encoded(), before);
            assert!(!editor.session.can_undo());
            assert!(editor.pending.is_none());
        }
        assert_eq!(
            source_caption(&HashMap::new(), PortRef { node: 42, port: 1 }),
            "#42 出力ポート 1"
        );
    }

    #[test]
    fn japanese_copy_name_requires_a_fresh_click_after_conversion() {
        use std::time::{SystemTime, UNIX_EPOCH};
        for (index, button) in ["試験形式のコピーを保存", "通常形式のコピーを保存"]
            .into_iter()
            .enumerate()
        {
            let dir = std::env::temp_dir().join(format!(
                "nodes-copy-ime-{}-{index}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&dir).unwrap();
            struct Guard(PathBuf);
            impl Drop for Guard {
                fn drop(&mut self) {
                    let _ = fs::remove_dir_all(&self.0);
                }
            }
            let dir = Guard(dir);
            let source = dir.0.join("原本.morph");
            let bytes = PortProject::from_legacy(Project::new("作品", Graph::default()))
                .unwrap()
                .encode()
                .unwrap();
            fs::write(&source, &bytes).unwrap();
            let mut editor = Editor::open(source.clone()).unwrap();
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut paint = |e: &mut Editor, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(320., 585.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |c| eframe::App::update(e, c, &mut frame),
                )
            };
            let pointer = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let pos = |out: &egui::FullOutput, label| {
                out.shapes
                    .iter()
                    .find_map(|s| find(&s.shape, label))
                    .unwrap()
            };
            let first = paint(&mut editor, vec![]);
            let field = pos(&first, "作品-配線.morph");
            let id = egui::Id::new("typed-port-copy-name");
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(field), pointer(field, true)],
            );
            let _ = paint(&mut editor, vec![pointer(field, false)]);
            assert!(ctx.memory(|m| m.has_focus(id)));
            let commit_base = paint(&mut editor, vec![egui::Event::Text(".morph".into())]);
            let target = pos(&commit_base, button);
            let home = |pressed| egui::Event::Key {
                key: egui::Key::Home,
                pressed,
                physical_key: None,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(&mut editor, vec![home(true)]);
            let _ = paint(
                &mut editor,
                vec![home(false), egui::Event::Ime(egui::ImeEvent::Enabled)],
            );
            let _ = paint(
                &mut editor,
                vec![egui::Event::Ime(egui::ImeEvent::Preedit("かり".into()))],
            );
            let find = |pressed| egui::Event::Key {
                key: egui::Key::F,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            };
            let _ = paint(&mut editor, vec![find(true)]);
            let _ = paint(&mut editor, vec![find(false)]);
            assert!(
                ctx.memory(|m| m.has_focus(id)),
                "Ctrl+F stole ongoing filename composition"
            );
            assert_eq!(
                editor.filename, "かり.morph",
                "the live egui widget must display the preedit"
            );
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(target), pointer(target, true)],
            );
            let _ = paint(&mut editor, vec![pointer(target, false)]);
            assert!(
                editor.last_copy.is_none(),
                "conversion-absorbing click published {:?}",
                editor.last_copy
            );
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
            assert_eq!(editor.filename, ".morph");
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(field), pointer(field, true)],
            );
            let _ = paint(&mut editor, vec![pointer(field, false)]);
            let _ = paint(&mut editor, vec![home(true)]);
            let _ = paint(
                &mut editor,
                vec![home(false), egui::Event::Ime(egui::ImeEvent::Enabled)],
            );
            let _ = paint(
                &mut editor,
                vec![egui::Event::Ime(egui::ImeEvent::Preedit("かくてい".into()))],
            );
            let _ = paint(
                &mut editor,
                vec![egui::Event::Ime(egui::ImeEvent::Commit("確定".into()))],
            );
            assert_eq!(editor.filename, "確定.morph");
            assert!(editor.last_copy.is_none());
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(target), pointer(target, true)],
            );
            let _ = paint(&mut editor, vec![pointer(target, false)]);
            let dst = dir.0.join("確定.morph");
            assert_eq!(
                editor.last_copy.as_deref(),
                Some(dst.as_path()),
                "{}",
                editor.notice
            );
            assert_eq!(fs::read(&source).unwrap(), bytes);
            assert!(!editor.session.can_undo());
            if index == 0 {
                assert!(PortProject::load_tagged(&dst).is_ok());
            } else {
                assert!(nodes::persistence::load(&dst).is_ok());
            }
        }
    }

    #[test]
    fn copy_click_press_consumed_by_same_frame_ime_commit_needs_new_press() {
        use std::time::{SystemTime, UNIX_EPOCH};
        for (index, button) in ["試験形式のコピーを保存", "通常形式のコピーを保存"]
            .into_iter()
            .enumerate()
        {
            let dir = std::env::temp_dir().join(format!(
                "nodes-copy-ime-race-{}-{index}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&dir).unwrap();
            struct Guard(PathBuf);
            impl Drop for Guard {
                fn drop(&mut self) {
                    let _ = fs::remove_dir_all(&self.0);
                }
            }
            let dir = Guard(dir);
            let original = dir.0.join("原本.morph");
            let bytes = PortProject::from_legacy(Project::new("作品", Graph::default()))
                .unwrap()
                .encode()
                .unwrap();
            fs::write(&original, &bytes).unwrap();
            let mut editor = Editor::open(original.clone()).unwrap();
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut paint = |e: &mut Editor, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(320., 585.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |c| eframe::App::update(e, c, &mut frame),
                )
            };
            let pointer = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let pos = |out: &egui::FullOutput, label| {
                out.shapes
                    .iter()
                    .find_map(|s| find(&s.shape, label))
                    .unwrap()
            };
            let first = paint(&mut editor, vec![]);
            let field = pos(&first, "作品-配線.morph");
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(field), pointer(field, true)],
            );
            let _ = paint(&mut editor, vec![pointer(field, false)]);
            let loaded = paint(
                &mut editor,
                vec![egui::Event::Text("元の名前.morph".into())],
            );
            let target = pos(&loaded, button);
            let home = |pressed| egui::Event::Key {
                key: egui::Key::Home,
                pressed,
                physical_key: None,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(&mut editor, vec![home(true)]);
            let _ = paint(
                &mut editor,
                vec![home(false), egui::Event::Ime(egui::ImeEvent::Enabled)],
            );
            assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-copy-name"))));
            let _ = paint(
                &mut editor,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Preedit("かくてい".into())),
                    egui::Event::Ime(egui::ImeEvent::Commit("確定".into())),
                    egui::Event::PointerMoved(target),
                    pointer(target, true),
                ],
            );
            // Paint a held frame so a one-frame-only guard is insufficient.
            let _ = paint(&mut editor, vec![]);
            let _ = paint(&mut editor, vec![pointer(target, false)]);
            assert!(
                editor.last_copy.is_none(),
                "the same gesture saved {:?}",
                editor.last_copy
            );
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
            assert_eq!(editor.filename, "確定元の名前.morph");
            let _ = paint(
                &mut editor,
                vec![egui::Event::PointerMoved(target), pointer(target, true)],
            );
            let _ = paint(&mut editor, vec![pointer(target, false)]);
            let dst = dir.0.join("確定元の名前.morph");
            assert_eq!(
                editor.last_copy.as_deref(),
                Some(dst.as_path()),
                "{}",
                editor.notice
            );
            assert_eq!(fs::read(&original).unwrap(), bytes);
            if index == 0 {
                assert!(PortProject::load_tagged(dst.as_path()).is_ok());
            } else {
                assert!(nodes::persistence::load(dst.as_path()).is_ok());
            }
        }
    }

    #[test]
    fn compact_wide_filename_saves_normal_by_keyboard_and_tagged_by_pointer() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-compact-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("原本.morph");
        let before = PortProject::from_legacy(Project::new("試験", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        fs::write(&origin, &before).unwrap();
        let mut editor = Editor::open(origin.clone()).unwrap();
        let original_lease = editor.session.lease();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 585.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        fn visible(frame: &egui::FullOutput, exact: &str) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, clip: egui::Rect, exact: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t)
                        if t.galley.text() == exact
                            && !t.galley.elided
                            && clip.contains(t.pos)
                            && clip.contains(t.pos + t.galley.size()) =>
                    {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, clip, exact)),
                    _ => None,
                }
            }
            frame
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, s.clip_rect, exact))
        }
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            pressed,
            modifiers,
            physical_key: None,
            repeat: false,
        };
        let initial = paint(&mut editor, vec![]);
        assert!(visible(&initial, "コピーのファイル名").is_some());
        let field = visible(&initial, "作品-配線.morph").unwrap();
        let _ = paint(
            &mut editor,
            vec![egui::Event::PointerMoved(field), pointer(field, true)],
        );
        let _ = paint(&mut editor, vec![pointer(field, false)]);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-copy-name"))));
        let normal = format!("{}-通常.morph", "設".repeat(70));
        let typed = format!("{}-試験.morph", "幅".repeat(70));
        let long = paint(&mut editor, vec![egui::Event::Text(normal.clone())]);
        assert_eq!(editor.filename, normal);
        let typed_button = visible(&long, "試験形式のコピーを保存").unwrap();
        assert!(visible(&long, "通常形式のコピーを保存").is_some());
        assert!(field.y < typed_button.y);
        for _ in 0..2 {
            let _ = paint(
                &mut editor,
                vec![key(egui::Key::Tab, true, egui::Modifiers::NONE)],
            );
            let _ = paint(
                &mut editor,
                vec![key(egui::Key::Tab, false, egui::Modifiers::NONE)],
            );
        }
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::Enter, true, egui::Modifiers::NONE)],
        );
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)],
        );
        let ordinary = dir.0.join(&normal);
        assert_eq!(
            editor.last_copy.as_deref(),
            Some(ordinary.as_path()),
            "{}",
            editor.notice
        );
        assert!(nodes::persistence::load(&ordinary).is_ok());
        assert!(PortProject::load_tagged(&ordinary).is_err());

        let _ = paint(
            &mut editor,
            vec![egui::Event::PointerMoved(field), pointer(field, true)],
        );
        let _ = paint(&mut editor, vec![pointer(field, false)]);
        let _ = paint(
            &mut editor,
            vec![
                key(egui::Key::A, true, egui::Modifiers::COMMAND),
                egui::Event::Text(typed.clone()),
            ],
        );
        let f = paint(
            &mut editor,
            vec![key(egui::Key::A, false, egui::Modifiers::COMMAND)],
        );
        assert_eq!(editor.filename, typed);
        let p = visible(&f, "試験形式のコピーを保存").unwrap();
        let _ = paint(
            &mut editor,
            vec![egui::Event::PointerMoved(p), pointer(p, true)],
        );
        let _ = paint(&mut editor, vec![pointer(p, false)]);
        let tagged = dir.0.join(&typed);
        assert_eq!(
            editor.last_copy.as_deref(),
            Some(tagged.as_path()),
            "{}",
            editor.notice
        );
        assert!(editor.notice.starts_with("試験形式でコピーを保存しました"));
        assert_eq!(fs::read(tagged).unwrap(), before);
        assert_eq!(fs::read(&origin).unwrap(), before);
        assert!(editor.session.lease_is_current(&original_lease) && !editor.session.can_undo());
        assert_eq!(editor.source, origin);
    }

    #[test]
    fn normal_copy_click_exports_shared_coordinate_cards_without_changing_editor() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-normal-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let original = dir.0.join("元の作品.morph");
        let destination = dir.0.join("通常形式.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [100., 300.]).unwrap();
        let first = graph.add(NodeKind::Add, [500., 0.]).unwrap();
        let second = graph.add(NodeKind::Add, [500., 300.]).unwrap();
        let other = graph.add(NodeKind::Add, [500., 600.]).unwrap();
        for (axis, n) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            graph.node_mut(point).unwrap().params.insert(axis.into(), n);
        }
        for (id, n) in [(first, 100.), (second, 200.), (other, 100.)] {
            graph.node_mut(id).unwrap().params.insert("b".into(), n);
        }
        let mut doc = PortProject::from_legacy(Project::new("配線を移す", graph)).unwrap();
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        doc.connect(z, second, "a").unwrap();
        doc.connect(x, other, "a").unwrap();
        let original_bytes = doc.encode().unwrap();
        fs::write(&original, &original_bytes).unwrap();
        let mut editor = Editor::open(original.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(860., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = paint(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        click(&mut editor, &mut paint, &format!("#{point} 出力 Z"));
        click(&mut editor, &mut paint, &format!("#{first} 入力 A"));
        let edited = editor.session.encoded().to_vec();
        let lease = editor.session.lease();
        assert!(editor.session.can_undo() && !editor.session.can_redo());
        click(&mut editor, &mut paint, "作品-配線.morph");
        let _ = paint(
            &mut editor,
            vec![egui::Event::Text("通常形式.morph".into())],
        );
        click(&mut editor, &mut paint, "通常形式のコピーを保存");
        assert!(
            editor.notice.contains("通常形式でコピーを保存"),
            "{}",
            editor.notice
        );
        assert_eq!(editor.last_copy.as_deref(), Some(destination.as_path()));
        assert_eq!(editor.source, original);
        assert_eq!(editor.session.encoded(), edited);
        assert!(editor.session.lease_is_current(&lease));
        assert!(editor.session.can_undo() && !editor.session.can_redo());
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        let saved = fs::read(&destination).unwrap();
        let plain = nodes::persistence::load(&destination).unwrap();
        assert_eq!(plain.graph.nodes.len(), 6);
        assert!(PortProject::load_tagged(&destination).is_err());
        let adapter = plain.graph.node(first).unwrap().inputs["a"];
        assert_eq!(plain.graph.node(second).unwrap().inputs["a"], adapter);
        assert_ne!(plain.graph.node(other).unwrap().inputs["a"], adapter);
        assert_eq!(
            plain.graph.node(adapter).unwrap().kind,
            NodeKind::PointComponent
        );
        let result = nodes::engine::Evaluator::default().evaluate(&plain.graph, &|| false);
        let scalar = |id| {
            result.outputs[&id]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
        };
        assert_eq!(
            [scalar(first), scalar(second), scalar(other)],
            [119., 219., 102.]
        );

        click(&mut editor, &mut paint, "通常形式のコピーを保存");
        assert!(editor.notice.contains("すでにファイルがあります"));
        assert_eq!(fs::read(&destination).unwrap(), saved);
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        assert!(editor.session.lease_is_current(&lease));
        click(&mut editor, &mut paint, "元に戻す");
        assert_eq!(editor.session.encoded(), original_bytes);
        click(&mut editor, &mut paint, "やり直す");
        assert_eq!(editor.session.encoded(), edited);
    }

    #[test]
    fn real_pointer_selects_typed_z_undoes_and_saves_without_overwriting() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-port-panel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let source = dir.0.join("original.morph");
        let dest = dir.0.join("別名.morph");
        let mut graph = Graph::default();
        let p = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        graph.node_mut(p).unwrap().params.insert("z".into(), 19.);
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        let before = PortProject::from_legacy(Project::new("beta", graph))
            .unwrap()
            .encode()
            .unwrap();
        fs::write(&source, &before).unwrap();
        let mut editor = Editor::open(source.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 660.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     e: &mut Editor,
                     name: &str| {
            let snap = paint(e, vec![]);
            let at = snap
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, name))
                .unwrap_or_else(|| panic!("missing {name}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        click(&mut paint, &mut editor, &format!("#{p} 出力 Z"));
        assert_eq!(editor.session.encoded(), before);
        let _ = paint(&mut editor, vec![key(egui::Key::Escape, true)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Escape, false)]);
        assert!(editor.pending.is_none());
        click(&mut paint, &mut editor, &format!("#{target} 入力 A"));
        assert_eq!(editor.session.encoded(), before);
        assert!(!editor.session.can_undo());
        click(&mut paint, &mut editor, &format!("#{p} 出力 Z"));
        assert!(editor.pending.is_some());
        // Tab moves from the focused Z control to the first enabled input.
        let _ = paint(&mut editor, vec![key(egui::Key::Tab, true)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Tab, false)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Enter, true)]);
        let _ = paint(&mut editor, vec![key(egui::Key::Enter, false)]);
        let after = editor.session.encoded().to_vec();
        assert_ne!(
            after,
            before,
            "selection / notice {:?}: {}",
            editor.pending.as_ref().map(|p| p.0),
            editor.notice
        );
        assert_eq!(
            editor.session.document().wires[0].from,
            PortRef {
                node: p,
                port: Z_PORT
            }
        );
        click(&mut paint, &mut editor, "元に戻す");
        assert_eq!(editor.session.encoded(), before);
        click(&mut paint, &mut editor, "やり直す");
        assert_eq!(editor.session.encoded(), after);
        click(&mut paint, &mut editor, "作品-配線.morph");
        let _ = paint(&mut editor, vec![egui::Event::Text("別名.morph".into())]);
        click(&mut paint, &mut editor, "試験形式のコピーを保存");
        assert_eq!(editor.last_copy.as_deref(), Some(dest.as_path()));
        assert_eq!(fs::read(&dest).unwrap(), after);
        click(&mut paint, &mut editor, "試験形式のコピーを保存");
        assert!(editor.notice.contains("すでにファイルがあります"));
        assert_eq!(fs::read(&dest).unwrap(), after);
        assert!(editor.session.can_undo());
        let reopened = PortProject::load_tagged(&dest).unwrap();
        assert_eq!(reopened.project.graph.nodes.len(), 2);
        assert_eq!(
            reopened.wires[0].from,
            PortRef {
                node: p,
                port: Z_PORT
            }
        );
        let v = PortRef::primary(target);
        let r = PortEvaluator::default()
            .evaluate(&reopened, &[v], &|| false)
            .unwrap();
        assert!(
            matches!(r.outputs[&v].as_ref().unwrap().branches.values().next().unwrap().as_slice(),[Value::Number(n)] if *n==119.)
        );
        assert_eq!(fs::read(&source).unwrap(), before);
    }
    #[test]
    fn real_point_output_buttons_drive_native_box_dimensions() {
        real_xyz_buttons_drive_native_box_dimensions(NodeKind::Point);
    }

    #[test]
    fn real_vector_output_buttons_drive_native_box_dimensions() {
        real_xyz_buttons_drive_native_box_dimensions(NodeKind::ConstructVector);
    }

    fn real_xyz_buttons_drive_native_box_dimensions(source_kind: NodeKind) {
        use nodes::multi_port::PortEvaluator;
        let mut g = Graph::default();
        let point = g.add(source_kind, [0.; 2]).unwrap();
        let bx = g.add(NodeKind::ExactBox, [0.; 2]).unwrap();
        let volume = g.add(NodeKind::ExactVolume, [0.; 2]).unwrap();
        for (key, val) in [("x", 2.), ("y", 3.), ("z", 19.)] {
            g.node_mut(point).unwrap().params.insert(key.into(), val);
        }
        for key in ["width", "depth", "height"] {
            g.node_mut(bx).unwrap().params.insert(key.into(), 10.);
        }
        let mut project = PortProject::from_legacy(Project::new("shape test", g)).unwrap();
        project
            .connect(PortRef::primary(bx), volume, "brep")
            .unwrap();
        let document = project.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("never-overwrite.json"),
            session: PortSession::open_tagged(&document).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let mut click = |e: &mut Editor, label: &str| {
            let at = paint(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        click(&mut editor, &format!("#{point} 出力 X"));
        click(&mut editor, &format!("#{bx} 入力 幅"));
        click(&mut editor, &format!("#{point} 出力 Z"));
        click(&mut editor, &format!("#{bx} 入力 高さ"));
        let q = PortRef::primary(volume);
        let amount = |e: &Editor| {
            let result = PortEvaluator::default()
                .evaluate_safe(e.session.document(), &[q], &|| false)
                .unwrap();
            result.outputs[&q]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
        };
        assert!((amount(&editor) - 380.).abs() < 1e-6);
        let plain = editor
            .session
            .document()
            .materialize_point_ports_for_legacy_copy()
            .unwrap();
        let bytes = nodes::persistence::encode_normal_copy(&plain).unwrap();
        let p = nodes::persistence::decode_project(&bytes).unwrap();
        let out = nodes::engine::Evaluator::default().evaluate(&p.graph, &|| false);
        assert!(
            (out.outputs[&volume]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
                - 380.)
                .abs()
                < 1e-6
        );
        click(&mut editor, "元に戻す");
        assert!((amount(&editor) - 200.).abs() < 1e-6);
        assert!(editor.last_copy.is_none());
    }
    #[test]
    fn real_cylinder_buttons_roundtrip_two_ports_and_undo() {
        use nodes::multi_port::PortEvaluator;
        let dir = std::env::temp_dir().join(format!(
            "nodes-cylinder-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let source = dir.0.join("original.json");
        let tagged = dir.0.join("cylinder.morph");
        let ordinary = dir.0.join("ordinary.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let cylinder = graph.add(NodeKind::ExactCylinder, [0.; 2]).unwrap();
        let volume = graph.add(NodeKind::ExactVolume, [0.; 2]).unwrap();
        for (axis, n) in [("x", 2.), ("z", 3.)] {
            graph.node_mut(point).unwrap().params.insert(axis.into(), n);
        }
        for (key, n) in [("radius", 5.), ("height", 7.)] {
            graph
                .node_mut(cylinder)
                .unwrap()
                .params
                .insert(key.into(), n);
        }
        let mut project = PortProject::from_legacy(Project::new("円柱", graph)).unwrap();
        project
            .connect(PortRef::primary(cylinder), volume, "brep")
            .unwrap();
        let original = project.encode().unwrap();
        fs::write(&source, &original).unwrap();
        let mut editor = Editor::open(source.clone()).unwrap();

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = paint(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let q = PortRef::primary(volume);
        let amount = |doc: &PortProject| {
            PortEvaluator::default()
                .evaluate_safe(doc, &[q], &|| false)
                .unwrap()
                .outputs[&q]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
        };
        let near_analytic = |measured: f64, height: f64| {
            let analytical = std::f64::consts::PI * 2.0_f64.powi(2) * height;
            assert!(
                (measured - analytical).abs() / analytical < 0.0002,
                "{measured} vs {analytical}"
            );
        };

        click(&mut editor, &mut paint, &format!("#{point} 出力 X"));
        click(&mut editor, &mut paint, &format!("#{cylinder} 入力 半径"));
        let radius_only = editor.session.encoded().to_vec();
        near_analytic(amount(editor.session.document()), 7.);
        click(&mut editor, &mut paint, &format!("#{point} 出力 Z"));
        click(&mut editor, &mut paint, &format!("#{cylinder} 入力 高さ"));
        let routed = editor.session.encoded().to_vec();
        let measured = amount(editor.session.document());
        near_analytic(measured, 3.);
        assert_eq!(editor.session.document().wires.len(), 3);
        for (key, port) in [("radius", X_PORT), ("height", Z_PORT)] {
            assert!(editor.session.document().wires.iter().any(|w| {
                w.to == cylinder && w.input == key && w.from == PortRef { node: point, port }
            }));
        }

        click(&mut editor, &mut paint, "作品-配線.morph");
        let _ = paint(
            &mut editor,
            vec![egui::Event::Text("cylinder.morph".into())],
        );
        click(&mut editor, &mut paint, "試験形式のコピーを保存");
        assert_eq!(fs::read(&tagged).unwrap(), routed);
        let reopened = PortProject::load_tagged(&tagged).unwrap();
        assert_eq!(amount(&reopened).to_bits(), measured.to_bits());

        click(&mut editor, &mut paint, "cylinder.morph");
        let _ = paint(
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("ordinary.morph".into()),
            ],
        );
        click(&mut editor, &mut paint, "通常形式のコピーを保存");
        let normal = nodes::persistence::load(&ordinary).unwrap();
        let result = nodes::engine::Evaluator::default().evaluate(&normal.graph, &|| false);
        let saved_volume = result.outputs[&volume]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap();
        assert_eq!(saved_volume.to_bits(), measured.to_bits());

        click(&mut editor, &mut paint, "元に戻す");
        assert_eq!(editor.session.encoded(), radius_only);
        near_analytic(amount(editor.session.document()), 7.);
        click(&mut editor, &mut paint, "元に戻す");
        assert_eq!(editor.session.encoded(), original);
        click(&mut editor, &mut paint, "やり直す");
        click(&mut editor, &mut paint, "やり直す");
        assert_eq!(editor.session.encoded(), routed);
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&tagged).unwrap(), routed);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
        eprintln!("circle cylinder 2 mm radius / 3 mm height: {measured:.15} mm^3");
    }
    #[test]
    fn real_sphere_radius_wire_replaces_undoes_and_reopens_in_both_formats() {
        use nodes::multi_port::PortEvaluator;

        let dir = std::env::temp_dir().join(format!(
            "nodes-sphere-wire-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Cleanup(dir);
        let source = dir.0.join("original.json");
        let mut graph = Graph::default();
        let vector = graph.add(NodeKind::ConstructVector, [0., 0.]).unwrap();
        let negative = graph.add(NodeKind::ConstructVector, [0., 200.]).unwrap();
        graph
            .node_mut(negative)
            .unwrap()
            .params
            .insert("x".into(), -4.);
        let sphere = graph.add(NodeKind::ExactSphere, [560., 0.]).unwrap();
        let volume = graph.add(NodeKind::ExactVolume, [800., 0.]).unwrap();
        let add = graph.add(NodeKind::Add, [560., 280.]).unwrap();
        for (key, value) in [("x", 2.), ("y", 3.), ("z", 19.)] {
            graph
                .node_mut(vector)
                .unwrap()
                .params
                .insert(key.into(), value);
        }
        graph.node_mut(add).unwrap().params.insert("b".into(), 100.);
        let mut project = PortProject::from_legacy(Project::new("球の半径", graph)).unwrap();
        project
            .connect(PortRef::primary(sphere), volume, "brep")
            .unwrap();
        let original = project.encode().unwrap();
        fs::write(&source, &original).unwrap();
        let mut editor = Editor::open(source.clone()).unwrap();

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut click = |editor: &mut Editor, label: &str| {
            let mut paint = |e: &mut Editor, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(520., 720.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |c| eframe::App::update(e, c, &mut frame),
                )
            };
            let at = paint(editor, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|p| s.clip_rect.contains(*p)))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(editor, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(editor, vec![event(false)]);
        };
        let measure = |doc: &PortProject, radius: f64, port| {
            assert_eq!(
                doc.wires.iter().find(|w| w.to == sphere).unwrap().from,
                PortRef { node: vector, port }
            );
            let [body, vol, other] = [sphere, volume, add].map(PortRef::primary);
            let out = PortEvaluator::default()
                .evaluate_safe(doc, &[body, vol, other], &|| false)
                .unwrap();
            let leaf = |id| {
                out.outputs[&id]
                    .as_ref()
                    .unwrap()
                    .branches
                    .values()
                    .flatten()
                    .next()
                    .unwrap()
            };
            let Value::Brep(body) = leaf(body) else {
                panic!("expected a native sphere");
            };
            assert!(body.native_is_closed() && !body.body().is_mesh());
            assert_eq!(leaf(other).number().unwrap(), 119.);
            let measured = leaf(vol).number().unwrap();
            let analytic = (4. / 3.) * std::f64::consts::PI * radius.powi(3);
            assert!(
                (measured - analytic).abs() / analytic < 0.0002,
                "{measured} vs {analytic}"
            );
            measured
        };

        click(&mut editor, &format!("#{vector} 出力 Z"));
        click(&mut editor, &format!("#{add} 入力 A"));
        click(&mut editor, &format!("#{vector} 出力 Y"));
        click(&mut editor, &format!("#{sphere} 入力 半径"));
        let y = editor.session.encoded().to_vec();
        let measured_y = measure(editor.session.document(), 3., Y_PORT);
        click(&mut editor, &format!("#{vector} 出力 X"));
        click(&mut editor, &format!("#{sphere} 半径を差し替え"));
        let x = editor.session.encoded().to_vec();
        measure(editor.session.document(), 2., X_PORT);
        click(&mut editor, "元に戻す");
        assert_eq!(editor.session.encoded(), y);
        measure(editor.session.document(), 3., Y_PORT);
        click(&mut editor, "やり直す");
        assert_eq!(editor.session.encoded(), x);
        measure(editor.session.document(), 2., X_PORT);
        click(&mut editor, "元に戻す");

        editor.filename = "sphere-tagged.morph".into();
        click(&mut editor, "試験形式のコピーを保存");
        let tagged = dir.0.join("sphere-tagged.morph");
        assert_eq!(fs::read(&tagged).unwrap(), y);
        let reopened = PortProject::load_tagged(&tagged).unwrap();
        assert_eq!(
            measure(&reopened, 3., Y_PORT).to_bits(),
            measured_y.to_bits()
        );

        editor.filename = "sphere-normal.morph".into();
        click(&mut editor, "通常形式のコピーを保存");
        let normal = nodes::persistence::load(&dir.0.join("sphere-normal.morph")).unwrap();
        let out = nodes::engine::Evaluator::default().evaluate(&normal.graph, &|| false);
        let leaf = |id| {
            out.outputs[&id]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
        };
        let Value::Brep(body) = leaf(sphere) else {
            panic!("expected a native sphere after ordinary copy");
        };
        assert!(body.native_is_closed() && !body.body().is_mesh());
        assert_eq!(
            leaf(volume).number().unwrap().to_bits(),
            measured_y.to_bits()
        );
        assert_eq!(leaf(add).number().unwrap(), 119.);
        let adapter = normal.graph.node(sphere).unwrap().inputs["radius"];
        assert_eq!(normal.graph.node(adapter).unwrap().name, "Y 成分");
        assert_eq!(editor.session.encoded(), y);
        let positive_normal = dir.0.join("sphere-normal.morph");
        let positive_normal_bytes = fs::read(&positive_normal).unwrap();
        click(&mut editor, &format!("#{negative} 出力 X"));
        click(&mut editor, &format!("#{sphere} 半径を差し替え"));
        let [body, vol, other] = [sphere, volume, add].map(PortRef::primary);
        let bad = PortEvaluator::default()
            .evaluate_safe(editor.session.document(), &[body, vol, other], &|| false)
            .unwrap();
        let typed_error = bad.outputs[&body].as_ref().unwrap_err();
        assert!(
            typed_error.contains("半径") && typed_error.contains("範囲"),
            "{typed_error}"
        );
        assert!(bad.outputs[&vol].is_err());
        assert_eq!(
            bad.outputs[&other].as_ref().unwrap().branches[&vec![0]][0]
                .number()
                .unwrap(),
            119.
        );

        editor.filename = "sphere-negative-normal.morph".into();
        click(&mut editor, "通常形式のコピーを保存");
        let bad_normal =
            nodes::persistence::load(&dir.0.join("sphere-negative-normal.morph")).unwrap();
        let out = nodes::engine::Evaluator::default().evaluate(&bad_normal.graph, &|| false);
        assert_eq!(out.outputs[&sphere].as_ref().unwrap_err(), typed_error);
        assert!(out.outputs[&volume].is_err());
        assert_eq!(
            out.outputs[&add].as_ref().unwrap().branches[&vec![0]][0]
                .number()
                .unwrap(),
            119.
        );
        click(&mut editor, "元に戻す");
        assert_eq!(editor.session.encoded(), y);
        assert_eq!(
            measure(editor.session.document(), 3., Y_PORT).to_bits(),
            measured_y.to_bits()
        );
        assert_eq!(fs::read(positive_normal).unwrap(), positive_normal_bytes);
        assert_eq!(fs::read(tagged).unwrap(), y);
        assert_eq!(fs::read(source).unwrap(), original);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);
        eprintln!("negative radius policy in both formats: {typed_error}");
    }
    #[test]
    fn named_cylinders_show_explicit_replacement_on_only_the_clicked_input() {
        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let inlet = g.add(NodeKind::ExactCylinder, [0.; 2]).unwrap();
        let outlet = g.add(NodeKind::ExactCylinder, [0.; 2]).unwrap();
        g.node_mut(point).unwrap().name = "高さの寸法".into();
        g.node_mut(inlet).unwrap().name = "入口側".into();
        g.node_mut(outlet).unwrap().name = "出口側".into();
        let mut doc = PortProject::from_legacy(Project::new("差し替え", g)).unwrap();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let y = PortRef {
            node: point,
            port: Y_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        doc.connect(x, inlet, "height").unwrap();
        doc.connect(y, outlet, "height").unwrap();
        let before = doc.encode().unwrap();
        let mut e = Editor {
            source: PathBuf::from("never-overwrite.json"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |f: &egui::FullOutput, label: &str| {
            f.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|p| s.clip_rect.contains(*p)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let f = paint(&mut e, vec![]);
        for label in [
            format!("#{point} 点：高さの寸法"),
            format!("#{inlet} 円柱：入口側"),
            format!("#{outlet} 円柱：出口側"),
        ] {
            assert!(
                visible(&f, &label).is_some(),
                "missing authored caption {label}"
            );
        }

        click(&mut e, &mut paint, &format!("#{point} 出力 Z"));
        let f = paint(&mut e, vec![]);
        assert_eq!(
            e.pending.as_ref().map(|x| x.0),
            Some(z),
            "point Z pointer failed"
        );
        for target in [inlet, outlet] {
            assert!(
                visible(&f, &format!("#{target} 高さを差し替え")).is_some(),
                "replacement for target {target} not visible: {:?}",
                f.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some((t.galley.text(), t.pos, s.clip_rect)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            );
            assert!(visible(&f, &format!("#{target} 入力 半径")).is_some());
        }
        assert_eq!(e.session.encoded(), before);
        click(&mut e, &mut paint, &format!("#{outlet} 高さを差し替え"));
        assert_eq!(e.notice, format!("配線を差し替えました: #{outlet} / 高さ"));
        let routed = e.session.encoded().to_vec();
        let mut expected = doc;
        expected
            .replace_input_wire(Some(y), Some(z), outlet, "height")
            .unwrap();
        assert_eq!(routed, expected.encode().unwrap());
        click(&mut e, &mut paint, "元に戻す");
        assert_eq!(e.session.encoded(), before);
        click(&mut e, &mut paint, &format!("#{point} 出力 Y"));
        click(
            &mut e,
            &mut paint,
            &format!("#{outlet} 入力 高さ（接続済み）"),
        );
        assert_eq!(e.session.encoded(), before);
        assert!(e.session.can_redo());
        click(&mut e, &mut paint, "やり直す");
        assert_eq!(e.session.encoded(), routed);
    }
    #[test]
    fn old_normal_roundtrip_and_unsupported_named_output_are_non_destructive() {
        use nodes::multi_port::DISPATCH_A_PORT;
        let dir = std::env::temp_dir().join(format!(
            "nodes-v1-typed-roundtrip-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("元の作品.morph");
        let tagged = dir.0.join("試験用.json");
        let ordinary = dir.0.join("通常コピー.morph");
        let incompatible = dir.0.join("分配を含む.json");
        let recovery = dir.0.join("配線を残す.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [100., 100.]).unwrap();
        let axis = graph.add(NodeKind::PointComponent, [650., 100.]).unwrap();
        let add = graph.add(NodeKind::Add, [1020., 100.]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [20., 600.]).unwrap();
        let relay = graph.add(NodeKind::Reroute, [300., 600.]).unwrap();
        for (id, key, n) in [
            (point, "x", 2.),
            (point, "z", 19.),
            (axis, "axis", 2.),
            (add, "b", 100.),
        ] {
            graph.node_mut(id).unwrap().params.insert(key.into(), n);
        }
        graph.node_mut(axis).unwrap().name = "元からあるZ座標".into();
        graph.node_mut(dispatch).unwrap().name = "条件別".into();
        graph.node_mut(relay).unwrap().name = "配送前".into();
        graph.connect(point, axis, "point").unwrap();
        graph.connect(axis, add, "a").unwrap();
        let mut original = Project::new("元の作品", graph);
        original.pan = [-102., 38.];
        original.zoom = 0.83;
        nodes::persistence::save(&origin, &original).unwrap();
        let source_bytes = fs::read(&origin).unwrap();
        // Same three backend steps as --make-ports-copy for this .json destination.
        let migrated =
            PortProject::from_legacy(nodes::persistence::load(&origin).unwrap()).unwrap();
        assert_eq!(migrated.to_legacy().unwrap(), original);
        assert!(migrated.wires.iter().all(|wire| wire.from.port == 0));
        copy::publish_copy(&migrated, &tagged, |_| Ok(())).unwrap();
        let tagged_bytes = fs::read(&tagged).unwrap();
        let mut e = Editor::open(tagged.clone()).unwrap();

        let scalar = |p: &Project| {
            let out = nodes::engine::Evaluator::default().evaluate(&p.graph, &|| false);
            out.outputs[&add]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
        };
        assert_eq!(scalar(&nodes::persistence::load(&origin).unwrap()), 119.);
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = paint(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        click(&mut e, &mut paint, &format!("#{point} 出力 X"));
        click(&mut e, &mut paint, &format!("#{add} Aを差し替え"));
        click(&mut e, &mut paint, "作品-配線.morph");
        let _ = paint(&mut e, vec![egui::Event::Text("通常コピー.morph".into())]);
        click(&mut e, &mut paint, "通常形式のコピーを保存");
        let normal = nodes::persistence::load(&ordinary).unwrap();
        assert_eq!(scalar(&normal), 102.);
        assert_eq!(
            (normal.name, normal.pan, normal.zoom),
            (original.name.clone(), original.pan, original.zoom)
        );
        assert_eq!(normal.graph.node(axis), original.graph.node(axis));
        let adapter = normal.graph.node(add).unwrap().inputs["a"];
        assert_ne!(adapter, axis);
        assert_eq!(normal.graph.node(adapter).unwrap().params["axis"], 0.);
        assert_eq!(fs::read(&origin).unwrap(), source_bytes);
        assert_eq!(fs::read(&tagged).unwrap(), tagged_bytes);
        click(&mut e, &mut paint, "元に戻す");
        assert_eq!(e.session.encoded(), tagged_bytes);
        assert!(e.session.can_redo());

        let mut beta = e.session.document().clone();
        let a = PortRef {
            node: dispatch,
            port: DISPATCH_A_PORT,
        };
        beta.connect(a, relay, "value").unwrap();
        copy::publish_copy(&beta, &incompatible, |_| Ok(())).unwrap();
        let bad = fs::read(&incompatible).unwrap();
        let mut e = Editor::open(incompatible.clone()).unwrap();
        click(&mut e, &mut paint, "作品-配線.morph");
        let _ = paint(&mut e, vec![egui::Event::Text("配線を残す.morph".into())]);
        click(&mut e, &mut paint, "通常形式のコピーを保存");
        assert!(e.notice.contains(&format!("#{dispatch}")), "{}", e.notice);
        assert!(
            e.notice.contains("条件別") && e.notice.contains("出力 A"),
            "{}",
            e.notice
        );
        assert!(
            e.notice.contains(&format!("#{relay}")) && e.notice.contains("配送前"),
            "{}",
            e.notice
        );
        assert!(
            e.notice.contains("試験形式のコピーを保存") && e.notice.contains("変更していません"),
            "{}",
            e.notice
        );
        assert!(!e.notice.contains("出力 X"), "{}", e.notice);
        assert!(!recovery.exists());
        assert!(e.last_copy.is_none() && !e.session.can_undo());
        assert_eq!(e.session.encoded(), bad);
        click(&mut e, &mut paint, "試験形式のコピーを保存");
        assert_eq!(fs::read(&recovery).unwrap(), bad);
        let retained = PortProject::load_tagged(&recovery).unwrap();
        assert!(
            retained
                .wires
                .iter()
                .any(|w| w.from == a && w.to == relay && w.input == "value")
        );
        assert!(nodes::persistence::load(&recovery).is_err());
        assert_eq!(fs::read(&incompatible).unwrap(), bad);
        assert_eq!(fs::read(&tagged).unwrap(), tagged_bytes);
        assert_eq!(fs::read(&origin).unwrap(), source_bytes);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 5);
    }
    #[test]
    fn keyboard_escape_cancels_a_ready_load_without_reviving_the_previous_selection() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let d = PortProject::from_legacy(Project::new("previous", graph)).unwrap();
        let mut editor = Editor {
            source: PathBuf::from("previous.json"),
            session: PortSession::open_tagged(&d.encode().unwrap()).unwrap(),
            pending: None,
            filename: "未保存のコピー名.morph".into(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        let first = editor.session.begin_wire(x).unwrap();
        assert!(editor.session.finish_wire(first, add, "b").unwrap());
        let before = editor.session.encoded().to_vec();
        let source_before = editor.source.clone();
        let lease = editor.session.lease();
        let (tx, ready) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mut opening = OpeningEditor {
            label: "new.json".into(),
            task: None,
            editor: Some(editor),
            notice: String::new(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut OpeningEditor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |f: &egui::FullOutput, label: &str| {
            f.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click =
            |e: &mut OpeningEditor,
             paint: &mut dyn FnMut(&mut OpeningEditor, Vec<egui::Event>) -> egui::FullOutput,
             label: &str| {
                let at =
                    visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
                let event = |pressed| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
                let _ = paint(e, vec![event(false)]);
            };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        click(&mut opening, &mut paint, &format!("#{point} 出力 Z"));
        assert_eq!(
            opening
                .editor
                .as_ref()
                .unwrap()
                .pending
                .as_ref()
                .map(|s| s.0),
            Some(z)
        );
        // The published startup uses task+None. Supply an existing editor
        // explicitly to test the fallback invariant for future reopen routes.
        opening.task = Some(OpenTask {
            stop: stop.clone(),
            ready,
        });
        let loading = paint(&mut opening, vec![]);
        assert!(
            visible(&loading, "読み込みを中止").is_some(),
            "old editor took precedence over loading"
        );
        assert!(visible(&loading, &format!("#{add} 入力 A")).is_none());
        let _ = paint(&mut opening, vec![key(egui::Key::Tab, true)]);
        let _ = paint(&mut opening, vec![key(egui::Key::Tab, false)]);
        assert!(ctx.memory(|m| m.focused()).is_some());

        let fresh = PortProject::from_legacy(Project::new("new", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        tx.send(Ok(Editor {
            source: PathBuf::from("new.json"),
            session: PortSession::open_tagged(&fresh).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        }))
        .unwrap();
        let _ = paint(&mut opening, vec![key(egui::Key::Escape, true)]);
        assert!(stop.load(Ordering::Relaxed) && opening.task.is_none());
        assert!(ctx.memory(|m| m.focused()).is_none());
        let resumed = paint(&mut opening, vec![key(egui::Key::Escape, false)]);
        assert!(visible(&resumed, "作品の読み込みを停止しました。").is_some());
        let e = opening.editor.as_ref().unwrap();
        assert_eq!(e.source, source_before);
        assert_eq!(e.session.encoded(), before);
        assert!(e.session.lease_is_current(&lease) && e.session.can_undo());
        assert_eq!(e.filename, "未保存のコピー名.morph");
        assert!(e.pending.is_none());
        click(&mut opening, &mut paint, &format!("#{add} 入力 A"));
        assert_eq!(opening.editor.as_ref().unwrap().session.encoded(), before);
        click(&mut opening, &mut paint, &format!("#{point} 出力 Z"));
        click(&mut opening, &mut paint, &format!("#{add} 入力 A"));
        assert_ne!(opening.editor.as_ref().unwrap().session.encoded(), before);
    }

    #[test]
    fn cold_start_escape_wins_even_when_the_worker_result_is_ready() {
        let (tx, ready) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mut opening = OpeningEditor {
            label: "new.json".into(),
            task: Some(OpenTask {
                stop: stop.clone(),
                ready,
            }),
            editor: None,
            notice: String::new(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut OpeningEditor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let _ = paint(&mut opening, vec![]);
        let d = PortProject::from_legacy(Project::new("new", Graph::default())).unwrap();
        tx.send(Ok(Editor {
            source: PathBuf::from("new.json"),
            session: PortSession::open_tagged(&d.encode().unwrap()).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        }))
        .unwrap();
        let _ = paint(
            &mut opening,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(stop.load(Ordering::Relaxed) && opening.task.is_none() && opening.editor.is_none());
        assert_eq!(opening.notice, "作品の読み込みを停止しました。");
    }
    #[test]
    fn sparse_frozen_point_tree_drives_exact_geometry_through_real_copy_buttons() {
        use nodes::model::Tree;
        use std::collections::BTreeMap;
        let dir = std::env::temp_dir().join(format!(
            "nodes-sparse-typed-tree-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let origin = dir.0.join("source.json");
        let tagged = dir.0.join("typed.morph");
        let normal = dir.0.join("ordinary.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let block = graph.add(NodeKind::ExactBox, [260., 0.]).unwrap();
        let volume = graph.add(NodeKind::ExactVolume, [560., 0.]).unwrap();
        let add = graph.add(NodeKind::Add, [270., 275.]).unwrap();
        graph.node_mut(point).unwrap().name = "実測した幅と高さ".into();
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("z".into(), -99.);
        graph
            .node_mut(block)
            .unwrap()
            .params
            .insert("depth".into(), 10.);
        graph.node_mut(add).unwrap().params.insert("b".into(), 100.);
        graph.connect(block, volume, "brep").unwrap();
        graph
            .bake_node(
                point,
                &Tree {
                    branches: BTreeMap::from([
                        (vec![0], vec![Value::Point([2., 7., 3.])]),
                        (
                            vec![2, 3],
                            vec![Value::Point([5., 7., 2.]), Value::Point([7., 11., 4.])],
                        ),
                        (vec![5], vec![]),
                        (vec![9, 1, 4], vec![Value::Point([11., 13., 5.])]),
                    ]),
                },
            )
            .unwrap();
        let initial = PortProject::from_legacy(Project::new("枝ごとの実測寸法", graph)).unwrap();
        let original = initial.encode().unwrap();
        fs::write(&origin, &original).unwrap();
        let mut e = Editor::open(origin.clone()).unwrap();

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |f: &egui::FullOutput, label: &str| {
            f.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        click(&mut e, &mut paint, &format!("#{point} 出力 X"));
        click(&mut e, &mut paint, &format!("#{block} 入力 幅"));
        click(&mut e, &mut paint, &format!("#{point} 出力 Z"));
        click(&mut e, &mut paint, &format!("#{block} 入力 高さ"));
        click(&mut e, &mut paint, &format!("#{point} 出力 Z"));
        click(&mut e, &mut paint, &format!("#{add} 入力 A"));
        let edited = e.session.encoded().to_vec();

        click(&mut e, &mut paint, "作品-配線.morph");
        let _ = paint(&mut e, vec![egui::Event::Text("typed.morph".into())]);
        click(&mut e, &mut paint, "試験形式のコピーを保存");
        assert_eq!(fs::read(&tagged).unwrap(), edited);
        let beta = PortProject::load_tagged(&tagged).unwrap();
        assert!(beta.project.graph.node(point).unwrap().baked.is_some());
        let b = PortEvaluator::default()
            .evaluate_safe(
                &beta,
                &[x, z, PortRef::primary(volume), PortRef::primary(add)],
                &|| false,
            )
            .unwrap();
        let summary = |tree: &Tree| {
            tree.branches
                .iter()
                .map(|(path, leaves)| {
                    (
                        path.clone(),
                        leaves
                            .iter()
                            .map(|leaf| leaf.number().unwrap())
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        let expected = |a, b, c, d| {
            BTreeMap::from([
                (vec![0], vec![a]),
                (vec![2, 3], vec![b, c]),
                (vec![5], vec![]),
                (vec![9, 1, 4], vec![d]),
            ])
        };
        let beta_tree = |port| b.outputs[&port].as_ref().unwrap();
        assert_eq!(summary(beta_tree(x)), expected(2., 5., 7., 11.));
        assert_eq!(summary(beta_tree(z)), expected(3., 2., 4., 5.));
        let volumes = summary(beta_tree(PortRef::primary(volume)));
        let boxes = expected(60., 100., 280., 550.);
        assert_eq!(
            volumes.keys().collect::<Vec<_>>(),
            boxes.keys().collect::<Vec<_>>()
        );
        for (path, numbers) in &volumes {
            assert_eq!(numbers.len(), boxes[path].len());
            for (&measured, &analytic) in numbers.iter().zip(&boxes[path]) {
                assert!((measured - analytic).abs() < 1e-9);
            }
        }
        let added = summary(beta_tree(PortRef::primary(add)));
        assert_eq!(added, expected(103., 102., 104., 105.));
        for v in beta_tree(PortRef::primary(block))
            .branches
            .values()
            .flatten()
        {
            let Value::Brep(shape) = v else {
                panic!("native B-rep expected")
            };
            assert!(shape.native_is_closed() && !shape.body().is_mesh());
            assert_eq!(shape.face_count(), 6);
        }

        click(&mut e, &mut paint, "typed.morph");
        let _ = paint(
            &mut e,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("ordinary.morph".into()),
            ],
        );
        click(&mut e, &mut paint, "通常形式のコピーを保存");
        let v1 = nodes::persistence::load(&normal).unwrap();
        assert_eq!(v1.graph.nodes.len(), 6);
        assert!(v1.graph.node(point).unwrap().baked.is_some());
        let axis_x = v1.graph.node(block).unwrap().inputs["width"];
        let axis_z = v1.graph.node(block).unwrap().inputs["height"];
        assert_ne!(axis_x, axis_z);
        assert_eq!(axis_z, v1.graph.node(add).unwrap().inputs["a"]);
        for (axis, n) in [(axis_x, 0.), (axis_z, 2.)] {
            let node = v1.graph.node(axis).unwrap();
            assert_eq!(node.kind, NodeKind::PointComponent);
            assert_eq!(node.params["axis"], n);
            assert_eq!(node.inputs["point"], point);
        }
        let ordinary = nodes::engine::Evaluator::default().evaluate(&v1.graph, &|| false);
        let ordinary_tree = |id| ordinary.outputs[&id].as_ref().unwrap();
        assert_eq!(summary(ordinary_tree(axis_x)), summary(beta_tree(x)));
        assert_eq!(summary(ordinary_tree(axis_z)), summary(beta_tree(z)));
        assert_eq!(summary(ordinary_tree(volume)), volumes);
        assert_eq!(summary(ordinary_tree(add)), added);
        assert!(ordinary_tree(block).branches[&vec![5]].is_empty());

        for _ in 0..3 {
            click(&mut e, &mut paint, "元に戻す");
        }
        assert_eq!(e.session.encoded(), original);
        assert_eq!(fs::read(&origin).unwrap(), original);
        assert_eq!(fs::read(&tagged).unwrap(), edited);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
        let f = paint(&mut e, vec![]);
        assert!(
            visible(
                &f,
                &format!("#{point} 点（値として固定）：実測した幅と高さ")
            )
            .is_some(),
            "frozen Point looked like a live editable Point source"
        );
        eprintln!(
            "preserved branches {{0}}={:?}, {{2;3}}={:?}, {{5}}={:?}, {{9;1;4}}={:?}",
            volumes[&vec![0]],
            volumes[&vec![2, 3]],
            volumes[&vec![5]],
            volumes[&vec![9, 1, 4]]
        );
    }
    #[test]
    fn removing_hidden_destination_filter_preserves_the_selected_output() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut expected = PortProject::from_legacy(Project::new("filter route", graph)).unwrap();
        let before = expected.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.morph"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(860., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let pos =
                visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(pos), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        click(&mut editor, &mut paint, "ノード名または #番号");
        let _ = paint(&mut editor, vec![egui::Event::Text(format!("#{source}"))]);
        let input = format!("#{target} 入力 A");
        assert!(visible(&paint(&mut editor, vec![]), &input).is_none());
        click(&mut editor, &mut paint, &format!("#{source} 出力 Y"));
        let output = PortRef {
            node: source,
            port: Y_PORT,
        };
        let lease = editor.session.lease();
        assert_eq!(editor.pending.as_ref().map(|(p, _)| *p), Some(output));
        assert!(
            visible(&paint(&mut editor, vec![]), "接続先の絞り込みを解除").is_some(),
            "hidden destinations leave a selected output without a clear action"
        );
        click(&mut editor, &mut paint, "接続先の絞り込みを解除");
        assert_eq!(editor.pending.as_ref().map(|(p, _)| *p), Some(output));
        assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());
        assert_eq!(editor.session.encoded(), before);
        assert!(visible(&paint(&mut editor, vec![]), &input).is_some());
        click(&mut editor, &mut paint, &input);
        expected.connect(output, target, "a").unwrap();
        assert_eq!(editor.session.encoded(), expected.encode().unwrap());
    }

    #[test]
    fn held_enter_cannot_replace_existing_wire_after_tab_moves_focus() {
        held_activation_cannot_replace_existing_wire_after_tab_moves_focus(egui::Key::Enter);
    }

    #[test]
    fn held_space_cannot_replace_existing_wire_after_tab_moves_focus() {
        held_activation_cannot_replace_existing_wire_after_tab_moves_focus(egui::Key::Space);
    }

    fn held_activation_cannot_replace_existing_wire_after_tab_moves_focus(activation: egui::Key) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut doc =
            PortProject::from_legacy(Project::new("fresh wire activation", graph)).unwrap();
        let x = PortRef {
            node: source,
            port: X_PORT,
        };
        let y = PortRef {
            node: source,
            port: Y_PORT,
        };
        doc.connect(x, target, "a").unwrap();
        let saved = doc.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.morph"),
            session: PortSession::open_tagged(&saved).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let draw = |e: &mut Editor, events, frame: &mut eframe::Frame| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(860., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(e, ctx, frame),
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let focused_on = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|p| s.clip_rect.contains(*p)))
                .is_some_and(|pos| {
                    ctx.memory(|m| m.focused())
                        .and_then(|id| ctx.read_response(id))
                        .is_some_and(|r| r.enabled() && r.rect.contains(pos))
                })
        };
        {
            let mut tab_to = |editor: &mut Editor, label: &str| {
                let out = draw(editor, vec![], &mut frame);
                if focused_on(&out, label) {
                    return;
                }
                for _ in 0..30 {
                    let _ = draw(editor, vec![key(egui::Key::Tab, true)], &mut frame);
                    let out = draw(editor, vec![key(egui::Key::Tab, false)], &mut frame);
                    if focused_on(&out, label) {
                        return;
                    }
                }
                panic!("real Tab never focused {label}");
            };
            tab_to(&mut editor, &format!("#{source} 出力 Y"));
        }
        let _ = draw(&mut editor, vec![key(activation, true)], &mut frame);
        assert_eq!(editor.pending.as_ref().map(|p| p.0), Some(y));
        assert_eq!(editor.input_source(target, "a"), Some(x));
        assert!(!editor.session.can_undo());
        let destination = format!("#{target} Aを差し替え");
        let mut reached = false;
        for _ in 0..30 {
            let _ = draw(&mut editor, vec![key(egui::Key::Tab, true)], &mut frame);
            let out = draw(&mut editor, vec![key(egui::Key::Tab, false)], &mut frame);
            if focused_on(&out, &destination) {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab did not reach the replacement control");
        assert!(ctx.input(|i| i.key_down(activation)));
        let _ = draw(&mut editor, vec![key(activation, true)], &mut frame);
        assert!(ctx.input(|i| i.events.iter().any(|event| matches!(
            event,
            egui::Event::Key {
                key,
                pressed: true,
                repeat: true,
                ..
            } if *key == activation
        ))));
        assert_eq!(
            editor.input_source(target, "a"),
            Some(x),
            "held {activation:?} replaced an existing wire"
        );
        assert_eq!(editor.pending.as_ref().map(|p| p.0), Some(y));
        assert_eq!(editor.session.encoded(), saved);
        assert!(!editor.session.can_undo());
        let quiet = draw(&mut editor, vec![key(activation, false)], &mut frame);
        assert!(focused_on(&quiet, &destination));
        let _ = draw(&mut editor, vec![key(activation, true)], &mut frame);
        let _ = draw(&mut editor, vec![key(activation, false)], &mut frame);
        assert_eq!(editor.input_source(target, "a"), Some(y));
        assert!(editor.session.can_undo());
        editor.history(true);
        assert_eq!(editor.session.encoded(), saved);
    }

    #[test]
    fn clear_filter_requires_fresh_pointer_press_after_same_frame_japanese_commit() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut expected = PortProject::from_legacy(Project::new("filter route", graph)).unwrap();
        let before = expected.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.morph"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(860., 680.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let pos =
                visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(pos), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        click(&mut editor, &mut paint, "ノード名または #番号");
        let _ = paint(&mut editor, vec![egui::Event::Text(format!("#{source}"))]);
        let input = format!("#{target} 入力 A");
        assert!(visible(&paint(&mut editor, vec![]), &input).is_none());
        click(&mut editor, &mut paint, &format!("#{source} 出力 Y"));
        let output = PortRef {
            node: source,
            port: Y_PORT,
        };
        let lease = editor.session.lease();
        assert_eq!(editor.pending.as_ref().map(|(p, _)| *p), Some(output));
        assert!(
            visible(&paint(&mut editor, vec![]), "接続先の絞り込みを解除").is_some(),
            "hidden destinations leave a selected output without a clear action"
        );
        let button = "接続先の絞り込みを解除";
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::F, true, egui::Modifiers::COMMAND)],
        );
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::F, false, egui::Modifiers::COMMAND)],
        );
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::Home, true, egui::Modifiers::NONE)],
        );
        let focused = paint(
            &mut editor,
            vec![
                key(egui::Key::Home, false, egui::Modifiers::NONE),
                egui::Event::Ime(egui::ImeEvent::Enabled),
            ],
        );
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter"))));
        let pos = visible(&focused, button).expect("clear button painted at focused search");
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let pressed = paint(
            &mut editor,
            vec![
                egui::Event::Ime(egui::ImeEvent::Preedit("かくてい".into())),
                egui::Event::Ime(egui::ImeEvent::Commit("確定".into())),
                egui::Event::PointerMoved(pos),
                pointer(true),
            ],
        );
        let committed = format!("確定#{source}");
        assert_eq!(
            editor.node_filter.applied, committed,
            "fixture needs a real IME commit"
        );
        assert_eq!(editor.node_filter.draft, committed);
        assert_eq!(visible(&pressed, button), Some(pos), "button must not move");
        assert!(visible(&pressed, &input).is_none());
        let _ = paint(&mut editor, vec![]);
        let released = paint(&mut editor, vec![pointer(false)]);
        assert_eq!(
            editor.node_filter.applied, committed,
            "same IME gesture cleared the committed query"
        );
        assert_eq!(editor.node_filter.draft, committed);
        assert!(visible(&released, &input).is_none());
        assert_eq!(editor.pending.as_ref().map(|(p, _)| *p), Some(output));
        assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());
        assert_eq!(editor.session.encoded(), before);
        click(&mut editor, &mut paint, button);
        assert!(editor.node_filter.applied.is_empty() && editor.node_filter.draft.is_empty());
        assert_eq!(editor.pending.as_ref().map(|(p, _)| *p), Some(output));
        assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());
        assert_eq!(editor.session.encoded(), before);
        assert!(visible(&paint(&mut editor, vec![]), &input).is_some());
        click(&mut editor, &mut paint, &input);
        expected.connect(output, target, "a").unwrap();
        assert_eq!(editor.session.encoded(), expected.encode().unwrap());
    }

    #[test]
    fn node_filter_reaches_late_targets_without_changing_project_order_or_history() {
        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let mut late = 0;
        for i in 0..260 {
            late = g.add(NodeKind::Add, [400., 110. * i as f32]).unwrap();
        }
        g.node_mut(late).unwrap().name = "末尾の検証ノード".into();
        let original = PortProject::from_legacy(Project::new("large graph", g)).unwrap();
        let before = original.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.json"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let title = format!("#{late} 足し算：末尾の検証ノード");
        let input = format!("#{late} 入力 A");
        assert!(visible(&paint(&mut editor, vec![]), &input).is_none());
        click(&mut editor, &mut paint, &format!("#{point} 出力 X"));
        let lease = editor.session.lease();
        click(&mut editor, &mut paint, "ノード名または #番号");
        let _ = paint(&mut editor, vec![egui::Event::Text(format!("#{late}"))]);
        let found = paint(&mut editor, vec![]);
        assert!(visible(&found, &title).is_some());
        assert!(visible(&found, &input).is_some());
        assert!(visible(&found, &format!("#{point} 出力 X")).is_none());
        assert!(visible(&found, &format!("選択中: #{point} 出力 X")).is_some());
        assert_eq!(editor.session.encoded(), before);
        assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());

        click(&mut editor, &mut paint, &input);
        let mut expected = original;
        expected
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                late,
                "a",
            )
            .unwrap();
        assert_eq!(editor.session.encoded(), expected.encode().unwrap());
        click(&mut editor, &mut paint, "元に戻す");
        assert_eq!(editor.session.encoded(), before);
        assert!(editor.session.can_redo());
        let _ = paint(&mut editor, vec![]);
        click(&mut editor, &mut paint, &format!("#{late}"));
        let _ = paint(
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("検証ノード".into()),
            ],
        );
        assert!(visible(&paint(&mut editor, vec![]), &title).is_some());
        assert_eq!(editor.session.encoded(), before);
        assert!(editor.session.can_redo());
    }
    #[test]
    fn pending_move_ignores_destination_press_started_during_japanese_preedit() {
        use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, Y_PORT};
        let mut graph = Graph::default();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let origin = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let stale = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let wanted = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let retain_a = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let retain_y = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        graph.node_mut(stale).unwrap().name = "入口側".into();
        graph.node_mut(wanted).unwrap().name = "出口側".into();

        let b = PortRef {
            node: dispatch,
            port: DISPATCH_B_PORT,
        };
        let y = PortRef {
            node: point,
            port: Y_PORT,
        };
        assert_eq!(b.port, y.port);
        assert_ne!(b, y);
        let mut doc = PortProject::from_legacy(Project::new("変換中の接続先", graph)).unwrap();
        doc.connect(b, origin, "value").unwrap();
        doc.connect(
            PortRef {
                node: dispatch,
                port: DISPATCH_A_PORT,
            },
            retain_a,
            "value",
        )
        .unwrap();
        doc.connect(y, retain_y, "value").unwrap();
        let before = doc.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged-preedit-target.morph"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |editor: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(editor, ctx, &mut frame),
            )
        };
        let visible = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| {
                find(&shape.shape, label).filter(|p| shape.clip_rect.contains(*p))
            })
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            pressed,
            physical_key: Some(key),
            repeat: false,
            modifiers,
        };
        let pointer = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let command = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let filter_id = egui::Id::new("typed-port-node-filter");
        let apply_filter =
            |paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
             editor: &mut Editor,
             query: &str| {
                let _ = paint(editor, vec![key(egui::Key::F, true, command)]);
                let _ = paint(editor, vec![key(egui::Key::F, false, command)]);
                assert!(ctx.memory(|m| m.has_focus(filter_id)));
                let _ = paint(
                    editor,
                    vec![
                        key(egui::Key::A, true, command),
                        egui::Event::Text(query.into()),
                        key(egui::Key::A, false, command),
                    ],
                );
                assert_eq!(editor.node_filter.applied, query);
            };
        let left = egui::PointerButton::Primary;
        let click = |paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     editor: &mut Editor,
                     label: &str,
                     button: egui::PointerButton| {
            let pos = visible(&paint(editor, vec![]), label)
                .unwrap_or_else(|| panic!("actual button or row not painted: {label}"));
            let _ = paint(
                editor,
                vec![egui::Event::PointerMoved(pos), pointer(pos, button, true)],
            );
            let _ = paint(editor, vec![pointer(pos, button, false)]);
        };
        let arm_is_b = |editor: &Editor| {
            editor
                .pending
                .as_ref()
                .is_some_and(|(from, gesture)| *from == b && gesture.is_move())
        };
        let moved_to = |destination| {
            let mut expected = doc.wires.clone();
            let wire = expected
                .iter_mut()
                .find(|wire| wire.from == b && wire.to == origin && wire.input == "value")
                .unwrap();
            wire.to = destination;
            wire.input = "a".into();
            expected
        };

        let _ = paint(&mut editor, vec![]);
        apply_filter(&mut paint, &mut editor, &format!("#{origin}"));
        click(
            &mut paint,
            &mut editor,
            &format!("← #{dispatch} 出力 B"),
            egui::PointerButton::Secondary,
        );
        click(&mut paint, &mut editor, "この配線を移動", left);
        assert!(arm_is_b(&editor));
        apply_filter(&mut paint, &mut editor, "入口");
        let stale_label = format!("#{stale} 入力 A");
        let wanted_label = format!("#{wanted} 入力 A");
        let baseline = paint(&mut editor, vec![]);
        assert!(visible(&baseline, &stale_label).is_some());
        assert!(visible(&baseline, &wanted_label).is_none());
        let lease = editor.session.lease();

        let _ = paint(&mut editor, vec![key(egui::Key::A, true, command)]);
        let _ = paint(&mut editor, vec![key(egui::Key::A, false, command)]);
        let _ = paint(&mut editor, vec![egui::Event::Ime(egui::ImeEvent::Enabled)]);
        let composing = paint(
            &mut editor,
            vec![egui::Event::Ime(egui::ImeEvent::Preedit("出口".into()))],
        );
        assert!(ctx.memory(|m| m.has_focus(filter_id)));
        assert!(editor.node_filter.composing);
        assert_eq!(editor.node_filter.draft, "出口");
        assert_eq!(editor.node_filter.applied, "入口");
        assert!(visible(&composing, &wanted_label).is_none());
        let at = visible(&composing, &stale_label)
            .expect("old destination still painted during preedit");

        let _ = paint(&mut editor, vec![egui::Event::PointerMoved(at)]);
        assert!(
            editor.node_filter.composing,
            "preedit must still be active when the pointer goes down"
        );
        assert!(arm_is_b(&editor));
        let _ = paint(&mut editor, vec![pointer(at, left, true)]);
        assert!(ctx.input(|input| input.pointer.primary_down()));
        assert!(editor.session.lease_is_current(&lease));
        assert_eq!(editor.session.encoded(), before);
        assert!(arm_is_b(&editor) && !editor.session.can_undo());
        let _ = paint(
            &mut editor,
            vec![
                egui::Event::Ime(egui::ImeEvent::Disabled),
                pointer(at, left, false),
            ],
        );
        assert!(!ctx.input(|input| input.pointer.primary_down()));
        assert!(
            !editor.node_filter.composing,
            "the release ends the preedit interaction"
        );
        assert_eq!(editor.node_filter.applied, "入口");
        if editor.session.encoded() != before {
            assert_eq!(
                editor.session.document().wires,
                moved_to(stale),
                "a different route changed on preedit release"
            );
            assert!(!editor.session.lease_is_current(&lease) && editor.session.can_undo());
            panic!(
                "a press begun during Japanese preedit moved Dispatch B to the stale destination"
            );
        }
        assert!(arm_is_b(&editor));
        assert!(editor.session.lease_is_current(&lease) && !editor.session.can_undo());

        let _ = paint(&mut editor, vec![key(egui::Key::F, true, command)]);
        let _ = paint(&mut editor, vec![key(egui::Key::F, false, command)]);
        assert!(ctx.memory(|m| m.has_focus(filter_id)));
        let _ = paint(&mut editor, vec![key(egui::Key::A, true, command)]);
        let _ = paint(&mut editor, vec![key(egui::Key::A, false, command)]);
        let _ = paint(&mut editor, vec![egui::Event::Ime(egui::ImeEvent::Enabled)]);
        let _ = paint(
            &mut editor,
            vec![egui::Event::Ime(egui::ImeEvent::Preedit("出口".into()))],
        );
        let committed = paint(
            &mut editor,
            vec![egui::Event::Ime(egui::ImeEvent::Commit("出口".into()))],
        );
        assert_eq!(editor.node_filter.applied, "出口");
        assert!(
            visible(&committed, &stale_label).is_none()
                && visible(&committed, &wanted_label).is_some()
        );
        assert_eq!(editor.session.encoded(), before);
        assert!(arm_is_b(&editor));
        click(&mut paint, &mut editor, &wanted_label, left);
        assert_eq!(editor.session.document().wires, moved_to(wanted));
        assert!(editor.pending.is_none());
        assert!(editor.session.undo().unwrap());
        assert_eq!(editor.session.encoded(), before);
        assert!(!editor.session.can_undo());
    }

    #[test]
    fn japanese_filter_preedit_never_retargets_a_pending_wire_before_commit() {
        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let inlet = g.add(NodeKind::Add, [300., 50.]).unwrap();
        let outlet = g.add(NodeKind::Add, [700., 50.]).unwrap();
        g.node_mut(inlet).unwrap().name = "入口側".into();
        g.node_mut(outlet).unwrap().name = "出口側".into();
        let original = PortProject::from_legacy(Project::new("日本語入力", g)).unwrap();
        let before = original.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.json"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let inlet_a = format!("#{inlet} 入力 A");
        let outlet_a = format!("#{outlet} 入力 A");
        click(&mut editor, &mut paint, &format!("#{point} 出力 X"));
        click(&mut editor, &mut paint, "ノード名または #番号");
        let initial = paint(&mut editor, vec![egui::Event::Text("入口".into())]);
        assert!(visible(&initial, &inlet_a).is_some() && visible(&initial, &outlet_a).is_none());
        let start_preedit =
            |e: &mut Editor,
             paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput| {
                let _ = paint(e, vec![key(egui::Key::A, true, egui::Modifiers::COMMAND)]);
                let _ = paint(e, vec![key(egui::Key::A, false, egui::Modifiers::COMMAND)]);
                let _ = paint(e, vec![egui::Event::Ime(egui::ImeEvent::Enabled)]);
                paint(
                    e,
                    vec![egui::Event::Ime(egui::ImeEvent::Preedit("出口".into()))],
                )
            };
        let composing = start_preedit(&mut editor, &mut paint);
        assert!(
            visible(&composing, "出口").is_some(),
            "widget did not receive IME preedit"
        );
        assert!(
            visible(&composing, &inlet_a).is_some() && visible(&composing, &outlet_a).is_none(),
            "uncommitted Japanese IME candidate moved the actionable target"
        );
        let candidate_down = paint(
            &mut editor,
            vec![key(egui::Key::ArrowDown, true, egui::Modifiers::NONE)],
        );
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter"))));
        assert!(visible(&candidate_down, &inlet_a).is_some());
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::ArrowDown, false, egui::Modifiers::NONE)],
        );
        let cancelled = paint(
            &mut editor,
            vec![
                egui::Event::Ime(egui::ImeEvent::Preedit(String::new())),
                key(egui::Key::Escape, true, egui::Modifiers::NONE),
            ],
        );
        assert!(
            visible(&cancelled, &inlet_a).is_some() && visible(&cancelled, &outlet_a).is_none()
        );
        let _ = paint(
            &mut editor,
            vec![
                egui::Event::Ime(egui::ImeEvent::Disabled),
                key(egui::Key::Escape, false, egui::Modifiers::NONE),
            ],
        );
        assert_eq!(editor.pending.as_ref().map(|s| s.0), Some(x));
        assert_eq!(editor.session.encoded(), before);
        assert!(!editor.session.can_undo());

        click(&mut editor, &mut paint, "入口");
        let _ = start_preedit(&mut editor, &mut paint);
        let _ = paint(
            &mut editor,
            vec![egui::Event::Ime(egui::ImeEvent::Disabled)],
        );
        let no_ime = paint(&mut editor, vec![]);
        assert!(visible(&no_ime, &inlet_a).is_some() && visible(&no_ime, &outlet_a).is_none());
        assert!(visible(&no_ime, "入口").is_some());
        assert_eq!(editor.pending.as_ref().map(|s| s.0), Some(x));
        assert_eq!(editor.session.encoded(), before);

        click(&mut editor, &mut paint, "入口");
        let _ = start_preedit(&mut editor, &mut paint);
        let committed = paint(
            &mut editor,
            vec![
                egui::Event::Ime(egui::ImeEvent::Commit("出口".into())),
                key(egui::Key::Enter, true, egui::Modifiers::NONE),
            ],
        );
        assert!(
            visible(&committed, &inlet_a).is_none() && visible(&committed, &outlet_a).is_some()
        );
        assert_eq!(editor.session.encoded(), before);
        assert_eq!(editor.pending.as_ref().map(|s| s.0), Some(x));
        let _ = paint(
            &mut editor,
            vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)],
        );
        click(&mut editor, &mut paint, &outlet_a);
        let mut expected = original;
        expected.connect(x, outlet, "a").unwrap();
        assert_eq!(editor.session.encoded(), expected.encode().unwrap());
    }
    #[test]
    fn search_result_navigation_uses_down_then_enter_and_only_rewires_first_match() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let first = graph.add(NodeKind::Add, [380., 0.]).unwrap();
        let second = graph.add(NodeKind::Add, [360., 100.]).unwrap();
        graph.node_mut(point).unwrap().name = "寸法".into();
        graph.node_mut(first).unwrap().name = "出口A".into();
        graph.node_mut(second).unwrap().name = "出口B".into();
        let mut original = PortProject::from_legacy(Project::new("キーボード配線", graph)).unwrap();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let y = PortRef {
            node: point,
            port: Y_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        original.connect(y, first, "a").unwrap();
        original.connect(z, second, "a").unwrap();
        let before = original.encode().unwrap();
        let mut editor = Editor {
            source: PathBuf::from("unchanged.json"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = visible(&paint(e, vec![]), label).unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let down = |pressed| key(egui::Key::ArrowDown, pressed, egui::Modifiers::NONE);
        let enter = |pressed| key(egui::Key::Enter, pressed, egui::Modifiers::NONE);
        let filter = egui::Id::new("typed-port-node-filter");
        click(&mut editor, &mut paint, "ノード名または #番号");
        let _ = paint(&mut editor, vec![egui::Event::Text("寸法".into())]);
        assert!(ctx.memory(|m| m.has_focus(filter)));
        let _ = paint(&mut editor, vec![down(true)]);
        assert!(
            ctx.memory(|m| m.focused()).is_some_and(|id| id != filter),
            "Down did not move from the query into the matching Point outputs"
        );
        assert!(editor.pending.is_none());
        let _ = paint(&mut editor, vec![down(false), enter(true)]);
        let _ = paint(&mut editor, vec![enter(false)]);
        assert_eq!(editor.pending.as_ref().map(|s| s.0), Some(x));
        assert_eq!(editor.session.encoded(), before);

        let lease = editor.session.lease();
        let find = |pressed| key(egui::Key::F, pressed, egui::Modifiers::COMMAND);
        let _ = paint(&mut editor, vec![find(true)]);
        let _ = paint(&mut editor, vec![find(false)]);
        assert!(
            ctx.memory(|m| m.has_focus(filter)),
            "Ctrl+F must refocus the search from a candidate"
        );
        assert_eq!(editor.pending.as_ref().map(|s| s.0), Some(x));
        assert!(editor.session.lease_is_current(&lease));
        assert_eq!(editor.session.encoded(), before);
        let _ = paint(
            &mut editor,
            vec![
                key(egui::Key::A, true, egui::Modifiers::COMMAND),
                egui::Event::Text("出口".into()),
            ],
        );
        assert!(ctx.memory(|m| m.has_focus(filter)));
        let pending = paint(&mut editor, vec![down(true), enter(true)]);
        assert!(visible(&pending, &format!("#{first} Aを差し替え")).is_some());
        assert!(visible(&pending, &format!("#{second} Aを差し替え")).is_some());
        assert_eq!(
            editor.session.encoded(),
            before,
            "focus-only navigation performed a wire edit"
        );
        assert_eq!(editor.pending.as_ref().map(|s| s.0), Some(x));
        let _ = paint(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            editor.session.encoded(),
            before,
            "held Enter must not select a newly focused input"
        );
        let _ = paint(&mut editor, vec![down(false), enter(false)]);
        let _ = paint(&mut editor, vec![enter(true)]);
        let _ = paint(&mut editor, vec![enter(false)]);
        let mut expected = original;
        expected
            .replace_input_wire(Some(y), Some(x), first, "a")
            .unwrap();
        assert_eq!(editor.session.encoded(), expected.encode().unwrap());
        assert!(editor.pending.is_none());
        click(&mut editor, &mut paint, "元に戻す");
        assert_eq!(editor.session.encoded(), before);
    }
    #[test]
    fn compact_keyboard_can_reach_late_source_by_committed_fullwidth_id() {
        let mut graph = Graph::default();
        let mut late = 0;
        for i in 0..261 {
            late = graph.add(NodeKind::Point, [100., i as f32 * 110.]).unwrap();
        }
        assert_eq!(late, 260);
        let before = PortProject::from_legacy(Project::new(" compact search ", graph))
            .unwrap()
            .encode()
            .unwrap();
        let mut e = Editor {
            source: PathBuf::from("unchanged.json"),
            session: PortSession::open_tagged(&before).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 440.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let item = format!("#{late} 出力 X");
        assert!(visible(&paint(&mut e, vec![]), &item).is_none());
        let _ = paint(&mut e, vec![key(egui::Key::Tab, true)]);
        let _ = paint(&mut e, vec![key(egui::Key::Tab, false)]);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter"))));
        let _ = paint(&mut e, vec![egui::Event::Ime(egui::ImeEvent::Enabled)]);
        let hidden = paint(
            &mut e,
            vec![egui::Event::Ime(egui::ImeEvent::Preedit("＃２６０".into()))],
        );
        assert!(visible(&hidden, "＃２６０").is_some());
        assert!(
            visible(&hidden, &item).is_none(),
            "preedit moved the search result"
        );
        let committed = paint(
            &mut e,
            vec![egui::Event::Ime(egui::ImeEvent::Commit("＃２６０".into()))],
        );
        assert!(
            visible(&committed, &item).is_some(),
            "committed full-width node ID did not find #260"
        );
        assert!(visible(&committed, "#26 出力 X").is_none());
        assert!(e.pending.is_none());
        let _ = paint(&mut e, vec![key(egui::Key::ArrowDown, true)]);
        let _ = paint(&mut e, vec![key(egui::Key::ArrowDown, false)]);
        let committed = paint(&mut e, vec![key(egui::Key::Enter, true)]);
        let _ = paint(&mut e, vec![key(egui::Key::Enter, false)]);
        assert_eq!(
            e.pending.as_ref().map(|s| s.0),
            Some(PortRef {
                node: late,
                port: X_PORT
            })
        );
        let next = paint(&mut e, vec![]);
        assert!(visible(&committed, &item).is_some() && visible(&next, &item).is_some());
        assert!(visible(&next, &format!("選択中: #{late} 出力 X")).is_some());
        assert_eq!(e.session.encoded(), before);
        assert!(!e.session.can_undo());
    }
    #[test]
    fn explicit_node_id_parser_does_not_accept_partial_or_overflowing_values() {
        assert_eq!(exact_node_number("　２6０　"), Some(260));
        assert_eq!(
            exact_node_number(&NodeId::MAX.to_string()),
            Some(NodeId::MAX)
        );
        assert_eq!(exact_node_number(&format!("{}１", NodeId::MAX)), None);
        for invalid in ["", "　", "２ ６０", "２６abc", "+１", "−１", "⑫"] {
            assert_eq!(exact_node_number(invalid), None);
        }
    }
    #[test]
    fn copy_buttons_reject_nonportable_windows_names_before_any_output() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-portable-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let original = dir.0.join("元.json");
        let bytes = PortProject::from_legacy(Project::new("持ち運び", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        fs::write(&original, &bytes).unwrap();
        let mut editor = Editor::open(original.clone()).unwrap();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |e: &mut Editor, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 560.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(e, c, &mut frame),
            )
        };
        let click = |e: &mut Editor,
                     paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                     label: &str| {
            let at = paint(e, vec![])
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
                .unwrap_or_else(|| panic!("missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = paint(e, vec![egui::Event::PointerMoved(at), event(true)]);
            let _ = paint(e, vec![event(false)]);
        };
        for button in ["試験形式のコピーを保存", "通常形式のコピーを保存"] {
            for invalid in ["CoM¹.archive.morph", "試作?.morph"] {
                editor.filename = invalid.into();
                click(&mut editor, &mut paint, button);
                assert!(
                    fs::read_dir(&dir.0).unwrap().count() == 1 && editor.last_copy.is_none(),
                    "nonportable filename published by {button}: {:?}",
                    editor.last_copy
                );
                assert!(editor.notice.contains("Windows") && editor.notice.contains("別の名前"));
            }
        }
        editor.filename = "試作―ｃｏｍ１.morph".into();
        click(&mut editor, &mut paint, "試験形式のコピーを保存");
        let tagged = dir.0.join("試作―ｃｏｍ１.morph");
        assert!(PortProject::load_tagged(&tagged).is_ok());
        editor.filename = "図面・COM10.v2.morph".into();
        click(&mut editor, &mut paint, "通常形式のコピーを保存");
        assert!(nodes::persistence::load(&dir.0.join("図面・COM10.v2.morph")).is_ok());
        assert_eq!(fs::read(&original).unwrap(), bytes);
        assert_eq!(editor.session.encoded(), bytes);
        assert!(!editor.session.can_undo());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
    }
    #[test]
    fn copy_buttons_accept_255_utf8_bytes_and_refuse_256_before_publication() {
        let dir = std::env::temp_dir().join(format!(
            "nodes-portable-leaf-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Guard(dir);
        let source = dir.0.join("原本.json");
        let original = PortProject::from_legacy(Project::new("名前の上限", Graph::default()))
            .unwrap()
            .encode()
            .unwrap();
        fs::write(&source, &original).unwrap();

        for (index, (glyph, button)) in [
            ("あ", "試験形式のコピーを保存"),
            ("い", "通常形式のコピーを保存"),
        ]
        .into_iter()
        .enumerate()
        {
            let short = format!("{}.morph", glyph.repeat(83));
            let long = format!("{}x.morph", glyph.repeat(83));
            assert_eq!((short.len(), long.len()), (255, 256));
            assert!(long.chars().count() < 180);
            let mut editor = Editor::open(source.clone()).unwrap();
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut paint = |e: &mut Editor, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(320., 500.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |c| eframe::App::update(e, c, &mut frame),
                )
            };
            let center = |out: &egui::FullOutput, label: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            let event = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let click =
                |e: &mut Editor,
                 paint: &mut dyn FnMut(&mut Editor, Vec<egui::Event>) -> egui::FullOutput,
                 pos| {
                    let _ = paint(e, vec![egui::Event::PointerMoved(pos), event(pos, true)]);
                    let _ = paint(e, vec![event(pos, false)]);
                };
            let field = center(&paint(&mut editor, vec![]), "作品-配線.morph");
            click(&mut editor, &mut paint, field);
            let layout = paint(&mut editor, vec![egui::Event::Text(long.clone())]);
            assert_eq!(
                editor.filename, long,
                "widget silently truncated the filename"
            );
            click(&mut editor, &mut paint, center(&layout, button));
            assert!(editor.last_copy.is_none());
            assert!(
                editor.notice.contains("255バイト") && editor.notice.contains("256バイト"),
                "expected a targeted length message, got {}",
                editor.notice
            );
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), index + 1);
            assert_eq!(editor.filename, long, "input was silently shortened");

            click(&mut editor, &mut paint, field);
            let layout = paint(
                &mut editor,
                vec![
                    egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                    egui::Event::Text(short.clone()),
                ],
            );
            assert_eq!(editor.filename, short);
            click(&mut editor, &mut paint, center(&layout, button));
            let saved = dir.0.join(&short);
            assert_eq!(editor.last_copy.as_deref(), Some(saved.as_path()));
            if index == 0 {
                assert!(PortProject::load_tagged(&saved).is_ok());
            } else {
                assert!(nodes::persistence::load(&saved).is_ok());
            }
            assert_eq!(editor.session.encoded(), original);
            assert!(!editor.session.can_undo());
        }
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
    }

    fn copy_check_closed(
        editor: &mut Editor,
        mut frame: impl FnMut(&mut Editor) -> egui::FullOutput,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let out = frame(editor);
            if out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|v| {
                    v.commands
                        .iter()
                        .any(|c| matches!(c, egui::ViewportCommand::Close))
                })
            {
                assert!(editor.close.closing);
                // The kittest does not destroy this viewport. Clear only its
                // simulated final close so the next independent event can run.
                editor.close.closing = false;
                return true;
            }
            if editor.close.confirming {
                return false;
            }
            assert!(
                Instant::now() < deadline,
                "copy close verification never returned"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn clean_close_requires_the_saved_tagged_wire_copy_to_remain_present() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = Scratch(std::env::temp_dir().join(format!(
            "nodes-typed-copy-replaced-{}-{tick}",
            std::process::id()
        )));
        fs::create_dir(&dir.0).unwrap();
        let source = dir.0.join("原本.morph");
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let add = graph.add(NodeKind::Add, [200., 0.]).unwrap();
        let link = PortRef {
            node: point,
            port: Z_PORT,
        };
        let mut opened = PortProject::from_legacy(Project::new("配線の作品", graph)).unwrap();
        opened.connect(link, add, "a").unwrap();
        let original = opened.encode().unwrap();
        fs::write(&source, &original).unwrap();

        for case in [
            "replaced",
            "deleted",
            "late-worker",
            "cancelled-ready",
            "mouse-back-ready",
        ] {
            let mut editor = Editor::open(source.clone()).unwrap();
            let replacement_wire = PortRef {
                node: point,
                port: X_PORT,
            };
            let lease = editor.session.lease();
            assert!(
                editor
                    .session
                    .replace_input_wire(&lease, Some(link), Some(replacement_wire), add, "a")
                    .unwrap()
            );
            let edited = editor.session.encoded().to_vec();
            assert_ne!(original, edited);
            assert_eq!(
                original.len(),
                edited.len(),
                "replacement must not be caught by length alone"
            );
            let filename = match case {
                "replaced" => "置換対象.morph",
                "deleted" => "削除対象.morph",
                "late-worker" => "締切の対象.morph",
                "mouse-back-ready" => "戻るの対象.morph",
                _ => "中止の対象.morph",
            };
            let destination = dir.0.join(filename);
            editor.filename = filename.into();
            editor.save_copy(CopyFormat::Typed);
            assert_eq!(fs::read(&destination).unwrap(), edited);
            let reread = PortProject::load_tagged(&destination).unwrap();
            assert_eq!(reread.wires.len(), 1);
            assert_eq!(reread.wires[0].from, replacement_wire);

            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut run = |e: &mut Editor, events: Vec<egui::Event>, close: bool| {
                let mut input = egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 630.),
                    )),
                    ..Default::default()
                };
                if close {
                    input
                        .viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .events
                        .push(egui::ViewportEvent::Close);
                }
                ctx.run(input, |c| eframe::App::update(e, c, &mut frame))
            };
            let cancelled = |out: egui::FullOutput| {
                out.viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .is_some_and(|v| {
                        v.commands
                            .iter()
                            .any(|c| matches!(c, egui::ViewportCommand::CancelClose))
                    })
            };

            if case == "replaced" {
                editor.filename = "通常のコピー.morph".into();
                editor.save_copy(CopyFormat::Normal);
                assert!(dir.0.join("通常のコピー.morph").is_file());
            }
            assert!(cancelled(run(&mut editor, vec![], true)));
            assert!(
                copy_check_closed(&mut editor, |e| run(e, vec![], false)),
                "unchanged saved tagged copy permits closing even after a normal copy"
            );
            if matches!(case, "cancelled-ready" | "mouse-back-ready") {
                let (sender, ready) = mpsc::channel();
                editor.close.verifying = Some(CopyCloseCheck {
                    ready,
                    deadline: Instant::now() + Duration::from_secs(30),
                });
                let _ = run(&mut editor, vec![], false);
                let painted = run(&mut editor, vec![], false);
                let forbid_close = |out: &egui::FullOutput| {
                    assert!(
                        out.viewport_output
                            .get(&egui::ViewportId::ROOT)
                            .is_none_or(|v| v
                                .commands
                                .iter()
                                .all(|cmd| !matches!(cmd, egui::ViewportCommand::Close))),
                        "escape or Back must beat a queued saved-copy verification success"
                    );
                };
                if case == "mouse-back-ready" {
                    let pos = painted
                        .shapes
                        .iter()
                        .find_map(|shape| find(&shape.shape, "確認を中止して編集に戻る"))
                        .expect("painted Back button");
                    let pointer = |pressed| egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    };
                    let _ = run(&mut editor, vec![egui::Event::PointerMoved(pos)], false);
                    forbid_close(&run(&mut editor, vec![pointer(true)], false));
                    sender.send(true).unwrap();
                    forbid_close(&run(&mut editor, vec![], false));
                    assert!(
                        editor.close.verifying.is_some(),
                        "hold Back owns the pending click"
                    );
                    forbid_close(&run(&mut editor, vec![pointer(false)], false));
                } else {
                    sender.send(true).unwrap();
                    let press = egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: Some(egui::Key::Escape),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    };
                    forbid_close(&run(&mut editor, vec![press], false));
                }
                assert!(!editor.close.closing && !editor.close.confirming);
                assert!(editor.close.verifying.is_none() && editor.close.tagged_copy.is_some());
                assert_eq!(editor.session.encoded(), edited.as_slice());
                assert_eq!(fs::read(&source).unwrap(), original);
                assert_eq!(fs::read(&destination).unwrap(), edited);
                assert!(cancelled(run(&mut editor, vec![], true)));
                assert!(
                    copy_check_closed(&mut editor, |e| run(e, vec![], false)),
                    "an explicit second close can still verify the untouched copy"
                );
                continue;
            }
            match case {
                "deleted" => {
                    fs::remove_file(&destination).unwrap();
                    assert!(cancelled(run(&mut editor, vec![], true)));
                }
                "replaced" => {
                    // A different valid tagged file of the same byte length.
                    fs::write(&destination, &original).unwrap();
                    let read = PortProject::load_tagged(&destination).unwrap();
                    assert_eq!(read.wires.len(), 1);
                    assert_eq!(read.wires[0].from, link);
                    assert!(cancelled(run(&mut editor, vec![], true)));
                }
                _ => {
                    // Already finished, but too late to authorize closing.
                    // Drive the real frame with a ready channel, not a sleep
                    // or an indefinitely blocked filesystem operation.
                    let (sender, ready) = mpsc::channel();
                    editor.close.verifying = Some(CopyCloseCheck {
                        ready,
                        deadline: Instant::now() - Duration::from_millis(10),
                    });
                    sender.send(true).unwrap();
                }
            }
            assert!(
                !copy_check_closed(&mut editor, |e| run(e, vec![], false)),
                "unverified tagged copy must not allow clean close ({case})"
            );
            assert!(editor.close.confirming && editor.close.copy_not_verified);
            assert_eq!(editor.session.encoded(), edited.as_slice());
            assert_eq!(fs::read(&source).unwrap(), original);
            match case {
                "deleted" => assert!(!destination.exists()),
                "replaced" => assert_eq!(fs::read(&destination).unwrap(), original),
                _ => assert_eq!(fs::read(&destination).unwrap(), edited),
            }
        }
    }

    #[test]
    fn close_keeps_unsaved_wires_until_a_copy_succeeds_or_edit_is_undone() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tick = format!(
            "{tick}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = Scratch(
            std::env::temp_dir().join(format!("nodes-typed-close-{}-{tick}", std::process::id())),
        );
        fs::create_dir(&dir.0).unwrap();
        let origin = dir.0.join("original.morph");
        let collision = dir.0.join("existing.morph");
        let good = dir.0.join("new.morph");
        let mut graph = Graph::default();
        let sn = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let add = graph.add(NodeKind::Add, [200., 0.]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("ワイヤー", graph)).unwrap();
        let wire = PortRef {
            node: sn,
            port: Z_PORT,
        };
        doc.connect(wire, add, "a").unwrap();
        let original = doc.encode().unwrap();
        fs::write(&origin, &original).unwrap();
        fs::write(&collision, b"not ours").unwrap();
        let mut e = Editor::open(origin.clone()).unwrap();

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |e: &mut Editor, events: Vec<egui::Event>, close: bool| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760., 630.),
                )),
                events,
                ..Default::default()
            };
            if close {
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .events
                    .push(egui::ViewportEvent::Close);
            }
            ctx.run(input, |c| eframe::App::update(e, c, &mut frame))
        };
        let has_cancel = |o: &egui::FullOutput| {
            o.viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|v| {
                    v.commands
                        .iter()
                        .any(|c| matches!(c, egui::ViewportCommand::CancelClose))
                })
        };
        // The cancellation is observed as an egui viewport command.
        assert!(!has_cancel(&run(&mut e, vec![], true)));
        e.disconnect(add, "a", "A", wire);
        assert!(e.session.document().wires.is_empty());
        assert!(has_cancel(&run(&mut e, vec![], true)));
        assert!(e.close.confirming);
        // Use Escape exactly as the native dialog supports; no file is touched.
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let release = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = run(&mut e, vec![esc.clone()], false);
        assert!(!e.close.confirming);
        let _ = run(&mut e, vec![release.clone()], false);
        e.history(true);
        assert_eq!(e.session.encoded(), original);
        assert!(!has_cancel(&run(&mut e, vec![], true)));
        e.history(false);
        e.filename = "existing.morph".into();
        e.save_copy(CopyFormat::Normal);
        assert!(e.last_copy.is_none());
        assert_eq!(fs::read(collision).unwrap(), b"not ours");
        assert!(has_cancel(&run(&mut e, vec![esc.clone()], true)));
        assert!(e.close.confirming); // Escape in the same input batch cannot dismiss it.
        let _ = run(&mut e, vec![esc.clone()], false);
        assert!(e.close.confirming, "held Escape must not dismiss");
        let _ = run(&mut e, vec![release.clone()], false);
        let _ = run(&mut e, vec![esc.clone()], false);
        assert!(!e.close.confirming);
        let _ = run(&mut e, vec![release], false);
        e.filename = "normal.morph".into();
        e.save_copy(CopyFormat::Normal);
        assert!(dir.0.join("normal.morph").exists());
        assert!(has_cancel(&run(&mut e, vec![], true)));
        let _ = run(&mut e, vec![esc], false);
        assert!(!e.close.confirming);
        e.filename = "new.morph".into();
        e.save_copy(CopyFormat::Typed);
        assert_eq!(e.last_copy.as_ref(), Some(&good));
        assert!(PortProject::load_tagged(&good).unwrap().wires.is_empty());
        assert_eq!(fs::read(&origin).unwrap(), original);
        assert!(has_cancel(&run(&mut e, vec![], true)));
        assert!(copy_check_closed(&mut e, |e| run(e, vec![], false)));
        e.history(true);
        assert_eq!(e.session.encoded(), original);
        assert!(!has_cancel(&run(&mut e, vec![], true)));
        e.history(false);
        assert!(has_cancel(&run(&mut e, vec![], true)));
        assert!(copy_check_closed(&mut e, |e| run(e, vec![], false)));

        let x = PortRef {
            node: sn,
            port: X_PORT,
        };
        let lease = e.session.lease();
        assert!(
            e.session
                .replace_input_wire(&lease, None, Some(x), add, "a")
                .unwrap()
        );
        assert_eq!(e.input_source(add, "a"), Some(x));
        assert!(has_cancel(&run(&mut e, vec![], true)));
        let quiet = run(&mut e, vec![], false);
        let discard = quiet
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, "保存せず閉じる"))
            .expect("discard appears only on the confirmation panel");
        let keep = quiet
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, "編集に戻る"))
            .expect("safe action appears on the confirmation panel");
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut focused_keep = false;
        for _ in 0..8 {
            let _ = run(&mut e, vec![key(egui::Key::Tab, true)], false);
            let _ = run(&mut e, vec![key(egui::Key::Tab, false)], false);
            let focus = ctx.memory(|memory| memory.focused());
            if focus
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|r| r.enabled() && r.rect.contains(keep) && !r.rect.contains(discard))
            {
                focused_keep = true;
                break;
            }
        }
        assert!(
            focused_keep,
            "Tab did not place real focus on the safe action"
        );
        let keep_id = ctx.memory(|memory| memory.focused()).unwrap();
        let _ = run(
            &mut e,
            vec![egui::Event::Ime(egui::ImeEvent::Enabled)],
            false,
        );
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(keep_id));
        let _ = run(
            &mut e,
            vec![egui::Event::Ime(egui::ImeEvent::Disabled)],
            false,
        );
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(keep_id));
        assert!(e.close.confirming);
        let before_chord = e.session.encoded().to_vec();
        let chord = run(
            &mut e,
            vec![key(egui::Key::Tab, true), key(egui::Key::Enter, true)],
            false,
        );
        let chord_closed = chord
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|v| {
                v.commands
                    .iter()
                    .any(|cmd| matches!(cmd, egui::ViewportCommand::Close))
            });
        assert!(!chord_closed);
        assert!(e.close.confirming && !e.close.closing);
        let _ = run(
            &mut e,
            vec![key(egui::Key::Tab, false), key(egui::Key::Enter, false)],
            false,
        );
        assert!(e.close.confirming && !e.close.closing);
        assert_eq!(e.session.encoded(), before_chord);
        assert_eq!(fs::read(&origin).unwrap(), original);
        let click = |pressed| egui::Event::PointerButton {
            pos: discard,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = run(
            &mut e,
            vec![egui::Event::PointerMoved(discard), click(true)],
            false,
        );
        let output = run(&mut e, vec![click(false)], false);
        let count = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(0, |v| {
                v.commands
                    .iter()
                    .filter(|cmd| matches!(cmd, egui::ViewportCommand::Close))
                    .count()
            });
        assert_eq!(count, 1);
        assert!(!has_cancel(&run(&mut e, vec![], true)));
        assert_eq!(fs::read(origin).unwrap(), original);
        assert!(PortProject::load_tagged(&good).unwrap().wires.is_empty());
    }

    #[test]
    fn viewport_close_preempts_real_disconnect_release_when_clean_or_dirty() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let now = format!(
            "{now}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = Scratch(std::env::temp_dir().join(format!(
            "nodes-typed-close-release-{}-{now}",
            std::process::id()
        )));
        fs::create_dir(&dir.0).unwrap();
        let path = dir.0.join("original.morph");

        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let other = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("close release", graph)).unwrap();
        let x = PortRef {
            node: source,
            port: X_PORT,
        };
        let z = PortRef {
            node: source,
            port: Z_PORT,
        };
        doc.connect(x, other, "a").unwrap();
        doc.connect(z, target, "a").unwrap();
        let original = doc.encode().unwrap();
        fs::write(&path, &original).unwrap();

        // Ordinary click, clean close + click, dirty close + click.
        for (close, was_dirty) in [(false, false), (true, false), (true, true)] {
            let mut e = Editor::open(path.clone()).unwrap();
            if was_dirty {
                e.disconnect(other, "a", "A", x);
            }
            assert_eq!(e.input_source(target, "a"), Some(z));
            assert_eq!(e.session.can_undo(), was_dirty);
            let before = e.session.encoded().to_vec();

            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut draw = |e: &mut Editor, events: Vec<egui::Event>, close: bool| {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 630.),
                    )),
                    events,
                    ..Default::default()
                };
                if close {
                    input
                        .viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .events
                        .push(egui::ViewportEvent::Close);
                }
                ctx.run(input, |c| eframe::App::update(e, c, &mut frame))
            };
            let click_label = format!("#{target} 入力 A の配線を外す");
            let at = draw(&mut e, vec![], false)
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, &click_label))
                .expect("disconnect button is actually painted");
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = draw(
                &mut e,
                vec![egui::Event::PointerMoved(at), button(true)],
                false,
            );
            assert_eq!(e.session.encoded(), before);

            let out = draw(&mut e, vec![button(false)], close);
            let cancels = out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map_or(0, |v| {
                    v.commands
                        .iter()
                        .filter(|c| matches!(c, egui::ViewportCommand::CancelClose))
                        .count()
                });
            assert_eq!(cancels, if close && was_dirty { 1 } else { 0 });

            if close {
                assert_eq!(e.session.encoded(), before);
                assert_eq!(e.session.can_undo(), was_dirty);
                assert_eq!(e.input_source(target, "a"), Some(z));
                assert_eq!(e.input_source(other, "a"), (!was_dirty).then_some(x));
            } else {
                assert_ne!(e.session.encoded(), before);
                assert!(e.session.can_undo());
                assert_eq!(e.input_source(target, "a"), None);
                assert_eq!(e.input_source(other, "a"), Some(x));
            }
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }
}
