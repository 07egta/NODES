//! The Japanese STL / 3MF / OBJ export dialog. Logic lives in `nodes::stl_export`.

use crate::file_picker::FileTask;
use crate::theme;
use eframe::egui::{self, Align2, Color32, RichText};
use nodes::model::{Mesh, NodeId, Tree};
use nodes::stl_export::{
    BodyStats, Check, ExportOptions, Level, OutputFormat, RepairReport, StoredSettings,
    WriteFailure, WriteSummary, check_bodies, config_path, default_file_name, detect_slicer,
    gather_meshes, launch_slicer, load_stored, prepare_bodies, repair_meshes, save_stored,
    write_bodies_colored,
};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn warning_color() -> Color32 {
    if theme::is_dark() {
        Color32::from_rgb(235, 187, 99)
    } else {
        Color32::from_rgb(132, 85, 12)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceMode {
    Output,
    Selected,
}

/// Everything the dialog needs from the app, captured for one frame.
pub struct StlSources {
    pub output: Result<Vec<Tree>, String>,
    pub selected: Result<Vec<Tree>, String>,
    pub selection: Vec<NodeId>,
    pub output_follows_selection: bool,
    pub revision: u64,
    pub base_name: String,
    pub start_dir: PathBuf,
}

/// Work the dialog asks the app to do (file dialogs live in the app).
pub enum UiRequest {
    Pick {
        task: FileTask,
        directory: PathBuf,
        file_name: String,
    },
    PickSlicer {
        directory: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct SourceKey {
    revision: u64,
    mode: SourceMode,
    selection: Vec<NodeId>,
}

#[derive(Clone, Debug, PartialEq)]
struct ExportKey {
    source: SourceKey,
    options: ExportOptions,
    repaired: bool,
}

#[derive(Clone, Debug)]
struct Analysis {
    checks: Vec<Check>,
    stats: BodyStats,
    skipped: usize,
}

struct RepairState {
    source: SourceKey,
    meshes: Vec<Mesh>,
    report: RepairReport,
}

enum Action {
    Repair,
    Export,
    Quick,
    OpenSlicer,
    PickSlicer,
}

pub struct StlExportUi {
    open: bool,
    mode: SourceMode,
    options: ExportOptions,
    repair: Option<RepairState>,
    analysis: Option<(ExportKey, Result<Analysis, String>)>,
    pending_export: Option<ExportKey>,
    stored: StoredSettings,
    config: Option<PathBuf>,
    settings_loaded: bool,
    project_destination: Option<PathBuf>,
    last_files: Vec<PathBuf>,
    status: Option<(String, bool)>,
    notice: Option<(String, bool)>,
    output_stl_success: bool,
}

impl Default for StlExportUi {
    fn default() -> Self {
        Self::new()
    }
}

impl StlExportUi {
    pub fn new() -> Self {
        Self {
            open: false,
            mode: SourceMode::Output,
            options: ExportOptions::default(),
            repair: None,
            analysis: None,
            pending_export: None,
            stored: StoredSettings::default(),
            config: None,
            settings_loaded: false,
            project_destination: None,
            last_files: Vec::new(),
            status: None,
            notice: None,
            output_stl_success: false,
        }
    }

    /// Defer filesystem access until the first export operation, not app startup.
    fn ensure_settings(&mut self) {
        if self.settings_loaded {
            return;
        }
        self.load_settings_from(config_path());
    }

    fn load_settings_from(&mut self, config: Option<PathBuf>) {
        if self.settings_loaded {
            return;
        }
        self.stored = config.as_deref().map(load_stored).unwrap_or_default();
        self.stored.last_base_file = None;
        self.config = config;
        self.settings_loaded = true;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open_dialog(&mut self) {
        self.ensure_settings();
        self.open = true;
        self.status = None;
    }

    /// Open the existing export dialog for the beginner exercise, without writing a file.
    pub fn open_tutorial_stl(&mut self) {
        self.mode = SourceMode::Output;
        self.options.format = OutputFormat::StlBinary;
        self.open_dialog();
    }

    /// A successful, non-empty STL export of explicit Output nodes. Taken once.
    pub fn take_output_stl_success(&mut self) -> bool {
        std::mem::take(&mut self.output_stl_success)
    }

    /// A message for the app's toast line. Taken once.
    pub fn take_notice(&mut self) -> Option<(String, bool)> {
        self.notice.take()
    }

    pub fn set_slicer(&mut self, path: PathBuf) {
        self.ensure_settings();
        self.stored.slicer_exe = Some(path);
        self.persist();
        self.say("スライサーを登録しました。", false);
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        self.status = Some((text.clone(), error));
        self.notice = Some((text, error));
    }

    fn persist(&mut self) {
        let Some(path) = self.config.clone() else {
            return;
        };
        if let Err(error) = save_stored(&path, &self.stored) {
            self.say(format!("設定を保存できませんでした: {error}"), true);
        }
    }

    fn trees<'a>(&self, sources: &'a StlSources) -> Result<&'a Vec<Tree>, String> {
        let result = match self.mode {
            SourceMode::Output => &sources.output,
            SourceMode::Selected => &sources.selected,
        };
        result.as_ref().map_err(Clone::clone)
    }

    fn source_key(&self, sources: &StlSources) -> Result<SourceKey, String> {
        self.trees(sources)?;
        let selection = if self.mode == SourceMode::Selected || sources.output_follows_selection {
            sources.selection.clone()
        } else {
            Vec::new()
        };
        Ok(SourceKey {
            revision: sources.revision,
            mode: self.mode,
            selection,
        })
    }

    fn export_key(&self, sources: &StlSources) -> Result<ExportKey, String> {
        let source = self.source_key(sources)?;
        Ok(ExportKey {
            repaired: self
                .repair
                .as_ref()
                .is_some_and(|repair| repair.source == source),
            source,
            options: self.options.clone(),
        })
    }

    fn repair_for(&self, sources: &StlSources) -> Option<&RepairState> {
        let source = self.source_key(sources).ok()?;
        self.repair.as_ref().filter(|r| r.source == source)
    }

    /// Meshes after the optional repair, split, scale and placement; plus the skipped count.
    fn prepared(&self, sources: &StlSources) -> Result<(Vec<Mesh>, usize), String> {
        let trees = self.trees(sources)?;
        let (meshes, skipped) = gather_meshes(trees)?;
        let base = match self.repair_for(sources) {
            Some(state) => state.meshes.clone(),
            None => meshes,
        };
        Ok((prepare_bodies(&base, &self.options)?, skipped))
    }

    fn analyze(&mut self, sources: &StlSources) -> Result<Analysis, String> {
        let key = self.export_key(sources)?;
        if let Some((cached, result)) = &self.analysis
            && *cached == key
        {
            return result.clone();
        }
        let max = self.options.max_size_mm;
        let result = self.prepared(sources).and_then(|(bodies, skipped)| {
            check_bodies(&bodies, max).map(|(checks, stats)| Analysis {
                checks,
                stats,
                skipped,
            })
        });
        self.analysis = Some((key, result.clone()));
        result
    }

    fn repair(&mut self, sources: &StlSources) {
        let outcome = self.source_key(sources).and_then(|source| {
            let (meshes, _) = gather_meshes(self.trees(sources)?)?;
            let (meshes, report) = repair_meshes(&meshes)?;
            Ok((source, meshes, report))
        });
        match outcome {
            Ok((source, meshes, report)) => {
                let changed = report.changed();
                self.repair = Some(RepairState {
                    source,
                    meshes,
                    report,
                });
                self.analysis = None;
                if changed {
                    self.say(
                        "自動修復しました。内容を確認してから書き出してください。",
                        false,
                    );
                } else {
                    self.say("直す箇所は見つかりませんでした。", false);
                }
            }
            Err(error) => self.say(error, true),
        }
    }

    fn pick_request(&mut self, sources: &StlSources) -> Option<UiRequest> {
        self.ensure_settings();
        self.cancel_picker();
        match self.export_key(sources) {
            Ok(key) => self.pending_export = Some(key),
            Err(error) => {
                self.say(error, true);
                return None;
            }
        }
        let task = match self.options.format {
            OutputFormat::StlBinary | OutputFormat::StlAscii => FileTask::ExportStl,
            OutputFormat::Obj => FileTask::ExportObj,
            OutputFormat::Ply => FileTask::ExportPly,
            OutputFormat::ThreeMf => FileTask::ExportThreeMf,
        };
        let directory = self
            .stored
            .last_dir
            .clone()
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| sources.start_dir.clone());
        Some(UiRequest::Pick {
            task,
            directory,
            file_name: default_file_name(
                &sources.base_name,
                self.options.format,
                SystemTime::now(),
            ),
        })
    }

    pub fn cancel_picker(&mut self) {
        self.pending_export = None;
    }

    pub fn project_changed(&mut self) {
        self.open = false;
        self.repair = None;
        self.analysis = None;
        self.cancel_picker();
        self.project_destination = None;
        self.last_files.clear();
        self.status = None;
        self.notice = None;
        self.output_stl_success = false;
    }

    pub fn finish_picker(&mut self, sources: &StlSources, base: &Path) {
        let pending = self.pending_export.take();
        if let (Some(pending), Ok(current)) = (pending, self.export_key(sources))
            && pending == current
        {
            self.export_to(sources, base);
        } else {
            self.say(
                "書き出す形状や設定が変わりました。内容を確認してからもう一度書き出してください。",
                true,
            );
        }
    }

    /// Writes to `base` (the chosen name; split bodies get numbered suffixes).
    fn export_to(&mut self, sources: &StlSources, base: &Path) {
        self.output_stl_success = false;
        match self.write(sources, base) {
            Ok(summary) => {
                self.output_stl_success = self.mode == SourceMode::Output
                    && !sources.output_follows_selection
                    && matches!(
                        self.options.format,
                        OutputFormat::StlBinary | OutputFormat::StlAscii
                    )
                    && summary.triangles > 0
                    && !summary.files.is_empty();
                let text = match summary.files.first() {
                    Some(first) if summary.files.len() == 1 => format!(
                        "{} 面を書き出しました: {}",
                        summary.triangles,
                        display_name(first)
                    ),
                    _ => format!(
                        "{} 面を {} 個のファイルに書き出しました",
                        summary.triangles,
                        summary.files.len()
                    ),
                };
                self.last_files = summary.files;
                self.say(text, false);
            }
            Err(error) => {
                let message = error.to_string();
                if !error.completed.files.is_empty() {
                    self.last_files = error.completed.files;
                    self.remember_destination(base);
                }
                self.say(message, true);
            }
        }
    }

    fn remember_destination(&mut self, base: &Path) {
        self.ensure_settings();
        self.stored.last_dir = base.parent().map(Path::to_path_buf);
        self.project_destination = Some(base.to_path_buf());
        self.persist();
    }

    fn write(&mut self, sources: &StlSources, base: &Path) -> Result<WriteSummary, WriteFailure> {
        self.options.validate()?;
        let (bodies, _) = self.prepared(sources)?;
        let summary = write_bodies_colored(
            self.options.format,
            base,
            &bodies,
            self.options.split_bodies,
            self.options.color_bodies,
        )?;
        self.remember_destination(base);
        Ok(summary)
    }

    /// Re-exports to the remembered file (hot reload for the slicer). Opens the picker if none.
    pub fn quick(&mut self, sources: &StlSources) -> Option<UiRequest> {
        let reusable = self
            .project_destination
            .clone()
            .filter(|p| has_extension(p, self.options.format.extension()));
        match reusable {
            Some(base) => {
                self.export_to(sources, &base);
                None
            }
            None => self.pick_request(sources),
        }
    }

    fn open_slicer(&mut self, sources: &StlSources) -> Option<UiRequest> {
        self.ensure_settings();
        let Some(file) = self.last_files.first().cloned() else {
            self.say("先に書き出してから開いてください。", true);
            return None;
        };
        let exe = self
            .stored
            .slicer_exe
            .clone()
            .filter(|p| p.is_file())
            .or_else(detect_slicer);
        let Some(exe) = exe else {
            self.say("スライサーが見つかりません。exe を選んでください。", true);
            return Some(UiRequest::PickSlicer {
                directory: sources.start_dir.clone(),
            });
        };
        match launch_slicer(&exe, &file) {
            Ok(()) => {
                self.stored.slicer_exe = Some(exe);
                self.persist();
                self.say("スライサーで開きました。", false);
            }
            Err(error) => self.say(error, true),
        }
        None
    }
}

/// Ctrl+Shift+E: re-export to the last file. Checked by the app before its other shortcuts.
pub fn quick_export_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| {
        i.consume_key(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::E,
        )
    })
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// Rough size only; the label says 約.
fn estimated_bytes(format: OutputFormat, triangles: usize) -> u64 {
    let t = triangles as u64;
    match format {
        OutputFormat::StlBinary => 84 + 50 * t,
        OutputFormat::StlAscii => 260 * t,
        OutputFormat::ThreeMf | OutputFormat::Obj => 100 * t,
        OutputFormat::Ply => 40 * t,
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{} KB", bytes.div_ceil(1000))
    }
}

impl StlExportUi {
    pub fn show(&mut self, ctx: &egui::Context, sources: &StlSources) -> Option<UiRequest> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut request: Option<UiRequest> = None;
        egui::Window::new("メッシュを書き出す")
            .id(egui::Id::new("mesh_export"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .max_width((ctx.content_rect().width() - 64.0).clamp(280.0, 560.0))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                request = self.body(ui, sources);
            });
        if !open {
            self.open = false;
        }
        request
    }

    fn body(&mut self, ui: &mut egui::Ui, sources: &StlSources) -> Option<UiRequest> {
        let mut action: Option<Action> = None;
        let mut request: Option<UiRequest> = None;

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("対象").strong());
            ui.radio_value(&mut self.mode, SourceMode::Output, "完成形（出力ノード）");
            ui.radio_value(&mut self.mode, SourceMode::Selected, "選択ノード");
        });

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("形式").strong());
            for format in OutputFormat::ALL {
                ui.radio_value(&mut self.options.format, format, format.label());
            }
        });
        ui.separator();

        // Reserve room for the actions even if both detail sections are expanded.
        let detail_height = (ui.ctx().content_rect().height() - 275.0).clamp(90.0, 420.0);
        let (ready, has_error, repair) = egui::ScrollArea::vertical()
            .id_salt("stl_export_details")
            .max_height(detail_height)
            .show(ui, |ui| {
                egui::CollapsingHeader::new("倍率・配置・分割")
                    .show(ui, |ui| self.placement_options(ui));
                let analysis = self.analyze(sources);
                self.show_analysis(ui, sources, analysis)
            })
            .inner;
        if repair {
            action = Some(Action::Repair);
        }
        ui.separator();

        let export_label = if has_error {
            "それでも書き出す…"
        } else {
            "書き出す…"
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    ready,
                    egui::Button::new(RichText::new(export_label).strong().color(
                        if theme::is_dark() {
                            Color32::from_rgb(18, 36, 31)
                        } else {
                            Color32::WHITE
                        },
                    ))
                    .fill(theme::teal()),
                )
                .clicked()
            {
                action = Some(Action::Export);
            }
            if ui
                .add_enabled(ready, egui::Button::new("すぐ書き出し"))
                .on_hover_text("Ctrl+Shift+E · この作品で直前に書き出したファイルを上書きします。保存先がなければ選択画面を開きます。")
                .clicked()
            {
                action = Some(Action::Quick);
            }
            if !self.last_files.is_empty() && ui.button("スライサーで開く").clicked() {
                action = Some(Action::OpenSlicer);
            }
            if ui.small_button("スライサー設定…")
                .on_hover_text(self.stored.slicer_exe.as_ref().map_or_else(
                    || "未設定（開くときに自動で探します）".into(),
                    |path| path.display().to_string(),
                ))
                .clicked()
            {
                action = Some(Action::PickSlicer);
            }
        });
        if let Some((text, error)) = &self.status {
            let color = if *error {
                theme::error()
            } else {
                theme::teal()
            };
            ui.add(egui::Label::new(RichText::new(text.as_str()).color(color)).truncate())
                .on_hover_text(text);
        }

        match action {
            Some(Action::Repair) => self.repair(sources),
            Some(Action::Export) => request = self.pick_request(sources),
            Some(Action::Quick) => request = self.quick(sources),
            Some(Action::OpenSlicer) => request = self.open_slicer(sources),
            Some(Action::PickSlicer) => {
                request = Some(UiRequest::PickSlicer {
                    directory: sources.start_dir.clone(),
                })
            }
            None => {}
        }
        request
    }

    fn placement_options(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.options.split_bodies,
            "離れた部品ごとに別ファイルにする（部品が複数あるとき）",
        );
        ui.checkbox(
            &mut self.options.refuse_contacts,
            "接触・重なりがあれば書き出さない（既定は警告のみ。近似判定）",
        );
        if matches!(
            self.options.format,
            OutputFormat::ThreeMf | OutputFormat::Ply
        ) {
            ui.checkbox(
                &mut self.options.color_bodies,
                "部品ごとに色を付ける（3MF・PLY。スライサーでの色の扱いは実機で未確認）",
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("置き方");
            ui.radio_value(
                &mut self.options.place_on_bed,
                true,
                "ベッドに置く（一番低い所を Z=0）",
            );
            ui.radio_value(&mut self.options.place_on_bed, false, "作った位置のまま");
        });
        ui.add_enabled(
            self.options.place_on_bed,
            egui::Checkbox::new(&mut self.options.center_xy, "XY の中心を原点に合わせる"),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("単位");
            ui.label(RichText::new("mm で書き出します").strong());
            ui.label("倍率");
            ui.add(
                egui::DragValue::new(&mut self.options.scale)
                    .speed(0.01)
                    .range(1.0e-6..=1.0e6),
            );
            for factor in [0.1, 10.0, 25.4] {
                if ui.small_button(format!("×{factor}")).clicked() {
                    self.options.scale = (self.options.scale * factor).clamp(1.0e-6, 1.0e6);
                }
            }
        });
        ui.label(theme::small(
            "STL には単位が書かれないため、スライサーは mm と見なします。cm のデータなら ×10、inch なら ×25.4 を押してください。",
        ));
        ui.horizontal_wrapped(|ui| {
            ui.label("印刷できる最大の大きさ");
            ui.add(
                egui::DragValue::new(&mut self.options.max_size_mm)
                    .speed(1.0)
                    .range(10.0..=1000.0)
                    .suffix(" mm"),
            );
            ui.label(theme::small("（Bambu A1 は 256 mm）"));
        });
    }

    fn show_analysis(
        &self,
        ui: &mut egui::Ui,
        sources: &StlSources,
        analysis: Result<Analysis, String>,
    ) -> (bool, bool, bool) {
        let ready = analysis.is_ok();
        let mut has_error = false;
        let mut repair = false;
        match &analysis {
            Ok(analysis) => {
                let [sx, sy, sz] = analysis.stats.size_mm;
                egui::Grid::new("stl_export_stats")
                    .num_columns(2)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("大きさ（X × Y × Z）");
                        ui.label(format!("{sx:.1} × {sy:.1} × {sz:.1} mm"));
                        ui.end_row();
                        ui.label("部品数 / 三角形");
                        ui.label(format!(
                            "{} 個 / {} 枚",
                            analysis.stats.bodies, analysis.stats.triangles
                        ));
                        ui.end_row();
                        ui.label("ファイルの大きさ（約）");
                        ui.label(format_bytes(estimated_bytes(
                            self.options.format,
                            analysis.stats.triangles,
                        )));
                        ui.end_row();
                    });
                has_error = analysis.checks.iter().any(|c| c.level == Level::Error);
                let (verdict, color) = if has_error {
                    (
                        "印刷には向かない箇所があります。「自動修復」を試してから書き出してください。",
                        theme::error(),
                    )
                } else if analysis.checks.iter().any(|c| c.level == Level::Warn) {
                    ("注意があります。内容を確認してください。", warning_color())
                } else {
                    (
                        "この検査では問題は見つかりませんでした。自己交差・最小肉厚は未検査です。",
                        theme::teal(),
                    )
                };
                ui.colored_label(color, verdict);
                for check in analysis.checks.iter().filter(|c| c.level != Level::Ok) {
                    check_row(ui, check);
                }
                if analysis.skipped > 0 {
                    ui.label(theme::small(format!(
                        "数値・点・曲線の {} 要素は書き出しに含みません。",
                        analysis.skipped
                    )));
                }
            }
            Err(error) => {
                ui.colored_label(theme::error(), error);
                ui.label(theme::small(
                    "立体を作り、「出力」ノードにつないでください。",
                ));
            }
        }

        let repair_button = |ui: &mut egui::Ui| {
            ui.button("自動修復")
                .on_hover_text("ほぼ同じ頂点の統合、つぶれた面と重なった面の削除、向きそろえ、小さな穴のふさぎ。作品は変えません。")
                .clicked()
        };
        if has_error {
            repair = repair_button(ui);
        }
        egui::CollapsingHeader::new("検査の詳細").show(ui, |ui| {
            if let Ok(analysis) = &analysis {
                for check in analysis.checks.iter().filter(|c| c.level == Level::Ok) {
                    check_row(ui, check);
                }
            }
            if !has_error {
                repair = repair_button(ui);
            }
            if let Some(state) = self.repair_for(sources) {
                for line in state.report.lines() {
                    ui.label(theme::small(line));
                }
            }
        });
        (ready, has_error, repair)
    }
}

fn check_row(ui: &mut egui::Ui, check: &Check) {
    let color = match check.level {
        Level::Ok => theme::teal(),
        Level::Warn => warning_color(),
        Level::Error => theme::error(),
    };
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(color, "●");
        ui.label(RichText::new(check.title).strong());
        ui.add(egui::Label::new(theme::small(check.detail.as_str())).wrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::Value;
    use std::sync::Arc;

    fn sources(id: NodeId, size: f64) -> StlSources {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [size, 0., 0.], [0., size, 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let trees = vec![Tree::single(Value::Mesh(Arc::new(mesh)))];
        StlSources {
            output: Ok(trees.clone()),
            selected: Ok(trees),
            selection: vec![id],
            output_follows_selection: true,
            revision: 3,
            base_name: "test".into(),
            start_dir: std::env::temp_dir(),
        }
    }

    #[test]
    fn export_settings_are_lazy_and_loaded_only_once() {
        let mut dialog = StlExportUi::new();
        assert!(!dialog.settings_loaded);
        assert!(dialog.config.is_none());
        dialog.project_changed();
        dialog.cancel_picker();
        assert!(!dialog.is_open());
        assert!(dialog.take_notice().is_none());
        assert!(!dialog.settings_loaded);

        let serial = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("nodes-export-lazy-{}-{serial}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let config = dir.join("settings.json");
        let saved = StoredSettings {
            last_dir: Some(dir.clone()),
            last_base_file: Some(dir.join("old.stl")),
            ..Default::default()
        };
        save_stored(&config, &saved).unwrap();
        dialog.load_settings_from(Some(config.clone()));
        assert!(dialog.settings_loaded);
        assert_eq!(dialog.stored.last_dir.as_deref(), Some(dir.as_path()));
        assert!(dialog.stored.last_base_file.is_none());

        save_stored(&config, &StoredSettings::default()).unwrap();
        dialog.open_dialog();
        dialog.project_changed();
        assert_eq!(dialog.stored.last_dir.as_deref(), Some(dir.as_path()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn selection_change_recomputes_dimensions_and_drops_old_repair() {
        let first = sources(1, 10.0);
        let second = sources(2, 20.0);
        let mut dialog = StlExportUi::new();
        for mode in [SourceMode::Selected, SourceMode::Output] {
            dialog.mode = mode;
            dialog.repair(&first);
            assert!(dialog.repair_for(&first).is_some());
            assert_eq!(dialog.analyze(&first).unwrap().stats.size_mm[0], 10.0);
            assert!(dialog.repair_for(&second).is_none());
            assert_eq!(dialog.analyze(&second).unwrap().stats.size_mm[0], 20.0);
        }
        let mut updating = second;
        updating.output = Err("updating".into());
        assert_eq!(dialog.analyze(&updating).unwrap_err(), "updating");
    }

    #[test]
    fn picker_writes_only_current_export_and_quick_path_is_project_scoped() {
        let mut first = sources(1, 10.0);
        first.output_follows_selection = false;
        let mut dialog = StlExportUi::new();
        dialog.load_settings_from(None);
        dialog.config = None;
        dialog.stored = StoredSettings::default();
        dialog.options = ExportOptions::default();
        dialog.open_tutorial_stl();
        assert_eq!(dialog.mode, SourceMode::Output);
        assert_eq!(dialog.options.format, OutputFormat::StlBinary);
        let serial = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = first
            .start_dir
            .join(format!("nodes-export-ui-{}-{serial}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("result.stl");

        assert!(dialog.pick_request(&first).is_some());
        dialog.options.scale = 2.0;
        dialog.finish_picker(&first, &path);
        assert!(!path.exists());
        assert!(!dialog.take_output_stl_success());

        assert!(dialog.pick_request(&first).is_some());
        first.revision += 1;
        dialog.finish_picker(&first, &path);
        assert!(!path.exists());
        assert!(!dialog.take_output_stl_success());

        assert!(dialog.pick_request(&first).is_some());
        first.selection = vec![2];
        dialog.finish_picker(&first, &path);
        assert!(dialog.take_output_stl_success());
        assert!(!dialog.take_output_stl_success());
        let bytes = std::fs::read(&path).unwrap();
        let mesh = nodes::import::parse_stl(&bytes, &|| false).unwrap();
        let (_, stats) = check_bodies(&[mesh], 256.0).unwrap();
        assert_eq!(stats.size_mm, [20.0, 20.0, 0.0]);
        std::fs::remove_file(&path).unwrap();

        assert_eq!(dialog.project_destination.as_deref(), Some(path.as_path()));
        dialog.mode = SourceMode::Selected;
        dialog.export_to(&first, &path);
        assert!(path.exists());
        assert!(!dialog.take_output_stl_success());
        std::fs::remove_file(&path).unwrap();

        dialog.mode = SourceMode::Output;
        dialog.options.format = OutputFormat::Obj;
        let obj_path = directory.join("result.obj");
        dialog.export_to(&first, &obj_path);
        assert!(obj_path.exists());
        assert!(!dialog.take_output_stl_success());
        std::fs::remove_file(&obj_path).unwrap();

        dialog.project_changed();
        assert!(dialog.quick(&first).is_some());
        assert!(!path.exists());
        std::fs::remove_dir(directory).unwrap();
    }
}
