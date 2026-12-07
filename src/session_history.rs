//! Session-only history presentation over the existing document undo engine.
//! Metadata never owns a Project; named alternatives have a separate byte cap.
use eframe::egui;
use nodes::{
    model::{Node, NodeId},
    persistence::{HISTORY_LIMIT, History, Project, same_history_document, same_parameter_bits},
};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Write},
    time::{SystemTime, UNIX_EPOCH},
};

const CHECKPOINT_LIMIT: usize = 8;
const CHECKPOINT_BYTES: usize = 8 * 1024 * 1024;
const ARCHIVE_BYTES: usize = 16 * 1024 * 1024;
const CHANGE_PREVIEW_LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Summary {
    added: usize,
    removed: usize,
    moved: usize,
    parameters: usize,
    wires: usize,
    other_nodes: usize,
    structure: bool,
}

fn parameter_bits_equal(a: &Node, b: &Node) -> bool {
    a.params.len() == b.params.len()
        && a.params
            .iter()
            .zip(&b.params)
            .all(|((ak, av), (bk, bv))| ak == bk && av.to_bits() == bv.to_bits())
}

impl Summary {
    fn between(before: &Project, after: &Project) -> Self {
        let a = &before.graph;
        let b = &after.graph;
        let mut old: BTreeMap<NodeId, &Node> = a.nodes.iter().map(|n| (n.id, n)).collect();
        let mut summary = Self::default();
        for node in &b.nodes {
            if let Some(previous) = old.remove(&node.id) {
                summary.moved += usize::from(
                    previous.position.map(f32::to_bits) != node.position.map(f32::to_bits),
                );
                summary.parameters += usize::from(!parameter_bits_equal(previous, node));
                summary.wires += usize::from(previous.inputs != node.inputs);
                summary.other_nodes += usize::from(
                    previous.kind != node.kind
                        || previous.name != node.name
                        || previous.preview != node.preview
                        || previous.off != node.off
                        || previous.cluster != node.cluster
                        || previous.script != node.script
                        || previous.baked != node.baked,
                );
            } else {
                summary.added += 1;
            }
        }
        summary.removed = old.len();
        summary.structure = before.name != after.name
            || before.controls != after.controls
            || before.schema_version != after.schema_version
            || a.groups != b.groups
            || a.notes != b.notes
            || a.clusters != b.clusters
            || (a.nodes.len() == b.nodes.len()
                && a.nodes.iter().zip(&b.nodes).any(|(x, y)| x.id != y.id))
            || (summary.added == 0 && summary.removed == 0 && a.next_id != b.next_id);
        // Nested signed-zero changes can occur alongside top-level edits.
        if !summary.structure
            && a.clusters
                .iter()
                .zip(&b.clusters)
                .any(|(a, b)| !same_parameter_bits(&a.graph, &b.graph))
        {
            summary.structure = true;
        }
        // Preserve a visible edit label even for bit-exact changes in
        // baked payloads or annotations that structural equality hides.
        if summary == Self::default() && !same_history_document(before, after) {
            summary.structure = true;
        }
        summary
    }

    fn name(self) -> &'static str {
        let categories = [
            (self.added != 0, "ノード追加"),
            (self.removed != 0, "ノード削除"),
            (self.moved != 0, "ノード移動"),
            (self.parameters != 0, "数値変更"),
            (self.wires != 0, "配線変更"),
            (self.other_nodes != 0, "ノード設定・形状変更"),
            (self.structure, "作品構成変更"),
        ];
        let mut nonempty = categories.into_iter().filter(|(present, _)| *present);
        match (nonempty.next(), nonempty.next()) {
            (Some((_, name)), None) => name,
            (Some(_), Some(_)) => "複合編集",
            _ => "作品編集",
        }
    }

    fn description(self) -> String {
        format!(
            "追加 {} / 削除 {} / 移動 {} / 数値 {} / 配線 {} / その他ノード {} / 構成 {}",
            self.added,
            self.removed,
            self.moved,
            self.parameters,
            self.wires,
            self.other_nodes,
            if self.structure { "変更" } else { "—" }
        )
    }
}

/// A bounded, on-demand comparison. Only the displayed rows own strings;
/// the remaining changes are counted without copying node or geometry data.
#[derive(Default)]
struct ChangePreview {
    total: usize,
    rows: Vec<String>,
}

impl ChangePreview {
    fn record(&mut self, row: impl FnOnce() -> String) {
        self.total += 1;
        if self.rows.len() < CHANGE_PREVIEW_LIMIT {
            self.rows.push(row());
        }
    }

    fn between(before: &Project, after: &Project) -> Self {
        let mut preview = Self::default();
        let mut old: BTreeMap<NodeId, &Node> = before
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node))
            .collect();
        for node in &after.graph.nodes {
            let id = node.id;
            let Some(previous) = old.remove(&id) else {
                preview.record(|| format!("#{id}: ノード追加"));
                continue;
            };
            for key in previous
                .params
                .keys()
                .chain(
                    node.params
                        .keys()
                        .filter(|key| !previous.params.contains_key(*key)),
                )
            {
                let a = previous.params.get(key).copied();
                let b = node.params.get(key).copied();
                if a.map(f64::to_bits) != b.map(f64::to_bits) {
                    preview.record(|| format!("#{id} 数値 {}: {a:?} → {b:?}", short_key(key)));
                }
            }
            for key in previous
                .inputs
                .keys()
                .chain(
                    node.inputs
                        .keys()
                        .filter(|key| !previous.inputs.contains_key(*key)),
                )
            {
                let a = previous.inputs.get(key);
                let b = node.inputs.get(key);
                if a != b {
                    preview.record(|| format!("#{id} 配線 {}: {a:?} → {b:?}", short_key(key)));
                }
            }
        }
        for id in old.keys() {
            preview.record(|| format!("#{id}: ノード削除"));
        }
        preview
    }

    fn description(&self) -> String {
        let mut result = format!("追加・削除・数値・配線の詳細: {} 件", self.total);
        for row in &self.rows {
            result.push('\n');
            result.push_str(row);
        }
        if self.total > self.rows.len() {
            result.push_str(&format!(
                "\nほか {} 件（表示は最大 {CHANGE_PREVIEW_LIMIT} 件）",
                self.total - self.rows.len()
            ));
        }
        result
    }
}

fn short_key(key: &str) -> String {
    key.chars()
        .take(48)
        .map(|c| if c.is_control() { '�' } else { c })
        .collect()
}

fn same_document(a: &Project, b: &Project) -> bool {
    same_history_document(a, b)
}

#[derive(Clone, Copy)]
struct Entry {
    name: &'static str,
    timestamp: u64,
    summary: Option<Summary>,
}

impl Entry {
    fn new(summary: Option<Summary>, name: Option<&'static str>) -> Self {
        Self {
            name: name.unwrap_or_else(|| summary.map_or("作品編集", Summary::name)),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |duration| duration.as_secs()),
            summary,
        }
    }

    fn time(self) -> String {
        let seconds = self.timestamp % 86_400;
        format!(
            "UTC {:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

/// Serialize only explicitly requested alternatives, never every frame.
/// Reject a too-large write before allocating beyond the logical payload cap.
struct LimitedBytes {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for LimitedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(io::Error::other("checkpoint byte limit exceeded"));
        }
        let required = self.bytes.len() + bytes.len();
        if required > self.bytes.capacity() {
            let target = required.next_power_of_two().min(self.limit);
            self.bytes
                .try_reserve_exact(target - self.bytes.len())
                .map_err(io::Error::other)?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Checkpoint {
    name: String,
    bytes: Box<[u8]>,
    created: Entry,
}

impl Checkpoint {
    fn decode(&self) -> Result<Project, String> {
        let project: Project = serde_json::from_slice(&self.bytes)
            .map_err(|error| format!("設計案を読み取れません: {error}"))?;
        project.validate()?;
        Ok(project)
    }
}

#[derive(Default)]
struct Archive {
    entries: Vec<Checkpoint>,
    bytes: usize,
}

impl Archive {
    fn save(&mut self, name: &str, project: &Project) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err("設計案名は 1〜80 文字で入力してください。".into());
        }
        if self.entries.iter().any(|entry| entry.name == name) {
            return Err("同じ名前の設計案があります。".into());
        }
        if self.entries.len() >= CHECKPOINT_LIMIT {
            return Err("設計案は8件までです。不要な案を削除してください。".into());
        }
        project.validate()?;
        let mut writer = LimitedBytes {
            bytes: Vec::new(),
            limit: CHECKPOINT_BYTES.min(ARCHIVE_BYTES.saturating_sub(self.bytes)),
        };
        serde_json::to_writer(&mut writer, project)
            .map_err(|error| format!("設計案を記録できません（容量上限あり）: {error}"))?;
        let bytes = writer.bytes.into_boxed_slice();
        // Verify that the in-memory encoding round-trips a valid project before
        // publishing it. No native project file is read, written or changed.
        let entry = Checkpoint {
            name: name.into(),
            bytes,
            created: Entry::new(None, Some("設計案記録")),
        };
        let restored = entry.decode()?;
        if !same_document(&restored, project)
            || restored.pan.map(f32::to_bits) != project.pan.map(f32::to_bits)
            || restored.zoom.to_bits() != project.zoom.to_bits()
        {
            return Err("設計案の完全な復元を確認できません。".into());
        }
        self.bytes += entry.bytes.len();
        self.entries.push(entry);
        Ok(())
    }

    fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.bytes -= self.entries.remove(index).bytes.len();
        }
    }

    fn get(&self, index: usize) -> Result<&Checkpoint, String> {
        self.entries
            .get(index)
            .ok_or_else(|| "設計案がありません。".into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Jump(usize),
    Fork(usize),
}

#[derive(Default)]
pub(super) struct SessionHistory {
    inner: History,
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
    archive: Archive,
    pub(super) open: bool,
    checkpoint_name: String,
    message: String,
}

impl SessionHistory {
    pub(super) fn record_edit(
        &mut self,
        before: Project,
        after: &Project,
        name: Option<&'static str>,
    ) {
        if same_document(&before, after) {
            return;
        }
        let entry = Entry::new(Some(Summary::between(&before, after)), name);
        self.record(before, entry);
    }

    fn record(&mut self, before: Project, entry: Entry) {
        if self.inner.checkpoint_owned_recorded(before) {
            self.undo.push_back(entry);
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.pop_front();
            }
        } else if let Some(last) = self.undo.back_mut() {
            *last = entry;
        }
        self.redo.clear();
    }

    #[cfg(test)]
    pub(super) fn checkpoint(&mut self, before: &Project) {
        self.checkpoint_owned(before.clone());
    }

    #[cfg(test)]
    pub(super) fn checkpoint_owned(&mut self, before: Project) {
        self.record(before, Entry::new(None, None));
    }

    pub(super) fn undo_name(&self) -> &'static str {
        self.undo.back().map_or("編集", |entry| entry.name)
    }

    pub(super) fn redo_name(&self) -> &'static str {
        self.redo.last().map_or("編集", |entry| entry.name)
    }

    pub(super) fn can_undo(&self) -> bool {
        self.inner.can_undo()
    }

    pub(super) fn can_redo(&self) -> bool {
        self.inner.can_redo()
    }

    pub(super) fn undo_replacing(&mut self, project: &mut Project) -> Option<&Project> {
        let replaced = self.inner.undo_replacing(project)?;
        if let Some(entry) = self.undo.pop_back() {
            self.redo.push(entry);
        }
        Some(replaced)
    }

    pub(super) fn redo_replacing(&mut self, project: &mut Project) -> Option<&Project> {
        let replaced = self.inner.redo_replacing(project)?;
        if let Some(entry) = self.redo.pop() {
            self.undo.push_back(entry);
        }
        Some(replaced)
    }

    #[cfg(test)]
    pub(super) fn undo(&mut self, project: &mut Project) -> bool {
        self.undo_replacing(project).is_some()
    }

    #[cfg(test)]
    pub(super) fn redo(&mut self, project: &mut Project) -> bool {
        self.redo_replacing(project).is_some()
    }

    fn cursor(&self) -> usize {
        self.undo.len()
    }

    fn end(&self) -> usize {
        self.undo.len() + self.redo.len()
    }

    pub(super) fn jump(&mut self, project: &mut Project, target: usize) -> bool {
        if target > self.end() || target == self.cursor() {
            return false;
        }
        while self.cursor() > target {
            if self.undo_replacing(project).is_none() {
                return false;
            }
        }
        while self.cursor() < target {
            if self.redo_replacing(project).is_none() {
                return false;
            }
        }
        true
    }

    /// A named alternative is immutable. Restoring it is one new edit, so
    /// Undo returns to the starting design; the source alternative survives.
    pub(super) fn fork(&mut self, project: &mut Project, index: usize) -> Result<bool, String> {
        let restored = self.archive.get(index)?.decode()?;
        if same_document(project, &restored) {
            return Ok(false);
        }
        let before = std::mem::replace(project, restored);
        self.record_edit(before, project, Some("設計分岐"));
        Ok(true)
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, project: &Project) -> Option<Action> {
        if !self.open {
            return None;
        }
        let mut open = self.open;
        let mut action = None;
        let cursor = self.cursor();
        let end = self.end();
        egui::Window::new("編集履歴・設計案")
            .open(&mut open)
            .default_width(460.)
            .show(ctx, |ui| {
                ui.label(format!("作業中の履歴 {cursor}/{end}（最大 {HISTORY_LIMIT} 操作）"));
                ui.horizontal(|ui| {
                    for (label, enabled, target) in [
                        ("最初へ", cursor > 0, 0),
                        ("戻る", cursor > 0, cursor.saturating_sub(1)),
                        ("進む", cursor < end, cursor.saturating_add(1)),
                        ("最後へ", cursor < end, end),
                    ] {
                        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                            action = Some(Action::Jump(target));
                        }
                    }
                });
                egui::ScrollArea::vertical().id_salt("session_timeline").max_height(230.).show(ui, |ui| {
                    if ui.selectable_label(cursor == 0, "0  保持範囲の開始").clicked() {
                        action = Some(Action::Jump(0));
                    }
                    for (offset, entry) in self.undo.iter().chain(self.redo.iter().rev()).enumerate() {
                        let index = offset + 1;
                        let label = format!("{index}  {}  {}", entry.time(), entry.name);
                        let detail = format!("UNIX {} 秒\n{}", entry.timestamp,
                            entry.summary.map_or_else(|| "変更詳細なし".into(), Summary::description));
                        if ui.selectable_label(cursor == index, label).on_hover_text(detail).clicked() {
                            action = Some(Action::Jump(index));
                        }
                    }
                });
                ui.separator();
                ui.label(format!("名前付き設計案 {}/{} — {} / {} KiB",
                    self.archive.entries.len(), CHECKPOINT_LIMIT, self.archive.bytes / 1024,
                    ARCHIVE_BYTES / 1024));
                ui.label("過去から編集を始めると通常のRedoは消えます。残す案は先に名前を付けて記録してください。");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.checkpoint_name)
                        .hint_text("設計案名").char_limit(80));
                    if ui.button("現在を記録").clicked() {
                        match self.archive.save(&self.checkpoint_name, project) {
                            Ok(()) => {
                                self.checkpoint_name.clear();
                                self.message = "設計案を記録しました。".into();
                            }
                            Err(error) => self.message = error,
                        }
                    }
                });
                let mut remove = None;
                let mut compare = None;
                egui::ScrollArea::vertical().id_salt("session_checkpoints").max_height(170.).show(ui, |ui| {
                    for (index, entry) in self.archive.entries.iter().enumerate() {
                        ui.push_id(index, |ui| {
                            ui.label(format!("{}  ({})", entry.name, entry.created.time()));
                            ui.horizontal(|ui| {
                                if ui.button("復元して別案を開始").clicked() {
                                    action = Some(Action::Fork(index));
                                }
                                if ui.button("現在と比較").clicked() {
                                    compare = Some(index);
                                }
                                if ui.button("削除").clicked() {
                                    remove = Some(index);
                                }
                            });
                        });
                    }
                });
                if let Some(index) = compare {
                    self.message = match self.archive.get(index).and_then(Checkpoint::decode) {
                        Ok(before) => format!(
                            "記録案 → 現在: {}\n{}",
                            Summary::between(&before, project).description(),
                            ChangePreview::between(&before, project).description()
                        ),
                        Err(error) => error,
                    };
                }
                if let Some(index) = remove {
                    // An index must not refer to a different alternative after removal.
                    action = None;
                    self.archive.remove(index);
                    self.message = "設計案を削除しました。".into();
                }
                if !self.message.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("session_history_message")
                        .max_height(180.)
                        .show(ui, |ui| {
                            ui.label(&self.message);
                        });
                }
                ui.label("設計案はこの編集セッションのみ。作品ファイルには書き込みません。");
            });
        self.open = open;
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{Graph, NodeKind};

    fn base() -> Project {
        Project::new("history", Graph::default())
    }

    #[test]
    fn timeline_round_trip_and_branch_preserves_named_alternative() {
        let mut p = base();
        let mut h = SessionHistory::default();
        let original = p.clone();
        let id = p.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        h.record_edit(original.clone(), &p, None);
        assert_eq!(h.undo_name(), "ノード追加");
        let first = p.clone();
        p.graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), -0.);
        h.record_edit(first.clone(), &p, None);
        assert_eq!(h.undo_name(), "数値変更");
        let tip = p.clone();
        h.archive.save("tip", &p).unwrap();
        assert!(h.jump(&mut p, 0));
        assert_eq!(p, original);
        assert_eq!(h.end(), 2);
        assert_eq!(h.redo_name(), "ノード追加");
        assert!(h.jump(&mut p, 2));
        assert_eq!(p, tip);
        assert!(same_parameter_bits(&p.graph, &tip.graph));
        assert!(h.jump(&mut p, 1));
        assert_eq!(p, first);
        let alternative = p.clone();
        p.graph.node_mut(id).unwrap().position = [4., 9.];
        h.record_edit(alternative, &p, None);
        assert!(!h.can_redo());
        let edited = p.clone();
        assert!(h.fork(&mut p, 0).unwrap());
        assert_eq!(p, tip);
        assert!(same_parameter_bits(&p.graph, &tip.graph));
        assert_eq!(h.undo_name(), "設計分岐");
        assert!(h.undo(&mut p));
        assert_eq!(p, edited);
        assert!(h.redo(&mut p));
        assert_eq!(p, tip);
        assert_eq!(h.archive.entries.len(), 1);
    }

    #[test]
    fn no_op_preserves_redo_and_invalid_target_does_not_change_state() {
        let mut p = base();
        let mut h = SessionHistory::default();
        let before = p.clone();
        p.name = "edit".into();
        h.record_edit(before, &p, None);
        assert!(h.undo(&mut p));
        let before = p.clone();
        p.pan = [50., 100.];
        h.record_edit(before, &p, None);
        assert!(h.can_redo());
        let current = p.clone();
        assert!(!h.jump(&mut p, 99));
        assert_eq!(p, current);
        assert!(h.redo(&mut p));
        assert_eq!(p.name, "edit");
    }

    #[test]
    fn history_bound_and_compound_edit() {
        let mut p = base();
        let mut h = SessionHistory::default();
        for i in 0..(HISTORY_LIMIT + 9) {
            let before = p.clone();
            p.name = format!("step {i}");
            h.record_edit(before, &p, None);
        }
        assert_eq!(h.end(), HISTORY_LIMIT);
        assert!(h.jump(&mut p, 0));
        assert_eq!(p.name, "step 8");
        assert!(h.jump(&mut p, HISTORY_LIMIT));
        let before = p.clone();
        p.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        p.name = "compound".into();
        h.record_edit(before.clone(), &p, None);
        assert_eq!(h.undo_name(), "複合編集");
        assert!(h.undo(&mut p));
        assert_eq!(p, before);
    }

    #[test]
    fn archive_limits_and_failed_write_do_not_change_archive() {
        let p = base();
        let mut a = Archive::default();
        for i in 0..CHECKPOINT_LIMIT {
            a.save(&format!("checkpoint {i}"), &p).unwrap();
        }
        let bytes = a.bytes;
        assert!(a.save("extra", &p).is_err());
        assert_eq!(a.bytes, bytes);
        assert!(a.save("checkpoint 0", &p).is_err());
        a.remove(0);
        assert!(a.bytes < bytes);
        a.save("extra", &p).unwrap();
        assert_eq!(
            a.bytes,
            a.entries.iter().map(|e| e.bytes.len()).sum::<usize>()
        );
        let mut writer = LimitedBytes {
            bytes: vec![],
            limit: 4,
        };
        assert!(writer.write_all(b"1234").is_ok());
        assert!(writer.write_all(b"5").is_err());
        assert_eq!(writer.bytes, b"1234");
        let mut bounded = Archive {
            entries: Vec::new(),
            bytes: ARCHIVE_BYTES - 1,
        };
        assert!(bounded.save("too large", &p).is_err());
        assert!(bounded.entries.is_empty());
        assert_eq!(bounded.bytes, ARCHIVE_BYTES - 1);
    }

    #[test]
    fn timeline_window_renders_without_mutating_the_document() {
        let mut p = base();
        let mut h = SessionHistory::default();
        let before = p.clone();
        p.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        h.record_edit(before, &p, None);
        h.archive.save("alternative", &p).unwrap();
        h.open = true;
        let saved = p.clone();
        let ctx = egui::Context::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 800.),
                )),
                ..Default::default()
            },
            |ctx| assert_eq!(h.show(ctx, &p), None),
        );
        assert!(!output.shapes.is_empty());
        assert_eq!(p, saved);
        assert_eq!(h.cursor(), 1);
        assert_eq!(h.archive.entries.len(), 1);
    }

    #[test]
    fn comparison_counts_exact_parameter_and_wire_changes_with_bounded_rows() {
        let mut before = base();
        let source = before.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let target = before.graph.add(NodeKind::Add, [1., 0.]).unwrap();
        let mut after = before.clone();
        after.graph.connect(source, target, "a").unwrap();
        after
            .graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), -0.);
        let preview = ChangePreview::between(&before, &after);
        assert_eq!(preview.total, 2);
        assert!(preview.rows.iter().any(|row| row.contains("-0.0")));
        assert!(preview.rows.iter().any(|row| row.contains("配線 a")));
        assert_eq!(ChangePreview::between(&after, &before).total, 2);

        let mut large = base();
        for i in 0..128 {
            large.graph.add(NodeKind::Number, [i as f32, 0.]).unwrap();
        }
        let mut changed = large.clone();
        for node in &mut changed.graph.nodes {
            node.params.insert("value".into(), 1.);
        }
        let preview = ChangePreview::between(&large, &changed);
        assert_eq!(preview.total, 128);
        assert_eq!(preview.rows.len(), CHANGE_PREVIEW_LIMIT);
        assert!(preview.description().contains("ほか 96 件"));
        assert_eq!(short_key(&"あ".repeat(100)).chars().count(), 48);
        assert!(!short_key("a\nb").contains('\n'));
    }

    #[test]
    fn bit_exact_position_change_is_undoable_with_compact_history() {
        let mut project = base();
        let id = project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let before = project.clone();
        project.graph.node_mut(id).unwrap().position[0] = -0.;
        let mut history = SessionHistory::default();
        history.record_edit(before, &project, None);
        assert_eq!(history.undo_name(), "ノード移動");
        assert!(history.undo(&mut project));
        assert_eq!(
            project.graph.node(id).unwrap().position[0].to_bits(),
            0.0_f32.to_bits()
        );
        assert!(history.redo(&mut project));
        assert_eq!(
            project.graph.node(id).unwrap().position[0].to_bits(),
            (-0.0_f32).to_bits()
        );
    }

    #[test]
    fn summary_counts_large_graph_without_storing_snapshots_in_metadata() {
        let mut a = base();
        for i in 0..2048 {
            a.graph.add(NodeKind::Number, [i as f32, 0.]).unwrap();
        }
        let mut b = a.clone();
        b.graph.nodes[0].params.insert("value".into(), -0.);
        b.graph.nodes[1].position = [2., 3.];
        let summary = Summary::between(&a, &b);
        assert_eq!(summary.parameters, 1);
        assert_eq!(summary.moved, 1);
        assert_eq!(summary.name(), "複合編集");
        assert!(std::mem::size_of::<Entry>() <= 128);
    }
}
