//! Read-only, session-local inspection and bounded numeric snapshot recording.
//! No evaluation, persistence, or geometry ownership is introduced here.
use super::{IndexedNodes, node_link};
use crate::theme::CompactButton as _;
use crate::{data_view, theme};
use eframe::egui::{self, RichText};
use nodes::{
    cluster,
    diagnostics::{DiagnosticReport, NodeFailure, NodeRef},
    engine::Evaluation,
    model::{Graph, Node, NodeId, Tree, Value},
    visual_color,
};
use std::collections::VecDeque;

const MAX_SAMPLES: usize = 1024;
const MAX_NEIGHBOURS: usize = 64;
const MAX_PREVIEW_BRANCHES: usize = 256;
const MAX_PREVIEW_ITEMS: usize = 4096;
const MAX_PREVIEW_PATH: usize = 64;
const MAX_INSPECT_BRANCHES: usize = 32;
const MAX_INSPECT_ITEMS: usize = 100;
const MAX_INSPECT_ITEMS_PER_BRANCH: usize = 8;
const MAX_COUNT_BRANCHES: usize = 4096;
const MAX_ERROR_CHARS: usize = 512;

// Counting every branch on every frame is avoidable for enormous trees.
// None means the total was deliberately not counted, not zero.
fn bounded_item_count(tree: &Tree) -> Option<usize> {
    if tree.branches.len() > MAX_COUNT_BRANCHES {
        return None;
    }
    Some(tree.item_count())
}

fn tree_summary(tree: &Tree) -> String {
    match bounded_item_count(tree) {
        Some(items) => format!("{} 枝 / {} 要素", tree.branches.len(), items),
        None => format!("{} 枝 / 要素総数は未集計", tree.branches.len()),
    }
}

fn bounded_path_text(path: &[u32]) -> String {
    let shown = path.len().min(MAX_PREVIEW_PATH);
    let mut text = data_view::path_text(&path[..shown]);
    if shown < path.len() {
        text.push_str(&format!(" … 残り {} 成分", path.len() - shown));
    }
    text
}

// Diagnostic-only view: never run B-rep inspection, format a whole G-code
// job, or retain a geometry reference. The full Values viewer remains separate.
fn show_bounded_tree(ui: &mut egui::Ui, tree: &Tree) {
    ui.label(theme::small(tree_summary(tree)));
    let mut remaining = MAX_INSPECT_ITEMS;
    for (path, values) in tree.branches.iter().take(MAX_INSPECT_BRANCHES) {
        ui.label(format!("{} · {} 件", bounded_path_text(path), values.len()));
        let shown = values
            .len()
            .min(remaining)
            .min(MAX_INSPECT_ITEMS_PER_BRANCH);
        for (index, value) in values.iter().take(shown).enumerate() {
            let text = match value {
                Value::Number(number) => format!("{number:e}"),
                Value::Point(p) => format!("({:e}, {:e}, {:e})", p[0], p[1], p[2]),
                _ => value.kind().label().to_string(),
            };
            ui.monospace(format!("[{index}] {text}"));
        }
        remaining -= shown;
        if shown < values.len() {
            ui.label(theme::small(format!("… 残り {} 件", values.len() - shown)));
        }
    }
    if tree.branches.len() > MAX_INSPECT_BRANCHES {
        ui.label(theme::small(format!(
            "… 残り {} 枝",
            tree.branches.len() - MAX_INSPECT_BRANCHES
        )));
    }
    ui.label(theme::small(
        "限定プレビューです。全件の確認は「値を見る」を使用してください。",
    ));
}

fn reported_failure(report: &DiagnosticReport, id: NodeId) -> Option<&NodeFailure> {
    report
        .root_failures
        .iter()
        .chain(&report.blocked_nodes)
        .find(|failure| failure.node.id == id)
}

/// Explicit user-triggered, bounded JSON export. No raw geometry, input values,
/// whole graph, file writes, or network requests.
fn diagnostic_json(
    node: &Node,
    report: &DiagnosticReport,
    evaluation: &Evaluation,
) -> serde_json::Value {
    let output = match evaluation.outputs.get(&node.id) {
        Some(Ok(tree)) => serde_json::json!({
            "status": "ok",
            "branches": tree.branches.len(),
            "items": bounded_item_count(tree),
        }),
        Some(Err(message)) => {
            let short: String = message.chars().take(MAX_ERROR_CHARS).collect();
            serde_json::json!({
                "status": "error",
                "message_truncated": short.len() < message.len(),
                "message": short,
            })
        }
        None => serde_json::json!({"status": "not_evaluated"}),
    };
    let timing = evaluation.node_timings.get(&node.id).map(|timing| {
        serde_json::json!({
            "elapsed_ms": timing.elapsed_ms,
            "cached": timing.cached,
        })
    });
    let failure = reported_failure(report, node.id).map(|failure| {
        serde_json::json!({
            "upstream_root_count": failure.upstream_root_count,
            "upstream_roots": failure.upstream_roots.iter().take(MAX_NEIGHBOURS).copied().collect::<Vec<_>>(),
            "upstream_roots_truncated": failure.upstream_roots_truncated
                || failure.upstream_roots.len() > MAX_NEIGHBOURS,
        })
    });
    let sources: Vec<_> = node
        .inputs
        .iter()
        .take(MAX_NEIGHBOURS)
        .map(|(port, source)| {
            serde_json::json!({
                "port": port.chars().take(128).collect::<String>(),
                "source_node": source,
            })
        })
        .collect();
    serde_json::json!({
        "schema_version": 1,
        "node_id": node.id,
        "disabled": node.off,
        "output": output,
        "timing": timing,
        "failure": failure,
        "direct_input_count": node.inputs.len(),
        "direct_inputs": sources,
        "direct_inputs_truncated": node.inputs.len() > MAX_NEIGHBOURS,
    })
}

/// Temporary viewport previews reuse the adopted tree. Bound the structural
/// clone (geometry values already share immutable Arc payloads).
pub(crate) fn temporary_preview_tree_fits(tree: &Tree) -> bool {
    if tree.branches.len() > MAX_PREVIEW_BRANCHES {
        return false;
    }
    let mut remaining = MAX_PREVIEW_ITEMS;
    let mut geometry = false;
    for (path, values) in &tree.branches {
        if path.len() > MAX_PREVIEW_PATH || values.len() > remaining {
            return false;
        }
        remaining -= values.len();
        geometry |= values
            .iter()
            .any(|value| !matches!(value, Value::Number(_)));
    }
    geometry
}

/// Only a single, explicitly identified numeric slot is sampled. In particular,
/// a giant tree never becomes an owned recording and an empty first branch is
/// not silently replaced with a different branch.
fn first_number(tree: &Tree) -> Option<f64> {
    match tree.branches.first_key_value()?.1.first()? {
        Value::Number(value) if value.is_finite() => Some(*value),
        _ => None,
    }
}

struct Recorder {
    recording: bool,
    capacity: usize,
    samples: VecDeque<f64>,
    last_serial: Option<u64>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self {
            recording: false,
            capacity: 256,
            samples: VecDeque::new(),
            last_serial: None,
        }
    }
}

impl Recorder {
    fn trim(&mut self) {
        while self.samples.len() > self.capacity {
            self.samples.pop_front();
        }
    }

    fn observe(&mut self, serial: u64, tree: Option<&Tree>) {
        if !self.recording || self.last_serial == Some(serial) {
            return;
        }
        self.last_serial = Some(serial);
        let Some(value) = tree.and_then(first_number) else {
            return;
        };
        if self
            .samples
            .back()
            .is_some_and(|last| last.to_bits() == value.to_bits())
        {
            return;
        }
        // Evict before pushing, so even the largest configured capacity never
        // needs room for an extra sample.
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(value);
    }

    fn reset(&mut self) {
        self.samples.clear();
    }
}

/// Diagnostic color ramp, not a new graph value type or a replacement for
/// the pending display-node work in PR #895.
fn gradient(value: f64, low: f64, high: f64) -> Option<[u8; 3]> {
    if !value.is_finite() || !low.is_finite() || !high.is_finite() || low >= high {
        return None;
    }
    let t = if value <= low {
        0.
    } else if value >= high {
        1.
    } else {
        let width = high - low;
        if width.is_finite() {
            (value - low) / width
        } else {
            (value * 0.5 - low * 0.5) / (high * 0.5 - low * 0.5)
        }
    };
    Some(
        visual_color::mix_linear([0., 0., 1.], [1., 0., 0.], t)
            .map(|channel| (channel * 255.).round() as u8),
    )
}

struct DirectDownstream {
    ids: Vec<NodeId>,
    count: usize,
}

impl DirectDownstream {
    fn collect(graph: &Graph, id: NodeId) -> Self {
        let mut ids = Vec::new();
        let mut count = 0;
        for downstream in &graph.nodes {
            if downstream.id == id || !downstream.inputs.values().any(|&source| source == id) {
                continue;
            }
            count += 1;
            if ids.len() < MAX_NEIGHBOURS {
                ids.push(downstream.id);
            }
        }
        Self { ids, count }
    }
}

pub(super) struct GraphDebugger {
    target: Option<NodeId>,
    current_serial: Option<u64>,
    downstream: Option<DirectDownstream>,
    recorder: Recorder,
    low: f64,
    high: f64,
}

impl Default for GraphDebugger {
    fn default() -> Self {
        Self {
            target: None,
            current_serial: None,
            downstream: None,
            recorder: Recorder::default(),
            low: 0.,
            high: 1.,
        }
    }
}

impl GraphDebugger {
    pub(super) fn is_recording(&self) -> bool {
        self.recorder.recording
    }

    pub(super) fn observe(
        &mut self,
        selection: Option<NodeId>,
        evaluation: Option<&Evaluation>,
        stale: bool,
        serial: u64,
    ) {
        if self.target != selection {
            self.target = selection;
            self.recorder = Recorder::default();
            self.downstream = None;
        }
        if stale {
            self.current_serial = None;
            self.downstream = None;
            return;
        }
        if self.current_serial != Some(serial) {
            self.current_serial = Some(serial);
            self.downstream = None;
        }
        if let (Some(id), Some(evaluation)) = (selection, evaluation)
            && !evaluation.cancelled
        {
            self.recorder.observe(
                serial,
                evaluation
                    .outputs
                    .get(&id)
                    .and_then(|result| result.as_ref().ok()),
            );
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        nodes: &IndexedNodes<'_>,
        report: &DiagnosticReport,
        evaluation: &Evaluation,
    ) -> Option<NodeId> {
        let Some(id) = self.target else {
            ui.label(theme::small(
                "ノードを1つ選択すると入出力と依存関係を確認できます。",
            ));
            return None;
        };
        let node = nodes.node(id)?;
        let mut selected = None;
        ui.push_id(("graph_debugger_node", id), |ui| {
            ui.horizontal_wrapped(|ui| {
                if node_link(ui, nodes, &NodeRef::from(node), false) {
                    selected = Some(id);
                }
                if node.off {
                    ui.label(theme::small("無効"));
                }
                if let Some(timing) = evaluation.node_timings.get(&id) {
                    ui.label(theme::small(format!(
                        "{:.3} ms · {}",
                        timing.elapsed_ms,
                        if timing.cached { "再利用" } else { "計算" }
                    )));
                } else {
                    ui.label(theme::small("計測なし"));
                }
            });
            if let Some(profile) = &report.dependency_profile {
                ui.label(theme::small(format!(
                    "グラフの依存深さ {} · 計測経路 {} ノード{}",
                    profile.depth,
                    profile.measured_path.len(),
                    if profile.measured_path.contains(&id) {
                        " · このノードを含む"
                    } else {
                        ""
                    }
                )));
            }
            if ui
                .compact_button("選択ノードの診断 JSON をコピー")
                .clicked()
                && let Ok(text) =
                    serde_json::to_string_pretty(&diagnostic_json(node, report, evaluation))
            {
                ui.ctx().copy_text(text);
            }
            ui.label(RichText::new("出力（採用済みの評価結果）").strong());
            match evaluation.outputs.get(&id) {
                Some(Ok(tree)) => {
                    ui.label(theme::small(format!(
                        "{} · {}",
                        node.kind.spec().output.label(),
                        tree_summary(tree)
                    )));
                    egui::CollapsingHeader::new("出力の Data Tree")
                        .id_salt("output_tree")
                        .show(ui, |ui| show_bounded_tree(ui, tree));
                    if let Some(value) = first_number(tree) {
                        self.show_gradient(ui, value);
                    }
                }
                Some(Err(message)) => {
                    let short: String = message.chars().take(MAX_ERROR_CHARS).collect();
                    ui.colored_label(theme::error(), &short);
                    if short.len() < message.len() {
                        ui.label(theme::small("残りは問題一覧で確認してください。"));
                    }
                    if let Some(failure) = reported_failure(report, id) {
                        if failure.upstream_root_count == 0 {
                            ui.label(theme::small("上流の失敗は報告されていません。"));
                        } else {
                            ui.label(theme::small(format!(
                                "上流の原因候補 {} 件",
                                failure.upstream_root_count
                            )));
                            for &root in failure.upstream_roots.iter().take(MAX_NEIGHBOURS) {
                                if let Some(source) = nodes.node(root)
                                    && node_link(ui, nodes, &NodeRef::from(source), false)
                                {
                                    selected = Some(root);
                                }
                            }
                            if failure.upstream_roots_truncated
                                || failure.upstream_roots.len() > MAX_NEIGHBOURS
                            {
                                ui.label(theme::small(
                                    "原因候補一覧は上限により省略されています。",
                                ));
                            }
                        }
                    } else {
                        ui.label(theme::small("このノードの原因候補は診断一覧にありません。"));
                    }
                }
                None => {
                    ui.label(theme::small("未計算・出力なし"));
                }
            }
            egui::CollapsingHeader::new("入力・上流接続")
                .id_salt("inputs")
                .show(ui, |ui| {
                    ui.label(theme::small(
                        "接続元の生データです。入力変換・照合・内部計算は未適用です。",
                    ));
                    for (index, spec) in node
                        .kind
                        .spec()
                        .inputs
                        .iter()
                        .enumerate()
                        .take(cluster::real_input_count(nodes.graph, node).min(MAX_NEIGHBOURS))
                    {
                        ui.push_id(spec.key, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!(
                                    "{} · {}",
                                    cluster::input_label(nodes.graph, node, index, spec),
                                    spec.kind.label()
                                ));
                                if let Some(&source) = node.inputs.get(spec.key) {
                                    if let Some(source_node) = nodes.node(source) {
                                        if node_link(ui, nodes, &NodeRef::from(source_node), false)
                                        {
                                            selected = Some(source);
                                        }
                                    } else {
                                        ui.label(format!("入力元 #{source}"));
                                    }
                                } else if let Some(value) =
                                    node.params.get(spec.key).or(spec.default.as_ref())
                                {
                                    ui.label(format!("設定値 {value:e}"));
                                } else {
                                    ui.label(theme::small("未接続 / 内部既定値"));
                                }
                            });
                            if let Some(source) = node.inputs.get(spec.key) {
                                match evaluation.outputs.get(source) {
                                    Some(Ok(tree)) => {
                                        egui::CollapsingHeader::new(tree_summary(tree))
                                            .id_salt("input_tree")
                                            .show(ui, |ui| show_bounded_tree(ui, tree));
                                    }
                                    Some(Err(_)) => {
                                        ui.colored_label(theme::error(), "入力元の評価エラー");
                                    }
                                    None => {
                                        ui.label(theme::small("入力元は未計算"));
                                    }
                                }
                            }
                        });
                    }
                });
            if cluster::real_input_count(nodes.graph, node) > MAX_NEIGHBOURS {
                ui.label(theme::small("入力一覧は先頭64ポートに制限されています。"));
            }
            egui::CollapsingHeader::new("下流の直接接続")
                .id_salt("downstream")
                .show(ui, |ui| {
                    // Rebuild only on a new adopted evaluation or selection.
                    let downstream = self
                        .downstream
                        .get_or_insert_with(|| DirectDownstream::collect(nodes.graph, id));
                    for &next in &downstream.ids {
                        if let Some(next_node) = nodes.node(next)
                            && node_link(ui, nodes, &NodeRef::from(next_node), false)
                        {
                            selected = Some(next);
                        }
                    }
                    let count = downstream.count;
                    ui.label(theme::small(format!("直接接続 {count} ノード")));
                    if count > MAX_NEIGHBOURS {
                        ui.label(theme::small(format!(
                            "ほか {} ノード（一覧を制限）",
                            count - MAX_NEIGHBOURS
                        )));
                    }
                    ui.label(theme::small(
                        "リモート接続・クラスタ内部はこの直接配線一覧に含みません。",
                    ));
                });
            egui::CollapsingHeader::new("データレコーダー（数値）")
                .id_salt("recorder")
                .show(ui, |ui| self.show_recorder(ui));
        });
        selected
    }

    fn show_gradient(&mut self, ui: &mut egui::Ui, value: f64) {
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::small("先頭値 → 色"));
            ui.add(egui::DragValue::new(&mut self.low).prefix("最小 "));
            ui.add(egui::DragValue::new(&mut self.high).prefix("最大 "));
        });
        if let Some([r, g, b]) = gradient(value, self.low, self.high) {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(32., 18.), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 3., egui::Color32::from_rgb(r, g, b));
                ui.label(format!("{value:e} · #{r:02X}{g:02X}{b:02X}"));
            });
        } else {
            ui.label(theme::small(
                "最小値より大きな有限の最大値を指定してください。",
            ));
        }
    }

    fn show_recorder(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::small(
            "先頭の枝の先頭要素が有限の数値の場合のみ、採用済み評価ごとの変化を記録します。選択変更・作品切替で消去され、保存されません。",
        ));
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.recorder.recording, "記録する")
                .changed()
            {
                self.recorder.last_serial = None;
                ui.ctx().request_repaint();
            }
            if ui.compact_button("リセット").clicked() {
                self.recorder.reset();
            }
            ui.label("上限");
            for capacity in [64, 256, MAX_SAMPLES] {
                if ui
                    .selectable_value(&mut self.recorder.capacity, capacity, capacity.to_string())
                    .changed()
                {
                    self.recorder.trim();
                }
            }
            ui.label(format!("{} 件", self.recorder.samples.len()));
        });
        egui::ScrollArea::vertical()
            .id_salt("recorded_numbers")
            .max_height(140.)
            .show_rows(ui, 18., self.recorder.samples.len(), |ui, rows| {
                for index in rows {
                    ui.label(format!("[{index}] {:e}", self.recorder.samples[index]));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;
    use std::collections::BTreeMap;

    #[test]
    fn recording_is_serial_gated_change_only_and_bounded() {
        let mut recorder = Recorder {
            recording: true,
            capacity: 3,
            ..Default::default()
        };
        for (serial, value) in [(1, 1.), (1, 99.), (2, 1.), (3, 2.), (4, 3.), (5, 4.)] {
            recorder.observe(serial, Some(&Tree::single(Value::Number(value))));
        }
        assert_eq!(
            recorder.samples.iter().copied().collect::<Vec<_>>(),
            [2., 3., 4.]
        );
        recorder.capacity = 1;
        recorder.trim();
        assert_eq!(recorder.samples.back(), Some(&4.));
        recorder.reset();
        assert!(recorder.samples.is_empty());
    }

    #[test]
    fn large_tree_records_one_scalar_and_empty_branch_is_not_skipped() {
        let mut recorder = Recorder {
            recording: true,
            ..Default::default()
        };
        let mut tree = Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Number(7.); 100_000])]),
        };
        recorder.observe(1, Some(&tree));
        assert_eq!(recorder.samples.front(), Some(&7.));
        assert_eq!(recorder.samples.len(), 1);
        assert!(!temporary_preview_tree_fits(&tree));
        tree.branches.insert(vec![], vec![]);
        assert_eq!(first_number(&tree), None);
        recorder.observe(2, Some(&tree));
        assert_eq!(recorder.samples.len(), 1);
    }

    #[test]
    fn gradient_handles_endpoints_midpoint_and_invalid_range() {
        assert_eq!(gradient(-1., 0., 1.), Some([0, 0, 255]));
        assert_eq!(gradient(2., 0., 1.), Some([255, 0, 0]));
        assert_eq!(gradient(0.5, 0., 1.), Some([188, 0, 188]));
        assert_eq!(gradient(0., -f64::MAX, f64::MAX), Some([188, 0, 188]));
        assert_eq!(gradient(0., 1., 1.), None);
        assert_eq!(gradient(f64::NAN, 0., 1.), None);
    }

    #[test]
    fn temporary_preview_rejects_oversized_structure() {
        assert!(temporary_preview_tree_fits(&Tree::single(Value::Point(
            [0.; 3]
        ))));
        assert!(!temporary_preview_tree_fits(&Tree::single(Value::Number(
            0.
        ))));
        let mut tree = Tree::default();
        tree.branches
            .insert(vec![0; MAX_PREVIEW_PATH + 1], vec![Value::Point([0.; 3])]);
        assert!(!temporary_preview_tree_fits(&tree));
        tree.branches =
            BTreeMap::from([(vec![0], vec![Value::Point([0.; 3]); MAX_PREVIEW_ITEMS + 1])]);
        assert!(!temporary_preview_tree_fits(&tree));
    }

    #[test]
    fn debugger_ignores_stale_and_clears_on_selection_change() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let mut evaluation = Evaluation::default();
        evaluation
            .outputs
            .insert(id, Ok(Tree::single(Value::Number(2.))));
        let mut debugger = GraphDebugger::default();
        debugger.observe(Some(id), Some(&evaluation), false, 1);
        debugger.recorder.recording = true;
        debugger.observe(Some(id), Some(&evaluation), true, 2);
        assert!(debugger.recorder.samples.is_empty());
        debugger.observe(Some(id), Some(&evaluation), false, 2);
        assert_eq!(debugger.recorder.samples.back(), Some(&2.));
        debugger.observe(None, Some(&evaluation), false, 3);
        assert!(debugger.recorder.samples.is_empty());
        assert!(!debugger.recorder.recording);
    }

    #[test]
    fn downstream_summary_caps_storage_and_invalidates_on_adoption() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        for _ in 0..1000 {
            let id = graph.add(NodeKind::Add, [0.; 2]).unwrap();
            let node = graph.node_mut(id).unwrap();
            node.inputs.insert("a".into(), source);
            node.inputs.insert("b".into(), source);
        }
        let other = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let dependencies = DirectDownstream::collect(&graph, source);
        assert_eq!(dependencies.count, 1000);
        assert_eq!(dependencies.ids.len(), MAX_NEIGHBOURS);
        assert!(!dependencies.ids.contains(&other));
        let mut debugger = GraphDebugger::default();
        debugger.observe(Some(source), None, false, 1);
        debugger.downstream = Some(dependencies);
        debugger.observe(Some(source), None, false, 1);
        assert!(debugger.downstream.is_some());
        debugger.observe(Some(source), None, true, 1);
        assert!(debugger.downstream.is_none());
        debugger.observe(Some(source), None, false, 2);
        debugger.downstream = Some(DirectDownstream::collect(&graph, source));
        debugger.observe(Some(other), None, false, 2);
        assert!(debugger.downstream.is_none());
    }

    #[test]
    fn selected_failure_export_uses_reported_upstream_root() {
        let mut graph = Graph::default();
        let root = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let blocked = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        graph.connect(root, blocked, "a").unwrap();
        let mut evaluation = Evaluation::default();
        evaluation.outputs.insert(root, Err("root failure".into()));
        evaluation
            .outputs
            .insert(blocked, Err("upstream failed".into()));
        let report = nodes::diagnostics::diagnose(&graph, &evaluation);
        let failure = reported_failure(&report, blocked).unwrap();
        assert_eq!(failure.upstream_roots, vec![root]);
        let export = diagnostic_json(graph.node(blocked).unwrap(), &report, &evaluation);
        assert_eq!(
            export["failure"]["upstream_roots"],
            serde_json::json!([root])
        );
        assert_eq!(export["failure"]["upstream_root_count"], 1);
    }

    #[test]
    fn bounded_tree_summary_does_not_count_giant_branch_sets() {
        let mut tree = Tree::default();
        for index in 0..=MAX_COUNT_BRANCHES {
            tree.branches.insert(vec![index as u32], vec![]);
        }
        assert_eq!(bounded_item_count(&tree), None);
        assert_eq!(
            bounded_item_count(&Tree::single(Value::Number(2.))),
            Some(1)
        );
        let path = vec![u32::MAX; MAX_PREVIEW_PATH + 9];
        assert!(bounded_path_text(&path).ends_with("残り 9 成分"));
        assert!(bounded_path_text(&path).len() < 800);
    }

    #[test]
    fn diagnostic_export_distinguishes_missing_and_error_without_raw_values() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let node = graph.node(id).unwrap();
        let mut evaluation = Evaluation::default();
        let report = nodes::diagnostics::diagnose(&graph, &evaluation);
        let json = diagnostic_json(node, &report, &evaluation);
        assert_eq!(json["output"]["status"], "not_evaluated");
        evaluation.outputs.insert(id, Err("x".repeat(2048)));
        let report = nodes::diagnostics::diagnose(&graph, &evaluation);
        let json = diagnostic_json(node, &report, &evaluation);
        assert_eq!(json["output"]["status"], "error");
        assert_eq!(
            json["output"]["message"].as_str().unwrap().len(),
            MAX_ERROR_CHARS
        );
        assert_eq!(json["output"]["message_truncated"], true);
        evaluation
            .outputs
            .insert(id, Ok(Tree::single(Value::Number(98765.))));
        let report = nodes::diagnostics::diagnose(&graph, &evaluation);
        let json = diagnostic_json(node, &report, &evaluation);
        assert_eq!(json["output"]["items"], 1);
        assert!(!json.to_string().contains("98765"));
    }

    #[test]
    fn headless_inspector_reads_without_editing_graph_or_evaluation() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let before = graph.clone();
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let report = nodes::diagnostics::diagnose(&graph, &evaluation);
        let indices = BTreeMap::from([(id, 0)]);
        let indexed = IndexedNodes {
            graph: &graph,
            indices: &indices,
        };
        let mut debugger = GraphDebugger::default();
        debugger.observe(Some(id), Some(&evaluation), false, 1);
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(debugger.show(ui, &indexed, &report, &evaluation), None);
            });
        });
        assert_eq!(graph, before);
        assert!(evaluation.outputs.get(&id).is_some_and(Result::is_ok));
    }
}
