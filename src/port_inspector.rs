//! Separate experimental viewer; does not enter the normal editor/history/save paths.
use eframe::egui::{self, Color32, RichText};
use nodes::engine::NodeTiming;
use nodes::model::{DataType, NodeId, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, declared_outputs};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const MAX_ROWS: usize = 128;
// u64 can be written with up to 20 decimal digits, plus '#' and the
// optional ASCII '+' accepted by the existing parser. Leave one extra
// character in the widget to distinguish truncation from a complete ID.
const MAX_FOCUS_QUERY_CHARS: usize = 22;

const MAX_TARGETS: usize = 6;
const PREVIEW: usize = 6;
type Summaries = BTreeMap<PortRef, Preview>;
const BRANCHES: usize = 4;
// A session keeps bounded text only, never the evaluator's geometry or trees.
// Charge every branch, path component and leaf against the shared budget.
const DETAIL_CELLS: usize = 32_768;
const DETAIL_PAGE: usize = 50;
const CANCELLED: &str = "計算を停止しました。途中の結果は表示しません。";

// Accept Japanese full-width ID notation without broad Unicode normalization
// (which would also turn such things as circled digits into other node IDs).
fn parse_focus_node_number(query: &str) -> Option<NodeId> {
    let trimmed = query.trim();
    let number = trimmed.strip_prefix(['#', '＃']).unwrap_or(trimmed);
    if number.is_ascii() {
        return number.parse().ok();
    }
    let folded: String = number
        .chars()
        .map(|ch| match ch {
            '０'..='９' => char::from(b'0' + (ch as u32 - '０' as u32) as u8),
            _ => ch,
        })
        .collect();
    folded.parse().ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputState {
    Missing,
    Ready,
    Empty,
    Error,
}
impl OutputState {
    fn label(self) -> &'static str {
        match self {
            Self::Missing => "未計算",
            Self::Ready => "計算済み",
            Self::Empty => "空の結果",
            Self::Error => "エラー",
        }
    }
}

struct DetailTree {
    cells: usize,
    branches: Vec<(String, Vec<String>)>,
    // Full Path components are optional metadata charged after all visual
    // details. Never retain evaluator trees or allocate a full formatted copy.
    exact_paths: BTreeMap<(usize, usize), Box<[u32]>>,
}

impl DetailTree {
    fn keep_exact_paths(&mut self, remaining: &mut usize) {
        self.exact_paths.retain(|_, indices| {
            let cost = indices.len().saturating_add(1);
            if cost > *remaining {
                return false;
            }
            *remaining -= cost;
            true
        });
    }
}

struct Preview {
    headline: String,
    paths: Vec<String>,
    state: OutputState,
    kinds: Vec<DataType>,
    timing: Option<NodeTiming>,
    detail: Option<DetailTree>,
}
impl Preview {
    fn message(headline: String) -> Self {
        Self {
            headline,
            paths: Vec::new(),
            state: OutputState::Missing,
            kinds: Vec::new(),
            timing: None,
            detail: None,
        }
    }

    fn metadata(&self, declared: DataType) -> String {
        let actual = if self.kinds.is_empty() {
            "値なし / 不明".into()
        } else {
            self.kinds
                .iter()
                .map(|kind| kind.label())
                .collect::<Vec<_>>()
                .join(" / ")
        };
        let time = self.timing.map_or_else(
            || "未取得".into(),
            |t| {
                format!(
                    "{:.3} ms ({})",
                    t.elapsed_ms,
                    if t.cached { "再利用" } else { "処理" }
                )
            },
        );
        format!(
            "登録型: {} · 実データ型: {}\n状態: {} · 端子結果の処理時間: {}",
            declared.label(),
            actual,
            self.state.label(),
            time
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Trace {
    from: PortRef,
    to: NodeId,
    input: String,
}
#[cfg(test)]
fn receiver_widget_key(trace: &Trace) -> egui::Id {
    egui::Id::new(("wired-receiver-test-id", trace.from, trace.to, &trace.input))
}

#[derive(Debug)]
struct Receiver {
    trace: Trace,
    title: String,
}
#[derive(Debug)]
struct Row {
    endpoint: PortRef,
    port_label: &'static str,
    declared_kind: DataType,
    title: String,
    receivers: Vec<Receiver>,
    total_receivers: usize,
    receiver_page: usize,
}
impl Row {
    fn heading(&self) -> String {
        format!(
            "出力 {} [{}] · #{}",
            self.port_label, self.endpoint.port, self.endpoint.node
        )
    }
}
struct PreviewWatch {
    stop: Arc<AtomicBool>,
    until: Instant,
}

impl solidcraft_kernel::watch::Watch for PreviewWatch {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Instant::now() >= self.until
    }

    fn progress(&self, _: &'static str, _: usize, _: usize) {}
}

struct Job {
    requested: Vec<PortRef>,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Summaries, String>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
enum FocusAction {
    Apply(String),
    Clear,
}
struct Inspector {
    document: Result<Arc<PortProject>, String>,
    rows: Vec<Row>,
    total_rows: usize,
    wired_rows: usize,
    job: Option<Job>,
    results: Option<Result<(), String>>,
    published: Summaries,
    trace: Option<Trace>,
    filter_text: String,
    focused_node: Option<NodeId>,
    filter_error: Option<&'static str>,
    focus_action: Option<FocusAction>,
    detail_endpoint: Option<PortRef>,
    detail_branch: usize,
    detail_page: usize,
    detail_scroll_context: Option<(PortRef, usize, usize)>,
}
// Look up only the authored declaration at this exact endpoint. No result,
// wire or evaluation state participates in the tooltip.
// Borrows only the job field, so UI closures can still update other fields.
fn job_is_pending(job: &Option<Job>, endpoint: PortRef) -> bool {
    job.as_ref()
        .is_some_and(|job| job.requested.contains(&endpoint))
}

fn output_declaration(document: Option<&PortProject>, endpoint: PortRef) -> Option<String> {
    let node = document?.project.graph.node(endpoint.node)?;
    Some(crate::output_port_metadata::tooltip(
        node.kind,
        endpoint.port,
    ))
}

fn clip(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(100).collect()
}
impl Inspector {
    fn new(document: Result<PortProject, String>) -> Self {
        let (rows, total_rows, wired_rows) = Self::collect_rows(document.as_ref().ok(), None);
        Self {
            document: document.map(Arc::new),
            rows,
            total_rows,
            wired_rows,
            job: None,
            results: None,
            published: BTreeMap::new(),
            trace: None,
            filter_text: String::new(),
            focused_node: None,
            filter_error: None,
            focus_action: None,
            detail_endpoint: None,
            detail_branch: 0,
            detail_page: 0,
            detail_scroll_context: None,
        }
    }

    fn collect_rows(
        document: Option<&PortProject>,
        focused: Option<NodeId>,
    ) -> (Vec<Row>, usize, usize) {
        let (mut rows, mut total_rows, mut wired_rows) = (Vec::new(), 0, 0);
        if let Some(doc) = document {
            let nodes: BTreeMap<_, _> = doc.project.graph.nodes.iter().map(|n| (n.id, n)).collect();
            let mut counts = BTreeMap::new();
            for w in doc
                .wires
                .iter()
                .filter(|w| w.from.port != 0 && focused.is_none_or(|id| w.from.node == id))
            {
                *counts.entry(w.from).or_insert(0usize) += 1;
            }
            let mut wired = Vec::new();
            let mut unwired = Vec::new();
            for n in doc
                .project
                .graph
                .nodes
                .iter()
                .filter(|n| focused.is_none_or(|id| n.id == id))
            {
                for out in declared_outputs(n.kind).into_iter().filter(|p| p.id != 0) {
                    total_rows += 1;
                    let endpoint = PortRef {
                        node: n.id,
                        port: out.id,
                    };
                    let total = counts.get(&endpoint).copied().unwrap_or_default();
                    let bucket = if total > 0 {
                        wired_rows += 1;
                        &mut wired
                    } else {
                        &mut unwired
                    };
                    if bucket.len() < MAX_ROWS {
                        bucket.push((n, out.label, out.kind, endpoint, total));
                    }
                }
            }
            let mut selected = BTreeMap::new();
            for (n, port_label, declared_kind, endpoint, total_receivers) in
                wired.into_iter().chain(unwired).take(MAX_ROWS)
            {
                selected.insert(endpoint, rows.len());
                rows.push(Row {
                    endpoint,
                    port_label,
                    declared_kind,
                    title: format!(
                        "{} #{} · {} [{}]",
                        clip(&n.name),
                        n.id,
                        port_label,
                        endpoint.port
                    ),
                    receivers: Vec::new(),
                    total_receivers,
                    receiver_page: 0,
                });
            }
            for w in &doc.wires {
                if let Some(&index) = selected.get(&w.from) {
                    let items = &mut rows[index].receivers;
                    if items.len() < MAX_TARGETS
                        && let Some(target) = nodes.get(&w.to)
                    {
                        items.push(Receiver {
                            trace: Trace {
                                from: w.from,
                                to: w.to,
                                input: w.input.clone(),
                            },
                            title: clip(&target.name),
                        });
                    }
                }
            }
        }
        (rows, total_rows, wired_rows)
    }

    fn set_receiver_page(&mut self, endpoint: PortRef, page: usize) {
        let Ok(doc) = &self.document else {
            return;
        };
        let Some(row) = self.rows.iter_mut().find(|row| row.endpoint == endpoint) else {
            return;
        };
        let pages = row.total_receivers.div_ceil(MAX_TARGETS).max(1);
        let page = page.min(pages - 1);
        if page == row.receiver_page {
            return;
        }
        row.receiver_page = page;
        row.receivers = doc
            .wires
            .iter()
            .filter(|wire| wire.from == endpoint)
            .skip(page * MAX_TARGETS)
            .take(MAX_TARGETS)
            .filter_map(|wire| {
                let target = doc.project.graph.node(wire.to)?;
                Some(Receiver {
                    trace: Trace {
                        from: wire.from,
                        to: wire.to,
                        input: wire.input.clone(),
                    },
                    title: clip(&target.name),
                })
            })
            .collect();
        // A trace on another output remains selected; never show an invisible trace on this one.
        if self.trace.as_ref().is_some_and(|trace| {
            trace.from == endpoint
                && !row
                    .receivers
                    .iter()
                    .any(|receiver| &receiver.trace == trace)
        }) {
            self.trace = None;
        }
    }

    fn set_focus_filter(&mut self, requested: Option<NodeId>) {
        if self.job.is_some() || requested == self.focused_node {
            return;
        }
        let Ok(doc) = &self.document else {
            return;
        };
        if let Some(id) = requested {
            let Some(node) = doc.project.graph.node(id) else {
                self.filter_error = Some("その番号のノードはありません。");
                return;
            };
            if !declared_outputs(node.kind)
                .into_iter()
                .any(|port| port.id != 0)
            {
                self.filter_error = Some("このノードには複数の出力がありません。");
                return;
            }
        }
        let (rows, total, wired) = Self::collect_rows(Some(doc.as_ref()), requested);
        let visible: std::collections::BTreeSet<_> = rows.iter().map(|r| r.endpoint).collect();
        self.published.retain(|id, _| visible.contains(id));
        if self
            .detail_endpoint
            .is_some_and(|id| !visible.contains(&id))
        {
            self.detail_endpoint = None;
        }
        // A scope change can retain the selected source without retaining its row.
        // Restore only the selected connection's page, not other rows' pagination.
        let trace_page = self.trace.as_ref().and_then(|trace| {
            self.rows
                .iter()
                .find(|row| row.endpoint == trace.from)
                .map(|row| (row.endpoint, row.receiver_page))
        });
        self.rows = rows;
        if let Some((endpoint, page)) = trace_page
            && visible.contains(&endpoint)
        {
            self.set_receiver_page(endpoint, page);
        }
        self.trace = self.trace.take().filter(|trace| {
            self.rows.iter().any(|row| {
                row.endpoint == trace.from
                    && row
                        .receivers
                        .iter()
                        .any(|receiver| receiver.trace == *trace)
            })
        });
        self.total_rows = total;
        self.wired_rows = wired;
        self.results = None;
        self.focused_node = requested;
        self.filter_error = None;
    }

    #[cfg(test)]
    fn apply_focus_text(&mut self) {
        self.apply_focus_query(&self.filter_text.clone());
    }

    fn apply_focus_query(&mut self, query: &str) {
        // Check the raw edit, not its trimmed form: a sentinel may be white space.
        // Do not feed a truncated sentinel prefix to NodeId or clear the old scope.
        if query.chars().take(MAX_FOCUS_QUERY_CHARS + 1).count() > MAX_FOCUS_QUERY_CHARS {
            self.filter_error = Some("ノード番号が長すぎます。");
            return;
        }
        let t = query.trim();
        if t.is_empty() {
            self.filter_error = None;
            self.set_focus_filter(None);
            return;
        }
        match parse_focus_node_number(t) {
            Some(id) => {
                self.filter_error = None;
                self.set_focus_filter(Some(id));
            }
            None => self.filter_error = Some("ノード番号を数字で入力してください。"),
        }
    }
    fn wired_requests(&self) -> Vec<PortRef> {
        self.rows
            .iter()
            .filter(|r| r.total_receivers != 0)
            .map(|r| r.endpoint)
            .collect()
    }

    fn start(&mut self, ctx: &egui::Context, ids: Vec<PortRef>) {
        let Ok(doc) = &self.document else {
            return;
        };
        if ids.is_empty() || self.job.is_some() || self.focus_action.is_some() {
            return;
        }
        let doc = doc.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.results = None;
        // This inspector owns an immutable document. While evaluation is
        // pending, painting hides its old values; retain those complete values
        // if a refresh is cancelled or fails.
        let requested = ids.clone();
        let started = std::thread::Builder::new()
            .name("nodes-port-inspector".into())
            .spawn(move || {
                let watch = Arc::new(PreviewWatch {
                    stop: signal,
                    until: Instant::now() + Duration::from_secs(10),
                });
                let cancel = || solidcraft_kernel::watch::Watch::cancelled(watch.as_ref());
                let result = PortEvaluator::default()
                    .evaluate_preview(&doc, &ids, watch.clone())
                    .and_then(|e| {
                        if cancel() || e.cancelled {
                            return Err(CANCELLED.into());
                        }
                        let mut remaining = DETAIL_CELLS;
                        let mut next = BTreeMap::new();
                        for id in ids {
                            if cancel() {
                                return Err(CANCELLED.into());
                            }
                            let summary = summarize_port(
                                e.outputs.get(&id),
                                e.timings.get(&id).copied(),
                                &mut remaining,
                            );
                            next.insert(id, summary);
                        }
                        for (id, preview) in &mut next {
                            if cancel() {
                                return Err(CANCELLED.into());
                            }
                            let (Some(detail), Some(Ok(tree))) =
                                (preview.detail.as_mut(), e.outputs.get(id))
                            else {
                                continue;
                            };
                            keep_exact_path_values(detail, tree, &mut remaining);
                        }
                        if cancel() {
                            return Err(CANCELLED.into());
                        }
                        Ok(next)
                    });
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        if started.is_ok() {
            self.job = Some(Job {
                requested,
                cancel: stop,
                result: rx,
            });
        } else {
            self.results = Some(Err("計算を開始できませんでした。".into()));
        }
    }
    fn poll_job(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let cancelled = job.cancel.load(Ordering::Relaxed);
        let result = match job.result.try_recv() {
            // A cancellation processed before publication wins even if the worker
            // already queued a complete result. Wait for its channel before
            // permitting another evaluation, so repeated clicks cannot overlap.
            Ok(_) | Err(mpsc::TryRecvError::Disconnected) if cancelled => Err(CANCELLED.into()),
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("計算が終了しました。結果はありません。".into())
            }
            Err(mpsc::TryRecvError::Empty) => return,
        };
        self.results = Some(result.map(|mut next| {
            // Prioritize new detail pages; old headline/type/timing stay visible
            // even if their optional detail text must be released.
            let mut remaining = DETAIL_CELLS.saturating_sub(detail_cost(&next));
            for (endpoint, previous) in &mut self.published {
                if next.contains_key(endpoint) {
                    continue;
                }
                if let Some(detail) = &previous.detail {
                    if detail.cells <= remaining {
                        remaining -= detail.cells;
                    } else {
                        previous.detail = None;
                    }
                }
            }
            // All visual pages get their original priority. Spend only
            // the remaining budget on clipboard metadata, newest batch first.
            for detail in next.values_mut().filter_map(|v| v.detail.as_mut()) {
                detail.keep_exact_paths(&mut remaining);
            }
            for (id, previous) in &mut self.published {
                if !next.contains_key(id)
                    && let Some(detail) = previous.detail.as_mut()
                {
                    detail.keep_exact_paths(&mut remaining);
                }
            }
            self.published.extend(next);
        }));
        self.job = None;
    }

    fn is_pending(&self, endpoint: PortRef) -> bool {
        job_is_pending(&self.job, endpoint)
    }

    fn open_detail(&mut self, endpoint: PortRef) {
        self.detail_endpoint = Some(endpoint);
        self.detail_branch = 0;
        self.detail_page = 0;
        self.detail_scroll_context = None;
    }

    fn show_detail(&mut self, ctx: &egui::Context) {
        let Some(endpoint) = self.detail_endpoint else {
            return;
        };
        let Some(row) = self.rows.iter().find(|row| row.endpoint == endpoint) else {
            self.detail_endpoint = None;
            self.detail_scroll_context = None;
            return;
        };
        let mut open = true;
        let mut branch = self.detail_branch;
        let mut page = self.detail_page;
        let mut scroll_context = self.detail_scroll_context;
        egui::Window::new("出力の詳細")
            .id(egui::Id::new("port_observation_detail"))
            .open(&mut open)
            .default_width(380.)
            .show(ctx, |ui| {
                ui.label(RichText::new(row.heading()).strong());
                if self.is_pending(endpoint) {
                    ui.label(format!("登録型: {}", row.declared_kind.label()));
                    ui.label("計算中");
                    return;
                }
                let Some(result) = self.published.get(&endpoint) else {
                    ui.label(format!("登録型: {}", row.declared_kind.label()));
                    ui.label("未計算");
                    return;
                };
                ui.label(result.metadata(row.declared_kind));
                ui.label("時間は観測 API の処理・取得時間です。共有演算の合計時間ではありません。");
                ui.label(&result.headline);
                if let Some(detail) = &result.detail {
                    let count = detail.branches.len();
                    if count == 0 {
                        ui.label("枝はありません。");
                        return;
                    }
                    branch = branch.min(count - 1);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(branch > 0, egui::Button::new("前の枝"))
                            .clicked()
                        {
                            branch -= 1;
                            page = 0;
                        }
                        let mut number = branch + 1;
                        if ui
                            .add(
                                egui::DragValue::new(&mut number)
                                    .range(1..=count)
                                    .prefix("枝 ")
                                    .suffix(format!(" / {count}")),
                            )
                            .changed()
                        {
                            branch = number - 1;
                            page = 0;
                        }
                        if ui
                            .add_enabled(branch + 1 < count, egui::Button::new("次の枝"))
                            .clicked()
                        {
                            branch += 1;
                            page = 0;
                        }
                    });
                    let (path, values) = &detail.branches[branch];
                    ui.label(format!("{} · {} 個", path, values.len()));
                    let pages = values.len().div_ceil(DETAIL_PAGE).max(1);
                    page = page.min(pages - 1);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(page > 0, egui::Button::new("前の値"))
                            .clicked()
                        {
                            page -= 1;
                        }
                        let mut number = page + 1;
                        if ui
                            .add(
                                egui::DragValue::new(&mut number)
                                    .range(1..=pages)
                                    .prefix("値のページ ")
                                    .suffix(format!(" / {pages}")),
                            )
                            .changed()
                        {
                            page = number - 1;
                        }
                        if ui
                            .add_enabled(page + 1 < pages, egui::Button::new("次の値"))
                            .clicked()
                        {
                            page += 1;
                        }
                    });
                    let current_scroll = (endpoint, branch, page);
                    let mut values_scroll = egui::ScrollArea::vertical()
                        .id_salt("port_observation_values")
                        .max_height(260.);
                    if scroll_context != Some(current_scroll) {
                        // A new branch/page starts at its first value; idle
                        // frames and scrolling within that page keep their offset.
                        values_scroll = values_scroll.vertical_scroll_offset(0.);
                    }
                    scroll_context = Some(current_scroll);
                    values_scroll.show(ui, |ui| {
                        if values.is_empty() {
                            ui.label("空枝（0 個）");
                        }
                        for index in detail_range(values.len(), page) {
                            if let Some(indices) = detail.exact_paths.get(&(branch, index)) {
                                ui.push_id((endpoint.node, endpoint.port, branch, index), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(format!("[{index}] {}", values[index]));
                                        if ui.small_button("パスをコピー").clicked() {
                                            ctx.copy_text(nodes::data_tree::path_text(indices));
                                        }
                                    });
                                });
                            } else {
                                ui.label(format!("[{index}] {}", values[index]));
                            }
                        }
                    });
                } else if matches!(result.state, OutputState::Ready | OutputState::Empty) {
                    ui.label("詳細ページは保持上限のため省略。短いプレビューのみ表示します。");
                    for path in &result.paths {
                        ui.label(path);
                    }
                }
            });
        self.detail_branch = branch;
        self.detail_page = page;
        self.detail_scroll_context = scroll_context;
        if !open {
            self.detail_endpoint = None;
            self.detail_scroll_context = None;
        }
    }
}

fn detail_range(count: usize, page: usize) -> std::ops::Range<usize> {
    let start = page.saturating_mul(DETAIL_PAGE).min(count);
    start..start.saturating_add(DETAIL_PAGE).min(count)
}

fn detail_cost(summaries: &Summaries) -> usize {
    summaries
        .values()
        .filter_map(|preview| preview.detail.as_ref())
        .fold(0usize, |total, detail| total.saturating_add(detail.cells))
}

fn keep_exact_path_values(detail: &mut DetailTree, tree: &Tree, remaining: &mut usize) {
    for (branch, values) in tree.branches.values().enumerate() {
        for (index, value) in values.iter().enumerate() {
            let Value::Path(indices) = value else {
                continue;
            };
            if indices.len() > PATH_PREVIEW_DEPTH && indices.len() <= nodes::data_tree::MAX_DEPTH {
                let cost = indices.len() + 1;
                if cost <= *remaining {
                    *remaining -= cost;
                    detail
                        .exact_paths
                        .insert((branch, index), indices.clone().into_boxed_slice());
                }
            }
        }
    }
}

const PATH_PREVIEW_DEPTH: usize = 12;

fn bounded_path_text(path: &[u32]) -> String {
    let mut text = nodes::data_tree::path_text(&path[..path.len().min(PATH_PREVIEW_DEPTH)]);
    if path.len() > PATH_PREVIEW_DEPTH {
        text.pop();
        text.push_str(";…}");
    }
    text
}

fn preview_path_item(path: &[u32]) -> String {
    format!("パス {}", bounded_path_text(path))
}

fn detail_value(value: &Value) -> String {
    match value {
        Value::Number(n) => preview_number(*n),
        Value::Point(p) => format!(
            "({}, {}, {})",
            preview_number(p[0]),
            preview_number(p[1]),
            preview_number(p[2])
        ),
        Value::Path(path) => preview_path_item(path),
        _ => value.kind().label().into(),
    }
}

fn summarize_port(
    output: Option<&Result<Tree, String>>,
    timing: Option<NodeTiming>,
    remaining: &mut usize,
) -> Preview {
    let mut preview = match output {
        Some(Ok(tree)) => {
            let mut preview = describe(tree);
            let cells = tree.branches.iter().fold(0usize, |total, (path, values)| {
                total
                    .saturating_add(1)
                    .saturating_add(path.len())
                    .saturating_add(values.len())
            });
            if cells <= *remaining {
                *remaining -= cells;
                preview.detail = Some(DetailTree {
                    cells,
                    exact_paths: BTreeMap::new(),
                    branches: tree
                        .branches
                        .iter()
                        .map(|(path, values)| {
                            (
                                nodes::data_tree::path_text(path),
                                values.iter().map(detail_value).collect(),
                            )
                        })
                        .collect(),
                });
            }
            preview
        }
        Some(Err(error)) => {
            let mut preview = Preview::message(format!("エラー: {}", clip(error)));
            preview.state = OutputState::Error;
            preview
        }
        None => Preview::message("結果がありません".into()),
    };
    if output.is_some() {
        preview.timing = timing.filter(|t| t.elapsed_ms.is_finite() && t.elapsed_ms >= 0.);
    }
    preview
}

fn preview_number(n: f64) -> String {
    let magnitude = n.abs();
    if magnitude != 0.0 && !(1e-6..1e10).contains(&magnitude) {
        format!("{n:e}")
    } else {
        n.to_string()
    }
}
fn describe(tree: &Tree) -> Preview {
    let mut paths = Vec::new();
    for (path, items) in tree.branches.iter().take(BRANCHES) {
        let header = bounded_path_text(path);
        if items.is_empty() {
            paths.push(format!("{header}  空"));
            continue;
        }
        let vals = items
            .iter()
            .take(PREVIEW)
            .map(|val| match val {
                Value::Number(n) => preview_number(*n),
                Value::Path(path) => preview_path_item(path),
                _ => val.kind().label().to_owned(),
            })
            .collect::<Vec<_>>();
        paths.push(format!(
            "{header}  {} 個  |  [{}{}]",
            items.len(),
            vals.join(", "),
            if items.len() > PREVIEW { ", …" } else { "" }
        ));
    }
    if tree.branches.len() > BRANCHES {
        paths.push(format!("ほか {} 枝", tree.branches.len() - BRANCHES));
    }
    let items = tree.item_count();
    let mut kinds = Vec::new();
    for value in tree.branches.values().flatten() {
        let kind = value.kind();
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    Preview {
        headline: format!("{} 枝 · {} 個", tree.branches.len(), items),
        paths,
        state: if items == 0 {
            OutputState::Empty
        } else {
            OutputState::Ready
        },
        kinds,
        timing: None,
        detail: None,
    }
}
impl eframe::App for Inspector {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Commit a UI scope change before painting any widget so title, rows,
        // errors and button states all describe either the old or new scope.
        if self.job.is_none()
            && let Some(action) = self.focus_action.take()
        {
            match action {
                FocusAction::Apply(query) => self.apply_focus_query(&query),
                FocusAction::Clear => {
                    self.filter_text.clear();
                    self.set_focus_filter(None);
                }
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("複数出力の確認");
            ui.label("実験・読み取り専用。元の作品を編集、保存しません。");
            match &self.document {
                Err(error) => {
                    ui.colored_label(
                        Color32::LIGHT_RED,
                        format!("作品を開けませんでした: {}", clip(error)),
                    );
                    return;
                }
                Ok(doc) => {
                    ui.label(clip(&doc.project.name));
                }
            }
            let mut cancel_held = false;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.wired_rows != 0 && self.job.is_none(),
                        egui::Button::new("結果を計算"),
                    )
                    .on_hover_text(
                        "表示中の接続済みの出力をまとめて計算します。各出力は個別にも計算できます。",
                    )
                    .clicked()
                {
                    self.start(ctx, self.wired_requests());
                }
                let cancel = ui.add_enabled(self.job.is_some(), egui::Button::new("中止"));
                cancel_held =
                    cancel.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
                if cancel.clicked()
                    && let Some(job) = &self.job
                {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                if self.job.is_some() {
                    ui.spinner();
                }
                ui.label(format!(
                    "表示 {} / {} 出力",
                    self.rows.len(),
                    self.total_rows
                ));
                if self.wired_rows > MAX_ROWS {
                    ui.label(format!(
                        "接続済みの出力を {} 件省略",
                        self.wired_rows - MAX_ROWS
                    ));
                }
            });
            // A result-driven repaint must not remove the pressed Stop
            // button before its primary-button release can complete.
            if !cancel_held {
                self.poll_job();
                if self.job.is_none() && self.focus_action.is_some() {
                    ctx.request_repaint();
                }
            }
            if let Some(Err(error)) = &self.results {
                ui.colored_label(Color32::LIGHT_RED, clip(error));
            }
            let allow_filter = self.job.is_none() && self.focus_action.is_none();
            ui.add_enabled_ui(allow_filter, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.filter_text)
                            .desired_width(96.)
                            .char_limit(MAX_FOCUS_QUERY_CHARS + 1)
                            .hint_text("例: #42"),
                    );
                    if ui.button("ノード番号で絞る").clicked()
                        || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        self.focus_action = Some(FocusAction::Apply(self.filter_text.clone()));
                        ctx.request_repaint();
                    }
                    if self.focused_node.is_some() {
                        if ui.button("一覧に戻る").clicked() {
                            self.focus_action = Some(FocusAction::Clear);
                            ctx.request_repaint();
                        }
                        if let Some(id) = self.focused_node {
                            ui.label(format!("ノード #{id}"));
                        }
                    }
                });
                if let Some(error) = self.filter_error {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
            });
            let detail = self.trace.as_ref().and_then(|selected| {
                self.rows
                    .iter()
                    .find(|row| row.endpoint == selected.from)
                    .and_then(|row| {
                        row.receivers
                            .iter()
                            .find(|r| &r.trace == selected)
                            .map(|r| {
                                (
                                    format!(
                                        "出力 {} [{}] · #{} → 入力 {} · #{}",
                                        row.port_label,
                                        selected.from.port,
                                        selected.from.node,
                                        clip(&selected.input),
                                        selected.to
                                    ),
                                    format!("配線: {} → {}", row.title, r.title),
                                )
                            })
                    })
            });
            let mut focus_after_clear = None;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(detail.is_some(), egui::Button::new("選択を解除"))
                    .clicked()
                {
                    focus_after_clear = self.trace.take();
                }
                if self.trace.is_some()
                    && let Some((identity, _)) = &detail
                {
                    ui.label(RichText::new(identity).strong());
                } else {
                    ui.label("接続先を選ぶと配線の両端が表示されます。");
                }
            });
            if self.trace.is_some()
                && let Some((_, detail)) = detail
            {
                ui.add(egui::Label::new(&detail).truncate())
                    .on_hover_text(detail);
            } else {
                ui.label(" ");
            }
            ui.separator();
            if self.rows.is_empty() {
                ui.label("複数の出力を持つノードがありません。");
            }
            let mut requested = None;
            let mut receiver_page = None;
            let mut detail_requested = None;
            let mut jump_to = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                let errors = self
                    .published
                    .iter()
                    .filter(|(endpoint, result)| {
                        !job_is_pending(&self.job, **endpoint) && result.state == OutputState::Error
                    })
                    .count();
                if errors > 0 {
                    ui.collapsing(format!("確認済み出力の問題 ({errors} 件)"), |ui| {
                        for (endpoint, result) in &self.published {
                            if !job_is_pending(&self.job, *endpoint)
                                && result.state == OutputState::Error
                                && ui
                                    .button(format!(
                                        "#{} [{}] · {}",
                                        endpoint.node, endpoint.port, result.headline
                                    ))
                                    .clicked()
                            {
                                jump_to = Some(*endpoint);
                                detail_requested = Some(*endpoint);
                            }
                        }
                    });
                }
                for row in &self.rows {
                    ui.push_id((row.endpoint.node, row.endpoint.port), |ui| {
                        ui.group(|ui| {
                            let can_calculate = self.job.is_none() && self.focus_action.is_none();
                            ui.horizontal_wrapped(|ui| {
                                let heading = ui.label(RichText::new(row.heading()).strong());
                                if jump_to == Some(row.endpoint) {
                                    heading.scroll_to_me(Some(egui::Align::Center));
                                }
                                let _ = heading.on_hover_text(if job_is_pending(&self.job, row.endpoint) {
                                    format!("登録型: {} · 状態: 計算中", row.declared_kind.label())
                                } else if let Some(result) = self.published.get(&row.endpoint) {
                                    result.metadata(row.declared_kind)
                                } else {
                                    format!(
                                        "登録型: {} · 状態: 未計算",
                                        row.declared_kind.label()
                                    )
                                });
                                if row.total_receivers != 0
                                    && ui
                                        .add_enabled(can_calculate, egui::Button::new("この出力を計算"))
                                        .clicked()
                                {
                                    requested = Some(row.endpoint);
                                }
                            });
                            ui.add(egui::Label::new(&row.title).truncate())
                                .on_hover_ui(|ui| {
                                    ui.label(&row.title);
                                    if let Some(text) = output_declaration(
                                        self.document.as_deref().ok(),
                                        row.endpoint,
                                    ) {
                                        ui.separator();
                                        ui.label(text);
                                    }
                                });
                            if row.total_receivers == 0 {
                                ui.horizontal(|ui| {
                                    ui.label("配線なし");
                                    if ui
                                        .add_enabled(can_calculate, egui::Button::new("この出力を計算"))
                                        .clicked()
                                    {
                                        requested = Some(row.endpoint);
                                    }
                                });
                            }
                            for r in &row.receivers {
                                let label = format!(
                                    "接続先 #{} / {}: {}",
                                    r.trace.to,
                                    clip(&r.trace.input),
                                    r.title
                                );
                                ui.push_id(
                                    (
                                        r.trace.from.node,
                                        r.trace.from.port,
                                        r.trace.to,
                                        &r.trace.input,
                                    ),
                                    |ui| {
                                        let response = ui
                                            .add(
                                                egui::Button::selectable(
                                                    self.trace.as_ref() == Some(&r.trace),
                                                    label,
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text("この配線を確認");
                                        #[cfg(test)]
                                        ui.ctx().data_mut(|data| {
                                            data.insert_temp(receiver_widget_key(&r.trace), response.id);
                                        });
                                        if focus_after_clear.as_ref() == Some(&r.trace) {
                                            response.request_focus();
                                        }
                                        if response.clicked() {
                                            self.trace = Some(r.trace.clone());
                                        }
                                    },
                                );
                            }
                            let pages = row.total_receivers.div_ceil(MAX_TARGETS);
                            if pages > 1 {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(
                                            row.receiver_page > 0,
                                            egui::Button::new("前へ"),
                                        )
                                        .clicked()
                                    {
                                        receiver_page = Some((row.endpoint, row.receiver_page - 1));
                                    }
                                    ui.label(format!(
                                        "接続先 {} / {} ページ（全{}件）",
                                        row.receiver_page + 1,
                                        pages,
                                        row.total_receivers
                                    ));
                                    if ui
                                        .add_enabled(
                                            row.receiver_page + 1 < pages,
                                            egui::Button::new("次へ"),
                                        )
                                        .clicked()
                                    {
                                        receiver_page = Some((row.endpoint, row.receiver_page + 1));
                                    }
                                });
                            }
                            let pending =
                                requested == Some(row.endpoint) || job_is_pending(&self.job, row.endpoint);
                            if pending {
                                ui.label("計算中");
                            } else if let Some(result) = self.published.get(&row.endpoint) {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&result.headline).strong())
                                        .on_hover_text(result.metadata(row.declared_kind));
                                    if ui.small_button("詳細").clicked() {
                                        detail_requested = Some(row.endpoint);
                                    }
                                });
                                for path in &result.paths {
                                    ui.label(path);
                                }
                            }
                        });
                    });
                }
            });
            if let Some((endpoint, page)) = receiver_page {
                self.set_receiver_page(endpoint, page);
                ctx.request_repaint();
            }
            if let Some(id) = requested {
                self.start(ctx, vec![id]);
            }
            if let Some(endpoint) = detail_requested {
                self.open_detail(endpoint);
            }
        });
        self.show_detail(ctx);
    }
}
struct Opening {
    stop: Arc<AtomicBool>,
    result: mpsc::Receiver<Inspector>,
}
impl Drop for Opening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct LoadingInspector {
    label: String,
    opening: Option<Opening>,
    inspector: Option<Inspector>,
}

fn assemble_open_result(
    document: Result<PortProject, String>,
    deadline: &dyn Fn() -> bool,
) -> Inspector {
    let expired = || Inspector::new(Err("作品の読み込みが制限時間を超えました。".into()));
    if deadline() {
        return expired();
    }
    let inspector = Inspector::new(document);
    if deadline() {
        return expired();
    }
    inspector
}

impl LoadingInspector {
    fn start(path: std::path::PathBuf, ctx: &egui::Context) -> Self {
        let label = path
            .file_name()
            .map(|n| clip(&n.to_string_lossy()))
            .unwrap_or_default();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let ctx = ctx.clone();
        let (tx, result) = mpsc::sync_channel(1);
        let start = std::thread::Builder::new()
            .name("nodes-port-open".into())
            .spawn(move || {
                let watch = Arc::new(PreviewWatch {
                    stop: signal.clone(),
                    until: Instant::now() + Duration::from_secs(30),
                });
                let cancel = || solidcraft_kernel::watch::Watch::cancelled(watch.as_ref());
                let doc = solidcraft_kernel::watch::watching(watch.clone(), || {
                    PortProject::load_tagged_with_cancel(&path, &cancel)
                });
                if signal.load(Ordering::Relaxed) {
                    return;
                }
                let view = assemble_open_result(doc, &cancel);
                if !signal.load(Ordering::Relaxed) {
                    let _ = tx.send(view);
                    ctx.request_repaint();
                }
            });
        if start.is_ok() {
            Self {
                label,
                opening: Some(Opening { stop, result }),
                inspector: None,
            }
        } else {
            Self {
                label,
                opening: None,
                inspector: Some(Inspector::new(Err(
                    "読み込みを開始できませんでした。".into()
                ))),
            }
        }
    }
}

impl eframe::App for LoadingInspector {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(view) = &mut self.inspector {
            view.update(ctx, frame);
            return;
        }
        let mut cancel_clicked = false;
        let mut cancel_held = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("読み込み中");
            ui.label(&self.label);
            ui.spinner();
            let stop = ui.button("読み込みを中止");
            cancel_held = stop.is_pointer_button_down_on();
            cancel_clicked = stop.clicked();
        });
        if cancel_clicked {
            self.opening.take();
            self.inspector = Some(Inspector::new(Err("作品の読み込みを停止しました。".into())));
            ctx.request_repaint();
            return;
        }
        // Repaint from the worker may arrive between the pointer's press and
        // release. Do not replace the Stop control before it can complete.
        if cancel_held {
            return;
        }
        if let Some(job) = &self.opening {
            match job.result.try_recv() {
                Ok(view) => self.inspector = Some(view),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.inspector =
                        Some(Inspector::new(Err("作品を読み込めませんでした。".into())))
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.opening.take();
            ctx.request_repaint();
        }
    }
}

pub(crate) fn launch(path: &Path, icon: egui::IconData) -> eframe::Result<()> {
    let path = path.to_owned();
    eframe::run_native(
        "NODES · 複数出力の確認",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([760., 560.])
                .with_min_inner_size([560., 400.])
                .with_icon(icon),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |cc| {
            crate::theme::configure(&cc.egui_ctx, crate::theme::Mode::Dark);
            Ok(Box::new(LoadingInspector::start(path, &cc.egui_ctx)))
        }),
    )
}

#[cfg(test)]
mod inspector_tests {
    use super::*;
    use nodes::{
        model::{Graph, NodeKind, Tree},
        multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT},
        persistence::{self, Project},
    };
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn unwired_rows_show_their_exact_bilingual_declarations_without_evaluation() {
        use nodes::multi_port::{X_PORT, Y_PORT, Z_PORT};

        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [100., 0.]).unwrap();
        let doc = PortProject::from_legacy(Project::new("declarations", graph)).unwrap();
        let before = doc.encode().unwrap();
        let (rows, total, wired) = Inspector::collect_rows(Some(&doc), None);
        assert_eq!((total, wired), (5, 0));
        for (node, port, label, meaning, kind, unit) in [
            (
                point,
                X_PORT,
                "X",
                "X 成分 / X component",
                "数値 / Number",
                "mm",
            ),
            (
                point,
                Y_PORT,
                "Y",
                "Y 成分 / Y component",
                "数値 / Number",
                "mm",
            ),
            (
                point,
                Z_PORT,
                "Z",
                "Z 成分 / Z component",
                "数値 / Number",
                "mm",
            ),
            (
                dispatch,
                DISPATCH_A_PORT,
                "A",
                "真のパターン側 / True-pattern side",
                "データ / Any",
                "未記載 / Not specified",
            ),
            (
                dispatch,
                DISPATCH_B_PORT,
                "B",
                "偽のパターン側 / False-pattern side",
                "データ / Any",
                "未記載 / Not specified",
            ),
        ] {
            let endpoint = PortRef { node, port };
            let row = rows.iter().find(|row| row.endpoint == endpoint).unwrap();
            assert_eq!(row.total_receivers, 0);
            let text = output_declaration(Some(&doc), row.endpoint).unwrap();
            assert!(text.starts_with(&format!("出力 / Output: {label}\n")));
            assert!(text.contains(&format!("意味 / Meaning: {meaning}")));
            assert!(text.contains(&format!("宣言型 / Declared type: {kind}")));
            assert!(text.contains(&format!("単位 / Unit: {unit}")));
            assert!(text.contains("利用条件 / Usage requirements: "));
        }
        let unknown = PortRef {
            node: dispatch,
            port: Z_PORT,
        };
        assert_eq!(
            output_declaration(Some(&doc), unknown).as_deref(),
            Some("出力の宣言なし / Output not declared")
        );
        assert_eq!(output_declaration(None, unknown), None);
        assert_eq!(doc.encode().unwrap(), before);
    }

    #[test]
    fn wired_row_calculates_only_the_clicked_endpoint_without_clearing_its_siblings() {
        use nodes::multi_port::{X_PORT, Y_PORT, Z_PORT};

        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        for (axis, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            graph
                .node_mut(point)
                .unwrap()
                .params
                .insert(axis.into(), value);
        }
        let destinations = [0., 100., 200.].map(|y| graph.add(NodeKind::Add, [200., y]).unwrap());
        let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
        let mut doc = PortProject::from_legacy(Project::new("Single wired output", graph)).unwrap();
        for (endpoint, to) in [x, y, z].into_iter().zip(destinations) {
            doc.connect(endpoint, to, "a").unwrap();
        }
        let bytes = doc.encode().unwrap();
        let mut inspector = Inspector::new(Ok(doc));
        assert_eq!(inspector.wired_requests(), [x, y, z]);
        assert_eq!(inspector.rows.len(), 3);
        assert!(inspector.rows.iter().all(|row| row.total_receivers == 1));
        inspector.trace = Some(Trace {
            from: z,
            to: destinations[2],
            input: "a".into(),
        });
        let established_trace = inspector.trace.clone();
        for (endpoint, label) in [(x, "old X"), (y, "kept Y"), (z, "kept Z")] {
            inspector
                .published
                .insert(endpoint, Preview::message(label.into()));
        }

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |view: &mut Inspector, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(view, ctx, &mut frame),
            )
        };
        let action = |view: &egui::FullOutput| {
            view.shapes
                .iter()
                .filter_map(|s| {
                    find(&s.shape, "この出力を計算").filter(|pos| s.clip_rect.contains(*pos))
                })
                .min_by(|a, b| a.y.total_cmp(&b.y))
        };
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(&mut inspector, vec![]);
        let rendered = draw(&mut inspector, vec![]);
        assert!(
            has_full_text(&rendered, &inspector.rows[0].heading()),
            "wired X heading is not actually visible"
        );
        let button = action(&rendered).expect("wired X row has no individual calculation button");
        let _ = draw(
            &mut inspector,
            vec![egui::Event::PointerMoved(button), click(button, true)],
        );
        let _ = draw(&mut inspector, vec![click(button, false)]);
        assert_eq!(inspector.job.as_ref().unwrap().requested, [x]);
        assert!(inspector.is_pending(x));
        assert_eq!(inspector.published[&x].headline, "old X");
        assert_eq!(inspector.published[&x].state, OutputState::Missing);
        assert_eq!(inspector.published[&y].headline, "kept Y");
        assert_eq!(inspector.published[&z].headline, "kept Z");
        assert_eq!(inspector.trace, established_trace);

        let wait_until = Instant::now() + Duration::from_secs(5);
        while inspector.job.is_some() && Instant::now() < wait_until {
            inspector.poll_job();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(inspector.job.is_none(), "real preview did not finish");
        assert!(matches!(inspector.results, Some(Ok(()))));
        assert!(!inspector.is_pending(x));
        let preview = &inspector.published[&x];
        assert_eq!(preview.state, OutputState::Ready);
        assert_eq!(preview.detail.as_ref().unwrap().branches[0].1, ["2"]);
        assert_eq!(inspector.published[&y].headline, "kept Y");
        assert_eq!(inspector.published[&z].headline, "kept Z");
        assert_eq!(inspector.trace, established_trace);

        // While a real action would be blocked by another pending worker,
        // a fresh pointer click must not cancel or supersede that worker nor
        // clear the selected endpoint's now-visible result.
        let (sender, result) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        inspector.job = Some(Job {
            requested: vec![z],
            cancel: stop.clone(),
            result,
        });
        let rendered = draw(&mut inspector, vec![]);
        let button = action(&rendered).expect("busy row no longer renders its action");
        let _ = draw(
            &mut inspector,
            vec![egui::Event::PointerMoved(button), click(button, true)],
        );
        let _ = draw(&mut inspector, vec![click(button, false)]);
        assert_eq!(inspector.job.as_ref().unwrap().requested, [z]);
        assert!(!stop.load(Ordering::Relaxed));
        assert_eq!(inspector.published[&x].state, OutputState::Ready);
        assert_eq!(inspector.trace, established_trace);
        assert_eq!(
            inspector.document.as_ref().unwrap().encode().unwrap(),
            bytes
        );
        inspector.job = None;
        drop(sender);

        // A controlled refresh keeps old X stored for fallback, hides it
        // while pending, and restores it after cancellation or failure.
        inspector
            .published
            .insert(x, Preview::message("old X".into()));
        let (sender, result) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        inspector.job = Some(Job {
            requested: vec![x],
            cancel: stop.clone(),
            result,
        });
        let pending = draw(&mut inspector, vec![]);
        assert!(inspector.is_pending(x));
        assert_eq!(inspector.published[&x].headline, "old X");
        assert!(frame_text_contains(&pending, "計算中"));
        assert!(!frame_text_contains(&pending, "old X"));
        assert!(frame_text_contains(&pending, "kept Y"));
        assert!(frame_text_contains(&pending, "kept Z"));
        assert_eq!(inspector.trace, established_trace);

        stop.store(true, Ordering::Relaxed);
        sender.send(Ok(BTreeMap::new())).unwrap();
        inspector.poll_job();
        assert!(matches!(&inspector.results, Some(Err(e)) if e == CANCELLED));
        assert!(inspector.job.is_none());
        assert_eq!(inspector.published[&x].headline, "old X");
        assert_eq!(inspector.published[&y].headline, "kept Y");
        assert_eq!(inspector.published[&z].headline, "kept Z");
        assert_eq!(inspector.trace, established_trace);
        let restored = draw(&mut inspector, vec![]);
        assert!(frame_text_contains(&restored, "old X"));
        assert!(!frame_text_contains(&restored, "計算中"));

        let (sender, result) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        inspector.job = Some(Job {
            requested: vec![x],
            cancel: stop,
            result,
        });
        let pending = draw(&mut inspector, vec![]);
        assert!(!frame_text_contains(&pending, "old X"));
        assert!(frame_text_contains(&pending, "計算中"));
        sender.send(Err("再計算失敗".into())).unwrap();
        inspector.poll_job();
        assert!(matches!(&inspector.results, Some(Err(e)) if e == "再計算失敗"));
        assert!(inspector.job.is_none());
        assert_eq!(inspector.published[&x].headline, "old X");
        assert_eq!(inspector.published[&y].headline, "kept Y");
        assert_eq!(inspector.published[&z].headline, "kept Z");
        assert_eq!(inspector.trace, established_trace);
        let restored = draw(&mut inspector, vec![]);
        assert!(frame_text_contains(&restored, "old X"));
        assert!(!frame_text_contains(&restored, "計算中"));
        assert_eq!(
            inspector.document.as_ref().unwrap().encode().unwrap(),
            bytes
        );
    }

    #[test]
    fn pages_reach_every_receiver_without_editing_the_graph() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let targets = (0..13)
            .map(|_| graph.add(NodeKind::Add, [100., 0.]).unwrap())
            .collect::<Vec<_>>();
        let endpoint = PortRef {
            node: point,
            port: 1,
        };
        let mut doc = PortProject::from_legacy(Project::new("fanout", graph)).unwrap();
        for &target in &targets {
            doc.connect(endpoint, target, "a").unwrap();
        }
        let independent = Trace {
            from: PortRef {
                node: point,
                port: 3,
            },
            to: targets[0],
            input: "b".into(),
        };
        doc.connect(independent.from, independent.to, &independent.input)
            .unwrap();
        let saved = doc.encode().unwrap();
        let mut inspector = Inspector::new(Ok(doc));
        inspector.trace = Some(independent.clone());
        let page_receivers = |view: &Inspector| {
            let row = view
                .rows
                .iter()
                .find(|row| row.endpoint == endpoint)
                .unwrap();
            assert_eq!(row.total_receivers, 13);
            row.receivers.iter().map(|r| r.trace.to).collect::<Vec<_>>()
        };
        assert_eq!(page_receivers(&inspector), targets[..6]);
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut fw = eframe::Frame::_new_kittest();
        let render = |app: &mut Inspector, fw: &mut eframe::Frame, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, fw),
            )
        };
        let click = |app: &mut Inspector, fw: &mut eframe::Frame, text: &str| {
            let frame = render(app, fw, vec![]);
            let p = frame
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, text).filter(|p| s.clip_rect.contains(*p)))
                .unwrap_or_else(|| panic!("no visible {text}"));
            let _ = render(app, fw, vec![egui::Event::PointerMoved(p)]);
            for pressed in [true, false] {
                let _ = render(
                    app,
                    fw,
                    vec![egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let _ = render(&mut inspector, &mut fw, vec![]);
        click(&mut inspector, &mut fw, "次へ");
        assert_eq!(page_receivers(&inspector), targets[6..12]);
        assert_eq!(inspector.trace.as_ref(), Some(&independent));
        let wanted = Trace {
            from: endpoint,
            to: targets[6],
            input: "a".into(),
        };
        let label = {
            let row = inspector
                .rows
                .iter()
                .find(|r| r.endpoint == endpoint)
                .unwrap();
            format!("接続先 #{} / a: {}", wanted.to, row.receivers[0].title)
        };
        click(&mut inspector, &mut fw, &label);
        assert_eq!(inspector.trace.as_ref(), Some(&wanted));
        click(&mut inspector, &mut fw, "次へ");
        assert!(inspector.trace.is_none());
        assert_eq!(page_receivers(&inspector), targets[12..]);
        click(&mut inspector, &mut fw, "次へ");
        assert_eq!(page_receivers(&inspector), targets[12..]);
        click(&mut inspector, &mut fw, "前へ");
        assert_eq!(page_receivers(&inspector), targets[6..12]);
        inspector.filter_text = format!("#{point}");
        click(&mut inspector, &mut fw, "ノード番号で絞る");
        let _ = render(&mut inspector, &mut fw, vec![]);
        assert_eq!(inspector.focused_node, Some(point));
        assert_eq!(page_receivers(&inspector), targets[..6]); // no selection: ordinary reset
        click(&mut inspector, &mut fw, "次へ");
        click(&mut inspector, &mut fw, &label);
        assert_eq!(inspector.trace.as_ref(), Some(&wanted));
        click(&mut inspector, &mut fw, "一覧に戻る");
        let _ = render(&mut inspector, &mut fw, vec![]);
        assert_eq!(inspector.focused_node, None);
        assert_eq!(
            inspector.trace.as_ref(),
            Some(&wanted),
            "filter rebuilt the selected receiver on page one"
        );
        assert_eq!(page_receivers(&inspector), targets[6..12]);
        inspector.filter_text = format!("#{point}");
        click(&mut inspector, &mut fw, "ノード番号で絞る");
        let _ = render(&mut inspector, &mut fw, vec![]);
        assert_eq!(inspector.focused_node, Some(point));
        assert_eq!(inspector.trace.as_ref(), Some(&wanted));
        assert_eq!(page_receivers(&inspector), targets[6..12]);
        assert_eq!(inspector.document.unwrap().encode().unwrap(), saved);
    }

    #[test]
    fn receiver_id_refusal_and_same_source_focus_keep_the_exact_trace() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let other = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Add, [100., 0.]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("focus", graph)).unwrap();
        let from = PortRef {
            node: point,
            port: 3,
        };
        let other_z = PortRef {
            node: other,
            port: 3,
        };
        doc.connect(from, target, "a").unwrap();
        doc.connect(other_z, target, "b").unwrap();
        let bytes = doc.encode().unwrap();
        let trace = Trace {
            from,
            to: target,
            input: "a".into(),
        };
        let mut view = Inspector::new(Ok(doc));
        view.trace = Some(trace.clone());
        view.published.insert(from, Preview::message("19".into()));
        view.results = Some(Ok(()));

        view.filter_text = format!("#{target}");
        view.apply_focus_text();
        assert_eq!(
            view.filter_error,
            Some("このノードには複数の出力がありません。")
        );
        assert_eq!(view.focused_node, None);
        assert_eq!(view.trace, Some(trace.clone()));
        assert_eq!(view.published[&from].headline, "19");
        assert!(matches!(view.results, Some(Ok(()))));

        view.filter_text = format!("#{point}");
        view.apply_focus_text();
        assert_eq!(view.filter_error, None);
        assert_eq!(view.focused_node, Some(point));
        assert_eq!(view.trace, Some(trace));
        assert_eq!(view.published[&from].headline, "19");
        assert!(view.job.is_none());

        view.filter_text = format!("#{other}");
        view.apply_focus_text();
        assert_eq!(view.focused_node, Some(other));
        assert!(view.trace.is_none());
        assert!(view.published.is_empty());
        assert!(view.job.is_none());
        assert_eq!(view.document.unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn accepted_scope_action_cannot_be_lost_to_a_late_worker() {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let second = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let receiver = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("focus", graph)).unwrap();
        let endpoint = PortRef {
            node: first,
            port: 3,
        };
        doc.connect(endpoint, receiver, "a").unwrap();
        let mut inspector = Inspector::new(Ok(doc));
        let ctx = egui::Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |v: &mut Inspector| {
            let _ = ctx.run(egui::RawInput::default(), |g| {
                eframe::App::update(v, g, &mut frame);
            });
        };
        inspector.focus_action = Some(FocusAction::Apply(format!("#{first}")));
        inspector.start(&ctx, vec![endpoint]);
        assert!(inspector.job.is_none());
        inspector.filter_text = format!("#{second}");
        paint(&mut inspector);
        assert_eq!(inspector.focused_node, Some(first));
        assert_eq!(inspector.filter_text, format!("#{second}"));

        let (tx, result) = mpsc::sync_channel(1);
        inspector.focus_action = Some(FocusAction::Clear);
        inspector.job = Some(Job {
            requested: vec![endpoint],
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        paint(&mut inspector);
        assert!(matches!(inspector.focus_action, Some(FocusAction::Clear)));
        assert_eq!(inspector.filter_text, format!("#{second}"));
        assert_eq!(inspector.focused_node, Some(first));
        tx.send(Err("旧スコープの結果".into())).unwrap();
        paint(&mut inspector);
        assert!(inspector.job.is_none() && inspector.focus_action.is_some());
        paint(&mut inspector);
        assert!(inspector.focused_node.is_none() && inspector.focus_action.is_none());
        assert!(inspector.filter_text.is_empty() && inspector.results.is_none());
    }

    #[test]
    fn focus_node_number_accepts_only_compatible_width_notation() {
        for input in [
            "129",
            "#129",
            "＃１２９",
            "#１２９",
            "＃1２9",
            "　＃１２９　",
        ] {
            assert_eq!(parse_focus_node_number(input), Some(129), "{input}");
        }
        let max = NodeId::MAX.to_string();
        let full: String = max
            .chars()
            .map(|ch| char::from_u32('０' as u32 + ch.to_digit(10).unwrap()).unwrap())
            .collect();
        assert_eq!(
            parse_focus_node_number(&format!("＃{full}")),
            Some(NodeId::MAX)
        );
        assert_eq!(parse_focus_node_number(&format!("＃{full}１")), None);
        for input in ["＃", "＃１29a", "＃１ ２９", "＃⑫", "＃−１", "＃＋１"] {
            assert_eq!(parse_focus_node_number(input), None, "{input}");
        }
        assert_eq!(
            parse_focus_node_number("#+1"),
            Some(1),
            "legacy ASCII syntax"
        );
    }

    #[test]
    fn node_id_filter_reaches_129th_connected_source_without_implicit_calculation() {
        let mut graph = Graph::default();
        let mut points = Vec::new();
        for _ in 0..129 {
            points.push(graph.add(NodeKind::Point, [0., 0.]).unwrap());
        }
        let mut adds = Vec::new();
        for _ in 0..129 {
            adds.push(graph.add(NodeKind::Add, [100., 0.]).unwrap());
        }
        let last = *points.last().unwrap();
        graph
            .node_mut(last)
            .unwrap()
            .params
            .insert("z".into(), 19.0);
        let mut doc = PortProject::from_legacy(Project::new("many", graph)).unwrap();
        for (&id, &target) in points.iter().zip(&adds) {
            doc.connect(PortRef { node: id, port: 3 }, target, "a")
                .unwrap();
        }
        let bytes = doc.encode().unwrap();
        let mut view = Inspector::new(Ok(doc));
        assert_eq!(
            (view.rows.len(), view.total_rows, view.wired_rows),
            (128, 387, 129)
        );
        assert!(!view.rows.iter().any(|x| x.endpoint.node == last));
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |view: &mut Inspector, ev| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024., 720.),
                    )),
                    events: ev,
                    ..Default::default()
                },
                |c| eframe::App::update(view, c, &mut frame),
            )
        };
        let text =
            |f: &egui::FullOutput, label: &str| f.shapes.iter().find_map(|s| find(&s.shape, label));
        let click = |p, press| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: press,
            modifiers: egui::Modifiers::NONE,
        };
        view.results = Some(Err("以前の計算エラー".into()));
        let f = draw(&mut view, vec![]);
        let entry = text(&f, "例: #42").unwrap();
        let _ = draw(
            &mut view,
            vec![egui::Event::PointerMoved(entry), click(entry, true)],
        );
        let _ = draw(&mut view, vec![click(entry, false)]);
        let filled = draw(&mut view, vec![egui::Event::Text(format!("#{last}"))]);
        let button = text(&filled, "ノード番号で絞る").unwrap();
        let _ = draw(
            &mut view,
            vec![egui::Event::PointerMoved(button), click(button, true)],
        );
        let release = draw(&mut view, vec![click(button, false)]);
        assert!(text(&release, "表示 128 / 387 出力").is_some());
        assert!(text(&release, "接続済みの出力を 1 件省略").is_some());
        assert!(text(&release, "以前の計算エラー").is_some());
        assert!(text(&release, &format!("ノード #{last}")).is_none());
        assert_eq!(view.focused_node, None);
        let filtered = draw(&mut view, vec![]);
        assert_eq!(view.focused_node, Some(last));
        assert!(text(&filtered, "表示 3 / 3 出力").is_some());
        assert!(text(&filtered, "表示 128 / 387 出力").is_none());
        assert!(text(&filtered, "以前の計算エラー").is_none());
        assert!(view.job.is_none() && view.published.is_empty());
        assert!(text(&filtered, &format!("出力 Z [3] · #{last}")).is_some());
        assert_eq!(view.rows[0].receivers[0].trace.to, *adds.last().unwrap());
        let go = text(&filtered, "結果を計算").unwrap();
        let _ = draw(
            &mut view,
            vec![egui::Event::PointerMoved(go), click(go, true)],
        );
        let _ = draw(&mut view, vec![click(go, false)]);
        let end = Instant::now() + Duration::from_secs(3);
        let f = loop {
            let f = draw(&mut view, vec![]);
            if view.results.is_some() {
                break f;
            }
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(view.published.len(), 1);
        assert!(text(&f, "{0}  1 個  |  [19]").is_some());
        let reset = text(&f, "一覧に戻る").unwrap();
        let _ = draw(
            &mut view,
            vec![egui::Event::PointerMoved(reset), click(reset, true)],
        );
        let clear_release = draw(&mut view, vec![click(reset, false)]);
        assert!(text(&clear_release, "表示 3 / 3 出力").is_some());
        assert!(text(&clear_release, &format!("ノード #{last}")).is_some());
        assert_eq!(view.focused_node, Some(last));
        let cleared = draw(&mut view, vec![]);
        assert!(text(&cleared, "表示 128 / 387 出力").is_some());
        assert!(text(&cleared, "接続済みの出力を 1 件省略").is_some());
        assert!(text(&cleared, "表示 3 / 3 出力").is_none());
        assert!(text(&cleared, &format!("ノード #{last}")).is_none());
        assert!(view.focused_node.is_none() && view.published.is_empty());
        assert_eq!(view.rows.len(), 128);
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn fullwidth_node_id_paste_finds_the_exact_wired_source_in_legacy_inspector() {
        use egui::{Event, FullOutput, Modifiers, PointerButton};

        let mut graph = Graph::default();
        let points: Vec<_> = (0..MAX_ROWS)
            .map(|_| graph.add(NodeKind::Point, [0., 0.]).unwrap())
            .collect();
        let hidden = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
        let targets: Vec<_> = (0..=MAX_ROWS)
            .map(|_| graph.add(NodeKind::Add, [100., 0.]).unwrap())
            .collect();
        let expected = PortRef {
            node: hidden,
            port: DISPATCH_B_PORT,
        };
        let expected_target = targets[MAX_ROWS];
        let mut doc = PortProject::from_legacy(Project::new("全角の番号", graph)).unwrap();
        for (&node, &target) in points.iter().zip(&targets) {
            doc.connect(PortRef { node, port: 3 }, target, "a").unwrap();
        }
        doc.connect(expected, expected_target, "a").unwrap();
        let source = doc.encode().unwrap();
        let mut view = Inspector::new(PortProject::decode(&source));
        assert_eq!(view.rows.len(), MAX_ROWS);
        assert_eq!(view.wired_rows, MAX_ROWS + 1);
        assert!(!view.rows.iter().any(|r| r.endpoint.node == hidden));

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut time = 1.;
        let mut draw = |view: &mut Inspector, events| {
            time += 1. / 60.;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024., 720.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(view, ctx, &mut frame),
            )
        };
        let text = |output: &FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        };
        let click = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };

        // First prove the existing ASCII lookup can reach this exact hidden
        // source with the same widget and an ordinary pasted query.
        let ascii = format!("#{hidden}");
        let fullwidth = format!(
            "＃{}",
            hidden
                .to_string()
                .chars()
                .map(|digit| char::from_u32(u32::from('０') + digit.to_digit(10).unwrap()).unwrap())
                .collect::<String>()
        );
        for (is_fullwidth, query) in [(false, &ascii), (true, &fullwidth)] {
            let _ = draw(&mut view, vec![]);
            let ready = draw(&mut view, vec![]);
            let entry = text(&ready, "例: #42").expect("visible actual node number entry");
            let _ = draw(
                &mut view,
                vec![Event::PointerMoved(entry), click(entry, true)],
            );
            let _ = draw(&mut view, vec![click(entry, false)]);
            let typed = draw(&mut view, vec![Event::Paste(query.clone())]);
            assert_eq!(
                &view.filter_text, query,
                "paste reached the actual TextEdit"
            );
            let button = text(&typed, "ノード番号で絞る").expect("actual apply button");
            let _ = draw(
                &mut view,
                vec![Event::PointerMoved(button), click(button, true)],
            );
            let _ = draw(&mut view, vec![click(button, false)]);
            assert!(matches!(
                view.focus_action.as_ref(),
                Some(FocusAction::Apply(applied)) if applied == query
            ));
            let filtered = draw(&mut view, vec![]);
            assert!(view.job.is_none() && view.published.is_empty());
            assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), source);
            assert_eq!(
                view.focused_node,
                Some(hidden),
                "{}",
                if is_fullwidth {
                    "legacy inspector rejected the fullwidth spelling of an existing wired node ID"
                } else {
                    "unqualified fixture: ASCII could not find this exact wired node"
                }
            );
            assert!(view.filter_error.is_none());
            assert!(text(&filtered, &format!("ノード #{hidden}")).is_some());
            assert!(text(&filtered, &format!("出力 B [2] · #{hidden}")).is_some());
            assert!(view.rows.iter().all(|row| row.endpoint.node == hidden));
            let row = view
                .rows
                .iter()
                .find(|row| row.endpoint == expected)
                .unwrap();
            assert_eq!(row.receivers.len(), 1);
            assert_eq!(row.receivers[0].trace.from, expected);
            assert_eq!(row.receivers[0].trace.to, expected_target);
            assert_eq!(row.receivers[0].trace.input, "a");
            if !is_fullwidth {
                let reset = text(&filtered, "一覧に戻る").expect("actual filter reset");
                let _ = draw(
                    &mut view,
                    vec![Event::PointerMoved(reset), click(reset, true)],
                );
                let _ = draw(&mut view, vec![click(reset, false)]);
                let _ = draw(&mut view, vec![]);
                assert!(view.focused_node.is_none() && view.filter_text.is_empty());
                assert_eq!(view.rows.len(), MAX_ROWS);
                assert!(!view.rows.iter().any(|row| row.endpoint.node == hidden));
            }
        }
    }

    #[test]
    fn overlong_pasted_node_id_does_not_select_its_valid_prefix_or_lose_trace() {
        use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2};

        let mut graph = Graph::default();
        let kept = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let wrong = graph.add(NodeKind::Point, [0., 80.]).unwrap();
        let destination = graph.add(NodeKind::Add, [130., 0.]).unwrap();
        graph.node_mut(destination).unwrap().name = "入力確認".into();
        let kept_port = PortRef {
            node: kept,
            port: 3,
        };
        let wrong_port = PortRef {
            node: wrong,
            port: 3,
        };
        let mut doc = PortProject::from_legacy(Project::new("番号を省略しない", graph)).unwrap();
        doc.connect(kept_port, destination, "a").unwrap();
        doc.connect(wrong_port, destination, "b").unwrap();
        let bytes = doc.encode().unwrap();
        let mut view = Inspector::new(PortProject::decode(&bytes));
        assert!(view.rows.iter().any(|row| row.endpoint == wrong_port));

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut time = 1.;
        let mut draw = |view: &mut Inspector, events| {
            time += 1. / 60.;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(1024., 720.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(view, ctx, &mut frame),
            )
        };
        type Draw<'a> = dyn FnMut(&mut Inspector, Vec<Event>) -> FullOutput + 'a;
        fn position(output: &FullOutput, label: &str) -> Option<Pos2> {
            output
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        }
        fn click(draw: &mut Draw<'_>, view: &mut Inspector, label: &str) {
            let pos = position(&draw(view, vec![]), label)
                .unwrap_or_else(|| panic!("unqualified fixture: visible control {label:?} absent"));
            let _ = draw(view, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let _ = draw(
                    view,
                    vec![Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
        }
        fn apply(draw: &mut Draw<'_>, view: &mut Inspector, presented: &str) -> FullOutput {
            click(draw, view, "ノード番号で絞る");
            assert!(matches!(
                view.focus_action.as_ref(),
                Some(FocusAction::Apply(query)) if query == presented
            ));
            draw(view, vec![])
        }

        let _ = draw(&mut view, vec![]);
        let _ = draw(&mut view, vec![]);
        let prefix = format!("#{wrong:020}");
        assert_eq!(prefix.chars().count(), 21);
        click(&mut draw, &mut view, "例: #42");
        let _ = draw(&mut view, vec![Event::Paste(prefix.clone())]);
        assert_eq!(view.filter_text, prefix);
        let valid = apply(&mut draw, &mut view, &prefix);
        assert_eq!(view.focused_node, Some(wrong));
        assert!(position(&valid, &format!("出力 Z [3] · #{wrong}")).is_some());
        click(&mut draw, &mut view, "一覧に戻る");
        let _ = draw(&mut view, vec![]);
        assert!(view.focused_node.is_none() && view.filter_text.is_empty());

        let old_query = format!("#{kept}");
        click(&mut draw, &mut view, "例: #42");
        let _ = draw(&mut view, vec![Event::Paste(old_query.clone())]);
        assert_eq!(view.filter_text, old_query);
        let _ = apply(&mut draw, &mut view, &old_query);
        assert_eq!(view.focused_node, Some(kept));
        click(
            &mut draw,
            &mut view,
            &format!("接続先 #{destination} / a: 入力確認"),
        );
        let trace = Trace {
            from: kept_port,
            to: destination,
            input: "a".into(),
        };
        assert_eq!(view.trace.as_ref(), Some(&trace));

        click(&mut draw, &mut view, &old_query);
        for pressed in [true, false] {
            let _ = draw(
                &mut view,
                vec![Event::Key {
                    key: Key::A,
                    physical_key: Some(Key::A),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
            );
        }
        let invalid = format!("{prefix}x");
        let _ = draw(&mut view, vec![Event::Paste(invalid.clone())]);
        let presented = view.filter_text.clone();
        assert!(
            presented == invalid || presented == prefix,
            "unqualified fixture: actual paste did not replace the old query: {presented:?}"
        );
        assert_eq!(view.focused_node, Some(kept));
        assert_eq!(view.trace.as_ref(), Some(&trace));
        let filtered = apply(&mut draw, &mut view, &presented);
        assert!(view.job.is_none() && view.results.is_none() && view.published.is_empty());
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
        assert_eq!(
            (view.focused_node, view.trace.as_ref()),
            (Some(kept), Some(&trace)),
            "legacy inspector accepted a truncated valid prefix of an invalid pasted node ID"
        );
        assert!(view.filter_error.is_some());
        assert!(position(&filtered, &format!("ノード #{kept}")).is_some());
        assert!(position(&filtered, &format!("ノード #{wrong}")).is_none());

        // More than the entire widget's capacity: the sentinel itself may still
        // be numeric, so parsing rather than checking the length would retarget.
        click(&mut draw, &mut view, &presented);
        for pressed in [true, false] {
            let _ = draw(
                &mut view,
                vec![Event::Key {
                    key: Key::A,
                    physical_key: Some(Key::A),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
            );
        }
        let valid_looking_sentinel_prefix = format!("#{wrong:022}");
        assert_eq!(
            valid_looking_sentinel_prefix.chars().count(),
            MAX_FOCUS_QUERY_CHARS + 1
        );
        let too_long = format!("{valid_looking_sentinel_prefix}x");
        let _ = draw(&mut view, vec![Event::Paste(too_long)]);
        assert_eq!(view.filter_text, valid_looking_sentinel_prefix);
        let _ = apply(&mut draw, &mut view, &valid_looking_sentinel_prefix);
        assert_eq!(view.filter_error, Some("ノード番号が長すぎます。"));
        assert_eq!(
            (view.focused_node, view.trace.as_ref()),
            (Some(kept), Some(&trace))
        );
        assert!(view.job.is_none() && view.results.is_none() && view.published.is_empty());
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn opening_deadline_between_validation_and_publication_cannot_show_ready() {
        let doc =
            PortProject::from_legacy(Project::new("not yet ready", Graph::default())).unwrap();
        let calls = std::cell::Cell::new(0usize);
        let view = assemble_open_result(Ok(doc), &|| {
            calls.set(calls.get() + 1);
            calls.get() == 2
        });
        assert!(matches!(view.document,Err(ref e) if e.contains("制限時間")));
        assert!(view.job.is_none() && view.results.is_none());
    }

    #[test]
    fn stop_during_loading_repaint_rejects_late_success() {
        let (tx, result) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mut ui = LoadingInspector {
            label: "元の作品.morph".into(),
            opening: Some(Opening {
                stop: stop.clone(),
                result,
            }),
            inspector: None,
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |ui: &mut LoadingInspector, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 500.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(ui, c, &mut frame),
            )
        };
        let f = draw(&mut ui, vec![]);
        let lookup =
            |f: &egui::FullOutput, text: &str| f.shapes.iter().find_map(|s| find(&s.shape, text));
        assert!(lookup(&f, "読み込み中").is_some() && lookup(&f, "結果を計算").is_none());
        let button = lookup(&f, "読み込みを中止").unwrap();
        let click = |pressed| egui::Event::PointerButton {
            pos: button,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(
            &mut ui,
            vec![egui::Event::PointerMoved(button), click(true)],
        );
        let doc =
            PortProject::from_legacy(Project::new("遅れて来たデータ", Graph::default())).unwrap();
        tx.send(Inspector::new(Ok(doc))).unwrap();
        let held = draw(&mut ui, vec![]);
        assert!(ui.inspector.is_none());
        assert!(lookup(&held, "読み込みを中止").is_some());
        let _ = draw(&mut ui, vec![click(false)]);
        let f = draw(&mut ui, vec![]);
        assert!(stop.load(Ordering::Relaxed));
        assert!(ui.opening.is_none());
        let view = ui.inspector.as_ref().unwrap();
        assert!(view.job.is_none() && view.results.is_none());
        assert!(matches!(&view.document,Err(e) if e.contains("停止")));
        assert!(lookup(&f, "遅れて来たデータ").is_none() && lookup(&f, "結果を計算").is_none());
    }

    #[test]
    fn actual_row_click_keeps_previously_checked_outputs() {
        let mut g = Graph::default();
        let point = g.add(NodeKind::Point, [0., 0.]).unwrap();
        let dest = g.add(NodeKind::Add, [100., 0.]).unwrap();
        for (key, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            g.node_mut(point).unwrap().params.insert(key.into(), value);
        }
        let x = PortRef {
            node: point,
            port: 1,
        };
        let y = PortRef {
            node: point,
            port: 2,
        };
        let z = PortRef {
            node: point,
            port: 3,
        };
        let mut doc = PortProject::from_legacy(Project::new("複数出力を比較", g)).unwrap();
        doc.connect(x, dest, "a").unwrap();
        let before = doc.encode().unwrap();
        let mut view = Inspector::new(Ok(doc));
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut fw = eframe::Frame::_new_kittest();
        let mut draw = |view: &mut Inspector, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |c| eframe::App::update(view, c, &mut fw),
            )
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(&mut view, vec![]);
        let frame = draw(&mut view, vec![]);
        let lookup =
            |f: &egui::FullOutput, label: &str| f.shapes.iter().find_map(|x| find(&x.shape, label));
        let button = lookup(&frame, "結果を計算").unwrap();
        let _ = draw(
            &mut view,
            vec![egui::Event::PointerMoved(button), press(button, true)],
        );
        let _ = draw(&mut view, vec![press(button, false)]);
        let deadline = Instant::now() + Duration::from_secs(3);
        let frame = loop {
            let f = draw(&mut view, vec![]);
            if view.results.is_some() {
                break f;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(lookup(&frame, "{0}  1 個  |  [2]").is_some());
        assert!(view.published.contains_key(&x));
        let heading = lookup(&frame, &format!("出力 Z [3] · #{point}")).unwrap();
        fn find_after(s: &egui::Shape, label: &str, y: f32) -> Option<egui::Pos2> {
            match s {
                egui::Shape::Vec(v) => v
                    .iter()
                    .filter_map(|s| find_after(s, label, y))
                    .min_by(|a, b| a.y.total_cmp(&b.y)),
                _ => find(s, label).filter(|p| p.y > y),
            }
        }
        let button = frame
            .shapes
            .iter()
            .filter_map(|s| find_after(&s.shape, "この出力を計算", heading.y))
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        let _ = draw(
            &mut view,
            vec![egui::Event::PointerMoved(button), press(button, true)],
        );
        view.published.insert(z, Preview::message("以前のZ".into()));
        let released = draw(&mut view, vec![press(button, false)]);
        assert!(
            lookup(&released, "以前のZ").is_none(),
            "stale row might flash on release"
        );
        assert!(lookup(&released, "計算中").is_some());
        assert!(view.published.contains_key(&x));

        let deadline = Instant::now() + Duration::from_secs(3);
        let final_frame = loop {
            let f = draw(&mut view, vec![]);
            if view.results.is_some() {
                break f;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(view.published.contains_key(&x));
        assert!(view.published.contains_key(&z));
        assert!(!view.published.contains_key(&y));
        assert!(lookup(&final_frame, "{0}  1 個  |  [2]").is_some());
        assert!(lookup(&final_frame, "{0}  1 個  |  [19]").is_some());
        assert!(lookup(&final_frame, "{0}  1 個  |  [7]").is_none());
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), before);
    }

    #[test]
    fn default_wired_request_fits_an_almost_full_valid_tagged_graph() {
        use nodes::model::{MAX_NODES, NodeKind};
        let mut graph = Graph::default();
        let mut last = None;
        for _ in 0..MAX_NODES - 2 {
            last = Some(graph.add(NodeKind::Point, [0., 0.]).unwrap());
        }
        let id = PortRef {
            node: last.unwrap(),
            port: 3,
        };
        let dest = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        graph
            .node_mut(id.node)
            .unwrap()
            .params
            .insert("z".into(), 19.);
        graph
            .node_mut(dest)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        let mut doc = PortProject::from_legacy(Project::new("容量付近", graph)).unwrap();
        doc.connect(id, dest, "a").unwrap();

        let bytes = doc.encode().unwrap();
        let inspector = Inspector::new(Ok(doc));
        let seen: Vec<_> = inspector.rows.iter().map(|r| r.endpoint).collect();
        assert_eq!(seen.len(), MAX_ROWS);
        assert_eq!(inspector.wired_requests(), [id]);
        let doc = inspector.document.as_ref().unwrap();
        assert!(
            PortEvaluator::default()
                .evaluate_safe(doc, &seen, &|| false)
                .is_err(),
            "old evaluation must exceed the adapter budget"
        );
        let out = PortEvaluator::default()
            .evaluate_safe(
                doc,
                &[
                    id,
                    PortRef {
                        node: dest,
                        port: 0,
                    },
                ],
                &|| false,
            )
            .unwrap();
        assert!(!out.cancelled);
        assert!(matches!(
            out.outputs[&id]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next(),
            Some(Value::Number(19.))
        ));
        assert_eq!(
            doc.encode().unwrap(),
            bytes,
            "viewer must never edit the file"
        );
    }

    #[test]
    fn late_wired_port_has_priority_and_does_not_request_unconnected_adapters() {
        use nodes::model::NodeKind;
        let mut graph = Graph::default();
        let points: Vec<_> = (0..43)
            .map(|_| graph.add(NodeKind::Point, [0., 0.]).unwrap())
            .collect();
        let dest = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let id = PortRef {
            node: *points.last().unwrap(),
            port: 3,
        };
        graph
            .node_mut(id.node)
            .unwrap()
            .params
            .insert("z".into(), 19.);
        graph
            .node_mut(dest)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        let mut doc = PortProject::from_legacy(Project::new("接続", graph)).unwrap();
        doc.connect(id, dest, "a").unwrap();
        let inspector = Inspector::new(Ok(doc));
        assert_eq!(
            (
                inspector.rows.len(),
                inspector.total_rows,
                inspector.wired_rows
            ),
            (128, 129, 1)
        );
        assert_eq!(inspector.rows[0].endpoint, id);
        assert_eq!(inspector.rows[0].receivers[0].trace.to, dest);
        assert_eq!(inspector.wired_requests(), [id]);
        let doc = inspector.document.as_ref().unwrap();
        let primary = PortRef {
            node: dest,
            port: 0,
        };
        let e = PortEvaluator::default()
            .evaluate_safe(doc, &[id, primary], &|| false)
            .unwrap();
        for (id, expected) in [(id, 19.0), (primary, 119.0)] {
            let out = e.outputs[&id].as_ref().unwrap();
            assert!(
                matches!(out.branches.values().flatten().next(), Some(Value::Number(x)) if *x == expected)
            );
        }
    }

    #[test]
    fn port_observation_reads_exact_endpoints_without_evaluating_or_saving() {
        use nodes::model::NodeKind;
        use nodes::multi_port::{X_PORT, Y_PORT, Z_PORT};

        let mut graph = Graph::default();
        let node = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        graph
            .bake_node(
                node,
                &Tree {
                    branches: BTreeMap::from([
                        (vec![2, 3], vec![Value::Point([2., -7., 19.])]),
                        (vec![5], vec![]),
                        (vec![9], vec![Value::Point([11., 13., -5.])]),
                    ]),
                },
            )
            .unwrap();
        let doc = PortProject::from_legacy(Project::new("端子の観測", graph)).unwrap();
        let before = doc.encode().unwrap();
        let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node, port });
        let evaluation = PortEvaluator::default()
            .evaluate_safe(&doc, &[z, x], &|| false)
            .unwrap();
        assert!(!evaluation.cancelled);
        let mut remaining = DETAIL_CELLS;
        for (endpoint, expected) in [(x, ["2", "11"]), (z, ["19", "-5"])] {
            let observed = summarize_port(
                evaluation.outputs.get(&endpoint),
                evaluation.timings.get(&endpoint).copied(),
                &mut remaining,
            );
            assert_eq!(observed.state, OutputState::Ready);
            assert_eq!(observed.kinds, vec![DataType::Number]);
            assert!(observed.timing.is_some());
            assert_eq!(observed.headline, "3 枝 · 2 個");
            let detail = observed.detail.unwrap();
            assert_eq!(
                detail.branches[0],
                (String::from("{2;3}"), vec![String::from(expected[0])])
            );
            assert_eq!(
                detail.branches[1],
                (String::from("{5}"), Vec::<String>::new())
            );
            assert_eq!(
                detail.branches[2],
                (String::from("{9}"), vec![String::from(expected[1])])
            );
        }
        let absent = summarize_port(evaluation.outputs.get(&y), None, &mut remaining);
        assert_eq!(absent.state, OutputState::Missing);
        assert!(absent.timing.is_none() && absent.detail.is_none());
        assert_eq!(doc.encode().unwrap(), before);
    }

    #[test]
    fn detail_budget_paginates_ten_thousand_values_and_keeps_empty_branches() {
        let tree = Ok(Tree {
            branches: BTreeMap::from([
                (
                    vec![1, 4],
                    (0..10_000).map(|n| Value::Number(f64::from(n))).collect(),
                ),
                (vec![9], vec![]),
            ]),
        });
        let mut remaining = DETAIL_CELLS;
        let first = summarize_port(Some(&tree), None, &mut remaining);
        assert_eq!(first.headline, "2 枝 · 10000 個");
        let detail = first.detail.unwrap();
        assert_eq!(detail.cells, 10_005);
        assert_eq!(detail.branches[0].0, "{1;4}");
        let values = &detail.branches[0].1;
        assert_eq!(detail_range(values.len(), 199), 9950..10_000);
        assert_eq!(values[9999], "9999");
        assert_eq!(
            detail.branches[1],
            (String::from("{9}"), Vec::<String>::new())
        );
        assert!(
            summarize_port(Some(&tree), None, &mut remaining)
                .detail
                .is_some()
        );
        assert!(
            summarize_port(Some(&tree), None, &mut remaining)
                .detail
                .is_some()
        );
        let omitted = summarize_port(Some(&tree), None, &mut remaining);
        assert!(omitted.detail.is_none());
        assert_eq!(omitted.headline, first.headline);
        assert_eq!(omitted.state, OutputState::Ready);
        assert_eq!(detail_range(0, usize::MAX), 0..0);
    }

    #[test]
    fn repeated_publication_caps_details_and_preserves_other_endpoint_summaries() {
        let tree = Ok(Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Number(7.); 10_000])]),
        });
        let endpoints = [1, 2, 3, 4].map(|node| PortRef { node, port: 1 });
        let mut inspector = Inspector::new(Err("fixture".into()));
        for endpoint in endpoints {
            let (tx, result) = mpsc::sync_channel(1);
            let mut remaining = DETAIL_CELLS;
            let preview = summarize_port(Some(&tree), None, &mut remaining);
            inspector.job = Some(Job {
                requested: vec![endpoint],
                cancel: Arc::new(AtomicBool::new(false)),
                result,
            });
            tx.send(Ok(BTreeMap::from([(endpoint, preview)]))).unwrap();
            inspector.poll_job();
            assert!(detail_cost(&inspector.published) <= DETAIL_CELLS);
            assert!(inspector.published[&endpoint].detail.is_some());
        }
        assert_eq!(inspector.published.len(), 4);
        assert_eq!(
            inspector
                .published
                .values()
                .filter(|preview| preview.detail.is_some())
                .count(),
            3
        );
        for preview in inspector.published.values() {
            assert_eq!(preview.headline, "1 枝 · 10000 個");
            assert_eq!(preview.kinds, vec![DataType::Number]);
        }
    }

    #[test]
    fn cancelling_an_actual_refresh_restores_the_last_good_detail() {
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let doc = PortProject::from_legacy(Project::new("refresh", graph)).unwrap();
        let bytes = doc.encode().unwrap();
        let endpoint = PortRef { node, port: 1 };
        let mut view = Inspector::new(Ok(doc));
        let ctx = egui::Context::default();
        let paint = |v: &mut Inspector| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 720.),
                    )),
                    ..Default::default()
                },
                |ctx| v.show_detail(ctx),
            );
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 720.),
                    )),
                    ..Default::default()
                },
                |ctx| v.show_detail(ctx),
            )
        };
        let settle = |v: &mut Inspector| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while v.job.is_some() {
                assert!(
                    Instant::now() < deadline,
                    "the real preview worker did not settle"
                );
                v.poll_job();
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let has = |frame: &egui::FullOutput, label: &str| {
            frame.shapes.iter().any(|s| find(&s.shape, label).is_some())
        };
        view.open_detail(endpoint);
        view.start(&ctx, vec![endpoint]);
        assert!(view.job.is_some());
        settle(&mut view);
        assert!(matches!(view.results, Some(Ok(()))));
        let old = &view.published[&endpoint];
        let (path, values) = &old.detail.as_ref().unwrap().branches[0];
        let path_label = format!("{path} · {} 個", values.len());
        assert!(has(&paint(&mut view), &path_label));

        view.start(&ctx, vec![endpoint]);
        let worker = view.job.as_ref().expect("real refresh started");
        worker.cancel.store(true, Ordering::Relaxed);
        let pending = paint(&mut view);
        assert!(has(&pending, "計算中") && !has(&pending, &path_label));
        settle(&mut view);
        assert!(matches!(&view.results, Some(Err(e)) if e==CANCELLED));
        let after = paint(&mut view);
        assert!(
            has(&after, &path_label),
            "cancelled refresh lost the last published detail"
        );
        assert!(!has(&after, "未計算"));
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn pending_error_recompute_hides_old_summary_and_hover_until_success() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Add, [100., 0.]).unwrap();
        let endpoint = PortRef {
            node: point,
            port: 1,
        };
        let mut doc = PortProject::from_legacy(Project::new("error refresh", graph)).unwrap();
        doc.connect(endpoint, target, "a").unwrap();
        let bytes = doc.encode().unwrap();
        let mut view = Inspector::new(Ok(doc));
        let mut remaining = DETAIL_CELLS;
        let old = summarize_port(
            Some(&Err("以前のエラー".into())),
            Some(NodeTiming {
                elapsed_ms: 12.5,
                cached: true,
            }),
            &mut remaining,
        );
        assert_eq!(old.state, OutputState::Error);
        let old_headline = old.headline.clone();
        view.published.insert(endpoint, old);

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        ctx.style_mut(|style| style.interaction.tooltip_delay = 0.);
        let mut fw = eframe::Frame::_new_kittest();
        let mut time = 0.;
        let mut render = |view: &mut Inspector, events: Vec<egui::Event>| {
            time += 0.15;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 740.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(view, ctx, &mut fw),
            )
        };

        let baseline = render(&mut view, vec![]);
        let summary = "確認済み出力の問題 (1 件)";
        assert!(frame_text_contains(&baseline, summary));
        let summary_pos = baseline
            .shapes
            .iter()
            .find_map(|s| {
                shape_text_pos(&s.shape, "確認済み出力の問題").filter(|p| s.clip_rect.contains(*p))
            })
            .unwrap();
        let _ = render(&mut view, vec![egui::Event::PointerMoved(summary_pos)]);
        for pressed in [true, false] {
            let _ = render(
                &mut view,
                vec![egui::Event::PointerButton {
                    pos: summary_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        let list_label = format!("#{} [{}] · {}", endpoint.node, endpoint.port, old_headline);
        let expanded = render(&mut view, vec![]);
        assert!(frame_text_contains(&expanded, &list_label));

        let (tx, result) = mpsc::sync_channel(1);
        view.job = Some(Job {
            requested: vec![endpoint],
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        let pending = render(&mut view, vec![]);
        assert!(frame_text_contains(&pending, "計算中"));
        assert!(!frame_text_contains(&pending, "確認済み出力の問題"));
        assert!(!frame_text_contains(&pending, &old_headline));
        assert!(!frame_text_contains(&pending, &list_label));
        assert_eq!(view.published[&endpoint].state, OutputState::Error);
        assert_eq!(view.published[&endpoint].headline, old_headline);

        let heading = view
            .rows
            .iter()
            .find(|row| row.endpoint == endpoint)
            .unwrap()
            .heading();
        let heading_pos = pending
            .shapes
            .iter()
            .find_map(|s| shape_text_pos(&s.shape, &heading).filter(|p| s.clip_rect.contains(*p)))
            .unwrap();
        let hover = hover_frame(&mut view, &mut render, heading_pos);
        assert!(frame_text_contains(&hover, "状態: 計算中"));
        assert!(!frame_text_contains(&hover, "状態: エラー"));
        assert!(!frame_text_contains(&hover, "12.500 ms"));

        let mut remaining = DETAIL_CELLS;
        let fresh = summarize_port(
            Some(&Ok(Tree::single(Value::Number(42.)))),
            Some(NodeTiming {
                elapsed_ms: 1.5,
                cached: false,
            }),
            &mut remaining,
        );
        let fresh_headline = fresh.headline.clone();
        tx.send(Ok(BTreeMap::from([(endpoint, fresh)]))).unwrap();
        view.poll_job();
        assert!(view.job.is_none());
        assert!(matches!(view.results, Some(Ok(()))));
        assert_eq!(view.published[&endpoint].state, OutputState::Ready);
        assert_eq!(view.published[&endpoint].headline, fresh_headline);
        let done = render(&mut view, vec![]);
        assert!(frame_text_contains(&done, &fresh_headline));
        assert!(!frame_text_contains(&done, &old_headline));
        assert!(!frame_text_contains(&done, "確認済み出力の問題"));
        assert!(!frame_text_contains(&done, "状態: エラー"));
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn cancelled_or_failed_error_recompute_restores_old_summary_and_hover() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Add, [100., 0.]).unwrap();
        let endpoint = PortRef {
            node: point,
            port: 1,
        };
        let mut doc = PortProject::from_legacy(Project::new("error restore", graph)).unwrap();
        doc.connect(endpoint, target, "a").unwrap();
        let bytes = doc.encode().unwrap();
        let mut view = Inspector::new(Ok(doc));
        let mut remaining = DETAIL_CELLS;
        let old = summarize_port(
            Some(&Err("以前のエラー".into())),
            Some(NodeTiming {
                elapsed_ms: 12.5,
                cached: true,
            }),
            &mut remaining,
        );
        assert_eq!(old.state, OutputState::Error);
        let old_headline = old.headline.clone();
        view.published.insert(endpoint, old);

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        ctx.style_mut(|style| style.interaction.tooltip_delay = 0.);
        let mut fw = eframe::Frame::_new_kittest();
        let mut time = 0.;
        let mut render = |view: &mut Inspector, events: Vec<egui::Event>| {
            time += 0.15;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 740.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(view, ctx, &mut fw),
            )
        };

        let baseline = render(&mut view, vec![]);
        assert!(frame_text_contains(&baseline, "確認済み出力の問題 (1 件)"));
        let summary_pos = baseline
            .shapes
            .iter()
            .find_map(|s| {
                shape_text_pos(&s.shape, "確認済み出力の問題").filter(|p| s.clip_rect.contains(*p))
            })
            .unwrap();
        let _ = render(&mut view, vec![egui::Event::PointerMoved(summary_pos)]);
        for pressed in [true, false] {
            let _ = render(
                &mut view,
                vec![egui::Event::PointerButton {
                    pos: summary_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        let list_label = format!("#{} [{}] · {}", endpoint.node, endpoint.port, old_headline);
        let expanded = render(&mut view, vec![]);
        assert!(frame_text_contains(&expanded, &list_label));

        let (tx, result) = mpsc::sync_channel(1);
        view.job = Some(Job {
            requested: vec![endpoint],
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        let pending = render(&mut view, vec![]);
        assert!(frame_text_contains(&pending, "計算中"));
        assert!(!frame_text_contains(&pending, "確認済み出力の問題"));
        assert!(!frame_text_contains(&pending, &old_headline));
        assert!(!frame_text_contains(&pending, &list_label));
        assert_eq!(view.published[&endpoint].state, OutputState::Error);

        let heading = view
            .rows
            .iter()
            .find(|row| row.endpoint == endpoint)
            .unwrap()
            .heading();
        let heading_pos = pending
            .shapes
            .iter()
            .find_map(|s| shape_text_pos(&s.shape, &heading).filter(|p| s.clip_rect.contains(*p)))
            .unwrap();
        let hover = hover_frame(&mut view, &mut render, heading_pos);
        assert!(frame_text_contains(&hover, "状態: 計算中"));
        assert!(!frame_text_contains(&hover, "状態: エラー"));
        assert!(!frame_text_contains(&hover, "12.500 ms"));

        view.job
            .as_ref()
            .unwrap()
            .cancel
            .store(true, Ordering::Relaxed);
        tx.send(Err("再計算失敗".into())).unwrap();
        view.poll_job();
        assert!(matches!(&view.results, Some(Err(e)) if e == CANCELLED));
        assert!(view.job.is_none());
        assert_eq!(view.published[&endpoint].state, OutputState::Error);
        assert_eq!(view.published[&endpoint].headline, old_headline);
        let restored = render(&mut view, vec![]);
        assert!(frame_text_contains(&restored, "確認済み出力の問題 (1 件)"));
        assert!(frame_text_contains(&restored, &old_headline));
        if !frame_text_contains(&restored, &list_label) {
            let summary_pos = restored
                .shapes
                .iter()
                .find_map(|s| {
                    shape_text_pos(&s.shape, "確認済み出力の問題")
                        .filter(|p| s.clip_rect.contains(*p))
                })
                .unwrap();
            let _ = render(&mut view, vec![egui::Event::PointerMoved(summary_pos)]);
            for pressed in [true, false] {
                let _ = render(
                    &mut view,
                    vec![egui::Event::PointerButton {
                        pos: summary_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            let reopened = render(&mut view, vec![]);
            assert!(frame_text_contains(&reopened, &list_label));
        }
        let heading_pos = restored
            .shapes
            .iter()
            .find_map(|s| shape_text_pos(&s.shape, &heading).filter(|p| s.clip_rect.contains(*p)))
            .unwrap();
        let restored_hover = hover_frame(&mut view, &mut render, heading_pos);
        assert!(frame_text_contains(&restored_hover, "状態: エラー"));
        assert!(frame_text_contains(&restored_hover, "12.500 ms"));
        assert!(!frame_text_contains(&restored_hover, "状態: 計算中"));

        let (tx, result) = mpsc::sync_channel(1);
        view.job = Some(Job {
            requested: vec![endpoint],
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        let pending_again = render(&mut view, vec![]);
        assert!(!frame_text_contains(&pending_again, "確認済み出力の問題"));
        assert!(!frame_text_contains(&pending_again, &old_headline));
        assert_eq!(view.published[&endpoint].state, OutputState::Error);
        tx.send(Err("別の失敗".into())).unwrap();
        view.poll_job();
        assert!(matches!(&view.results, Some(Err(e)) if e == "別の失敗"));
        assert!(view.job.is_none());
        assert_eq!(view.published[&endpoint].state, OutputState::Error);
        assert_eq!(view.published[&endpoint].headline, old_headline);
        let failed = render(&mut view, vec![]);
        assert!(frame_text_contains(&failed, "確認済み出力の問題 (1 件)"));
        assert!(frame_text_contains(&failed, &old_headline));
        assert!(!frame_text_contains(&failed, "エラー: 別の失敗"));
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn scrolling_old_values_does_not_hide_the_start_of_a_new_page_or_branch() {
        use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Shape};

        let mut graph = Graph::default();
        let input = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let pattern = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let source = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let tree = |rows: [(u32, Vec<f64>); 2]| Tree {
            branches: rows
                .into_iter()
                .map(|(branch, values)| {
                    (
                        vec![branch],
                        values.into_iter().map(Value::Number).collect(),
                    )
                })
                .collect(),
        };
        graph
            .bake_node(
                input,
                &tree([
                    (3, (0..120).map(f64::from).collect()),
                    (9, (1000..1120).map(f64::from).collect()),
                ]),
            )
            .unwrap();
        graph
            .bake_node(pattern, &tree([(3, vec![1.; 120]), (9, vec![1.; 120])]))
            .unwrap();
        let mut doc = PortProject::from_legacy(Project::new("詳細ページの先頭", graph)).unwrap();
        doc.connect(PortRef::primary(input), source, "list")
            .unwrap();
        doc.connect(PortRef::primary(pattern), source, "pattern")
            .unwrap();
        let bytes = doc.encode().unwrap();
        let endpoint = PortRef {
            node: source,
            port: nodes::multi_port::DISPATCH_A_PORT,
        };
        let mut view = Inspector::new(Ok(doc));
        let ctx = egui::Context::default();
        view.start(&ctx, vec![endpoint]);
        let limit = Instant::now() + Duration::from_secs(5);
        while view.job.is_some() {
            assert!(
                Instant::now() < limit,
                "actual preview worker did not finish"
            );
            view.poll_job();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(matches!(view.results, Some(Ok(()))));
        assert_eq!(
            view.published[&endpoint].detail.as_ref().unwrap().branches[0]
                .1
                .len(),
            120
        );
        view.open_detail(endpoint);

        fn locate(s: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
            match s {
                Shape::Text(text) if text.galley.text() == label => {
                    let p = text.visual_bounding_rect().center();
                    clip.contains(p).then_some(p)
                }
                Shape::Vec(items) => items.iter().find_map(|s| locate(s, clip, label)),
                _ => None,
            }
        }
        let visible = |f: &egui::FullOutput, label: &str| {
            f.shapes
                .iter()
                .find_map(|s| locate(&s.shape, s.clip_rect, label))
        };
        let run = |v: &mut Inspector, events| {
            ctx.run(
                RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 740.))),
                    events,
                    ..Default::default()
                },
                |ctx| v.show_detail(ctx),
            )
        };
        let click = |v: &mut Inspector, label: &str| {
            let f = run(v, vec![]);
            let p = visible(&f, label).expect("real detail navigation control");
            let _ = run(v, vec![Event::PointerMoved(p)]);
            for pressed in [true, false] {
                let _ = run(
                    v,
                    vec![Event::PointerButton {
                        pos: p,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
        };
        let scroll_to_bottom = |v: &mut Inspector, first: &str, last: &str| {
            let f = run(v, vec![]);
            let p = visible(&f, first).expect("value before scrolling");
            let _ = run(v, vec![Event::PointerMoved(p)]);
            for _ in 0..6 {
                let _ = run(
                    v,
                    vec![Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: egui::vec2(0., -650.),
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
            let f = (0..32).fold(f, |_, _| run(v, vec![]));
            assert!(
                visible(&f, last).is_some(),
                "values scrolled to actual last line"
            );
            assert!(visible(&f, first).is_none(), "viewport clipped first line");
        };
        let _ = run(&mut view, vec![]);
        scroll_to_bottom(&mut view, "[0] 0", "[49] 49");
        click(&mut view, "次の値");
        let first = run(&mut view, vec![]);
        assert_eq!(view.detail_page, 1);
        assert!(
            visible(&first, "[50] 50").is_some(),
            "next page retained the old scroll offset"
        );
        assert!(visible(&first, "[0] 0").is_none());

        scroll_to_bottom(&mut view, "[50] 50", "[99] 99");
        click(&mut view, "次の枝");
        let other = run(&mut view, vec![]);
        assert_eq!((view.detail_branch, view.detail_page), (1, 0));
        assert!(
            visible(&other, "[0] 1000").is_some(),
            "next branch retained the old scroll offset"
        );
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
    }

    #[test]
    fn legacy_typed_detail_shows_path_item_indices_separately_from_branch_paths() {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp = Scratch(std::env::temp_dir().join(format!(
            "nodes-port-path-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        fs::create_dir(&temp.0).unwrap();
        let source_file = temp.0.join("パスの値.morph");

        let mut graph = Graph::default();
        let index_source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let mask = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let make_path = graph.add(NodeKind::ConstructPath, [0.; 2]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let authored = [
            (1, vec![2, 10]),
            (2, vec![10, 2]),
            (10, (1..=32).collect::<Vec<_>>()),
            (11, (1..=12).chain(std::iter::once(99)).collect::<Vec<_>>()),
        ];
        graph
            .bake_node(
                index_source,
                &Tree {
                    branches: authored
                        .iter()
                        .map(|(branch, path)| {
                            (
                                vec![*branch],
                                path.iter().map(|&i| Value::Number(f64::from(i))).collect(),
                            )
                        })
                        .collect(),
                },
            )
            .unwrap();
        graph
            .bake_node(
                mask,
                &Tree {
                    branches: authored
                        .iter()
                        .map(|(branch, _)| (vec![*branch], vec![Value::Number(1.)]))
                        .collect(),
                },
            )
            .unwrap();
        graph.connect(index_source, make_path, "tree").unwrap();
        graph.connect(make_path, dispatch, "list").unwrap();
        graph.connect(mask, dispatch, "pattern").unwrap();
        let mut doc = PortProject::from_legacy(Project::new("パスの値と枝の番号", graph)).unwrap();
        let endpoint = PortRef {
            node: dispatch,
            port: DISPATCH_A_PORT,
        };
        doc.connect(endpoint, target, "value").unwrap();
        let original = doc.encode().unwrap();
        fs::write(&source_file, &original).unwrap();
        let doc = PortProject::load_tagged(&source_file).unwrap();

        // The same safe evaluator feeding the native worker really returns Path
        // items, not text labels or the branch's name.
        let evaluation = PortEvaluator::default()
            .evaluate_safe(&doc, &[endpoint], &|| false)
            .unwrap();
        let evaluated = evaluation.outputs[&endpoint].as_ref().unwrap();
        assert_eq!(evaluated.branches.len(), authored.len());
        for (branch, path) in &authored {
            assert!(matches!(
                &evaluated.branches[&vec![*branch]][..],
                [Value::Path(indices)] if indices == path
            ));
        }

        let mut inspector = Inspector::new(Ok(doc));
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let paint = |view: &mut Inspector, frame: &mut eframe::Frame, events| {
            ctx.run(
                RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 740.))),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(view, ctx, frame),
            )
        };
        fn locate(shape: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == label && !text.galley.elided => {
                    let point = text.visual_bounding_rect().center();
                    clip.contains(point).then_some(point)
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|s| locate(s, clip, label)),
                _ => None,
            }
        }
        let visible = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| locate(&s.shape, s.clip_rect, label))
        };
        let click = |view: &mut Inspector, frame: &mut eframe::Frame, label: &str| {
            let output = paint(view, frame, vec![]);
            let p = visible(&output, label).unwrap_or_else(|| panic!("no visible {label}"));
            let _ = paint(view, frame, vec![Event::PointerMoved(p)]);
            let _ = paint(
                view,
                frame,
                vec![Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                }],
            );
            paint(
                view,
                frame,
                vec![Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            )
        };
        let _ = paint(&mut inspector, &mut frame, vec![]);
        let _ = click(&mut inspector, &mut frame, "結果を計算");
        let timeout = Instant::now() + Duration::from_secs(5);
        let result_frame = loop {
            let output = paint(&mut inspector, &mut frame, vec![]);
            if inspector.results.is_some() {
                break output;
            }
            assert!(
                Instant::now() < timeout,
                "actual path preview worker did not finish"
            );
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(matches!(inspector.results, Some(Ok(()))));
        assert_eq!(inspector.published[&endpoint].state, OutputState::Ready);
        assert_eq!(inspector.published[&endpoint].kinds, [DataType::Path]);
        let inline_shows_item = visible(&result_frame, "{1}  1 個  |  [パス {2;10}]").is_some();

        let _ = click(&mut inspector, &mut frame, "詳細");
        let _ = paint(&mut inspector, &mut frame, vec![]);
        let details = paint(&mut inspector, &mut frame, vec![]);
        assert_eq!(inspector.detail_endpoint, Some(endpoint));
        assert!(visible(&details, "{1} · 1 個").is_some());
        assert!(
            visible(&details, "[0] パス {2;10}").is_some(),
            "typed path item preview hides its indices"
        );
        assert!(inline_shows_item, "inline path preview hides its indices");

        let _ = click(&mut inspector, &mut frame, "次の枝");
        let second = paint(&mut inspector, &mut frame, vec![]);
        assert!(visible(&second, "{2} · 1 個").is_some());
        assert!(visible(&second, "[0] パス {10;2}").is_some());

        let _ = click(&mut inspector, &mut frame, "次の枝");
        let third = paint(&mut inspector, &mut frame, vec![]);
        assert!(visible(&third, "{10} · 1 個").is_some());
        assert!(visible(&third, "[0] パス {1;2;3;4;5;6;7;8;9;10;11;12;…}").is_some());
        let copied = |output: &egui::FullOutput| {
            output
                .platform_output
                .commands
                .iter()
                .filter_map(|command| {
                    if let egui::OutputCommand::CopyText(text) = command {
                        Some(text.clone())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert!(copied(&third).is_empty(), "preview copied without consent");
        assert!(
            visible(&third, "パスをコピー").is_some(),
            "long typed Path has no explicit full copy control"
        );
        let pressed = click(&mut inspector, &mut frame, "パスをコピー");
        assert_eq!(
            copied(&pressed),
            [nodes::data_tree::path_text(&authored[2].1)]
        );
        let changed = click(&mut inspector, &mut frame, "次の枝");
        assert!(
            copied(&changed).is_empty(),
            "changing the branch copied a value"
        );
        let fourth = paint(&mut inspector, &mut frame, vec![]);
        assert!(visible(&fourth, "{11} · 1 個").is_some());
        assert!(visible(&fourth, "[0] パス {1;2;3;4;5;6;7;8;9;10;11;12;…}").is_some());
        let pressed = click(&mut inspector, &mut frame, "パスをコピー");
        assert_eq!(
            copied(&pressed),
            [nodes::data_tree::path_text(&authored[3].1)]
        );
        assert!(
            inspector.job.is_none(),
            "clipboard command did extra evaluation"
        );
        assert_eq!(
            inspector.document.as_ref().unwrap().encode().unwrap(),
            original
        );
        assert_eq!(fs::read(&source_file).unwrap(), original);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
    }

    #[test]
    fn copy_metadata_has_lower_priority_than_visual_pages() {
        let tree = Ok(Tree {
            branches: BTreeMap::from([(
                vec![5],
                vec![
                    Value::Path(vec![1; nodes::data_tree::MAX_DEPTH + 1]),
                    Value::Path(vec![3; 13]),
                    Value::Path(vec![7; nodes::data_tree::MAX_DEPTH]),
                ],
            )]),
        });
        let mut available = 19;
        let mut summary = summarize_port(Some(&tree), None, &mut available);
        let detail = summary.detail.as_mut().unwrap();
        assert_eq!(detail.cells, 5);
        assert_eq!(available, 14);
        let normal = detail.branches.clone();
        let Ok(value) = &tree else { unreachable!() };
        keep_exact_path_values(detail, value, &mut available);
        assert_eq!(available, 0);
        assert_eq!(detail.exact_paths.len(), 1);
        assert_eq!(&*detail.exact_paths[&(0, 1)], &[3; 13]);
        assert!(!detail.exact_paths.contains_key(&(0, 0)));
        detail.keep_exact_paths(&mut available);
        assert!(detail.exact_paths.is_empty());
        assert_eq!(detail.branches, normal);

        // A newly calculated copy option must not force an older visual
        // detail page out of the shared session budget.
        let [old_id, new_id] = [1, 2].map(|port| PortRef { node: 1, port });
        let old_tree = Ok(Tree {
            branches: BTreeMap::from([(vec![1], vec![Value::Number(1.); DETAIL_CELLS - 7])]),
        });
        let new_tree = Ok(Tree {
            branches: BTreeMap::from([(vec![2], vec![Value::Path(vec![6; 13])])]),
        });
        let mut remaining = DETAIL_CELLS;
        let old = summarize_port(Some(&old_tree), None, &mut remaining);
        let mut remaining = DETAIL_CELLS;
        let mut new = summarize_port(Some(&new_tree), None, &mut remaining);
        let Ok(new_values) = &new_tree else {
            unreachable!()
        };
        keep_exact_path_values(new.detail.as_mut().unwrap(), new_values, &mut remaining);
        assert!(!new.detail.as_ref().unwrap().exact_paths.is_empty());

        let mut inspector = Inspector::new(Err("publication budget only".into()));
        inspector.published.insert(old_id, old);
        let (tx, result) = mpsc::sync_channel(1);
        inspector.job = Some(Job {
            requested: vec![new_id],
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        tx.send(Ok(BTreeMap::from([(new_id, new)]))).unwrap();
        inspector.poll_job();
        let old = inspector.published[&old_id]
            .detail
            .as_ref()
            .expect("old visual page retained");
        let new = inspector.published[&new_id]
            .detail
            .as_ref()
            .expect("new visual page retained");
        assert!(new.exact_paths.is_empty());
        assert!(old.exact_paths.is_empty());
        assert_eq!(old.cells + new.cells, DETAIL_CELLS - 2);
    }

    #[test]
    fn replacement_counts_only_surviving_detail_pages() {
        let make_summary = |value| {
            let tree = Ok(Tree {
                branches: BTreeMap::from([
                    (vec![1], vec![Value::Number(value); 12_000]),
                    (vec![2], vec![]),
                    (vec![10], vec![Value::Number(10.)]),
                ]),
            });
            let mut available = DETAIL_CELLS;
            summarize_port(Some(&tree), None, &mut available)
        };
        let [x, y, z] = [1, 2, 3].map(|port| PortRef { node: 1, port });
        let mut inspector = Inspector::new(Err("cache only".into()));
        let send = |v: &mut Inspector, endpoint, value| {
            let (tx, result) = mpsc::sync_channel(1);
            v.job = Some(Job {
                requested: vec![endpoint],
                cancel: Arc::new(AtomicBool::new(false)),
                result,
            });
            tx.send(Ok(BTreeMap::from([(endpoint, make_summary(value))])))
                .unwrap();
            v.poll_job();
        };
        inspector
            .published
            .extend([(x, make_summary(1.)), (y, make_summary(2.))]);
        let original = detail_cost(&inspector.published);
        send(&mut inspector, x, 3.);
        assert_eq!(
            detail_cost(&inspector.published),
            original,
            "replacement evicted detail that fits in the final budget"
        );
        let x_data = inspector.published[&x].detail.as_ref().unwrap();
        let y_data = inspector.published[&y].detail.as_ref().unwrap();
        assert_eq!(x_data.branches[0].1[0], "3");
        assert_eq!(y_data.branches[0].1[0], "2");
        assert_eq!(y_data.branches[1], ("{2}".into(), vec![]));
        assert_eq!(y_data.branches[2], ("{10}".into(), vec!["10".into()]));

        send(&mut inspector, z, 4.);
        assert!(detail_cost(&inspector.published) <= DETAIL_CELLS);
        assert!(inspector.published[&z].detail.is_some());
        assert_eq!(inspector.published.len(), 3);
        assert!(
            inspector.published[&y].detail.is_none(),
            "genuine overflow must still evict optional detail"
        );
    }

    #[test]
    fn detail_window_keeps_endpoint_identity_and_does_not_start_a_job() {
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let doc = PortProject::from_legacy(Project::new("detail", graph)).unwrap();
        let before = doc.encode().unwrap();
        let mut view = Inspector::new(Ok(doc));
        let x = PortRef { node, port: 1 };
        let z = PortRef { node, port: 3 };
        let ok = Ok(Tree::single(Value::Number(2.)));
        let err = Err("fixture Z failure".into());
        let mut remaining = DETAIL_CELLS;
        view.published
            .insert(x, summarize_port(Some(&ok), None, &mut remaining));
        view.published
            .insert(z, summarize_port(Some(&err), None, &mut remaining));
        view.open_detail(z);
        let ctx = egui::Context::default();
        let render = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960., 720.),
            )),
            ..Default::default()
        };
        let _ = ctx.run(render(), |ctx| view.show_detail(ctx));
        let frame = ctx.run(render(), |ctx| view.show_detail(ctx));
        let heading = format!("出力 Z [3] · #{node}");
        assert!(
            frame
                .shapes
                .iter()
                .any(|s| find(&s.shape, &heading).is_some())
        );
        assert!(
            frame
                .shapes
                .iter()
                .any(|s| find(&s.shape, "エラー: fixture Z failure").is_some())
        );
        assert_eq!(view.detail_endpoint, Some(z));
        assert!(view.job.is_none());
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), before);
    }

    #[test]
    fn error_missing_empty_and_timing_are_not_conflated() {
        let mut remaining = DETAIL_CELLS;
        let error = Err("bad input".to_owned());
        let timing = NodeTiming {
            elapsed_ms: 3.25,
            cached: true,
        };
        let failed = summarize_port(Some(&error), Some(timing), &mut remaining);
        assert_eq!(failed.state, OutputState::Error);
        assert_eq!(failed.timing, Some(timing));
        assert!(failed.metadata(DataType::Any).contains("3.250 ms (再利用)"));
        assert!(failed.detail.is_none());
        let missing = summarize_port(None, Some(timing), &mut remaining);
        assert_eq!(missing.state, OutputState::Missing);
        assert!(missing.timing.is_none());
        let empty = Ok(Tree {
            branches: BTreeMap::from([(vec![5], vec![])]),
        });
        let invalid_time = NodeTiming {
            elapsed_ms: f64::NAN,
            cached: false,
        };
        let observed = summarize_port(Some(&empty), Some(invalid_time), &mut remaining);
        assert_eq!(observed.state, OutputState::Empty);
        assert!(observed.timing.is_none());
        assert_eq!(observed.headline, "1 枝 · 0 個");
        assert_eq!(observed.detail.unwrap().branches.len(), 1);
    }

    #[test]
    fn previews_bound_branch_path_items_and_extreme_digits() {
        let values = [f64::MAX, f64::from_bits(1), -0.0, 1e-7, 1e10, 42.0, 123.0];
        let deep: Vec<u32> = (0..=13).collect();
        let preview = describe(&Tree {
            branches: BTreeMap::from([
                (deep, values.into_iter().map(Value::Number).collect()),
                (vec![1], vec![]),
                (vec![2], vec![]),
                (vec![3], vec![]),
                (vec![4], vec![Value::Number(987.0)]),
            ]),
        });
        assert_eq!(preview.headline, "5 枝 · 8 個");
        assert!(preview.paths[0].starts_with("{0;1;2;3;4;5;6;7;8;9;10;11;…}  7 個  |  ["));
        let contents = preview.paths[0]
            .split_once(" |  [")
            .unwrap()
            .1
            .strip_suffix(", …]")
            .unwrap();
        let shown = contents.split(", ").collect::<Vec<_>>();
        assert_eq!(shown.len(), 6);
        for (text, value) in shown.into_iter().zip(&values[..6]) {
            assert!(text.len() <= 24, "{text}");
            assert_eq!(text.parse::<f64>().unwrap().to_bits(), value.to_bits());
        }
        assert_eq!(
            &preview.paths[1..],
            &["{1}  空", "{2}  空", "{3}  空", "ほか 1 枝"]
        );
    }

    fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
            _ => None,
        }
    }
    fn frame_text_contains(frame: &egui::FullOutput, needle: &str) -> bool {
        fn contains(shape: &egui::Shape, needle: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.text().contains(needle),
                egui::Shape::Vec(parts) => parts.iter().any(|s| contains(s, needle)),
                _ => false,
            }
        }
        frame.shapes.iter().any(|s| contains(&s.shape, needle))
    }
    fn shape_text_pos(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                Some(t.visual_bounding_rect().center())
            }
            egui::Shape::Vec(parts) => parts.iter().find_map(|s| shape_text_pos(s, needle)),
            _ => None,
        }
    }
    fn hover_frame(
        view: &mut Inspector,
        render: &mut impl FnMut(&mut Inspector, Vec<egui::Event>) -> egui::FullOutput,
        pos: egui::Pos2,
    ) -> egui::FullOutput {
        let mut frame = render(view, vec![egui::Event::PointerMoved(pos)]);
        for _ in 0..4 {
            frame = render(view, vec![egui::Event::PointerMoved(pos)]);
        }
        frame
    }
    #[test]
    fn cancelled_job_cannot_publish_an_already_queued_result() {
        let mut inspector = Inspector::new(Err("fixture".into()));
        let (tx, result) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(true));
        inspector.job = Some(Job {
            requested: Vec::new(),
            cancel,
            result,
        });
        inspector.poll_job();
        assert!(
            inspector.job.is_some(),
            "do not start another job before the old worker exits"
        );
        assert!(inspector.results.is_none());
        tx.send(Ok(BTreeMap::new())).unwrap();
        inspector.poll_job();
        assert!(inspector.job.is_none());
        assert!(matches!(inspector.results, Some(Err(ref msg)) if msg == CANCELLED));

        let (tx, result) = mpsc::sync_channel(1);
        inspector.job = Some(Job {
            requested: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        tx.send(Ok(BTreeMap::new())).unwrap();
        inspector.poll_job();
        assert!(matches!(inspector.results, Some(Ok(_))));
    }

    #[test]
    fn stop_click_wins_over_result_arriving_before_release_frame() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let x = PortRef {
            node: point,
            port: 1,
        };
        let z = PortRef {
            node: point,
            port: 3,
        };
        let doc = PortProject::from_legacy(Project::new("試験", graph)).unwrap();
        let mut inspector = Inspector::new(Ok(doc));
        inspector
            .published
            .insert(x, Preview::message("保持するX=2".into()));
        let (tx, result) = mpsc::sync_channel(1);
        inspector.job = Some(Job {
            requested: vec![z],
            cancel: Arc::new(AtomicBool::new(false)),
            result,
        });
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut fw = eframe::Frame::_new_kittest();
        let mut render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(&mut inspector, ctx, &mut fw),
            )
        };
        let _ = render(vec![]);
        let frame = render(vec![]);
        let button = frame
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, "中止"))
            .unwrap();
        let click = |pressed| egui::Event::PointerButton {
            pos: button,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = render(vec![egui::Event::PointerMoved(button), click(true)]);
        tx.send(Ok(BTreeMap::from([(
            z,
            Preview::message("漏れてはいけないZ=19".into()),
        )])))
        .unwrap();
        let held = render(vec![]);
        assert!(held.shapes.iter().any(|s| find(&s.shape, "中止").is_some()));
        assert!(
            held.shapes
                .iter()
                .any(|s| find(&s.shape, "保持するX=2").is_some())
        );
        assert!(
            !held
                .shapes
                .iter()
                .any(|s| find(&s.shape, "漏れてはいけないZ=19").is_some())
        );
        let frame = render(vec![click(false)]);
        assert!(
            frame
                .shapes
                .iter()
                .any(|s| find(&s.shape, CANCELLED).is_some())
        );
        assert!(matches!(inspector.results, Some(Err(ref e)) if e == CANCELLED));
        assert!(inspector.published.contains_key(&x));
        assert!(!inspector.published.contains_key(&z));
    }

    #[test]
    fn separate_read_only_viewer_shows_real_dispatch_wires_and_explicit_values() {
        replay_dispatch(false, false, false);
    }
    #[test]
    fn keyboard_calculates_without_enabling_save() {
        replay_dispatch(true, false, false);
    }
    #[test]
    fn wire_trace_uses_source_port_and_target_id_without_editing() {
        replay_dispatch(false, true, false);
    }
    #[test]
    fn wire_trace_is_keyboard_focusable_without_evaluation() {
        replay_dispatch(true, true, false);
    }
    #[test]
    fn long_same_name_wire_uses_unelided_ids_in_compact_keyboard_layout() {
        replay_dispatch(true, true, true);
    }
    fn has_full_text(frame: &egui::FullOutput, label: &str) -> bool {
        fn includes(shape: &egui::Shape, clip: egui::Rect, label: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => {
                    t.galley.text() == label
                        && !t.galley.elided
                        && clip.contains(t.pos)
                        && clip.contains(t.pos + t.galley.size())
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| includes(s, clip, label)),
                _ => false,
            }
        }
        frame
            .shapes
            .iter()
            .any(|s| includes(&s.shape, s.clip_rect, label))
    }
    fn replay_dispatch(keyboard: bool, trace_only: bool, compact: bool) {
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
        let dir = std::env::temp_dir().join(format!("nodes-port-ui-{}-{now}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = Scratch(dir);
        let ports = dir.0.join("ports.morph");
        let v1 = dir.0.join("normal.morph");
        let mut graph = Graph::default();
        let list = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let mask = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let a = graph.add(NodeKind::MathBounds, [0.; 2]).unwrap();
        let b = graph.add(NodeKind::MathBounds, [0.; 2]).unwrap();
        let source_name = if compact {
            "振り分け".repeat(30)
        } else {
            "振り分け".into()
        };
        let sink_name = if compact {
            "受け取る".repeat(30)
        } else {
            "受け取る".into()
        };
        for (id, label) in [(dispatch, &source_name), (a, &sink_name), (b, &sink_name)] {
            graph.node_mut(id).unwrap().name = label.clone();
        }
        let list_tree = |a: &[f64], b: &[f64]| Tree {
            branches: BTreeMap::from([
                (vec![0, 1], a.iter().copied().map(Value::Number).collect()),
                (vec![0, 2], b.iter().copied().map(Value::Number).collect()),
            ]),
        };
        graph
            .bake_node(list, &list_tree(&[1., 2., 3., 4.], &[9.]))
            .unwrap();
        graph
            .bake_node(mask, &list_tree(&[1., 0.], &[1., 0.]))
            .unwrap();
        graph.connect(list, dispatch, "list").unwrap();
        graph.connect(mask, dispatch, "pattern").unwrap();
        let legacy = Project::new("通常作品", graph);
        persistence::save(&v1, &legacy).unwrap();
        let v1_bytes = fs::read(&v1).unwrap();
        let mut port = PortProject::from_legacy(legacy).unwrap();
        let a_output = PortRef {
            node: dispatch,
            port: DISPATCH_A_PORT,
        };
        let b_output = PortRef {
            node: dispatch,
            port: DISPATCH_B_PORT,
        };
        port.connect(a_output, a, "values").unwrap();
        port.connect(b_output, b, "values").unwrap();
        let initial = port.encode().unwrap();
        fs::write(&ports, &initial).unwrap();
        assert!(
            PortProject::load_tagged(&v1).is_err(),
            "Do not admit normal editor files here"
        );

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut inspector = Inspector::new(PortProject::load_tagged(&ports));
        let mut fw = eframe::Frame::_new_kittest();
        let render = |app: &mut Inspector, fw: &mut eframe::Frame, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        if compact {
                            egui::vec2(560., 400.)
                        } else {
                            egui::vec2(760., 560.)
                        },
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, fw),
            )
        };
        let lookup = |frame: &egui::FullOutput, text: &str| {
            frame.shapes.iter().find_map(|s| find(&s.shape, text))
        };
        let _ = render(&mut inspector, &mut fw, vec![]);
        let initial_frame = render(&mut inspector, &mut fw, vec![]);
        let assert_source_headings = |frame: &egui::FullOutput| {
            for label in [
                format!("出力 A [1] · #{dispatch}"),
                format!("出力 B [2] · #{dispatch}"),
            ] {
                assert!(
                    has_full_text(frame, &label),
                    "source heading hidden: {label}"
                );
            }
        };
        assert_source_headings(&initial_frame);
        if !compact {
            for label in [
                format!("振り分け #{dispatch} · A [1]"),
                format!("振り分け #{dispatch} · B [2]"),
                format!("接続先 #{a} / values: 受け取る"),
                format!("接続先 #{b} / values: 受け取る"),
            ] {
                assert!(lookup(&initial_frame, &label).is_some(), "{label}");
            }
        }
        assert!(inspector.results.is_none());
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        if trace_only {
            let click = |app: &mut Inspector,
                         fw: &mut eframe::Frame,
                         origin: &egui::FullOutput,
                         text: &str| {
                let p = lookup(origin, text).unwrap_or_else(|| panic!("no {text}"));
                let _ = render(app, fw, vec![egui::Event::PointerMoved(p)]);
                for pressed in [true, false] {
                    let _ = render(
                        app,
                        fw,
                        vec![egui::Event::PointerButton {
                            pos: p,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                }
                render(app, fw, vec![])
            };
            let keytap = |app: &mut Inspector, fw: &mut eframe::Frame, k, modifiers| {
                for pressed in [true, false] {
                    let _ = render(app, fw, vec![key(k, pressed, modifiers)]);
                }
                render(app, fw, vec![])
            };
            let a_text = format!("出力 A [1] · #{dispatch} → 入力 values · #{a}");
            let b_text = format!("出力 B [2] · #{dispatch} → 入力 values · #{b}");
            let focus_receiver = |app: &mut Inspector, fw: &mut eframe::Frame, trace: Trace| {
                let marker = receiver_widget_key(&trace);
                let expected = ctx
                    .data(|data| data.get_temp::<egui::Id>(marker))
                    .expect("receiver widget did not render");
                for _ in 0..16 {
                    if ctx.memory(|memo| memo.focused()) == Some(expected) {
                        return;
                    }
                    keytap(app, fw, egui::Key::Tab, egui::Modifiers::NONE);
                }
                assert_eq!(
                    ctx.memory(|memo| memo.focused()),
                    Some(expected),
                    "Tab could not focus the exact receiver {trace:?}"
                );
            };
            let first = if keyboard {
                focus_receiver(
                    &mut inspector,
                    &mut fw,
                    Trace {
                        from: a_output,
                        to: a,
                        input: "values".into(),
                    },
                );
                keytap(
                    &mut inspector,
                    &mut fw,
                    egui::Key::Enter,
                    egui::Modifiers::NONE,
                )
            } else {
                click(
                    &mut inspector,
                    &mut fw,
                    &initial_frame,
                    &format!("接続先 #{a} / values: 受け取る"),
                )
            };
            assert_eq!(
                inspector.trace,
                Some(Trace {
                    from: a_output,
                    to: a,
                    input: "values".into()
                })
            );
            assert!(has_full_text(&first, &a_text) && lookup(&first, &b_text).is_none());
            let second = if keyboard {
                focus_receiver(
                    &mut inspector,
                    &mut fw,
                    Trace {
                        from: b_output,
                        to: b,
                        input: "values".into(),
                    },
                );
                keytap(
                    &mut inspector,
                    &mut fw,
                    egui::Key::Enter,
                    egui::Modifiers::NONE,
                )
            } else {
                click(
                    &mut inspector,
                    &mut fw,
                    &first,
                    &format!("接続先 #{b} / values: 受け取る"),
                )
            };
            assert_eq!(
                inspector.trace,
                Some(Trace {
                    from: b_output,
                    to: b,
                    input: "values".into()
                })
            );
            assert!(has_full_text(&second, &b_text) && lookup(&second, &a_text).is_none());
            assert!(inspector.job.is_none() && inspector.results.is_none());
            let _ = keytap(
                &mut inspector,
                &mut fw,
                egui::Key::S,
                egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
            );
            let cleared = click(&mut inspector, &mut fw, &second, "選択を解除");
            assert!(inspector.trace.is_none() && lookup(&cleared, &b_text).is_none());
            assert_source_headings(&cleared);
            let returned = keytap(
                &mut inspector,
                &mut fw,
                egui::Key::Enter,
                egui::Modifiers::NONE,
            );
            assert!(
                has_full_text(&returned, &b_text),
                "clear should restore focus to the selected wire"
            );
            assert!(inspector.job.is_none() && inspector.results.is_none());
            assert_eq!(
                inspector.document.as_ref().unwrap().encode().unwrap(),
                initial
            );
            drop(inspector);
            assert_eq!(fs::read(&ports).unwrap(), initial);
            assert_eq!(fs::read(&v1).unwrap(), v1_bytes);
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
            return;
        }
        if keyboard {
            for k in [egui::Key::Tab, egui::Key::Enter] {
                for pressed in [true, false] {
                    let _ = render(
                        &mut inspector,
                        &mut fw,
                        vec![key(k, pressed, egui::Modifiers::NONE)],
                    );
                }
            }
            assert!(
                inspector.job.is_some() || inspector.results.is_some(),
                "Tab then Enter should calculate without pointer input"
            );
        } else {
            let button = lookup(&initial_frame, "結果を計算").unwrap();
            let _ = render(
                &mut inspector,
                &mut fw,
                vec![egui::Event::PointerMoved(button)],
            );
            for pressed in [true, false] {
                let _ = render(
                    &mut inspector,
                    &mut fw,
                    vec![egui::Event::PointerButton {
                        pos: button,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        }
        let started = Instant::now();
        let rendered = loop {
            let view = render(&mut inspector, &mut fw, vec![]);
            if inspector.results.is_some() {
                break view;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(3),
                "viewer did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        for label in [
            "2 枝 · 3 個",
            "2 枝 · 2 個",
            "{0;1}  2 個  |  [1, 3]",
            "{0;1}  2 個  |  [2, 4]",
            "{0;2}  1 個  |  [9]",
            "{0;2}  空",
        ] {
            assert!(lookup(&rendered, label).is_some(), "{label}");
        }
        if keyboard {
            for pressed in [true, false] {
                let _ = render(
                    &mut inspector,
                    &mut fw,
                    vec![key(
                        egui::Key::S,
                        pressed,
                        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
                    )],
                );
            }
            assert!(matches!(inspector.results, Some(Ok(_))));
            assert_eq!(
                fs::read_dir(&dir.0).unwrap().count(),
                2,
                "no backup or alternate save"
            );
        }
        drop(inspector);
        assert_eq!(fs::read(&ports).unwrap(), initial);
        assert_eq!(fs::read(&v1).unwrap(), v1_bytes);
    }
}
