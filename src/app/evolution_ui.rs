//! One explicit interactive evolution session per document window.
//! The normal graph evaluator, cache, cancellation and undo machinery are unchanged.
use eframe::egui;
use nodes::{
    engine::Evaluation,
    model::{Graph, Node, NodeId},
    optimization_nodes::evolution_session::{EvolutionRequest, GenerationProgress, apply_genes},
};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

#[derive(Clone, Default)]
struct Snapshot {
    history: Vec<GenerationProgress>,
    result: Option<Result<Vec<f64>, String>>,
}

struct Job {
    source: NodeId,
    revision: u64,
    valid: bool,
    stop: Arc<AtomicBool>,
    snapshot: Arc<Mutex<Snapshot>>,
    handle: Option<JoinHandle<()>>,
}

impl Job {
    fn start(
        request: EvolutionRequest,
        source: NodeId,
        revision: u64,
        workers: usize,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let snapshot = Arc::new(Mutex::new(Snapshot::default()));
        let worker_stop = Arc::clone(&stop);
        let worker_snapshot = Arc::clone(&snapshot);
        let handle = thread::Builder::new()
            .name("nodes-evolution-session".into())
            .spawn(move || {
                let result = request.run(workers, &worker_stop, |p| {
                    if let Ok(mut state) = worker_snapshot.lock() {
                        state.history.push(p);
                    }
                    ctx.request_repaint();
                });
                if let Ok(mut state) = worker_snapshot.lock() {
                    state.result = Some(result);
                }
                ctx.request_repaint();
            })
            .map_err(|error| format!("探索スレッドを開始できません: {error}"))?;
        Ok(Self {
            source,
            revision,
            valid: true,
            stop,
            snapshot,
            handle: Some(handle),
        })
    }

    fn running(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    fn poll(&mut self) -> Snapshot {
        if self.handle.as_ref().is_some_and(JoinHandle::is_finished) {
            let failed = self
                .handle
                .take()
                .is_some_and(|handle| handle.join().is_err());
            if failed && let Ok(mut state) = self.snapshot.lock() {
                state.result = Some(Err("探索スレッドが停止しました。".into()));
            }
        }
        self.snapshot
            .lock()
            .map(|state| state.clone())
            .unwrap_or_else(|_| Snapshot {
                history: Vec::new(),
                result: Some(Err("探索結果を取得できません。".into())),
            })
    }

    fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn can_apply(&self, source: NodeId, revision: u64, current: bool) -> bool {
        self.valid
            && !self.stop.load(Ordering::Relaxed)
            && self.source == source
            && self.revision == revision
            && current
            && !self.running()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        // No join on the UI thread. The bounded worker checks the token.
    }
}

#[derive(Default)]
pub(super) struct Panel {
    job: Option<Job>,
    target_ids: String,
    parallel: bool,
    message: Option<String>,
}

fn parse_ids(text: &str) -> Result<Vec<NodeId>, String> {
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();
    for part in text.split(',') {
        if ids.len() == 4 {
            return Err("対象IDは最大4個です。".into());
        }
        let id = part
            .trim()
            .trim_start_matches('#')
            .parse::<NodeId>()
            .map_err(|_| "スライダーIDをカンマ区切りで入力してください。")?;
        if !seen.insert(id) {
            return Err("対象IDが重複しています。".into());
        }
        ids.push(id);
    }
    Ok(ids)
}

impl Panel {
    pub(super) fn invalidate(&mut self) {
        if let Some(job) = &mut self.job {
            job.valid = false;
            job.cancel();
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        node: &Node,
        graph: &mut Graph,
        evaluation: Option<&Evaluation>,
        revision: u64,
    ) {
        ui.separator();
        ui.strong("対話進化探索（数式）");
        ui.label("通常のノード評価とは別に同じ探索を実行。遺伝子 x, y, z, w の順序で採用先を指定します。");
        let state = self.job.as_mut().map(Job::poll);
        let running = self.job.as_ref().is_some_and(Job::running);
        ui.add_enabled_ui(!running, |ui| {
            ui.checkbox(&mut self.parallel, "CPU候補並列評価（実験）");
        });
        if ui
            .add_enabled(
                !running && evaluation.is_some() && !node.off && node.baked.is_none(),
                egui::Button::new("探索開始"),
            )
            .clicked()
        {
            self.message = None;
            if let Some(evaluation) = evaluation {
                let workers = if self.parallel {
                    thread::available_parallelism()
                        .map_or(1, |count| count.get())
                        .clamp(1, 4)
                } else {
                    1
                };
                match EvolutionRequest::prepare(node, evaluation)
                    .and_then(|req| Job::start(req, node.id, revision, workers, ui.ctx().clone()))
                {
                    Ok(job) => {
                        self.job = Some(job);
                        // The snapshot above belongs to the previous run.
                        return;
                    }
                    Err(error) => self.message = Some(error),
                }
            }
        }
        if let (Some(job), Some(state)) = (&self.job, state) {
            if running {
                if ui.button("探索を中断").clicked() {
                    job.cancel();
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
            if !job.valid || job.revision != revision {
                ui.label("作品が変更されたため、この探索結果は採用できません。");
            } else if job.source != node.id {
                ui.label(format!("別の進化ソルバー #{} の探索結果", job.source));
            }
            if let Some(last) = state.history.last() {
                ui.add(
                    egui::ProgressBar::new(last.generation as f32 / last.generations as f32)
                        .text(format!("世代 {} / {}", last.generation, last.generations)),
                );
                ui.label(format!(
                    "最良評価: {:.8e} / 候補評価: {}",
                    last.best_score, last.evaluations
                ));
                egui::CollapsingHeader::new("世代履歴").show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(130.)
                        .show(ui, |ui| {
                            for p in &state.history {
                                ui.label(format!("{}: {:.8e}", p.generation, p.best_score));
                            }
                        });
                });
            } else if running {
                ui.spinner();
            }
            if let Some(result) = state.result {
                match result {
                    Ok(genes) => {
                        ui.label(format!("最良遺伝子: {genes:?}"));
                        ui.label("反映先の数値ノードID（例: 3, 8）");
                        ui.add(egui::TextEdit::singleline(&mut self.target_ids).char_limit(96));
                        let ready = job.can_apply(node.id, revision, evaluation.is_some());
                        if ui
                            .add_enabled(ready, egui::Button::new("最良値をスライダーへ反映"))
                            .clicked()
                        {
                            self.message = Some(
                                match parse_ids(&self.target_ids)
                                    .and_then(|ids| apply_genes(graph, &ids, &genes))
                                {
                                    Ok(()) => "反映しました。通常のUndoで取り消せます。".into(),
                                    Err(error) => error,
                                },
                            );
                        }
                    }
                    Err(error) => {
                        ui.label(format!("探索終了: {error}"));
                    }
                }
            }
        }
        if let Some(message) = &self.message {
            ui.label(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_is_explicit_ordered_and_bounded() {
        assert_eq!(parse_ids("#9, 2").unwrap(), vec![9, 2]);
        assert!(parse_ids("1,1").is_err());
        assert!(parse_ids("1,2,3,4,5").is_err());
        assert!(parse_ids("").is_err());
    }

    #[test]
    fn stale_cancelled_and_other_node_results_cannot_apply() {
        let job = Job {
            source: 3,
            revision: 7,
            valid: true,
            stop: Arc::new(AtomicBool::new(false)),
            snapshot: Arc::new(Mutex::new(Snapshot::default())),
            handle: None,
        };
        assert!(job.can_apply(3, 7, true));
        assert!(!job.can_apply(3, 8, true));
        assert!(!job.can_apply(4, 7, true));
        assert!(!job.can_apply(3, 7, false));
        job.cancel();
        assert!(!job.can_apply(3, 7, true));
    }
}
