//! Read-only diagnostics from the worker's latest graph/result snapshot.
//!
//! Rendering does not evaluate nodes or rebuild the dependency graph. Navigation
//! uses current node IDs and labels; stale snapshots cannot change the selection.
use crate::{data_view, theme, ui_polish};
use eframe::egui::{self, RichText};
use nodes::{
    data_tree::PortTransform,
    diagnostics::{
        DiagnosticReport, InputCheck, InputIssue, InputState, InputTransform, NodeFailure, NodeRef,
        SourceResult, inspect_failure_inputs,
    },
    engine::Evaluation,
    model::{Graph, Node, NodeId},
};
use std::collections::BTreeMap;

const MAX_VISIBLE_ROWS: usize = 100;

#[derive(Default)]
pub struct DiagnosticsWindow {
    pub open: bool,
    timings: bool,
    show_cached: bool,
    query: String,
    /// Root, blocked, disabled, unevaluated and hotspot pages are independent.
    pages: [usize; 5],
    node_index: BTreeMap<NodeId, usize>,
    index_revision: Option<u64>,
    inspect_target: Option<NodeId>,
}

impl DiagnosticsWindow {
    /// A hidden diagnostics window otherwise keeps the previous node index.
    pub(crate) fn project_changed(&mut self) {
        self.node_index = BTreeMap::new();
        self.index_revision = None;
        self.pages = [0; 5];
        self.inspect_target = None;
    }

    #[cfg(test)]
    pub(crate) fn document_index_entries(&self) -> usize {
        self.node_index.len()
    }

    /// Return a node to select and frame on the canvas, without editing the graph.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        report: Option<&DiagnosticReport>,
        evaluation: Option<&Evaluation>,
        graph: &Graph,
        stale: bool,
        revision: u64,
    ) -> Option<NodeId> {
        if !self.open {
            return None;
        }
        if self.index_revision != Some(revision) {
            self.node_index = graph
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id, index))
                .collect();
            self.index_revision = Some(revision);
            self.pages = [0; 5];
            self.inspect_target = None;
        }
        let nodes = IndexedNodes {
            graph,
            indices: &self.node_index,
        };
        let mut open = self.open;
        let mut selected = None;
        egui::Window::new("診断と処理時間")
            .id(egui::Id::new("graph_diagnostics"))
            .open(&mut open)
            .default_width(590.)
            .default_height(460.)
            .min_width(300.)
            .resizable(true)
            .show(ctx, |ui| {
                if stale {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("計算中です。更新後の診断をお待ちください。");
                    });
                    if report.is_some() {
                        ui.label(theme::small(
                            "以下は前回の結果です。ノードへの移動は更新後にできます。",
                        ));
                    }
                    ui.add_space(6.);
                }
                let Some(report) = report else {
                    ui.label(theme::small(
                        "計算が終わると、入力の問題とノードごとの処理時間が表示されます。",
                    ));
                    return;
                };
                let summary = &report.summary;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(status_text(report)).strong().color(
                        if summary.failed_count > 0 || report.graph_error.is_some() {
                            theme::error()
                        } else {
                            theme::ink()
                        },
                    ));
                    ui.label(theme::small(format!(
                        "{} ノード · {:.3} ms",
                        summary.node_count, summary.elapsed_ms
                    )));
                });
                ui.label(theme::small(format!(
                    "計算 {} / 再利用 {} / 無効 {} / 未計算 {}",
                    summary.computed_count,
                    summary.cached_count,
                    summary.disabled_count,
                    summary.unevaluated_count,
                )));
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.timings, false, "入力とエラー");
                    ui.selectable_value(&mut self.timings, true, "処理時間");
                });
                ui.horizontal(|ui| {
                    // Allocate the actual button and spacing first. TextEdit's
                    // desired width excludes its margins: guessing a reservation
                    // could overflow the row and grow this window every frame.
                    let (changed, cleared) = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let cleared =
                                !self.query.is_empty() && ui.small_button("クリア").clicked();
                            if cleared {
                                self.query.clear();
                            }
                            let changed = ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.query)
                                        .id(egui::Id::new("diagnostics_query"))
                                        .hint_text("名前で絞り込む / #123 で ID")
                                        .char_limit(160)
                                        .desired_width(f32::INFINITY),
                                )
                                .changed();
                            (changed, cleared)
                        })
                        .inner;
                    if changed || cleared {
                        self.pages = [0; 5];
                    }
                });
                let filter = NodeFilter::new(&self.query);
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("diagnostics_scroll")
                    .max_height(ui.available_height().max(140.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.timings {
                            selected = show_timings(
                                ui,
                                report,
                                &nodes,
                                stale,
                                &mut self.show_cached,
                                &filter,
                                &mut self.pages[4],
                            );
                        } else {
                            let inspection_start = ui.next_widget_position();
                            let inspected = if !stale && report.graph_error.is_none() {
                                evaluation.and_then(|evaluation| {
                                    show_inspection(
                                        ui,
                                        &nodes,
                                        report,
                                        evaluation,
                                        &mut self.inspect_target,
                                    )
                                })
                            } else {
                                None
                            };
                            let mut requested_inspection = None;
                            selected = show_errors(
                                ui,
                                report,
                                &nodes,
                                stale,
                                &filter,
                                &mut self.pages,
                                &mut requested_inspection,
                            )
                            .or(inspected);
                            if let Some(id) = requested_inspection {
                                self.inspect_target = Some(id);
                                // The result appears above the failure list on the next frame.
                                ui.scroll_to_rect_animation(
                                    egui::Rect::from_min_size(inspection_start, egui::Vec2::ZERO),
                                    Some(egui::Align::TOP),
                                    egui::style::ScrollAnimation::none(),
                                );
                                ui.ctx().request_repaint();
                            }
                        }
                    });
            });
        self.open = open;
        selected
    }
}

/// IDs remain stable through rename/position edits, which do not queue geometry.
/// Rebuild the index only on graph revisions, then read current labels directly.
struct IndexedNodes<'a> {
    graph: &'a Graph,
    indices: &'a BTreeMap<NodeId, usize>,
}

impl IndexedNodes<'_> {
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.indices
            .get(&id)
            .and_then(|index| self.graph.nodes.get(*index))
            .filter(|node| node.id == id)
    }
}

enum NodeFilter {
    All,
    Id(Option<NodeId>),
    Name(String),
}

impl NodeFilter {
    fn new(query: &str) -> Self {
        let query = ui_polish::normalize(query.trim());
        if query.is_empty() {
            Self::All
        } else if let Some(id) = query.strip_prefix('#') {
            Self::Id(id.trim().parse().ok())
        } else {
            Self::Name(query)
        }
    }

    fn matches(&self, node: &NodeRef, nodes: &IndexedNodes<'_>) -> bool {
        match self {
            Self::All => true,
            Self::Id(id) => *id == Some(node.id),
            Self::Name(query) => {
                let name = nodes
                    .node(node.id)
                    .map_or(node.name.as_str(), |node| node.name.as_str());
                ui_polish::normalize(name).contains(query)
            }
        }
    }
}

fn matching_indices<T>(
    items: &[T],
    node: impl Fn(&T) -> &NodeRef,
    nodes: &IndexedNodes<'_>,
    filter: &NodeFilter,
) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| filter.matches(node(item), nodes).then_some(index))
        .collect()
}

fn page_range(count: usize, page: &mut usize) -> std::ops::Range<usize> {
    *page = (*page).min(count.saturating_sub(1) / MAX_VISIBLE_ROWS);
    let start = *page * MAX_VISIBLE_ROWS;
    start..(start + MAX_VISIBLE_ROWS).min(count)
}

fn page_controls(
    ui: &mut egui::Ui,
    id: &'static str,
    page: &mut usize,
    matched: usize,
    total: usize,
) -> std::ops::Range<usize> {
    let range = page_range(matched, page);
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::small(format!("該当 {matched} 件 / 全 {total} 件")));
            if matched > MAX_VISIBLE_ROWS {
                if ui
                    .add_enabled(*page > 0, egui::Button::new("前の100件").small())
                    .clicked()
                {
                    *page -= 1;
                }
                if ui
                    .add_enabled(range.end < matched, egui::Button::new("次の100件").small())
                    .clicked()
                {
                    *page += 1;
                }
                let current = page_range(matched, page);
                ui.label(theme::small(format!(
                    "{}–{} 件目",
                    current.start + 1,
                    current.end
                )));
            }
        });
    });
    page_range(matched, page)
}

fn show_timings(
    ui: &mut egui::Ui,
    report: &DiagnosticReport,
    nodes: &IndexedNodes<'_>,
    stale: bool,
    show_cached: &mut bool,
    filter: &NodeFilter,
    page: &mut usize,
) -> Option<NodeId> {
    ui.label(RichText::new("時間のかかったノード").strong());
    ui.label(theme::small(
        "入力準備・計算・出力検査の実測時間です。部品ノードは内部の処理を含みます。",
    ));
    ui.label(theme::small(
        "割合は非表示のノードも含む、測定済み有効ノードの時間合計に対する値です。CPU 使用率ではありません。",
    ));
    if ui
        .checkbox(show_cached, "キャッシュから再利用したノードも表示")
        .changed()
    {
        *page = 0;
    }
    ui.add_space(5.);
    let mut selected = None;
    let matching: Vec<_> = report
        .hotspots
        .iter()
        .enumerate()
        .filter_map(|(index, hotspot)| {
            ((*show_cached || !hotspot.cached) && filter.matches(&hotspot.node, nodes))
                .then_some(index)
        })
        .collect();
    let range = page_controls(
        ui,
        "hotspot_pages",
        page,
        matching.len(),
        report.hotspots.len(),
    );
    for &index in &matching[range] {
        let hotspot = &report.hotspots[index];
        ui.push_id(("hotspot", hotspot.node.id), |ui| {
            ui.horizontal_wrapped(|ui| {
                if node_link(ui, nodes, &hotspot.node, stale) {
                    selected = Some(hotspot.node.id);
                }
                ui.label(RichText::new(format!("{:.3} ms", hotspot.elapsed_ms)).monospace());
                ui.label(theme::small(format!("{:.1}%", hotspot.share_percent)));
                ui.label(theme::small(if !hotspot.completed {
                    "中断まで"
                } else if hotspot.cached {
                    "再利用"
                } else {
                    "計算"
                }));
            });
        });
    }
    if matching.is_empty() {
        ui.label(theme::small(if report.hotspots.is_empty() {
            "表示できるノードの計測結果はありません。"
        } else if !*show_cached && report.hotspots.iter().all(|hotspot| hotspot.cached) {
            "すべて再利用されました。チェックを付けると取得時間を確認できます。"
        } else {
            "絞り込みに一致するノードはありません。"
        }));
    }
    selected
}

fn status_text(report: &DiagnosticReport) -> &'static str {
    if report.graph_error.is_some() {
        "グラフの接続・構造を確認してください"
    } else if report.summary.cancelled {
        "計算が中断されています"
    } else if !report.summary.complete {
        "まだ計算されていないノードがあります"
    } else if report.summary.failed_count > 0 {
        "入力とエラーの原因候補を確認してください"
    } else {
        "計算エラーはありません"
    }
}

fn show_errors(
    ui: &mut egui::Ui,
    report: &DiagnosticReport,
    nodes: &IndexedNodes<'_>,
    stale: bool,
    filter: &NodeFilter,
    pages: &mut [usize; 5],
    inspect_target: &mut Option<NodeId>,
) -> Option<NodeId> {
    let mut selected = None;
    if let Some(error) = &report.graph_error {
        ui.colored_label(theme::error(), error);
        ui.label(theme::small(
            "グラフ全体を検証できないため、個別ノードへの原因の割り当ては行っていません。",
        ));
    } else if !report.root_failures.is_empty() {
        ui.label(
            RichText::new(format!(
                "最初に確認する原因候補 · {} 件",
                report.root_failures.len()
            ))
            .strong(),
        );
        ui.label(theme::small(
            "接続関係から上流の候補を絞っています。下流ノードにも別の入力問題がある場合があります。",
        ));
        let matching = matching_indices(
            &report.root_failures,
            |failure| &failure.node,
            nodes,
            filter,
        );
        let range = page_controls(
            ui,
            "root_pages",
            &mut pages[0],
            matching.len(),
            report.root_failures.len(),
        );
        for &index in &matching[range] {
            let failure = &report.root_failures[index];
            ui.push_id(("root_error", failure.node.id), |ui| {
                egui::Frame::new()
                    .fill(theme::error_fill())
                    .corner_radius(6)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if node_link(ui, nodes, &failure.node, stale) {
                                selected = Some(failure.node.id);
                            }
                            ui.label(theme::small(format!(
                                "下流のエラー {} ノード",
                                failure.affected_count
                            )));
                            inspect_button(ui, failure.node.id, stale, inspect_target);
                        });
                        ui.label(RichText::new(&failure.message).color(theme::error()));
                        if failure.message_truncated {
                            ui.label(theme::small("長いメッセージの一部を省略しています。"));
                        }
                    });
                ui.add_space(5.);
            });
        }
        if matching.is_empty() {
            ui.label(theme::small("絞り込みに一致する原因候補はありません。"));
        }
    } else if report.summary.failed_count == 0
        && report.summary.complete
        && !report.summary.cancelled
    {
        ui.label("接続されたグラフの計算が完了しています。");
        ui.label(theme::small(
            "形状の正確さや 3D プリント適性は、形状・メッシュの確認機能で確認してください。",
        ));
    }

    if !report.blocked_nodes.is_empty() {
        ui.add_space(8.);
        let matching = matching_indices(
            &report.blocked_nodes,
            |failure| &failure.node,
            nodes,
            filter,
        );
        egui::CollapsingHeader::new(format!(
            "上流にエラーがあるノード · 該当 {} / 全 {} 件",
            matching.len(),
            report.blocked_nodes.len()
        ))
        .id_salt("diagnostics_blocked")
        .show(ui, |ui| {
            let range = page_controls(
                ui,
                "blocked_pages",
                &mut pages[1],
                matching.len(),
                report.blocked_nodes.len(),
            );
            for &index in &matching[range] {
                let failure = &report.blocked_nodes[index];
                if let Some(id) = blocked_failure(ui, report, failure, nodes, stale, inspect_target)
                {
                    selected = Some(id);
                }
            }
            if matching.is_empty() {
                ui.label(theme::small("絞り込みに一致するノードはありません。"));
            }
        });
    }

    for (label, group, page) in [
        ("無効なノード", &report.disabled_nodes, 2),
        ("未計算のノード", &report.unevaluated_nodes, 3),
    ] {
        if !group.is_empty() {
            let matching = matching_indices(group, |node| node, nodes, filter);
            egui::CollapsingHeader::new(format!(
                "{label} · 該当 {} / 全 {} 件",
                matching.len(),
                group.len()
            ))
            .id_salt(("diagnostics_state", label))
            .show(ui, |ui| {
                let range = page_controls(ui, label, &mut pages[page], matching.len(), group.len());
                for &index in &matching[range] {
                    let node = &group[index];
                    if node_link(ui, nodes, node, stale) {
                        selected = Some(node.id);
                    }
                }
                if matching.is_empty() {
                    ui.label(theme::small("絞り込みに一致するノードはありません。"));
                }
            });
        }
    }
    selected
}

fn blocked_failure(
    ui: &mut egui::Ui,
    report: &DiagnosticReport,
    failure: &NodeFailure,
    nodes: &IndexedNodes<'_>,
    stale: bool,
    inspect_target: &mut Option<NodeId>,
) -> Option<NodeId> {
    let mut selected = None;
    ui.push_id(("blocked_error", failure.node.id), |ui| {
        if node_link(ui, nodes, &failure.node, stale) {
            selected = Some(failure.node.id);
        }
        inspect_button(ui, failure.node.id, stale, inspect_target);
        ui.label(theme::small(&failure.message));
        if failure.message_truncated {
            ui.label(theme::small("長いメッセージの一部を省略しています。"));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::small("上流の原因候補:"));
            for id in failure.upstream_roots.iter().take(8) {
                if let Ok(index) = report
                    .root_failures
                    .binary_search_by_key(id, |root| root.node.id)
                    && node_link(ui, nodes, &report.root_failures[index].node, stale)
                {
                    selected = Some(*id);
                }
            }
        });
        if failure.upstream_root_count > failure.upstream_roots.len().min(8) {
            ui.label(theme::small(format!(
                "ほか {} 件の上流候補があります。",
                failure.upstream_root_count - failure.upstream_roots.len().min(8)
            )));
        }
        ui.add_space(6.);
    });
    selected
}

fn inspect_button(ui: &mut egui::Ui, id: NodeId, stale: bool, target: &mut Option<NodeId>) {
    if ui
        .add_enabled(!stale, egui::Button::new("入力の詳細").small())
        .clicked()
    {
        *target = Some(id);
    }
}

/// Both lists are emitted in NodeId order by the existing diagnostics report.
fn failure_for_detail(report: &DiagnosticReport, id: NodeId) -> Option<&NodeFailure> {
    if report.graph_error.is_some() {
        return None;
    }
    [&report.root_failures, &report.blocked_nodes]
        .into_iter()
        .find_map(|failures| {
            failures
                .binary_search_by_key(&id, |failure| failure.node.id)
                .ok()
                .map(|index| &failures[index])
        })
}

/// Narrow presentation-only hints for known kernel messages, not a new error
/// classifier. Do not guess a port for an unknown, truncated or upstream error.
/// Item kernels can prefix their message with the failing Data Tree branch.
fn known_kernel_remedy(failure: &NodeFailure) -> Option<(&'static str, &'static str)> {
    use nodes::model::NodeKind::{Divide, Modulo};

    if failure.message_truncated || failure.upstream_root_count != 0 {
        return None;
    }
    let message = failure
        .message
        .strip_prefix("枝 ")
        .and_then(|branch| branch.split_once(": "))
        .map_or(failure.message.as_str(), |(_, message)| message);
    const NONZERO_REMEDY: &str =
        "0 以外の有限な数値を指定してください。接続時は入力元の値を修正してください。";
    match (failure.node.kind, message) {
        (Divide, "ゼロでは割れません。B を 0 以外にしてください。")
        | (Modulo, "ゼロでの剰余は計算できません。B を 0 以外にしてください。") => {
            Some(("b", NONZERO_REMEDY))
        }
        _ => None,
    }
}

fn show_inspection(
    ui: &mut egui::Ui,
    nodes: &IndexedNodes<'_>,
    report: &DiagnosticReport,
    evaluation: &Evaluation,
    target: &mut Option<NodeId>,
) -> Option<NodeId> {
    let id = (*target)?;
    let node = nodes.node(id)?;
    let failure = failure_for_detail(report, id)?;
    let inputs = inspect_failure_inputs(nodes.graph, evaluation, id)?;
    let mut selected = None;
    ui.push_id(("failure_input_inspection", id), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("入力の確認").strong());
            if node_link(ui, nodes, &NodeRef::from(node), false) {
                selected = Some(id);
            }
            if ui.small_button("閉じる").clicked() {
                *target = None;
            }
        });
        ui.label(theme::small(format!(
            "対象ノード: #{} {} · {}",
            id,
            ui_polish::one_line(&node.name, 80),
            node.kind.spec().label
        )));
        ui.label(RichText::new("原因（計算エラーの原文）").strong());
        ui.colored_label(theme::error(), &failure.message);
        if failure.message_truncated {
            ui.label(theme::small("長いメッセージの一部を省略しています。"));
        }
        if failure.upstream_root_count > 0 {
            ui.label(theme::small(format!(
                "対処方法: 上流の原因候補 {} 件を先に確認してください。このノードに別の問題が残る場合もあります。",
                failure.upstream_root_count
            )));
        } else if let Some((key, remedy)) = known_kernel_remedy(failure)
            && let Some(input) = inputs.iter().find(|input| input.key == key)
        {
            ui.label(format!("対処方法（入力 {}）: {remedy}", input.label));
        } else {
            ui.label(theme::small(
                "対処方法: 下記の入力ごとの確認結果とエラー原文を確認してください。個別の解決方法が分からない場合は、入力や接続を見直してください。",
            ));
        }
        ui.label(theme::small(
            "入力元の実データ（ツリー変換・照合前）です。候補は原因の確定ではありません。",
        ));
        if inputs.is_empty() {
            ui.label(theme::small("公開された入力ポートはありません。"));
        }
        for input in inputs {
            ui.push_id(input.key, |ui| {
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "入力: {} · 必要な型: {}",
                        input.label,
                        input.expected.label()
                    ))
                    .strong(),
                );
                match input.state {
                    InputState::Connected { source, result } => {
                        if let Some(source_node) = nodes.node(source) {
                            if node_link(ui, nodes, &NodeRef::from(source_node), false) {
                                selected = Some(source);
                            }
                        } else {
                            ui.label(format!("入力元 #{source}"));
                        }
                        match result {
                            SourceResult::Available(tree) => {
                                ui.label(theme::small(format!(
                                    "入力元の出力: {} 枝 / {} 要素",
                                    tree.branches.len(),
                                    tree.item_count(),
                                )));
                                if tree.item_count() == 0 {
                                    ui.label(theme::small(
                                        "空のデータです。空の出力自体はエラーではありません。",
                                    ));
                                }
                                egui::CollapsingHeader::new("入力元のデータを見る")
                                    .id_salt("source_values")
                                    .show(ui, |ui| {
                                        data_view::show_tree(ui, tree, "diagnostic_input", 180.);
                                    });
                            }
                            SourceResult::Failed => {
                                ui.colored_label(theme::error(), "入力元が失敗しています。");
                                ui.label(theme::small(
                                    "対処方法: まず入力元のエラーを確認してください。",
                                ));
                            }
                            SourceResult::NotEvaluated => {
                                ui.label(theme::small("入力元の計算結果はまだありません。"));
                                ui.label(theme::small(
                                    "対処方法: 計算の完了後に入力元の結果を確認してください。",
                                ));
                            }
                        }
                    }
                    InputState::LocalNumber(value) => {
                        ui.label(format!("接続なし · 設定値 {value:e}"));
                    }
                    InputState::MissingRequired => {
                        ui.colored_label(theme::error(), "必要な入力が未接続です。");
                        ui.label(theme::small(format!(
                            "対処方法: {} 型を出力する適切なノードを接続してください。",
                            input.expected.label()
                        )));
                    }
                    InputState::OptionalUnconnected => {
                        ui.label(theme::small("任意入力 · 接続なし"));
                    }
                    InputState::ClusterDefault => {
                        ui.label(theme::small("まとめノードの内部既定値を使用します。"));
                    }
                }
                match input.transform {
                    InputTransform::Configured(PortTransform::None) => {}
                    InputTransform::Configured(transform) => {
                        ui.label(theme::small(format!(
                            "ポート変換: {transform:?}（上の表示には未適用）"
                        )));
                    }
                    InputTransform::Invalid => {
                        ui.colored_label(theme::error(), "ポート変換の設定が無効です。");
                        ui.label(theme::small(
                            "対処方法: 入力ポートのツリー変換設定を見直してください。",
                        ));
                    }
                    InputTransform::Custom => {
                        ui.label(theme::small("独自の入力処理を行うノードです。"));
                    }
                }
                show_input_check(ui, input.check);
            });
        }
        ui.separator();
    });
    selected
}

fn show_input_check(ui: &mut egui::Ui, check: InputCheck<'_>) {
    match check {
        InputCheck::Issue { path, index, issue } => {
            if let (Some(path), Some(index)) = (path, index) {
                ui.label(theme::small(format!(
                    "確認位置: {}[{index}]",
                    data_view::path_text(path)
                )));
            }
            let (cause, remedy) = input_issue_details(issue);
            ui.colored_label(theme::error(), format!("確認された問題: {cause}"));
            ui.label(theme::small(format!("対処方法: {remedy}")));
        }
        InputCheck::NoIssueInPreview { limited: true } => {
            ui.label(theme::small(
                "先頭の一部だけを確認しました。残りはデータ表示から確認できます。",
            ));
        }
        InputCheck::NoIssueInPreview { limited: false } => {
            ui.label(theme::small(
                "事前検査で問題は見つかりませんでした。計算の成功を保証するものではありません。",
            ));
        }
        InputCheck::NotChecked => {}
    }
}

fn input_issue_details(issue: InputIssue) -> (String, String) {
    match issue {
        InputIssue::TypeMismatch(actual) => (
            format!("必要な型と異なります（現在の型: {}）。", actual.label()),
            "入力元または型変換ノードを確認してください。".into(),
        ),
        InputIssue::NonFinite => (
            "数値が有限ではありません。".into(),
            "有限な数値を指定してください。".into(),
        ),
        InputIssue::OutOfRange { value, min, max } => (
            format!("値 {value:e} が許容範囲外です。"),
            format!("{min:e} 〜 {max:e} の範囲にしてください。"),
        ),
        InputIssue::NonInteger(value) => (
            format!("値 {value:e} が整数ではありません。"),
            "整数を指定してください。".into(),
        ),
    }
}

fn node_link(ui: &mut egui::Ui, nodes: &IndexedNodes<'_>, node: &NodeRef, stale: bool) -> bool {
    // Name-only edits deliberately do not rerun geometry, so read the live label.
    let current = nodes.node(node.id);
    let name = current.map_or(node.name.as_str(), |node| node.name.as_str());
    let short = ui_polish::one_line(name, 32);
    ui.add_enabled(
        !stale && current.is_some(),
        egui::Button::new(format!("#{:02} {short}  ↗", node.id)).small(),
    )
    .on_hover_text(format!(
        "{name} · {}\nキャンバスで選択して表示",
        node.kind.spec().label
    ))
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{diagnostics::diagnose, engine::Evaluator, model::NodeKind};

    #[test]
    fn actual_error_detail_identifies_divisor_and_blocked_input_then_recovers() {
        let mut graph = Graph::default();
        let root = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
        let blocked = graph.add(NodeKind::Add, [200., 0.]).unwrap();
        let healthy = graph.add(NodeKind::Number, [400., 0.]).unwrap();
        graph.node_mut(root).unwrap().params.insert("b".into(), 0.);
        graph.connect(root, blocked, "a").unwrap();
        let mut evaluator = Evaluator::default();
        let evaluation = evaluator.evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        let root_failure = failure_for_detail(&report, root).unwrap();
        assert_eq!(root_failure.node.id, root);
        assert!(root_failure.message.contains("ゼロでは割れません"));
        let (key, remedy) = known_kernel_remedy(root_failure).unwrap();
        assert_eq!(key, "b");
        assert!(remedy.contains("0 以外"));
        let inputs = inspect_failure_inputs(&graph, &evaluation, root).unwrap();
        let divisor = inputs.iter().find(|input| input.key == key).unwrap();
        assert!(!divisor.label.is_empty());
        assert!(matches!(divisor.state, InputState::LocalNumber(value) if value == 0.));

        let blocked_failure = failure_for_detail(&report, blocked).unwrap();
        assert_eq!(blocked_failure.upstream_roots, vec![root]);
        assert!(known_kernel_remedy(blocked_failure).is_none());
        let inputs = inspect_failure_inputs(&graph, &evaluation, blocked).unwrap();
        let input = inputs.iter().find(|input| input.key == "a").unwrap();
        assert!(!input.label.is_empty());
        assert!(matches!(
            input.state,
            InputState::Connected {
                source,
                result: SourceResult::Failed,
            } if source == root
        ));
        assert!(failure_for_detail(&report, healthy).is_none());

        graph.node_mut(root).unwrap().params.insert("b".into(), 1.);
        let repaired = evaluator.evaluate(&graph, &|| false);
        let repaired_report = diagnose(&graph, &repaired);
        assert!(failure_for_detail(&repaired_report, root).is_none());
        assert!(failure_for_detail(&repaired_report, blocked).is_none());
    }

    #[test]
    fn unknown_or_truncated_errors_never_get_a_guessed_port() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let mut report = diagnose(&graph, &evaluation);
        let mut failure = failure_for_detail(&report, id).unwrap().clone();
        failure.message_truncated = true;
        assert!(known_kernel_remedy(&failure).is_none());
        failure.message_truncated = false;
        failure.message = "未知のエラー: ゼロでは割れません".into();
        assert!(known_kernel_remedy(&failure).is_none());
        failure.message =
            "枝 {0}: ゼロでの剰余は計算できません。B を 0 以外にしてください。".into();
        assert!(known_kernel_remedy(&failure).is_none());
        failure.node.kind = NodeKind::Modulo;
        assert_eq!(known_kernel_remedy(&failure).unwrap().0, "b");
        report.graph_error = Some("グラフ構造のエラー".into());
        assert!(failure_for_detail(&report, id).is_none());
    }

    #[test]
    fn actual_missing_input_remains_an_input_observation() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Move, [0.; 2]).unwrap();
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        let failure = failure_for_detail(&report, id).unwrap();
        assert!(!failure.message.is_empty());
        let inputs = inspect_failure_inputs(&graph, &evaluation, id).unwrap();
        let missing = inputs
            .iter()
            .find(|input| matches!(input.state, InputState::MissingRequired))
            .unwrap();
        assert!(!missing.label.is_empty());
        assert!(known_kernel_remedy(failure).is_none());
    }

    #[test]
    fn input_issue_details_separate_observation_and_remedy() {
        use nodes::model::DataType;

        let fixtures = [
            (
                InputIssue::TypeMismatch(DataType::Number),
                "必要な型",
                "入力元",
            ),
            (InputIssue::NonFinite, "有限ではありません", "有限な数値"),
            (
                InputIssue::OutOfRange {
                    value: 12.,
                    min: 0.,
                    max: 10.,
                },
                "許容範囲外",
                "範囲",
            ),
            (
                InputIssue::NonInteger(0.5),
                "整数ではありません",
                "整数を指定",
            ),
        ];
        for (issue, cause_fragment, remedy_fragment) in fixtures {
            let (cause, remedy) = input_issue_details(issue);
            assert!(cause.contains(cause_fragment), "{cause}");
            assert!(remedy.contains(remedy_fragment), "{remedy}");
        }
    }

    #[test]
    fn nonempty_filter_does_not_expand_the_window_each_frame() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        let mut window = DiagnosticsWindow {
            open: true,
            query: format!("#{id}"),
            ..Default::default()
        };
        let mut widths = Vec::new();
        for frame in 0..60 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1364., 920.),
                )),
                time: Some(frame as f64 / 60.),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                window.show(ctx, Some(&report), Some(&evaluation), &graph, false, 1);
            });
            widths.push(ctx.memory(|memory| {
                memory
                    .area_rect(egui::Id::new("graph_diagnostics"))
                    .unwrap()
                    .width()
            }));
        }
        assert!(
            widths
                .iter()
                .all(|width| width.is_finite() && *width <= 650.)
        );
        let settled = &widths[10..];
        let min = settled.iter().copied().fold(f32::INFINITY, f32::min);
        let max = settled.iter().copied().fold(0., f32::max);
        assert!(max - min <= 1., "window kept growing: {widths:?}");
    }

    #[test]
    fn incomplete_or_cancelled_results_never_display_success() {
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let mut evaluation = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            status_text(&diagnose(&graph, &evaluation)),
            "計算エラーはありません"
        );
        evaluation.outputs.clear();
        assert_eq!(
            status_text(&diagnose(&graph, &evaluation)),
            "まだ計算されていないノードがあります"
        );
        evaluation.cancelled = true;
        assert_eq!(
            status_text(&diagnose(&graph, &evaluation)),
            "計算が中断されています"
        );
    }

    #[test]
    fn cached_node_lookup_keeps_live_names_and_rejects_reordered_indices() {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.add(NodeKind::Number, [200., 0.]).unwrap();
        let indices = BTreeMap::from([(first, 0)]);
        graph.nodes[0].name = "変更後の名前".into();
        assert_eq!(
            IndexedNodes {
                graph: &graph,
                indices: &indices
            }
            .node(first)
            .unwrap()
            .name,
            "変更後の名前"
        );
        graph.nodes.swap(0, 1);
        assert!(
            IndexedNodes {
                graph: &graph,
                indices: &indices
            }
            .node(first)
            .is_none()
        );
    }

    #[test]
    fn the_101st_root_is_reachable_by_page_and_exact_id_filter() {
        let mut graph = Graph::default();
        for _ in 0..101 {
            let id = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
            graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        }
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        assert_eq!(report.root_failures.len(), 101);
        let indices = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect();
        let nodes = IndexedNodes {
            graph: &graph,
            indices: &indices,
        };
        let matching = matching_indices(
            &report.root_failures,
            |failure| &failure.node,
            &nodes,
            &NodeFilter::All,
        );
        let mut page = 1;
        let range = page_range(matching.len(), &mut page);
        assert_eq!(range, 100..101);
        assert_eq!(report.root_failures[matching[range.start]].node.id, 100);
        let filtered = matching_indices(
            &report.root_failures,
            |failure| &failure.node,
            &nodes,
            &NodeFilter::new("＃１００"),
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(report.root_failures[filtered[0]].node.id, 100);
        assert_eq!(page_range(filtered.len(), &mut page), 0..1);
        assert_eq!(page, 0);
        assert_eq!(page_range(0, &mut page), 0..0);
    }

    #[test]
    fn name_filter_uses_live_renames_without_new_diagnosis() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
        graph.nodes[0].params.insert("b".into(), 0.);
        graph.nodes[0].name = "Before Rename".into();
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        let indices = BTreeMap::from([(id, 0)]);
        graph.nodes[0].name = "After カナ".into();
        let nodes = IndexedNodes {
            graph: &graph,
            indices: &indices,
        };
        let find = |query: &str| {
            matching_indices(
                &report.root_failures,
                |failure| &failure.node,
                &nodes,
                &NodeFilter::new(query),
            )
        };
        assert!(find("Before").is_empty());
        assert_eq!(find("AFTER かな"), vec![0]);
        assert!(find("#invalid").is_empty());
    }
}
