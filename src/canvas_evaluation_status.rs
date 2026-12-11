//! Read-only projection of the existing evaluation lifecycle onto canvas cards.
//! In-flight information is graph-wide: it never identifies a running node.
use nodes::{engine::Evaluation, model::NodeId};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum EvaluationActivity {
    #[default]
    Idle,
    Queued,
    Running,
    RunningWithPending,
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NodeEvaluationStatus {
    Disabled,
    Unevaluated,
    Queued,
    Running,
    RunningWithPending,
    Updating,
    Complete,
    Cached,
    Cancelled,
    Stopped,
    Failed,
}

impl EvaluationActivity {
    pub(super) fn from_flags(pending: bool, in_flight: bool, worker_failed: bool) -> Self {
        match (worker_failed, in_flight, pending) {
            (true, _, _) => Self::Stopped,
            (false, true, true) => Self::RunningWithPending,
            (false, true, false) => Self::Running,
            (false, false, true) => Self::Queued,
            (false, false, false) => Self::Idle,
        }
    }

    pub(super) fn node_status(
        self,
        report: Option<&Evaluation>,
        stale: bool,
        id: NodeId,
        off: bool,
    ) -> NodeEvaluationStatus {
        use NodeEvaluationStatus as Status;
        if off {
            return Status::Disabled;
        }
        match self {
            Self::Queued => return Status::Queued,
            Self::Running => return Status::Running,
            Self::RunningWithPending => return Status::RunningWithPending,
            Self::Stopped => return Status::Stopped,
            Self::Idle => {}
        }
        // Never infer cache hits, successes or failures from an obsolete report.
        if stale {
            return Status::Updating;
        }
        let Some(report) = report else {
            return Status::Unevaluated;
        };
        if report.cancelled {
            return Status::Cancelled;
        }
        match report.outputs.get(&id) {
            None => Status::Unevaluated,
            Some(Err(_)) => Status::Failed,
            Some(Ok(_)) if report.node_timings.get(&id).is_some_and(|t| t.cached) => Status::Cached,
            Some(Ok(_)) => Status::Complete,
        }
    }
}

impl NodeEvaluationStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Disabled => "無効",
            Self::Unevaluated => "未評価",
            Self::Queued => "評価待ち",
            Self::Running => "評価中",
            Self::RunningWithPending => "再評価待ち",
            Self::Updating => "更新中",
            Self::Complete => "完了",
            Self::Cached => "再利用",
            Self::Cancelled => "キャンセル",
            Self::Stopped => "計算停止",
            Self::Failed => "評価エラー",
        }
    }

    pub(super) fn footer(self, report: Option<&Evaluation>, id: NodeId) -> String {
        match self {
            Self::Disabled => "無効 · 出力なし".into(),
            Self::Complete | Self::Cached => {
                if let Some(Ok(tree)) = report.and_then(|r| r.outputs.get(&id)) {
                    format!(
                        "{} {}枝/{}個",
                        self.label(),
                        tree.branches.len(),
                        tree.item_count()
                    )
                } else {
                    self.label().into()
                }
            }
            _ => self.label().into(),
        }
    }

    pub(super) fn tooltip(self, report: Option<&Evaluation>, id: NodeId) -> String {
        let detail = match self {
            Self::Disabled => "ノードは無効です。",
            Self::Unevaluated => "このノードの確定結果はまだありません。",
            Self::Queued => "グラフ全体の評価要求が待機中です。",
            Self::Running => "グラフ全体を評価中です。個別ノードの進捗は不明です。",
            Self::RunningWithPending => "前のグラフを評価中で、最新の評価要求が待機中です。",
            Self::Updating => "最新の確定結果を待っています。",
            Self::Complete => "現在の評価結果があります。",
            Self::Cached => "現在の評価でキャッシュを利用しました。",
            Self::Cancelled => "評価はキャンセルされました。部分結果は未確定です。",
            Self::Stopped => "計算スレッドが停止しました。保存して再起動してください。",
            Self::Failed => "現在の評価結果にエラーがあります。",
        };
        let mut text = format!("評価状態: {}\n{detail}", self.label());
        if matches!(self, Self::Complete | Self::Cached) {
            if let Some(Ok(tree)) = report.and_then(|r| r.outputs.get(&id)) {
                text.push_str(&format!(
                    "\n{} 枝 / {} 個",
                    tree.branches.len(),
                    tree.item_count()
                ));
            }
            if let Some(timing) = report.and_then(|r| r.node_timings.get(&id)) {
                text.push_str(&format!("\n今回の処理時間: {:.2} ms", timing.elapsed_ms));
            }
        } else if matches!(
            self,
            Self::Queued
                | Self::Running
                | Self::RunningWithPending
                | Self::Updating
                | Self::Stopped
        ) && report.is_some_and(|r| !r.cancelled && r.outputs.contains_key(&id))
        {
            text.push_str("\n前回の結果は最新ではありません。");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::GraphCanvas;
    use eframe::egui::{self, Pos2, Rect, Shape};
    use nodes::{
        engine::NodeTiming,
        model::{Graph, NodeKind, Tree, Value},
        persistence::Project,
    };

    fn report(id: NodeId, cached: bool) -> Evaluation {
        let mut report = Evaluation::default();
        report
            .outputs
            .insert(id, Ok(Tree::single(Value::Number(2.))));
        report.node_timings.insert(
            id,
            NodeTiming {
                elapsed_ms: 12.5,
                cached,
            },
        );
        report
    }

    #[test]
    fn rapid_transitions_and_stale_reports_do_not_reuse_completion_labels() {
        use EvaluationActivity as Activity;
        use NodeEvaluationStatus as Status;
        let id = 1;
        let fresh = report(id, false);
        let cached = report(id, true);
        let cases = [
            (false, false, false, false, None, Status::Unevaluated),
            (true, false, false, true, None, Status::Queued),
            (false, true, false, true, None, Status::Running),
            (false, false, false, false, Some(&fresh), Status::Complete),
            (true, false, false, true, Some(&fresh), Status::Queued),
            (false, true, false, true, Some(&fresh), Status::Running),
            (
                true,
                true,
                false,
                true,
                Some(&cached),
                Status::RunningWithPending,
            ),
            (false, true, false, true, Some(&cached), Status::Running),
            (false, false, false, false, Some(&cached), Status::Cached),
            (false, false, true, true, Some(&cached), Status::Stopped),
        ];
        for (pending, running, failed, stale, result, expected) in cases {
            let actual = Activity::from_flags(pending, running, failed)
                .node_status(result, stale, id, false);
            assert_eq!(actual, expected);
            if stale {
                assert!(!actual.footer(result, id).contains("枝"));
                let tooltip = actual.tooltip(result, id);
                assert!(!tooltip.contains("12.50"));
                if result.is_some() {
                    assert!(tooltip.contains("最新ではありません"));
                }
            }
        }
        assert_eq!(
            Activity::Idle.node_status(Some(&cached), true, id, false),
            Status::Updating
        );
        assert_eq!(
            Activity::Running.node_status(Some(&cached), true, id, true),
            Status::Disabled
        );
    }

    #[test]
    fn cancellation_missing_output_and_errors_are_not_successes() {
        use NodeEvaluationStatus as Status;
        let id = 1;
        let mut partial = report(id, true);
        partial.cancelled = true;
        let status = EvaluationActivity::Idle.node_status(Some(&partial), false, id, false);
        assert_eq!(status, Status::Cancelled);
        assert_eq!(status.footer(Some(&partial), id), "キャンセル");
        assert!(!status.tooltip(Some(&partial), id).contains("12.50"));
        assert_eq!(
            EvaluationActivity::Running.node_status(Some(&partial), true, id, false),
            Status::Running
        );
        partial.cancelled = false;
        partial.outputs.remove(&id);
        assert_eq!(
            EvaluationActivity::Idle.node_status(Some(&partial), false, id, false),
            Status::Unevaluated
        );
        partial.outputs.insert(id, Err("fixture".into()));
        assert_eq!(
            EvaluationActivity::Idle.node_status(Some(&partial), false, id, false),
            Status::Failed
        );
        partial.outputs.insert(id, Ok(Tree::default()));
        partial.node_timings.remove(&id);
        let status = EvaluationActivity::Idle.node_status(Some(&partial), false, id, false);
        assert_eq!(status, Status::Complete);
        assert_eq!(status.footer(Some(&partial), id), "完了 0枝/0個");
    }

    fn collect_text(shape: &Shape, labels: &mut Vec<String>) {
        match shape {
            Shape::Text(text) => labels.push(text.galley.text().to_owned()),
            Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_text(shape, labels);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn canvas_footer_tracks_mocked_activity_across_frames_including_long_evaluation() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [50., 50.]).unwrap();
        let mut project = Project::new("evaluation status fixture", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        let fresh = report(id, false);
        let cached = report(id, true);
        let mut cancelled = report(id, true);
        cancelled.cancelled = true;
        let cases = [
            (0., false, false, false, false, None, "未評価"),
            (0.01, true, false, false, true, None, "評価待ち"),
            (0.02, false, true, false, true, None, "評価中"),
            (30., false, true, false, true, None, "評価中"),
            (
                30.01,
                false,
                false,
                false,
                false,
                Some(&fresh),
                "完了 1枝/1個",
            ),
            (30.02, true, true, false, true, Some(&fresh), "再評価待ち"),
            (30.03, false, true, false, true, Some(&fresh), "評価中"),
            (60., false, true, false, true, Some(&fresh), "評価中"),
            (
                60.01,
                false,
                false,
                false,
                false,
                Some(&cached),
                "再利用 1枝/1個",
            ),
            (
                60.02,
                false,
                false,
                false,
                false,
                Some(&cancelled),
                "キャンセル",
            ),
            (60.03, false, false, true, true, Some(&cached), "計算停止"),
        ];
        for (time, pending, running, failed, stale, result, expected) in cases {
            canvas.set_evaluation_activity(pending, running, failed);
            let frame = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 500.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        canvas.show(ui, &mut project, result, stale);
                    });
                },
            );
            let mut labels = Vec::new();
            for shape in &frame.shapes {
                collect_text(&shape.shape, &mut labels);
            }
            assert!(labels.iter().any(|label| label == expected), "{labels:?}");
            if stale || result.is_some_and(|r| r.cancelled) {
                assert!(!labels.iter().any(|label| label.starts_with("完了 ")));
                assert!(!labels.iter().any(|label| label.starts_with("再利用 ")));
            }
        }
    }
}
