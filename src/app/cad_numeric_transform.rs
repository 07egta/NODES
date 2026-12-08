//! Host integration for the existing numeric panel and direct-edit adapter.
//! The independent CAD scene, not graph preview selection, owns target IDs.
use eframe::egui;
use nodes::cad_scene::{IDENTITY_TRANSFORM, ObjectId};
use nodes::direct_edit::{DirectPreview, Stamp};
use nodes::direct_edit_panel::{NumericTransformPanel, PanelAction, TransformMode, TransformRequest};
use nodes::model::Value;
use nodes::persistence::Project;
use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

const MAX_TARGETS: usize = 64;

fn eligible(project: &Project, id: ObjectId) -> Result<(), String> {
    let object = project
        .cad_scene
        .get(id)
        .ok_or("選択したCAD形状がありません。")?;
    if !project
        .cad_scene
        .cad_effective_presentation(id)
        .is_some_and(|style| style.selectable())
    {
        return Err("非表示・ロック済み形状は編集できません。".into());
    }
    // A placed object needs a world-space composition API to retain both
    // its local geometry and placement. Never silently reset its placement.
    if object.transform() != IDENTITY_TRANSFORM {
        return Err("配置済み形状のワールド変換は未統合です。".into());
    }
    Ok(())
}

fn validate_targets(project: &Project, ids: &[ObjectId]) -> Result<(), String> {
    if ids.is_empty() || ids.len() > MAX_TARGETS {
        return Err("独立CAD形状を1〜64個選択してください。".into());
    }
    let mut seen = BTreeSet::new();
    for &id in ids {
        if !seen.insert(id) {
            return Err("重複した対象IDです。".into());
        }
        eligible(project, id)?;
    }
    Ok(())
}

fn collect_values(
    project: &Project,
    ids: &[ObjectId],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    validate_targets(project, ids)?;
    ids.iter()
        .map(|&id| {
            if stop() {
                return Err("操作を取り消しました。".into());
            }
            project
                .cad_scene
                .get(id)
                .ok_or_else(|| "対象形状がありません。".to_owned())?
                .world_value(stop)
        })
        .collect()
}

struct Prepared {
    candidate: Project,
    preview: DirectPreview,
}

fn stage(
    base: &Project,
    ids: &[ObjectId],
    preview: DirectPreview,
    stop: &dyn Fn() -> bool,
) -> Result<Prepared, String> {
    if preview.result().len() != ids.len() {
        return Err("変換結果の個数が対象と一致しません。".into());
    }
    let mut candidate = base.clone();
    for (&id, value) in ids.iter().zip(preview.result()) {
        if stop() {
            return Err("操作を取り消しました。".into());
        }
        candidate.cad_replace_geometry(id, value, stop)?;
    }
    if stop() {
        return Err("操作を取り消しました。".into());
    }
    Ok(Prepared { candidate, preview })
}

fn publish(
    project: &mut Project,
    base: &Project,
    prepared: Prepared,
    current: Stamp,
    cancelled: bool,
) -> Result<bool, String> {
    if cancelled {
        return Err("操作を取り消しました。".into());
    }
    if super::document_changed(base, project) {
        return Err("作品が変更されました。対象を選び直してください。".into());
    }
    // Only accept the existing adapter preview at publication, using the
    // host's current stamp. All expensive scene checks happened off-thread.
    prepared.preview.accept(current, &|| cancelled)?;
    let changed = project.cad_scene != prepared.candidate.cad_scene;
    if changed {
        project.cad_scene = prepared.candidate.cad_scene;
    }
    Ok(changed)
}

struct Session {
    base: Project,
    ids: Vec<ObjectId>,
    stamp: Stamp,
    panel: NumericTransformPanel,
}

struct Job {
    base: Project,
    ids: Vec<ObjectId>,
    stamp: Stamp,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Prepared, String>>,
}

enum Action {
    Idle,
    Begin,
    Cancel,
    Stale,
    Confirm(TransformRequest),
}

#[derive(Default)]
pub(super) struct TransformPanel {
    pub(super) open: bool,
    revision: u64,
    selected: BTreeSet<ObjectId>,
    session: Option<Session>,
    job: Option<Job>,
    error: Option<String>,
}

impl Drop for TransformPanel {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl TransformPanel {
    pub(super) fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.open = false;
        self.selected.clear();
        self.session = None;
        self.error = None;
    }

    fn stamp(&self) -> Stamp {
        // Stamps are private to this application instance. Every new
        // captured selection gets a fresh revision, even at the same count.
        Stamp {
            session: 1,
            revision: self.revision,
        }
    }

    fn begin(&mut self, project: &Project) -> Result<(), String> {
        if self.job.is_some() || self.session.is_some() {
            return Err("先に現在の操作を終了してください。".into());
        }
        let ids: Vec<_> = self.selected.iter().copied().collect();
        validate_targets(project, &ids)?;
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or("変換セッションが上限です。")?;
        let stamp = self.stamp();
        let panel = NumericTransformPanel::begin(stamp, ids.len(), TransformMode::Move)?;
        self.session = Some(Session {
            base: project.clone(),
            ids,
            stamp,
            panel,
        });
        self.error = None;
        Ok(())
    }

    fn start(&mut self, ctx: &egui::Context, request: TransformRequest) -> Result<(), String> {
        if self.job.is_some() {
            return Err("前の操作が終了していません。".into());
        }
        let session = self.session.take().ok_or("選択が失効しました。")?;
        let base = session.base;
        let ids = session.ids;
        let stamp = session.stamp;
        let input = base.clone();
        let targets = ids.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let repaint = ctx.clone();
        let (tx, result) = mpsc::channel();
        std::thread::Builder::new()
            .name("cad-numeric-transform".into())
            .spawn(move || {
                let stop = || worker_cancel.load(Ordering::Relaxed);
                let prepared = collect_values(&input, &targets, &stop).and_then(|values| {
                    let preview = request.prepare(stamp, &values, &stop)?;
                    stage(&input, &targets, preview, &stop)
                });
                let _ = tx.send(prepared);
                repaint.request_repaint();
            })
            .map_err(|err| format!("変換処理を開始できません: {err}"))?;
        self.job = Some(Job {
            base,
            ids,
            stamp,
            cancel,
            result,
        });
        self.error = None;
        Ok(())
    }

    fn poll(&mut self, ctx: &egui::Context, project: &mut Project) -> Option<String> {
        // Do not combine asynchronous publication with a pointer edit gesture.
        if ctx.input(|i| i.pointer.any_down()) {
            return None;
        }
        let job = self.job.as_ref()?;
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return None;
            }
            Err(TryRecvError::Disconnected) => Err("変換処理が中断されました。".into()),
        };
        let job = self.job.take()?;
        if job.cancel.load(Ordering::Relaxed) || !self.open {
            return None;
        }
        let current = self.stamp();
        let same_ids = self.selected.iter().copied().eq(job.ids.iter().copied());
        let result = if current != job.stamp || !same_ids {
            Err("選択が変更されました。".into())
        } else {
            result.and_then(|prepared| publish(project, &job.base, prepared, current, false))
        };
        match result {
            Ok(changed) => {
                self.cancel();
                Some(
                    if changed {
                        "CAD 数値変換を確定しました。"
                    } else {
                        "変更はありません。"
                    }
                    .into(),
                )
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    fn body(&mut self, ui: &mut egui::Ui, project: &Project) -> Action {
        ui.set_width(360.0);
        if self.job.is_some() {
            ui.heading("CAD 数値変換");
            ui.label("変換・検証中。取消は作品への確定を防ぎます。");
            return if ui.button("取消").clicked() {
                Action::Cancel
            } else {
                Action::Idle
            };
        }
        if let Some(session) = &mut self.session {
            if super::document_changed(&session.base, project) {
                return Action::Stale;
            }
            ui.label("生成元・下流の参照は自動更新しません。");
            return match session.panel.show(ui, session.stamp, session.ids.len()) {
                PanelAction::Idle => Action::Idle,
                PanelAction::Cancelled => Action::Cancel,
                PanelAction::Invalidated => Action::Stale,
                PanelAction::Confirmed(request) => Action::Confirm(request),
            };
        }
        ui.heading("CAD 数値変換: 対象選択");
        ui.label("独立CAD形状を明示選択（ノード・ビューポート選択とは別）。");
        ui.label("ワールド座標。配置済み形状は変換未統合のため対象外です。");
        ui.label(format!("選択 {} / {MAX_TARGETS}", self.selected.len()));
        if ui.button("選択解除").clicked() {
            self.selected.clear();
        }
        let objects = project.cad_scene.objects();
        if objects.is_empty() {
            ui.label("独立CAD形状がありません。");
        }
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .show_rows(ui, height, objects.len(), |ui, range| {
                for object in &objects[range] {
                    let id = object.id();
                    let eligibility = eligible(project, id);
                    let mut selected = self.selected.contains(&id);
                    let enabled = selected
                        || (eligibility.is_ok() && self.selected.len() < MAX_TARGETS);
                    let label = format!("{}: {}", id.0, object.metadata().name);
                    ui.push_id(id.0, |ui| {
                        if ui
                            .add_enabled(enabled, egui::Checkbox::new(&mut selected, label))
                            .on_hover_text(eligibility.as_ref().err().map(String::as_str).unwrap_or("対象形状"))
                            .changed()
                        {
                            if selected {
                                self.selected.insert(id);
                            } else {
                                self.selected.remove(&id);
                            }
                        }
                    });
                }
            });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.horizontal(|ui| {
            let begin = ui
                .add_enabled(!self.selected.is_empty(), egui::Button::new("数値入力へ"))
                .clicked();
            let cancel = ui.button("取消").clicked();
            if cancel {
                Action::Cancel
            } else if begin {
                Action::Begin
            } else {
                Action::Idle
            }
        })
        .inner
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, project: &mut Project) -> Option<String> {
        if self.open {
            let modal = egui::Modal::new(egui::Id::new("cad_numeric_transform")).show(ctx, |ui| {
                self.body(ui, project)
            });
            let escape = modal.is_top_modal
                && !modal.any_popup_open
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let action = if escape { Action::Cancel } else { modal.inner };
            match action {
                Action::Idle => {}
                Action::Cancel => self.cancel(),
                Action::Stale => {
                    self.session = None;
                    self.selected.clear();
                    self.error = Some("作品が変更されました。対象を選び直してください。".into());
                }
                Action::Begin => {
                    if let Err(error) = self.begin(project) {
                        self.error = Some(error);
                    }
                }
                Action::Confirm(request) => {
                    if let Err(error) = self.start(ctx, request) {
                        self.error = Some(error);
                    }
                }
            }
        }
        self.poll(ctx, project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::cad_scene::{CadLayerStyle, CadMetadata};
    use nodes::direct_edit::{DirectCommand, prepare_direct};
    use nodes::model::Graph;
    use nodes::persistence::History;

    const STAMP: Stamp = Stamp {
        session: 1,
        revision: 1,
    };

    fn fixture() -> (Project, [ObjectId; 2]) {
        let mut project = Project::new("数値変換", Graph::default());
        let metadata = CadMetadata {
            name: "同名部品".into(),
            layer: "製品/部品".into(),
            ..Default::default()
        };
        let a = project
            .cad_insert(&Value::Point([1., 0., 0.]), metadata.clone(), &|| false)
            .unwrap();
        let b = project
            .cad_insert(&Value::Point([0., 2., 0.]), metadata, &|| false)
            .unwrap();
        (project, [a, b])
    }

    fn prepared(
        base: &Project,
        ids: &[ObjectId],
        command: &DirectCommand,
    ) -> Result<Prepared, String> {
        let values = collect_values(base, ids, &|| false)?;
        let preview = prepare_direct(STAMP, &values, command, &|| false)?;
        stage(base, ids, preview, &|| false)
    }

    fn point(project: &Project, id: ObjectId) -> [f64; 3] {
        let object = project.cad_scene.get(id).unwrap();
        let Value::Point(point) = object.world_value(&|| false).unwrap() else {
            panic!("expected point");
        };
        point
    }

    fn near(actual: [f64; 3], expected: [f64; 3]) {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-9, "{a} != {b}");
        }
    }

    #[test]
    fn numeric_transform_host_batch_move_rotate_scale_and_history() {
        let (mut project, ids) = fixture();
        let original = project.clone();
        let mut tracker = super::super::EditTracker::new(&project);
        let mut history = History::default();
        let commands = [
            DirectCommand::Move([2., -1., 0.]),
            DirectCommand::Rotate {
                pivot: [2., -1., 0.],
                axis: [0., 0., 1.],
                degrees: 90.,
            },
            DirectCommand::Scale {
                pivot: [2., -1., 0.],
                factors: [2., 3., 1.],
            },
        ];
        for command in &commands {
            let before = project.clone();
            tracker.begin(&project, false);
            let candidate = prepared(&before, &ids, command).unwrap();
            assert!(publish(&mut project, &before, candidate, STAMP, false).unwrap());
            assert_eq!(
                tracker.finish(&project, false, false, &mut history),
                (true, false)
            );
        }
        near(point(&project, ids[0]), [2., 2., 0.]);
        near(point(&project, ids[1]), [-2., -1., 0.]);
        assert_eq!(project.graph, original.graph);
        for id in ids {
            let now = project.cad_scene.get(id).unwrap();
            let then = original.cad_scene.get(id).unwrap();
            assert_eq!(now.metadata(), then.metadata());
            assert_eq!(now.transform(), then.transform());
        }
        for _ in 0..3 {
            assert!(history.undo(&mut project));
        }
        assert!(!history.can_undo());
        assert_eq!(project, original);
        assert!(history.redo(&mut project));
        near(point(&project, ids[0]), [3., -1., 0.]);
    }

    #[test]
    fn numeric_transform_host_invalid_cancel_stale_and_atomic_failure() {
        let (mut project, ids) = fixture();
        let original = project.clone();
        let command = DirectCommand::Move([1., 0., 0.]);
        assert!(collect_values(&project, &[], &|| false).is_err());
        assert!(collect_values(&project, &[ids[0], ids[0]], &|| false).is_err());
        assert!(collect_values(&project, &ids, &|| true).is_err());
        let invalid = DirectCommand::Scale {
            pivot: [0.; 3],
            factors: [1., 0., 1.],
        };
        assert!(prepared(&project, &ids, &invalid).is_err());
        let candidate = prepared(&project, &ids, &command).unwrap();
        assert!(publish(&mut project, &original, candidate, STAMP, true).is_err());
        assert_eq!(project, original);
        let candidate = prepared(&project, &ids, &command).unwrap();
        let stale = Stamp {
            revision: 2,
            ..STAMP
        };
        assert!(publish(&mut project, &original, candidate, stale, false).is_err());
        assert_eq!(project, original);
        let candidate = prepared(&project, &ids, &command).unwrap();
        let mut metadata = project.cad_scene.get(ids[1]).unwrap().metadata().clone();
        metadata.layer = "別".into();
        project.cad_set_metadata(ids[1], metadata).unwrap();
        let changed = project.clone();
        assert!(publish(&mut project, &original, candidate, STAMP, false).is_err());
        assert_eq!(project, changed);
        project
            .cad_set_layer_style(
                "別",
                CadLayerStyle {
                    locked: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let locked = project.clone();
        assert!(prepared(&project, &ids, &command).is_err());
        assert_eq!(project, locked);
    }

    #[test]
    fn numeric_transform_host_placed_hidden_and_missing_objects_are_rejected() {
        let (mut project, ids) = fixture();
        let mut placement = IDENTITY_TRANSFORM;
        placement[0][3] = 10.;
        project
            .cad_set_transform(ids[0], placement, &|| false)
            .unwrap();
        assert!(collect_values(&project, &ids, &|| false).is_err());
        assert_eq!(project.cad_scene.get(ids[0]).unwrap().transform(), placement);
        project
            .cad_set_layer_style(
                "製品",
                CadLayerStyle {
                    visible: false,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(eligible(&project, ids[1]).is_err());
        assert!(eligible(&project, ObjectId(u64::MAX)).is_err());
    }

    #[test]
    fn numeric_transform_host_cancels_draft_and_late_result() {
        let (mut project, ids) = fixture();
        let original = project.clone();
        let ctx = egui::Context::default();
        let mut host = TransformPanel::default();
        host.open = true;
        host.selected.extend(ids);
        host.begin(&project).unwrap();
        let first = host.stamp();
        host.cancel();
        assert!(!host.open && host.session.is_none());
        assert_eq!(project, original);
        host.open = true;
        host.selected.extend(ids);
        host.begin(&project).unwrap();
        let next = host.stamp();
        assert_ne!(first, next);
        host.session = None;
        let candidate = prepared(&project, &ids, &DirectCommand::Move([1., 0., 0.])).unwrap();
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        host.job = Some(Job {
            base: project.clone(),
            ids: ids.to_vec(),
            stamp: next,
            cancel: Arc::clone(&cancel),
            result,
        });
        host.cancel();
        assert!(cancel.load(Ordering::Relaxed));
        assert!(tx.send(Ok(candidate)).is_ok());
        assert!(host.poll(&ctx, &mut project).is_none());
        assert!(host.job.is_none());
        assert_eq!(project, original);
    }
}
