//! Desktop adapter for the existing evaluator LRU budget.
//! Memory is sampled at request boundaries, never on a repaint or idle timer.
use crate::theme;
use eframe::egui;
use nodes::engine::{Evaluation, Evaluator, NodeTiming};
use nodes::model::{Graph, NodeId};
use serde::Serialize;
use std::time::Duration;

const MIB: usize = 1024 * 1024;
/// Keep the opt-in panel compact even when a graph has many evaluated nodes.
const MAX_TIMING_ROWS: usize = 10;
const ENTER: u64 = 1024 * 1024 * 1024;
const EXIT: u64 = 2 * ENTER;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
enum Mode {
    #[default]
    Normal,
    Saver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Settings {
    mode: Mode,
    cache_mib: u32,
    pub(super) profile: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Normal,
            cache_mib: 256,
            profile: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Memory {
    available_bytes: Option<u64>,
    total_bytes: Option<u64>,
    resident_bytes: Option<u64>,
    peak_resident_bytes: Option<u64>,
    process_cpu_100ns: Option<u64>,
}

#[cfg(target_os = "linux")]
fn sample(profile: bool) -> Memory {
    fn kb(text: &str, key: &str) -> Option<u64> {
        let mut fields = text
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace();
        let amount = fields.next()?.parse::<u64>().ok()?;
        if fields.next()? != "kB" {
            return None;
        }
        amount.checked_mul(1024)
    }
    let system = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let process = if profile {
        std::fs::read_to_string("/proc/self/status").unwrap_or_default()
    } else {
        String::new()
    };
    Memory {
        available_bytes: kb(&system, "MemAvailable:"),
        total_bytes: kb(&system, "MemTotal:"),
        resident_bytes: kb(&process, "VmRSS:"),
        peak_resident_bytes: kb(&process, "VmHWM:"),
        process_cpu_100ns: None,
    }
}

#[cfg(target_os = "windows")]
fn sample(profile: bool) -> Memory {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatus {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    impl FileTime {
        fn ticks(&self) -> u64 {
            (u64::from(self.high) << 32) | u64::from(self.low)
        }
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessCounters,
            size: u32,
        ) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }

    let mut memory = Memory::default();
    let mut status = MemoryStatus {
        length: std::mem::size_of::<MemoryStatus>() as u32,
        ..Default::default()
    };
    // SAFETY: repr(C) matches MEMORYSTATUSEX; length and writable buffer
    // are valid for the call. Failed calls are not read.
    if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
        memory.available_bytes = Some(status.avail_phys);
        memory.total_bytes = Some(status.total_phys);
    }
    if profile {
        let size = std::mem::size_of::<ProcessCounters>() as u32;
        let mut counters = ProcessCounters {
            cb: size,
            ..Default::default()
        };
        // SAFETY: the current process pseudo-handle is borrowed, not closed.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: repr(C) buffer matches PROCESS_MEMORY_COUNTERS.
        if unsafe { K32GetProcessMemoryInfo(process, &mut counters, size) } != 0 {
            memory.resident_bytes = Some(counters.working_set_size as u64);
            memory.peak_resident_bytes = Some(counters.peak_working_set_size as u64);
        }
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        // SAFETY: distinct writable FILETIME structures and the borrowed
        // pseudo-handle are valid for the duration of the call.
        if unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) }
            != 0
        {
            memory.process_cpu_100ns = kernel.ticks().checked_add(user.ticks());
        }
    }
    memory
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn sample(_profile: bool) -> Memory {
    Memory::default()
}

#[derive(Default)]
pub(super) struct Policy {
    pressure: bool,
    document_epoch: Option<u64>,
}

impl Policy {
    fn limits(
        &mut self,
        settings: Settings,
        available: Option<u64>,
        cores: usize,
    ) -> (usize, usize) {
        // A missing reading cannot clear an already observed pressure state.
        if let Some(available) = available {
            if available < ENTER {
                self.pressure = true;
            } else if available >= EXIT {
                self.pressure = false;
            }
        }
        let mut budget = settings.cache_mib.min(4096) as usize;
        let mut threads = cores.clamp(1, 8);
        if settings.mode == Mode::Saver {
            budget = budget.min(64);
            threads = threads.min(2);
        }
        if self.pressure {
            budget = budget.min(16);
            threads = threads.min(2);
        }
        (budget.saturating_mul(MIB), threads)
    }

    pub(super) fn prepare(
        &mut self,
        evaluator: &mut Evaluator,
        settings: Settings,
        document_epoch: u64,
        revision: u64,
        nodes: usize,
    ) -> Report {
        let before = sample(settings.profile);
        self.prepare_sample(evaluator, settings, document_epoch, revision, nodes, before)
    }

    fn prepare_sample(
        &mut self,
        evaluator: &mut Evaluator,
        settings: Settings,
        document_epoch: u64,
        revision: u64,
        nodes: usize,
        before: Memory,
    ) -> Report {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let (budget, threads) = self.limits(settings, before.available_bytes, cores);
        let document_changed = self
            .document_epoch
            .replace(document_epoch)
            .is_some_and(|old| old != document_epoch);
        let initial = evaluator.cache_stats();
        if document_changed {
            evaluator.clear_cache();
        }
        if initial.budget_bytes != budget {
            evaluator.set_cache_budget_bytes(budget);
        }
        evaluator.set_max_threads(threads);
        Report {
            revision,
            document_epoch,
            nodes,
            settings,
            pressure_latched: self.pressure,
            configured_worker_cap: threads,
            cache_budget_bytes: budget,
            cache_before_bytes: initial.estimated_bytes,
            explicit_document_clear: document_changed,
            before,
            ..Default::default()
        }
    }
}

#[derive(Default, Serialize)]
pub(super) struct Report {
    revision: u64,
    document_epoch: u64,
    nodes: usize,
    settings: Settings,
    pressure_latched: bool,
    configured_worker_cap: usize,
    cache_budget_bytes: usize,
    cache_before_bytes: usize,
    cache_estimated_bytes: usize,
    cache_entries: usize,
    cache_evictions_lifetime: usize,
    explicit_document_clear: bool,
    computed: usize,
    cached: usize,
    failures: Option<usize>,
    before: Memory,
    after: Option<Memory>,
    evaluation_wall_ms: Option<f64>,
    diagnosis_wall_ms: Option<f64>,
    process_cpu_ms: Option<f64>,
    gpu_execution_ms: Option<f64>,
    gpu_transfer_bytes: Option<u64>,
    vram_bytes: Option<u64>,
    power_watts: Option<f64>,
}

impl Report {
    pub(super) fn finish(
        &mut self,
        evaluator: &Evaluator,
        result: &Evaluation,
        diagnosis: Option<Duration>,
    ) {
        let cache = evaluator.cache_stats();
        self.cache_estimated_bytes = cache.estimated_bytes;
        self.cache_entries = cache.entries;
        self.cache_evictions_lifetime = cache.evictions;
        self.computed = result.computed;
        self.cached = result.cached;
        if self.settings.profile {
            self.failures = Some(result.outputs.values().filter(|r| r.is_err()).count());
            self.evaluation_wall_ms = Some(result.elapsed_ms);
            self.diagnosis_wall_ms = diagnosis.map(|d| d.as_secs_f64() * 1000.0);
            let after = sample(true);
            self.process_cpu_ms = self
                .before
                .process_cpu_100ns
                .zip(after.process_cpu_100ns)
                .and_then(|(a, b)| b.checked_sub(a))
                .map(|ticks| ticks as f64 / 10_000.0);
            self.after = Some(after);
        }
    }

    fn json(&self) -> String {
        serde_json::json!({
            "schema": 1,
            "os": std::env::consts::OS,
            "report": self,
            "notes": [
                "Cache bytes are estimated, not RSS or a hard process limit.",
                "Process CPU time includes all process threads, not exclusive phase time.",
                "Resident peak is process-lifetime peak.",
                "GPU and power are unmeasured; null is not zero.",
                "Only completed adopted request snapshots are reported."
            ]
        })
        .to_string()
    }
}

#[derive(Debug, PartialEq)]
struct TimingRow {
    id: NodeId,
    label: String,
    elapsed_ms: f64,
    cached: bool,
}

fn node_label(graph: &Graph, id: NodeId) -> String {
    graph.node(id).map_or_else(
        || format!("#{id}"),
        |node| {
            if node.name.is_empty() {
                node.kind.spec().label.to_owned()
            } else {
                node.name.clone()
            }
        },
    )
}

#[derive(Debug, PartialEq)]
struct TimingRanking {
    serial: u64,
    rows: Vec<TimingRow>,
    visited: usize,
    total: usize,
    cached: usize,
}

impl TimingRanking {
    fn new(graph: &Graph, evaluation: &Evaluation, serial: u64) -> Self {
        let mut timings: Vec<(NodeId, &NodeTiming)> = evaluation
            .node_timings
            .iter()
            .map(|(&id, timing)| (id, timing))
            .collect();
        let visited = timings.len();
        let cached = timings.iter().filter(|(_, timing)| timing.cached).count();
        // select_nth is linear for a large graph; only the bounded top rows are
        // fully sorted, and only once per adopted evaluation (see Panel).
        if timings.len() > MAX_TIMING_ROWS {
            timings.select_nth_unstable_by(MAX_TIMING_ROWS, |a, b| {
                b.1.elapsed_ms
                    .total_cmp(&a.1.elapsed_ms)
                    .then_with(|| a.0.cmp(&b.0))
            });
            timings.truncate(MAX_TIMING_ROWS);
        }
        timings.sort_by(|a, b| {
            b.1.elapsed_ms
                .total_cmp(&a.1.elapsed_ms)
                .then_with(|| a.0.cmp(&b.0))
        });
        let rows = timings
            .into_iter()
            .map(|(id, timing)| TimingRow {
                id,
                label: node_label(graph, id),
                elapsed_ms: timing.elapsed_ms,
                cached: timing.cached,
            })
            .collect();
        Self {
            serial,
            rows,
            visited,
            total: graph.nodes.len(),
            cached,
        }
    }

    fn unvisited(&self) -> usize {
        self.total.saturating_sub(self.visited)
    }

    fn computed(&self) -> usize {
        self.visited.saturating_sub(self.cached)
    }
}

fn ranking_for_display(timing: Option<&TimingRanking>, stale: bool) -> Option<&TimingRanking> {
    if stale { None } else { timing }
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    pub(super) settings: Settings,
    pub(super) report: Option<Report>,
    timing: Option<TimingRanking>,
    labels_dirty: bool,
}

impl Panel {
    /// A display-name change is not a new evaluation, so keep the timing cache
    /// and refresh only the labels of the bounded displayed rows.
    pub(super) fn labels_changed(&mut self) {
        self.labels_dirty = true;
    }

    fn refresh_labels(&mut self, graph: &Graph) {
        if let Some(ranking) = &mut self.timing {
            for row in &mut ranking.rows {
                row.label = node_label(graph, row.id);
            }
        }
        self.labels_dirty = false;
    }

    fn refresh_timing(
        &mut self,
        evaluation_serial: u64,
        evaluation: Option<&Evaluation>,
        graph: &Graph,
    ) {
        let Some(evaluation) = evaluation else {
            self.timing = None;
            self.labels_dirty = false;
            return;
        };
        if self.report.is_none() {
            self.timing = None;
            self.labels_dirty = false;
            return;
        }
        if self
            .timing
            .as_ref()
            .is_some_and(|ranking| ranking.serial == evaluation_serial)
        {
            if self.labels_dirty {
                self.refresh_labels(graph);
            }
            return;
        }
        self.timing = Some(TimingRanking::new(graph, evaluation, evaluation_serial));
        self.labels_dirty = false;
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        stale: bool,
        evaluation_serial: u64,
        evaluation: Option<&Evaluation>,
        graph: &Graph,
    ) -> bool {
        if !self.open {
            return false;
        }
        self.refresh_timing(evaluation_serial, evaluation, graph);
        let ranking = ranking_for_display(self.timing.as_ref(), stale);
        let previous = self.settings;
        egui::Window::new("性能とメモリ予算")
            .open(&mut self.open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.settings.mode, Mode::Normal, "通常");
                    ui.selectable_value(&mut self.settings.mode, Mode::Saver, "省電力");
                });
                ui.horizontal(|ui| {
                    ui.label("CPU キャッシュ上限 (MiB)");
                    ui.add(egui::DragValue::new(&mut self.settings.cache_mib).range(0..=4096));
                });
                ui.checkbox(&mut self.settings.profile, "詳細計測 (任意)");
                ui.label("0 = 再利用なし。精密計算・保存・最終出力の精度は変えません。");
                ui.label("省電力は最大2ワーカー/64 MiB、圧迫時は16 MiB。変更は次の計算から。");
                if let Some(report) = &self.report {
                    if stale || report.settings != self.settings {
                        ui.label("前回の計算結果（更新待ち）");
                    }
                    ui.label(format!(
                        "リビジョン {} / ワーカー上限 {}",
                        report.revision, report.configured_worker_cap
                    ));
                    ui.label(format!(
                        "推定キャッシュ {:.1} / {:.1} MiB · {} 件 · 累積退避 {}",
                        report.cache_estimated_bytes as f64 / MIB as f64,
                        report.cache_budget_bytes as f64 / MIB as f64,
                        report.cache_entries,
                        report.cache_evictions_lifetime
                    ));
                    let available = report.before.available_bytes.map_or_else(
                        || "未測定".into(),
                        |n| format!("{:.1} MiB", n as f64 / MIB as f64),
                    );
                    ui.label(format!(
                        "計算前の空き物理メモリ: {} / 圧迫制限: {}",
                        available,
                        if report.pressure_latched {
                            "有効"
                        } else {
                            "無効"
                        }
                    ));
                    if let Some(ms) = report.evaluation_wall_ms {
                        ui.label(format!("評価 wall: {ms:.3} ms"));
                    }
                    if let Some(ms) = report.diagnosis_wall_ms {
                        ui.label(format!("診断 wall: {ms:.3} ms"));
                    }
                    if let Some(ms) = report.process_cpu_ms {
                        ui.label(format!("プロセス CPU: {ms:.3} ms"));
                    }
                    if let Some(bytes) = report.after.and_then(|m| m.resident_bytes) {
                        ui.label(format!("常駐メモリ: {:.1} MiB", bytes as f64 / MIB as f64));
                    }
                    if stale && self.timing.is_some() {
                        ui.separator();
                        ui.label(theme::small(
                            "ノード評価時間は更新待ちのため非表示（前回評価）",
                        ));
                    }
                    if let Some(ranking) = ranking {
                        ui.separator();
                        ui.label(theme::small("ノード評価時間（遅い順）"));
                        ui.label(theme::small(format!(
                            "訪問 {}（キャッシュ {} / 実測 {}）· 未訪問 {} / 全 {}",
                            ranking.visited,
                            ranking.cached,
                            ranking.computed(),
                            ranking.unvisited(),
                            ranking.total
                        )));
                        if ranking.rows.is_empty() {
                            ui.label(theme::small("訪問したノードはありません。"));
                        }
                        for row in &ranking.rows {
                            ui.horizontal(|ui| {
                                ui.label(theme::small(format!("{:>8.3} ms", row.elapsed_ms)));
                                ui.label(theme::small(if row.cached {
                                    "キャッシュ"
                                } else {
                                    "実測"
                                }));
                                ui.label(theme::small(format!("#{} {}", row.id, row.label)));
                            });
                        }
                        if ranking.visited > ranking.rows.len() {
                            ui.label(theme::small(format!(
                                "上位 {} 件を表示（訪問 {} 件中）",
                                ranking.rows.len(),
                                ranking.visited
                            )));
                        }
                    }
                    ui.label("GPU・VRAM・電力は未測定。推定キャッシュは実RSSではありません。");
                    if report.settings.profile && ui.button("計測 JSON をコピー").clicked() {
                        ctx.copy_text(report.json());
                    }
                } else {
                    ui.label("計算後に診断を表示します。");
                }
            });
        self.settings != previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{Graph, NodeKind};

    fn fixture(count: usize) -> Graph {
        let mut graph = Graph::default();
        for i in 0..count {
            let kind = if i % 8 == 0 {
                NodeKind::Sphere
            } else {
                NodeKind::Number
            };
            graph.add(kind, [0., 0.]).unwrap();
        }
        graph
    }

    #[test]
    fn pressure_hysteresis_and_missing_samples() {
        let mut p = Policy::default();
        let s = Settings::default();
        assert_eq!(p.limits(s, None, 16), (256 * MIB, 8));
        assert_eq!(p.limits(s, Some(ENTER - 1), 16), (16 * MIB, 2));
        assert_eq!(p.limits(s, None, 16), (16 * MIB, 2));
        assert_eq!(p.limits(s, Some(EXIT - 1), 16), (16 * MIB, 2));
        assert_eq!(p.limits(s, Some(EXIT), 16), (256 * MIB, 8));
        let saver = Settings {
            mode: Mode::Saver,
            ..s
        };
        assert_eq!(p.limits(saver, None, 1), (64 * MIB, 1));
        let zero = Settings {
            cache_mib: 0,
            ..saver
        };
        assert_eq!(p.limits(zero, None, 16), (0, 2));
    }

    #[test]
    fn zero_budget_and_document_switch_preserve_outputs() {
        let mut p = Policy::default();
        let mut engine = Evaluator::default();
        let graph = fixture(16);
        let s = Settings::default();
        let memory = Memory::default();
        p.prepare_sample(&mut engine, s, 0, 0, 16, memory);
        let normal = engine.evaluate(&graph, &|| false);
        assert!(!normal.cancelled);
        assert!(normal.outputs.values().all(Result::is_ok));
        assert!(engine.cache_stats().entries > 0);
        let saver = Settings {
            mode: Mode::Saver,
            cache_mib: 0,
            ..s
        };
        p.prepare_sample(&mut engine, saver, 0, 1, 16, memory);
        assert_eq!(engine.cache_stats().entries, 0);
        let reduced = engine.evaluate(&graph, &|| false);
        assert_eq!(normal.outputs, reduced.outputs);
        assert_eq!(engine.cache_stats().estimated_bytes, 0);
        p.prepare_sample(&mut engine, s, 0, 2, 16, memory);
        let _ = engine.evaluate(&graph, &|| false);
        assert!(engine.cache_stats().entries > 0);
        let report = p.prepare_sample(&mut engine, s, 1, 3, 16, memory);
        assert!(report.explicit_document_clear);
        assert_eq!(engine.cache_stats().entries, 0);
        assert_eq!(normal.outputs, engine.evaluate(&graph, &|| false).outputs);
    }

    #[test]
    fn missing_metrics_are_null_in_report() {
        let value: serde_json::Value = serde_json::from_str(&Report::default().json()).unwrap();
        for name in [
            "gpu_execution_ms",
            "gpu_transfer_bytes",
            "vram_bytes",
            "power_watts",
            "process_cpu_ms",
        ] {
            assert!(value["report"][name].is_null());
        }
        assert!(value["report"]["before"]["available_bytes"].is_null());
    }

    #[test]
    fn timing_ranking_orders_slowest_first_and_bounds_rows() {
        let mut graph = Graph::default();
        let ids: Vec<_> = (0..MAX_TIMING_ROWS + 4)
            .map(|_| graph.add(NodeKind::Number, [0., 0.]).unwrap())
            .collect();
        let mut evaluation = Evaluation::default();
        for (index, id) in ids.iter().enumerate() {
            evaluation.node_timings.insert(
                *id,
                NodeTiming {
                    elapsed_ms: index as f64,
                    cached: index % 2 == 0,
                },
            );
        }
        let ranking = TimingRanking::new(&graph, &evaluation, 9);
        assert_eq!(ranking.serial, 9);
        assert_eq!(ranking.rows.len(), MAX_TIMING_ROWS);
        assert_eq!(ranking.rows[0].elapsed_ms, (ids.len() - 1) as f64);
        assert_eq!(
            ranking.rows.last().unwrap().elapsed_ms,
            (ids.len() - MAX_TIMING_ROWS) as f64
        );
        assert_eq!(ranking.visited, ids.len());
        assert_eq!(ranking.cached, ids.len().div_ceil(2));
        assert_eq!(ranking.computed(), ids.len() - ids.len().div_ceil(2));
        assert_eq!(ranking.total, ids.len());
        assert_eq!(ranking.unvisited(), 0);
    }

    #[test]
    fn timing_ranking_marks_cached_unvisited_and_breaks_ties_by_id() {
        let mut graph = Graph::default();
        let ids: Vec<_> = (0..4)
            .map(|_| graph.add(NodeKind::Number, [0., 0.]).unwrap())
            .collect();
        graph.node_mut(ids[1]).unwrap().name = "Heavy".into();
        let mut evaluation = Evaluation::default();
        evaluation.node_timings.insert(
            ids[0],
            NodeTiming {
                elapsed_ms: 2.0,
                cached: true,
            },
        );
        evaluation.node_timings.insert(
            ids[1],
            NodeTiming {
                elapsed_ms: 9.0,
                cached: false,
            },
        );
        evaluation.node_timings.insert(
            ids[2],
            NodeTiming {
                elapsed_ms: 2.0,
                cached: false,
            },
        );
        // ids[3] deliberately has no timing: it must count as unvisited.
        let ranking = TimingRanking::new(&graph, &evaluation, 1);
        assert_eq!(ranking.rows.len(), 3);
        assert_eq!(ranking.rows[0].id, ids[1]);
        assert_eq!(ranking.rows[0].label, "Heavy");
        assert!(!ranking.rows[0].cached);
        let tied: Vec<_> = ranking.rows[1..].iter().map(|row| row.id).collect();
        let mut expected = vec![ids[0], ids[2]];
        expected.sort();
        assert_eq!(tied, expected);
        assert!(
            ranking
                .rows
                .iter()
                .any(|row| row.id == ids[0] && row.cached)
        );
        assert_eq!(ranking.visited, 3);
        assert_eq!(ranking.cached, 1);
        assert_eq!(ranking.computed(), 2);
        assert_eq!(ranking.total, 4);
        assert_eq!(ranking.unvisited(), 1);
    }

    #[test]
    fn timing_ranking_is_cached_until_the_evaluation_serial_changes() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let mut evaluation = Evaluation::default();
        evaluation.node_timings.insert(
            id,
            NodeTiming {
                elapsed_ms: 3.0,
                cached: false,
            },
        );
        let mut panel = Panel {
            report: Some(Report::default()),
            ..Default::default()
        };
        let context = egui::Context::default();
        assert!(!panel.show(&context, false, 5, Some(&evaluation), &graph));
        assert!(panel.timing.is_none());
        panel.open = true;
        panel.refresh_timing(5, Some(&evaluation), &graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].elapsed_ms, 3.0);
        evaluation.node_timings.get_mut(&id).unwrap().elapsed_ms = 8.0;
        panel.refresh_timing(5, Some(&evaluation), &graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].elapsed_ms, 3.0);
        panel.refresh_timing(6, Some(&evaluation), &graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].elapsed_ms, 8.0);
    }

    #[test]
    fn timing_labels_refresh_only_after_a_rename_is_marked() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().name = "Before".into();
        let mut evaluation = Evaluation::default();
        evaluation.node_timings.insert(
            id,
            NodeTiming {
                elapsed_ms: 3.0,
                cached: false,
            },
        );
        let mut panel = Panel {
            open: true,
            report: Some(Report::default()),
            ..Default::default()
        };
        panel.refresh_timing(5, Some(&evaluation), &graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].label, "Before");
        graph.node_mut(id).unwrap().name = "After".into();
        panel.refresh_timing(5, Some(&evaluation), &graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].label, "Before");
        panel.labels_changed();
        panel.refresh_timing(5, Some(&evaluation), &graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].label, "After");
        assert_eq!(panel.timing.as_ref().unwrap().serial, 5);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].elapsed_ms, 3.0);
        panel.open = false;
        assert!(!panel.show(
            &egui::Context::default(),
            false,
            5,
            Some(&evaluation),
            &graph
        ));
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].label, "After");
    }

    #[test]
    fn timing_ranking_clears_on_document_replacement_and_uses_new_nodes() {
        let mut old_graph = Graph::default();
        let old_id = old_graph.add(NodeKind::Number, [0., 0.]).unwrap();
        old_graph.node_mut(old_id).unwrap().name = "Old".into();
        let mut old_evaluation = Evaluation::default();
        old_evaluation.node_timings.insert(
            old_id,
            NodeTiming {
                elapsed_ms: 3.0,
                cached: false,
            },
        );
        let mut panel = Panel {
            report: Some(Report::default()),
            ..Default::default()
        };
        panel.refresh_timing(5, Some(&old_evaluation), &old_graph);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].id, old_id);
        assert_eq!(panel.timing.as_ref().unwrap().rows[0].label, "Old");

        // install_document clears evaluation and advances the serial.
        let new_graph = Graph::default();
        panel.refresh_timing(6, None, &new_graph);
        assert!(panel.timing.is_none());

        let mut new_graph = new_graph;
        let new_id = new_graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
        new_graph.node_mut(new_id).unwrap().name = "New".into();
        let mut new_evaluation = Evaluation::default();
        new_evaluation.node_timings.insert(
            new_id,
            NodeTiming {
                elapsed_ms: 9.0,
                cached: false,
            },
        );
        panel.refresh_timing(7, Some(&new_evaluation), &new_graph);
        let row = &panel.timing.as_ref().unwrap().rows[0];
        assert_eq!(new_id, old_id, "document replacement may reuse node ids");
        assert_eq!(row.id, new_id);
        assert_eq!(row.label, "New");
        assert_eq!(row.elapsed_ms, 9.0);
    }

    #[test]
    fn timing_ranking_is_hidden_while_stale() {
        let graph = Graph::default();
        let evaluation = Evaluation::default();
        let mut panel = Panel {
            report: Some(Report::default()),
            ..Default::default()
        };
        panel.refresh_timing(5, Some(&evaluation), &graph);
        assert!(panel.timing.is_some());
        assert!(ranking_for_display(panel.timing.as_ref(), true).is_none());
        assert!(ranking_for_display(panel.timing.as_ref(), false).is_some());
    }

    #[test]
    fn platform_sampling_smoke() {
        let s = sample(true);
        if let Some((available, total)) = s.available_bytes.zip(s.total_bytes) {
            assert!(available <= total);
        }
        if let Some((rss, peak)) = s.resident_bytes.zip(s.peak_resident_bytes) {
            assert!(rss <= peak);
        }
    }

    #[test]
    #[ignore = "release A/B measurement, no timing gate"]
    fn laptop_mode_release_ab() {
        let graph = fixture(256);
        let oracle = Evaluator::default().evaluate(&graph, &|| false);
        assert!(oracle.outputs.values().all(Result::is_ok));
        for block in 0..5 {
            let modes = if block % 2 == 0 {
                [Mode::Normal, Mode::Saver]
            } else {
                [Mode::Saver, Mode::Normal]
            };
            for mode in modes {
                let mut evaluator = Evaluator::default();
                let mut policy = Policy::default();
                let settings = Settings {
                    mode,
                    profile: true,
                    ..Default::default()
                };
                let mut warm_ms = Vec::new();
                for revision in 0..16 {
                    let mut report = policy.prepare(&mut evaluator, settings, 0, revision, 256);
                    let result = evaluator.evaluate(&graph, &|| false);
                    assert!(!result.cancelled);
                    assert_eq!(oracle.outputs, result.outputs);
                    report.finish(&evaluator, &result, None);
                    assert!(report.cache_estimated_bytes <= report.cache_budget_bytes);
                    if revision > 0 {
                        warm_ms.push(result.elapsed_ms);
                    }
                    println!("{}", report.json());
                }
                warm_ms.sort_unstable_by(f64::total_cmp);
                println!(
                    "block={block} mode={mode:?} warm_p50_ms={} warm_p95_ms={}",
                    warm_ms[(warm_ms.len() * 50).div_ceil(100) - 1],
                    warm_ms[(warm_ms.len() * 95).div_ceil(100) - 1]
                );
            }
        }
    }
}
