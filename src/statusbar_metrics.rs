//! Read-only status bar projection. The only graph traversal runs on a graph edit
//! or document replacement, never from the paint path.
use nodes::model::Graph;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EvaluationStatus {
    Stopped,
    Running,
    Ready,
    Waiting,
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
            EvaluationStatus::Running => "計算中…",
            EvaluationStatus::Ready => "更新済み",
            EvaluationStatus::Waiting => "未評価",
        }
    }
}

pub(super) fn evaluation_status(
    worker_failed: bool,
    stale: bool,
    has_evaluation: bool,
) -> EvaluationStatus {
    if worker_failed {
        EvaluationStatus::Stopped
    } else if stale {
        EvaluationStatus::Running
    } else if has_evaluation {
        EvaluationStatus::Ready
    } else {
        EvaluationStatus::Waiting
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
            assert_eq!(state.evaluation_label(), "更新済み");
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
        assert_eq!(
            evaluation_status(false, true, true),
            EvaluationStatus::Running
        );
        assert_eq!(
            evaluation_status(true, true, true),
            EvaluationStatus::Stopped
        );
        assert_eq!(
            evaluation_status(false, false, false),
            EvaluationStatus::Waiting
        );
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
            graph.nodes.len(), count, scan.as_micros(), paint.as_micros()
        );
        assert_eq!(snapshot.nodes, 8_192);
        assert_eq!(snapshot.connections, 0);
    }
}
