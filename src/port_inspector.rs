//! Separate experimental viewer; does not enter the normal editor/history/save paths.
use crate::typed_port_editor::{ImeChange, filename_or_filter_ime_event};
use eframe::egui::{self, RichText};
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
const MAX_ID_CHARS: usize = 21; // A prefix plus all 20 decimal digits of u64.
const MAX_TARGETS: usize = 6;
const PREVIEW: usize = 6;
type Summaries = BTreeMap<PortRef, Preview>;
const BRANCHES: usize = 4;
// A session keeps bounded text only, never the evaluator's geometry or trees.
// Charge every branch, path component and leaf against the shared budget.
const DETAIL_CELLS: usize = 32_768;
const DETAIL_PAGE: usize = 50;
const CANCELLED: &str = "計算を停止しました。途中の結果は表示しません。";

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
#[derive(Debug)]
struct Receiver {
    trace: Trace,
    title: String,
    input_label: &'static str,
}
impl Receiver {
    fn new(wire: &nodes::multi_port::Wire, target: &nodes::model::Node) -> Self {
        let input_label = target
            .kind
            .spec()
            .inputs
            .iter()
            .find(|input| input.key == wire.input)
            .map_or("入力", |input| input.label);
        Self {
            trace: Trace {
                from: wire.from,
                to: wire.to,
                input: wire.input.clone(),
            },
            title: clip(&target.name),
            input_label,
        }
    }
}
#[derive(Debug)]
struct Row {
    endpoint: PortRef,
    port_label: &'static str,
    declared_kind: DataType,
    source_name: String,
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
    filter_checkpoint: Option<String>,
    filter_wait_release: bool,
    focused_node: Option<NodeId>,
    filter_error: Option<&'static str>,
    focus_action: Option<FocusAction>,
    detail_endpoint: Option<PortRef>,
    detail_branch: usize,
    detail_page: usize,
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
            filter_checkpoint: None,
            filter_wait_release: false,
            focused_node: None,
            filter_error: None,
            focus_action: None,
            detail_endpoint: None,
            detail_branch: 0,
            detail_page: 0,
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
                let source_name = clip(&n.name);
                rows.push(Row {
                    endpoint,
                    port_label,
                    declared_kind,
                    title: format!("{source_name} #{} · {port_label} [{}]", n.id, endpoint.port),
                    source_name,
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
                        items.push(Receiver::new(w, target));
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
                Some(Receiver::new(wire, target))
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
        self.trace = self.trace.take().filter(|trace| {
            rows.iter().any(|row| {
                row.endpoint == trace.from
                    && row
                        .receivers
                        .iter()
                        .any(|receiver| receiver.trace == *trace)
            })
        });
        self.rows = rows;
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
        let t = query.trim();
        if t.is_empty() {
            self.filter_error = None;
            self.set_focus_filter(None);
            return;
        }
        // Reject the extra sentinel rather than selecting a valid prefix of a pasted ID.
        if query.chars().count() > MAX_ID_CHARS {
            self.filter_error = Some("ノード番号が長すぎます。数字は20桁までです。");
            return;
        }
        let digits = t.strip_prefix(['#', '＃']).unwrap_or(t);
        match crate::typed_port_editor::exact_node_number(digits) {
            Some(id) => {
                self.filter_error = None;
                self.set_focus_filter(Some(id));
            }
            None => {
                self.filter_error = Some("ノード番号を半角または全角の数字で入力してください。")
            }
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
        for id in &ids {
            self.published.remove(id);
        }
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
        self.results = Some(result.map(|next| {
            // Prioritize new detail pages; old headline/type/timing stay visible
            // even if their optional detail text must be released.
            let mut remaining = DETAIL_CELLS.saturating_sub(detail_cost(&next));
            for previous in self.published.values_mut() {
                if let Some(detail) = &previous.detail {
                    if detail.cells <= remaining {
                        remaining -= detail.cells;
                    } else {
                        previous.detail = None;
                    }
                }
            }
            self.published.extend(next);
        }));
        self.job = None;
    }

    fn open_detail(&mut self, endpoint: PortRef) {
        self.detail_endpoint = Some(endpoint);
        self.detail_branch = 0;
        self.detail_page = 0;
    }

    fn show_detail(&mut self, ctx: &egui::Context) {
        let Some(endpoint) = self.detail_endpoint else {
            return;
        };
        let Some(row) = self.rows.iter().find(|row| row.endpoint == endpoint) else {
            self.detail_endpoint = None;
            return;
        };
        let mut open = true;
        let mut branch = self.detail_branch;
        let mut page = self.detail_page;
        egui::Window::new("出力の詳細")
            .id(egui::Id::new("port_observation_detail"))
            .open(&mut open)
            .default_width(380.)
            .show(ctx, |ui| {
                ui.label(RichText::new(row.heading()).strong());
                if self
                    .job
                    .as_ref()
                    .is_some_and(|job| job.requested.contains(&endpoint))
                {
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
                    egui::ScrollArea::vertical()
                        .id_salt("port_observation_values")
                        .max_height(260.)
                        .show(ui, |ui| {
                            if values.is_empty() {
                                ui.label("空枝（0 個）");
                            }
                            for index in detail_range(values.len(), page) {
                                ui.label(format!("[{index}] {}", values[index]));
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
        if !open {
            self.detail_endpoint = None;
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

fn detail_value(value: &Value) -> String {
    match value {
        Value::Number(n) => preview_number(*n),
        Value::Point(p) => format!(
            "({}, {}, {})",
            preview_number(p[0]),
            preview_number(p[1]),
            preview_number(p[2])
        ),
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
        let path_text = path
            .iter()
            .take(12)
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(";");
        let header = format!(
            "{{{}{}}}",
            path_text,
            if path.len() > 12 { ";…" } else { "" }
        );
        if items.is_empty() {
            paths.push(format!("{header}  空"));
            continue;
        }
        let vals = items
            .iter()
            .take(PREVIEW)
            .map(|val| match val {
                Value::Number(n) => preview_number(*n),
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
                    self.filter_checkpoint = None;
                    self.filter_wait_release = false;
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
                        crate::theme::error(),
                        format!("作品を開けませんでした: {}", clip(error)),
                    );
                    return;
                }
                Ok(doc) => {
                    ui.add(egui::Label::new(clip(&doc.project.name)).truncate());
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
                        "表示中の接続済みの出力を計算します。未接続の出力は個別に計算できます。",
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
                if let Some(id) = self.focused_node {
                    ui.add(egui::Label::new(format!("ノード #{id}")).extend());
                }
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
                ui.colored_label(crate::theme::error(), clip(error));
            }
            let allow_filter = self.job.is_none() && self.focus_action.is_none();
            ui.add_enabled_ui(allow_filter, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // Preedit mutates TextEdit's buffer. Never use it as an actual ID.
                    let id = ui.make_persistent_id("port-inspector-id");
                    let composing = self.filter_checkpoint.is_some();
                    let ime = filename_or_filter_ime_event(ui, id, composing);
                    // Preedit and cancellation can arrive in the same frame.
                    if matches!(ime, ImeChange::Preview | ImeChange::Cancel) && !composing {
                        self.filter_checkpoint = Some(self.filter_text.clone());
                    }
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.filter_text)
                                .id(id)
                                // Fit a full-width ＃ and all 20 digits without
                                // pushing the filter actions off the minimum width.
                                .desired_width(280.)
                                .char_limit(MAX_ID_CHARS + 1)
                                .hint_text("例: #42"),
                        )
                        .on_hover_text("半角・全角の数字で絞り込みます。例: #42、＃４２");
                    if ime == ImeChange::Commit {
                        self.filter_checkpoint = None;
                    } else if (ime == ImeChange::Cancel || !edit.has_focus())
                        && let Some(text) = self.filter_checkpoint.take()
                    {
                        self.filter_text = text;
                        ctx.request_repaint();
                    }
                    // A press during conversion may register a click on a later release.
                    let blocked = composing || ime != ImeChange::None || self.filter_wait_release;
                    self.filter_wait_release = blocked && ui.input(|i| i.pointer.primary_down());
                    let apply = ui.button("ノード番号で絞る").clicked()
                        || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    if apply && !blocked {
                        self.focus_action = Some(FocusAction::Apply(self.filter_text.clone()));
                        ctx.request_repaint();
                    }
                    if self.focused_node.is_some() && ui.button("一覧に戻る").clicked() {
                        self.focus_action = Some(FocusAction::Clear);
                        ctx.request_repaint();
                    }
                });
                if let Some(error) = self.filter_error {
                    ui.colored_label(crate::theme::error(), error);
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
                                    format!(
                                        "配線: {} → {}（{}）",
                                        row.source_name, r.title, r.input_label
                                    ),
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
                    // Keep both full IDs and the stable input key visible even
                    // when the clear button leaves too little room for one line.
                    ui.add(egui::Label::new(RichText::new(identity).strong()).wrap());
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
                    .values()
                    .filter(|result| result.state == OutputState::Error)
                    .count();
                if errors > 0 {
                    ui.collapsing(format!("確認済み出力の問題 ({errors} 件)"), |ui| {
                        for (endpoint, result) in &self.published {
                            if result.state == OutputState::Error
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
                            let heading = ui.label(RichText::new(row.heading()).strong());
                            if jump_to == Some(row.endpoint) {
                                heading.scroll_to_me(Some(egui::Align::Center));
                            }
                            let _ = heading.on_hover_text(
                                self.published.get(&row.endpoint).map_or_else(
                                    || {
                                        let state = if self.job.as_ref().is_some_and(|job| {
                                            job.requested.contains(&row.endpoint)
                                        }) {
                                            "計算中"
                                        } else {
                                            "未計算"
                                        };
                                        format!(
                                            "登録型: {} · 状態: {}",
                                            row.declared_kind.label(),
                                            state
                                        )
                                    },
                                    |result| result.metadata(row.declared_kind),
                                ),
                            );
                            ui.add(egui::Label::new(&row.title).truncate())
                                .on_hover_text(&row.title);
                            if row.total_receivers == 0 {
                                ui.horizontal(|ui| {
                                    ui.label("配線なし");
                                    if ui
                                        .add_enabled(
                                            self.job.is_none(),
                                            egui::Button::new("この出力を計算"),
                                        )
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
                                            .on_hover_text(format!(
                                                "{} · この配線を確認",
                                                r.input_label
                                            ));
                                        if focus_after_clear.as_ref() == Some(&r.trace) {
                                            response.request_focus();
                                        }
                                        // A fan-out can push the next wire below the fold.
                                        // Reveal keyboard focus once; never pin manual scroll.
                                        if response.gained_focus()
                                            && !ui.clip_rect().contains_rect(response.rect)
                                            && !ui.input(|i| {
                                                i.pointer.any_down() || i.pointer.any_released()
                                            })
                                        {
                                            response.scroll_to_me_animation(
                                                Some(egui::Align::Center),
                                                egui::style::ScrollAnimation::none(),
                                            );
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
                            let pending = requested == Some(row.endpoint)
                                || self
                                    .job
                                    .as_ref()
                                    .is_some_and(|job| job.requested.contains(&row.endpoint));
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
        inspector.set_focus_filter(Some(point));
        assert_eq!(page_receivers(&inspector), targets[..6]);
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
    fn node_id_filter_reaches_129th_connected_source_without_implicit_calculation() {
        run_filter_case(1., false);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum FilterImeEnd {
        Disabled,
        Empty,
        FocusLoss,
        CommitPress,
        Commit,
        BatchCancel,
    }

    #[test]
    fn cancelled_ime_never_retargets_matching_z_outlets() {
        use FilterImeEnd::*;
        for scale in [1.5, 2.] {
            for case in [Disabled, Empty, FocusLoss, CommitPress, Commit, BatchCancel] {
                ime_replay(scale, case);
            }
        }
    }

    fn ime_replay(scale: f32, case: FilterImeEnd) {
        use FilterImeEnd::*;
        use egui::{Event, ImeEvent, Key, Modifiers};
        let mut graph = Graph {
            next_id: 42,
            ..Graph::default()
        };
        let first = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let next = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let receiver = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let from = PortRef {
            node: first,
            port: 3,
        };
        let other = PortRef {
            node: next,
            port: 3,
        };
        for (node, z) in [(first, 19.), (next, 7.)] {
            graph.node_mut(node).unwrap().params.insert("z".into(), z);
        }
        let mut doc = PortProject::from_legacy(Project::new("隣の点", graph)).unwrap();
        doc.connect(from, receiver, "a").unwrap();
        doc.connect(other, receiver, "b").unwrap();
        let bytes = doc.encode().unwrap();
        let mut view = Inspector::new(PortProject::decode(&bytes));
        view.filter_text = "＃４２".into();
        view.apply_focus_text();
        let outputs = PortEvaluator::default()
            .evaluate_safe(view.document.as_ref().unwrap(), &[from, other], &|| false)
            .unwrap();
        let mut remaining = DETAIL_CELLS;
        let summary = summarize_port(outputs.outputs.get(&from), None, &mut remaining);
        assert_eq!(summary.paths[0], "{0}  1 個  |  [19]");
        assert_eq!(
            summarize_port(outputs.outputs.get(&other), None, &mut remaining).paths[0],
            "{0}  1 個  |  [7]"
        );
        view.published.insert(from, summary);
        let expected = Trace {
            from,
            to: receiver,
            input: "a".into(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut frame = eframe::Frame::_new_kittest();
        let mut draw = |view: &mut Inspector, events| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560., 400.),
                )),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let output = ctx.run(input, |c| eframe::App::update(view, c, &mut frame));
            assert_eq!(output.pixels_per_point, scale);
            output
        };
        let key = |key, pressed, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let button = |p, pressed| Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let visible = |frame: &egui::FullOutput, label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|p| s.clip_rect.contains(*p)))
                .unwrap_or_else(|| panic!("missing: {label}"))
        };
        let _ = draw(&mut view, vec![]);
        let wire = format!(
            "接続先 #{receiver} / a: {}",
            view.rows[0].receivers[0].title
        );
        for label in [wire.as_str(), "＃４２"] {
            let p = visible(&draw(&mut view, vec![]), label);
            let _ = draw(&mut view, vec![Event::PointerMoved(p), button(p, true)]);
            let _ = draw(&mut view, vec![button(p, false)]);
        }
        assert_eq!(view.trace.as_ref(), Some(&expected));
        let cmd = Modifiers::CTRL | Modifiers::COMMAND;
        let _ = draw(
            &mut view,
            vec![key(Key::A, true, cmd), key(Key::A, false, cmd)],
        );
        let mark = Event::Ime(ImeEvent::Preedit("＃４３".into()));
        let preview = if case == BatchCancel {
            draw(
                &mut view,
                vec![
                    Event::Ime(ImeEvent::Enabled),
                    mark,
                    Event::Ime(ImeEvent::Disabled),
                ],
            )
        } else {
            let _ = draw(&mut view, vec![Event::Ime(ImeEvent::Enabled)]);
            let frame = draw(&mut view, vec![mark]);
            assert_eq!(view.filter_text, "＃４３");
            frame
        };
        assert_eq!(view.trace.as_ref(), Some(&expected));
        assert_eq!(view.focused_node, Some(first));
        if matches!(case, FocusLoss | CommitPress) {
            let p = visible(&preview, "ノード番号で絞る");
            let mut events = vec![Event::PointerMoved(p), button(p, true)];
            if case == CommitPress {
                events.insert(0, Event::Ime(ImeEvent::Commit("＃４３".into())));
            }
            let _ = draw(&mut view, events);
            let _ = draw(&mut view, vec![button(p, false)]);
        } else {
            if case == Empty {
                let _ = draw(
                    &mut view,
                    vec![Event::Ime(ImeEvent::Preedit(String::new()))],
                );
            } else if case == Commit {
                let _ = draw(
                    &mut view,
                    vec![Event::Ime(ImeEvent::Commit("＃４３".into()))],
                );
            }
            if case != BatchCancel {
                let _ = draw(&mut view, vec![Event::Ime(ImeEvent::Disabled)]);
            }
            let _ = draw(&mut view, vec![key(Key::Enter, true, Modifiers::NONE)]);
            let _ = draw(&mut view, vec![key(Key::Enter, false, Modifiers::NONE)]);
        }
        let output = draw(&mut view, vec![]);
        assert!(view.job.is_none());
        assert_eq!(view.document.as_ref().unwrap().encode().unwrap(), bytes);
        if case == Commit {
            assert_eq!(view.focused_node, Some(next));
            assert_eq!(view.rows[0].endpoint, other);
            assert!(view.trace.is_none() && view.published.is_empty());
            assert!(has_full_text(&output, "出力 Z [3] · #43"));
        } else {
            assert_eq!(view.focused_node, Some(first), "{scale} {case:?}");
            if case != CommitPress {
                assert_eq!(view.filter_text, "＃４２");
            }
            assert_eq!(view.trace.as_ref(), Some(&expected));
            assert_eq!(view.published[&from].paths[0], "{0}  1 個  |  [19]");
            assert!(has_full_text(&output, "出力 Z [3] · #42"));
        }
    }

    #[test]
    fn mixed_id_filter_does_not_select_a_prefix_of_invalid_input() {
        let mut graph = Graph {
            next_id: 42,
            ..Graph::default()
        };
        let first = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let other = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let mut view = Inspector::new(PortProject::from_legacy(Project::new("番号", graph)));
        for valid in ["#4２", "＃４2", "４２", "42"] {
            view.apply_focus_query(valid);
            assert_eq!(view.focused_node, Some(first));
            assert!(view.filter_error.is_none());
        }
        for invalid in [
            "＃４３x",
            "＃４ ３",
            "#＃43",
            "18446744073709551616",
            "#00000000000000000043x",
        ] {
            view.apply_focus_query(invalid);
            assert!(view.filter_error.is_some(), "{invalid}");
            assert_eq!(view.focused_node, Some(first));
        }
        view.apply_focus_query("＃４３");
        assert_eq!(view.focused_node, Some(other));
        assert!(view.filter_error.is_none() && view.job.is_none());
    }

    #[test]
    fn inspector_ime_node_id_uses_fullwidth_digits_at_150_percent() {
        run_filter_case(1.5, true);
    }

    #[test]
    fn inspector_ime_node_id_uses_fullwidth_digits_at_200_percent() {
        run_filter_case(2., true);
    }

    fn run_filter_case(scale: f32, fullwidth: bool) {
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
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    if fullwidth {
                        egui::vec2(560., 400.)
                    } else {
                        egui::vec2(1024., 720.)
                    },
                )),
                events: ev,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let output = ctx.run(input, |c| eframe::App::update(view, c, &mut frame));
            assert_eq!(output.pixels_per_point, scale);
            output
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
        let filled = if fullwidth {
            let query = format!(
                "＃{}",
                last.to_string()
                    .chars()
                    .map(|c| char::from_u32('０' as u32 + c.to_digit(10).unwrap()).unwrap())
                    .collect::<String>()
            );
            let _ = draw(&mut view, vec![egui::Event::Ime(egui::ImeEvent::Enabled)]);
            let _ = draw(
                &mut view,
                vec![egui::Event::Ime(egui::ImeEvent::Preedit(query.clone()))],
            );
            assert!(
                view.focus_action.is_none() && view.focused_node.is_none() && view.job.is_none()
            );
            let _ = draw(
                &mut view,
                vec![egui::Event::Ime(egui::ImeEvent::Commit(query.clone()))],
            );
            let filled = draw(&mut view, vec![egui::Event::Ime(egui::ImeEvent::Disabled)]);
            assert_eq!(view.filter_text, query);
            filled
        } else {
            draw(&mut view, vec![egui::Event::Text(format!("#{last}"))])
        };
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
        assert_eq!(
            view.focused_node,
            Some(last),
            "scale={scale} query={} error={:?}",
            view.filter_text,
            view.filter_error
        );
        assert!(text(&filtered, "表示 3 / 3 出力").is_some());
        assert!(text(&filtered, "表示 128 / 387 出力").is_none());
        assert!(text(&filtered, "以前の計算エラー").is_none());
        assert!(view.job.is_none() && view.published.is_empty());
        assert!(has_full_text(&filtered, &format!("出力 Z [3] · #{last}")));
        assert!(has_full_text(&filtered, &format!("ノード #{last}")));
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
    #[test]
    fn compact_tab_reveals_same_destination_from_adjacent_outputs_before_enter() {
        use egui::{Event, Key, Modifiers};
        use nodes::multi_port::{X_PORT, Y_PORT};
        let mut graph = Graph {
            next_id: 1_042_000_000_000_000_042,
            ..Graph::default()
        };
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let mut targets = Vec::new();
        for i in 0..6 {
            let id = graph.add(NodeKind::Add, [350., i as f32 * 100.]).unwrap();
            graph.node_mut(id).unwrap().name = "寸法".into();
            targets.push(id);
        }
        let last = *targets.last().unwrap();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let y = PortRef {
            node: point,
            port: Y_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("配線", graph)).unwrap();
        for &target in &targets {
            doc.connect(x, target, "a").unwrap();
        }
        doc.connect(y, last, "b").unwrap();
        let initial = doc.encode().unwrap();
        for scale in [1.5, 2.] {
            let mut app = Inspector::new(PortProject::decode(&initial));
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let mut frame = eframe::Frame::_new_kittest();
            let mut render = |app: &mut Inspector, events| {
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560., 400.),
                    )),
                    events,
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame))
            };
            let _ = render(&mut app, vec![]);
            let _ = render(&mut app, vec![]);
            let mut tap = |app: &mut Inspector, key| {
                for pressed in [true, false] {
                    let _ = render(
                        app,
                        vec![Event::Key {
                            key,
                            pressed,
                            physical_key: None,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        }],
                    );
                }
                let _ = render(app, vec![]);
                render(app, vec![])
            };
            // Calculate, ID, Apply, the scroll area, then the first five X wires.
            for _ in 0..9 {
                let _ = tap(&mut app, Key::Tab);
            }
            for (from, axis, input) in [(x, "X", "a"), (y, "Y", "b")] {
                let visible = tap(&mut app, Key::Tab);
                let label = format!("接続先 #{last} / {input}: 寸法");
                let focused = ctx
                    .memory(|m| m.focused())
                    .and_then(|id| ctx.read_response(id))
                    .unwrap();
                let shown = has_full_text(&visible, &label)
                    && visible
                        .shapes
                        .iter()
                        .any(|s| find(&s.shape, &label).is_some_and(|p| focused.rect.contains(p)));
                let selected = tap(&mut app, Key::Enter);
                assert_eq!(
                    app.trace,
                    Some(Trace {
                        from,
                        to: last,
                        input: input.into()
                    })
                );
                assert!(
                    shown,
                    "traced unseen {label} at {:?} (scale={scale})",
                    focused.rect
                );
                assert!(has_full_text(
                    &selected,
                    &format!(
                        "出力 {axis} [{}] · #{point} → 入力 {input} · #{last}",
                        from.port
                    )
                ));
            }
            assert!(app.job.is_none() && app.published.is_empty());
            assert_eq!(app.document.unwrap().encode().unwrap(), initial);
        }
    }

    #[test]
    fn compact_trace_keeps_twenty_digit_endpoints_and_declared_input_visible() {
        use crate::theme::{self, Mode};
        use nodes::multi_port::SURFACE_DOMAIN_V_PORT;
        let mut graph = Graph {
            next_id: 18_440_700_000_000_000_000,
            ..Graph::default()
        };
        let source = graph.add(NodeKind::SurfaceDomain, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::MathBounds, [0.; 2]).unwrap();
        graph.node_mut(source).unwrap().name = "曲面の範囲".into();
        graph.node_mut(target).unwrap().name = "上下限".into();
        let port = PortRef {
            node: source,
            port: SURFACE_DOMAIN_V_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("接続", graph)).unwrap();
        doc.connect(port, target, "values").unwrap();
        let mut app = Inspector::new(Ok(doc));
        let query = "＃１８４４０７００００００００００００００";
        app.filter_text = query.into();
        app.apply_focus_query(query);
        assert_eq!(app.focused_node, Some(source));
        app.trace = Some(app.rows[0].receivers[0].trace.clone());
        app.published
            .insert(port, describe(&Tree::single(Value::Number(1.25))));
        let identity = format!("出力 V Domain [1] · #{source} → 入力 values · #{target}");
        for (mode, scale, width) in [
            (Mode::Dark, 1.5, 560.),
            (Mode::Light, 2., 560.),
            (Mode::Light, 1.5, 760.),
        ] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, mode);
            let mut frame = eframe::Frame::_new_kittest();
            let mut draw = || {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 400.),
                    )),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                ctx.run(input, |ctx| eframe::App::update(&mut app, ctx, &mut frame))
            };
            let _ = draw();
            let output = draw();
            for label in [
                query,
                &identity,
                "配線: 曲面の範囲 → 上下限（数値のリスト）",
                "{0}  1 個  |  [1.25]",
            ] {
                assert!(
                    has_full_text(&output, label),
                    "clipped at {width} × {scale}: {label}"
                );
            }
        }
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
            let first = if keyboard {
                // Calculate, node-ID entry and its apply button precede
                // the first selectable wire in ordinary tab order.
                for _ in 0..4 {
                    keytap(
                        &mut inspector,
                        &mut fw,
                        egui::Key::Tab,
                        egui::Modifiers::NONE,
                    );
                }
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
                keytap(
                    &mut inspector,
                    &mut fw,
                    egui::Key::Tab,
                    egui::Modifiers::NONE,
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
