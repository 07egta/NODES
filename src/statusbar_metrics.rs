//! Read-only status bar projection. The only graph traversal runs on a graph edit
//! or document replacement, never from the paint path.
use nodes::model::Graph;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EvaluationStatus {
    Stopped,
    Queued,
    Running,
    RunningWithPending,
    AwaitingResult,
    Ready,
    Failed,
    Cancelled,
    Waiting,
}

impl EvaluationStatus {
    pub fn is_running(self) -> bool {
        matches!(self, Self::Running | Self::RunningWithPending)
    }

    pub fn has_final_report(self) -> bool {
        matches!(self, Self::Ready | Self::Failed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StatusMetrics {
    pub selected: usize,
    pub nodes: usize,
    pub connections: usize,
    pub evaluation: EvaluationStatus,
    pub dirty: bool,
    pub has_path: bool,
}

impl StatusMetrics {
    pub fn counts_label(self) -> String {
        format!(
            "選択 {} · ノード {} · 接続 {}",
            self.selected, self.nodes, self.connections
        )
    }

    pub fn save_label(self) -> &'static str {
        if self.dirty {
            "未保存の変更"
        } else if !self.has_path {
            "未保存の新規作品"
        } else {
            "保存済み"
        }
    }

    pub fn evaluation_label(self) -> &'static str {
        match self.evaluation {
            EvaluationStatus::Stopped => "計算停止 · 保存して再起動してください",
            EvaluationStatus::Queued => "評価待ち",
            EvaluationStatus::Running => "評価中…",
            EvaluationStatus::RunningWithPending => "評価中…（再評価待ち）",
            EvaluationStatus::AwaitingResult => "最新の評価結果待ち",
            EvaluationStatus::Ready => "評価完了",
            EvaluationStatus::Failed => "評価エラーあり",
            EvaluationStatus::Cancelled => "評価取消",
            EvaluationStatus::Waiting => "未評価",
        }
    }
}

/// Project existing worker flags and the current report; no estimated progress.
/// A cancelled report is only displayable if the worker actually publishes one.
/// The current worker discards cancelled/obsolete reports, so absence is not
/// evidence of cancellation.
pub(super) fn evaluation_status(
    worker_failed: bool,
    pending: bool,
    in_flight: bool,
    stale: bool,
    report_cancelled: Option<bool>,
    errors: usize,
) -> EvaluationStatus {
    use EvaluationStatus as Status;
    match (worker_failed, pending, in_flight, stale, report_cancelled) {
        (true, _, _, _, _) => Status::Stopped,
        (false, true, true, _, _) => Status::RunningWithPending,
        (false, false, true, _, _) => Status::Running,
        (false, true, false, _, _) => Status::Queued,
        (false, false, false, true, _) => Status::AwaitingResult,
        (false, false, false, false, Some(true)) => Status::Cancelled,
        (false, false, false, false, Some(false)) if errors != 0 => Status::Failed,
        (false, false, false, false, Some(false)) => Status::Ready,
        (false, false, false, false, None) => Status::Waiting,
    }
}

/// The graph already owns incoming connections under each node's input map.
/// This counts actual currently bound edges, including distinct input ports on
/// the same pair of nodes; it does not count possible/unconnected ports.
pub(super) fn count_connections(graph: &Graph) -> usize {
    graph.nodes.iter().map(|node| node.inputs.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{Graph, NodeKind};
    use std::hint::black_box;
    use std::time::Instant;

    #[test]
    fn display_fixtures_are_explicit() {
        let samples = [
            (
                0,
                0,
                0,
                false,
                false,
                "選択 0 · ノード 0 · 接続 0",
                "未保存の新規作品",
            ),
            (
                2,
                10,
                7,
                true,
                true,
                "選択 2 · ノード 10 · 接続 7",
                "未保存の変更",
            ),
            (
                3,
                16_384,
                20_000,
                false,
                true,
                "選択 3 · ノード 16384 · 接続 20000",
                "保存済み",
            ),
        ];
        for (selected, nodes, connections, dirty, has_path, counts, saved) in samples {
            let state = StatusMetrics {
                selected,
                nodes,
                connections,
                evaluation: EvaluationStatus::Ready,
                dirty,
                has_path,
            };
            assert_eq!(state.counts_label(), counts);
            assert_eq!(state.save_label(), saved);
            assert_eq!(state.evaluation_label(), "評価完了");
        }
        assert_eq!(
            StatusMetrics {
                selected: 0,
                nodes: 0,
                connections: 0,
                evaluation: EvaluationStatus::Stopped,
                dirty: true,
                has_path: false,
            }
            .evaluation_label(),
            "計算停止 · 保存して再起動してください"
        );
        use EvaluationStatus as Status;
        let cases = [
            (false, false, false, false, None, 0, Status::Waiting),
            (false, true, false, true, None, 0, Status::Queued),
            (false, false, true, true, None, 0, Status::Running),
            (
                false,
                true,
                true,
                true,
                Some(false),
                5,
                Status::RunningWithPending,
            ),
            (
                false,
                false,
                false,
                true,
                Some(false),
                5,
                Status::AwaitingResult,
            ),
            (false, false, false, false, Some(false), 0, Status::Ready),
            (false, false, false, false, Some(false), 5, Status::Failed),
            (false, false, false, false, Some(true), 5, Status::Cancelled),
            (true, true, true, true, Some(true), 5, Status::Stopped),
            (false, true, false, true, Some(true), 5, Status::Queued),
            (false, false, true, false, Some(false), 0, Status::Running),
        ];
        for (stopped, pending, running, stale, cancelled, errors, expected) in cases {
            let actual = evaluation_status(stopped, pending, running, stale, cancelled, errors);
            assert_eq!(actual, expected);
            assert_eq!(
                actual.is_running(),
                matches!(expected, Status::Running | Status::RunningWithPending)
            );
            assert_eq!(
                actual.has_final_report(),
                matches!(expected, Status::Ready | Status::Failed)
            );
        }
    }

    #[test]
    fn actual_connection_ports_and_removals() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [100., 0.]).unwrap();
        assert_eq!(count_connections(&graph), 0);
        graph.connect(a, b, "a").unwrap();
        graph.connect(a, b, "b").unwrap();
        assert_eq!(count_connections(&graph), 2);
        graph.disconnect(b, "a");
        assert_eq!(count_connections(&graph), 1);
        graph.connect(a, b, "a").unwrap();
        assert_eq!(count_connections(&graph), 2);
    }

    /// Informational performance measurement for the separate edit-time rebuild
    /// and O(1) paint projection. No wall-clock threshold or flaky runner gate.
    #[test]
    fn status_bar_large_graph_perf_fixture() {
        let mut graph = Graph::default();
        for i in 0..8_192 {
            graph.add(NodeKind::Number, [i as f32, 0.]).unwrap();
        }
        let start = Instant::now();
        let count = count_connections(&graph);
        let scan = start.elapsed();
        let snapshot = StatusMetrics {
            selected: 1,
            nodes: graph.nodes.len(),
            connections: count,
            evaluation: EvaluationStatus::Ready,
            dirty: false,
            has_path: true,
        };
        let start = Instant::now();
        for _ in 0..100_000 {
            black_box(snapshot.counts_label());
            black_box(snapshot.save_label());
            black_box(snapshot.evaluation_label());
        }
        let paint = start.elapsed();
        eprintln!(
            "statusbar fixture: nodes={} edges={} edit_scan_us={} paint_100k_us={}",
            graph.nodes.len(),
            count,
            scan.as_micros(),
            paint.as_micros()
        );
        assert_eq!(snapshot.nodes, 8_192);
        assert_eq!(snapshot.connections, 0);
    }
}
