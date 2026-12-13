//! Native study panel. The application still owns evaluation and Undo.
use eframe::egui;
use nodes::design_study::{self, Candidate, Interpolation, Metrics, Study, Timeline};
use nodes::engine::Evaluation;
use nodes::model::NodeId;
use nodes::persistence::Project;
use std::path::Path;

pub(super) struct StudyWindow {
    pub open: bool,
    study: Study,
    objective_on: bool,
    objective: NodeId,
    constraint_on: bool,
    constraint: NodeId,
    limit: f64,
    descending: bool,
    feasible: bool,
    compare_a: usize,
    compare_b: usize,
    comparison: Option<[String; 2]>,
    fps: u32,
    end: u32,
    frame: u32,
    target: NodeId,
    key: String,
    value: f64,
    linear: bool,
    report_numbers: bool,
    status: String,
}

impl Default for StudyWindow {
    fn default() -> Self {
        Self {
            open: false,
            study: Study::default(),
            objective_on: false,
            objective: 0,
            constraint_on: false,
            constraint: 0,
            limit: 0.,
            descending: false,
            feasible: false,
            compare_a: 0,
            compare_b: 1,
            comparison: None,
            fps: 24,
            end: 120,
            frame: 0,
            target: 0,
            key: "value".into(),
            value: 0.,
            linear: true,
            report_numbers: false,
            status: String::new(),
        }
    }
}

impl StudyWindow {
    fn status(&mut self, result: Result<(), String>, success: &str) {
        self.status = match result {
            Ok(()) => success.to_owned(),
            Err(error) => error,
        };
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        project: &mut Project,
        evaluation: Option<&Evaluation>,
        path: Option<&Path>,
        selected: Option<NodeId>,
    ) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        egui::Window::new("設計比較・パラメータ時間軸")
            .id(egui::Id::new("design_study"))
            .open(&mut open)
            .default_width(620.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label("候補は同じグラフの編集可能な数値差分のみ。評価結果は記録時のものです。");
                ui.label("サムネイル: 個別に正規化したXY点サンプル。縮尺・形状精度は保証しません。");
                let adopted_variant = self.gallery(ui, project, evaluation, selected);
                ui.separator();
                let adopted_frame = self.timeline(ui, project, selected);
                let evaluation = evaluation.filter(|_| !adopted_variant && !adopted_frame);
                ui.separator();
                ui.heading("設計解説書（オフライン）");
                ui.checkbox(&mut self.report_numbers, "数値パラメータと単一数値結果を含む");
                ui.label("名前・パス・式の原文・生のエラー・形状データは出力しません。");
                ui.horizontal(|ui| {
                    if ui.button("Markdownをコピー").clicked() {
                        ctx.copy_text(design_study::report_markdown(
                            project,
                            evaluation,
                            self.report_numbers,
                        ));
                        self.status = "Markdownをクリップボードへコピーしました".into();
                    }
                    if ui.button("HTMLをコピー").clicked() {
                        ctx.copy_text(design_study::report_html(
                            project,
                            evaluation,
                            self.report_numbers,
                        ));
                        self.status = "HTML（オフラインSVG接続図付き）をコピーしました".into();
                    }
                });
                ui.separator();
                ui.heading("候補と時間軸の保存");
                if let Some(path) = path {
                    let sidecar = path.with_extension("nodesstudy.json");
                    if sidecar.as_path() != path {
                        ui.label("作品とは別の .nodesstudy.json に保存します。");
                        ui.label("候補には作品の全スナップショットが含まれます。共有には注意してください。");
                        ui.horizontal(|ui| {
                            if ui.button("比較データを上書き保存").clicked() {
                                let result = self.study.save(&sidecar);
                                self.status(result, "比較データを保存しました");
                            }
                            if ui.button("比較データを再読込").clicked() {
                                match Study::load(&sidecar) {
                                    Ok(study) => {
                                        let metrics = study.gallery.metrics();
                                        self.objective_on = metrics.objective.is_some();
                                        self.objective = metrics.objective.unwrap_or_default();
                                        self.constraint_on = metrics.constraint.is_some();
                                        (self.constraint, self.limit) =
                                            metrics.constraint.unwrap_or_default();
                                        self.study = study;
                                        self.frame = 0;
                                        self.comparison = None;
                                        self.status =
                                            "読込完了（評価値は保存時の記録、未再検証）".into();
                                    }
                                    Err(error) => self.status = error,
                                }
                            }
                        });
                    }
                } else {
                    ui.label("先に通常の作品ファイルを保存してください。");
                }
                if !self.status.is_empty() {
                    ui.separator();
                    ui.label(&self.status);
                }
            });
        self.open = open;
    }

    fn gallery(
        &mut self,
        ui: &mut egui::Ui,
        project: &mut Project,
        evaluation: Option<&Evaluation>,
        selected: Option<NodeId>,
    ) -> bool {
        let mut adopted = false;
        ui.heading("バリエーション");
        let empty = self.study.gallery.candidates().is_empty();
        ui.add_enabled_ui(empty, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.objective_on, "目的値のノードID");
                ui.add(egui::DragValue::new(&mut self.objective));
                ui.checkbox(&mut self.constraint_on, "制約ノードID");
                ui.add(egui::DragValue::new(&mut self.constraint));
                ui.label("上限");
                ui.add(egui::DragValue::new(&mut self.limit).speed(0.1));
            });
        });
        let metrics = Metrics {
            objective: self.objective_on.then_some(self.objective),
            constraint: self.constraint_on.then_some((self.constraint, self.limit)),
        };
        ui.horizontal(|ui| {
            if ui
                .add_enabled(evaluation.is_some(), egui::Button::new("現在の結果を記録"))
                .on_hover_text("選択中の先頭ノードの出力を簡易XYサンプルとして記録")
                .clicked()
                && let Some(evaluation) = evaluation
            {
                let result = self
                    .study
                    .gallery
                    .capture(project, evaluation, metrics, selected);
                self.status(result, "候補を記録しました");
            }
            if evaluation.is_none() {
                ui.label("計算完了を待っています");
            }
            ui.checkbox(&mut self.descending, "降順");
            ui.checkbox(&mut self.feasible, "成功・制約内のみ");
        });
        ui.label(format!(
            "{} / {} 候補、スナップショット {} KiB",
            self.study.gallery.candidates().len(),
            design_study::MAX_CANDIDATES,
            self.study.gallery.snapshot_bytes() / 1024
        ));
        let order = self.study.gallery.order(self.descending, self.feasible);
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt("design_candidates")
            .max_height(240.)
            .show_rows(ui, 74., order.len(), |ui, rows| {
                for row in rows {
                    let index = order[row];
                    let c = &self.study.gallery.candidates()[index];
                    ui.horizontal(|ui| {
                        thumbnail(ui, c);
                        ui.vertical(|ui| {
                            ui.label(format!(
                                "候補 {index}: 目的値 {} / 制約 {}",
                                metric(c.objective),
                                match c.constraint_violated(self.study.gallery.metrics()) {
                                    Some(true) => "違反",
                                    Some(false) => "範囲内",
                                    None => "未指定・不明",
                                }
                            ));
                            ui.label(format!(
                                "エラー {} / 未評価 {} / 制約値 {} / XY元 {:?}",
                                c.failed_nodes,
                                c.missing_nodes,
                                metric(c.constraint_value),
                                c.preview_node
                            ));
                            ui.horizontal(|ui| {
                                if ui.button("数値を採用").clicked() {
                                    action = Some((index, 0));
                                }
                                if ui.button("複製").clicked() {
                                    action = Some((index, 1));
                                }
                                if ui.button("削除").clicked() {
                                    action = Some((index, 2));
                                }
                            });
                        });
                    });
                }
            });
        if let Some((index, action)) = action {
            let result = match action {
                0 => self.study.gallery.candidates()[index].adopt(project),
                1 => self.study.gallery.duplicate(index),
                _ => self.study.gallery.remove(index),
            };
            adopted = action == 0 && result.is_ok();
            self.comparison = None;
            self.status(result, "候補操作完了（作品への採用は Ctrl+Z で戻せます）");
        }
        let count = self.study.gallery.candidates().len();
        if count > 0 {
            self.compare_a = self.compare_a.min(count - 1);
            self.compare_b = self.compare_b.min(count - 1);
            ui.horizontal(|ui| {
                ui.label("比較する候補番号");
                ui.add(egui::DragValue::new(&mut self.compare_a).range(0..=count - 1));
                ui.add(egui::DragValue::new(&mut self.compare_b).range(0..=count - 1));
                if ui.button("比較表示").clicked() {
                    let candidates = self.study.gallery.candidates();
                    self.comparison = Some([
                        details(&candidates[self.compare_a]),
                        details(&candidates[self.compare_b]),
                    ]);
                }
            });
            if let Some(comparison) = &self.comparison {
                ui.columns(2, |columns| {
                    for (column, text) in columns.iter_mut().zip(comparison) {
                        column.label(text);
                    }
                });
            }
        }
        adopted
    }

    fn timeline(
        &mut self,
        ui: &mut egui::Ui,
        project: &mut Project,
        selected: Option<NodeId>,
    ) -> bool {
        let mut adopted = false;
        ui.heading("固定フレーム・キーフレーム");
        ui.label("基準作品のスナップショットを使用。スクラブは作品を変更しません。");
        ui.horizontal(|ui| {
            ui.label("FPS");
            ui.add(egui::DragValue::new(&mut self.fps).range(1..=120));
            ui.label("最終フレーム");
            ui.add(egui::DragValue::new(&mut self.end).range(0..=design_study::MAX_FRAME));
            if ui.button("基準を設定 / 時間軸を初期化").clicked() {
                match Timeline::new(project, self.fps, self.end) {
                    Ok(timeline) => {
                        self.study.timeline = Some(timeline);
                        self.frame = 0;
                        self.status = "基準作品を記録しました".into();
                    }
                    Err(error) => self.status = error,
                }
            }
        });
        let Some(timeline) = &mut self.study.timeline else {
            return false;
        };
        self.frame = self.frame.min(timeline.end());
        ui.add(egui::Slider::new(&mut self.frame, 0..=timeline.end()).text("フレーム"));
        if let Ok(seconds) = timeline.frame_seconds(self.frame) {
            ui.label(format!(
                "時刻: {seconds:.6} 秒（{} FPS / 最終フレーム {}）",
                timeline.fps(),
                timeline.end()
            ));
        }
        match timeline.track_summary(self.frame) {
            Ok(tracks) => {
                egui::ScrollArea::vertical()
                    .id_salt("study_keyframes")
                    .max_height(160.)
                    .show(ui, |ui| {
                        for track in tracks {
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(160., 24.),
                                    egui::Sense::hover(),
                                );
                                let painter = ui.painter_at(rect);
                                let x = |frame: u32| {
                                    rect.left()
                                        + rect.width() * frame as f32 / timeline.end().max(1) as f32
                                };
                                let mid = rect.center().y;
                                let color = ui.visuals().text_color();
                                let cursor = ui.visuals().selection.stroke.color;
                                painter.line_segment(
                                    [egui::pos2(rect.left(), mid), egui::pos2(rect.right(), mid)],
                                    egui::Stroke::new(1_f32, color),
                                );
                                for key in track.frames {
                                    painter.circle_filled(egui::pos2(x(key), mid), 3., color);
                                }
                                painter.line_segment(
                                    [
                                        egui::pos2(x(self.frame), rect.top()),
                                        egui::pos2(x(self.frame), rect.bottom()),
                                    ],
                                    egui::Stroke::new(2_f32, cursor),
                                );
                                ui.label(format!(
                                    "#{} {}: {} ({:?})",
                                    track.node, track.key, track.value, track.interpolation
                                ));
                            });
                        }
                    });
            }
            Err(error) => {
                ui.label(error);
            }
        }
        ui.horizontal(|ui| {
            ui.label("ノードID");
            ui.add(egui::DragValue::new(&mut self.target));
            if ui.button("選択ノード").clicked()
                && let Some(id) = selected
            {
                self.target = id;
            }
            ui.label("入力キー");
            ui.text_edit_singleline(&mut self.key);
        });
        ui.horizontal(|ui| {
            ui.label("値");
            ui.add(egui::DragValue::new(&mut self.value).speed(0.1));
            ui.checkbox(&mut self.linear, "線形（オフ: 保持）");
            if ui.button("キーを記録").clicked() {
                self.status = match timeline.record(
                    self.target,
                    &self.key,
                    self.frame,
                    self.value,
                    if self.linear {
                        Interpolation::Linear
                    } else {
                        Interpolation::Hold
                    },
                ) {
                    Ok(()) => "キーフレームを記録しました".into(),
                    Err(error) => error,
                };
            }
            if ui.button("このキーを削除").clicked() {
                self.status = match timeline.remove_key(self.target, &self.key, self.frame) {
                    Ok(()) => "キーフレームを削除しました".into(),
                    Err(error) => error,
                };
            }
        });
        ui.horizontal(|ui| {
            if ui.button("時刻の数値を確認").clicked() {
                self.status = match timeline.snapshot(self.frame) {
                    Ok(snapshot) => snapshot
                        .graph
                        .node(self.target)
                        .and_then(|node| node.params.get(&self.key))
                        .map_or("入力がありません".into(), |v| format!("値: {v}")),
                    Err(error) => error,
                };
            }
            if ui.button("フレームの数値を採用").clicked() {
                self.status = match timeline.adopt(self.frame, project) {
                    Ok(()) => {
                        adopted = true;
                        "採用しました（Ctrl+Z で戻せます）".into()
                    }
                    Err(error) => error,
                };
            }
        });
        ui.label("実時間の自動再生は別担当のタイマー輸送制御と統合が必要です。");
        adopted
    }
}

fn metric(value: Option<f64>) -> String {
    value.map_or_else(|| "不明".into(), |v| v.to_string())
}

fn details(candidate: &Candidate) -> String {
    use std::fmt::Write as _;
    let Ok(project) = candidate.project() else {
        return "スナップショット読込エラー".into();
    };
    let mut text = format!(
        "目的値: {}\n制約値: {}\n元の形式: v{}\n登録数値（先頭24件）\n",
        metric(candidate.objective),
        metric(candidate.constraint_value),
        project.schema_version
    );
    let params = project.graph.nodes.iter().flat_map(|node| {
        node.kind
            .spec()
            .inputs
            .iter()
            .filter_map(move |port| node.params.get(port.key).map(|v| (node.id, port.key, v)))
    });
    for (id, key, value) in params.take(24) {
        let _ = writeln!(text, "#{id} {key} = {value}");
    }
    text.push_str("seed（未接続の登録値、先頭16件）\n");
    for (id, seed) in project
        .graph
        .nodes
        .iter()
        .filter(|n| !n.inputs.contains_key("seed"))
        .filter_map(|n| n.params.get("seed").map(|seed| (n.id, seed)))
        .take(16)
    {
        let _ = writeln!(text, "#{id} = {seed}");
    }
    text
}

/// Lazy paint of visible rows only; fixed sample cap per candidate. Individual
/// normalized XY point samples are not comparable as physical scale or geometry.
fn thumbnail(ui: &mut egui::Ui, candidate: &Candidate) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(84., 62.), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3., ui.visuals().faint_bg_color);
    if candidate.preview.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "なし",
            egui::FontId::proportional(12.),
            ui.visuals().text_color(),
        );
        return;
    }
    let scale = candidate
        .preview
        .iter()
        .flatten()
        .map(|v| v.abs())
        .fold(0_f64, f64::max)
        .max(f64::MIN_POSITIVE);
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for p in &candidate.preview {
        for i in 0..2 {
            low[i] = low[i].min(p[i] / scale);
            high[i] = high[i].max(p[i] / scale);
        }
    }
    let extent = (high[0] - low[0]).max(high[1] - low[1]);
    for p in &candidate.preview {
        let center = |axis: usize| {
            if extent > 0. {
                (p[axis] / scale - low[axis] - (high[axis] - low[axis]) * 0.5) / extent
            } else {
                0.
            }
        };
        let pos = rect.center() + egui::vec2(center(0) as f32, -center(1) as f32) * 50.;
        painter.circle_filled(pos, 1.5, ui.visuals().text_color());
    }
}
