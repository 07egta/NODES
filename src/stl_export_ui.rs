//! The Japanese STL / 3MF / OBJ export dialog. Logic lives in `nodes::stl_export`.

use crate::file_picker::{ExportOverwriteSnapshot, FileTask, export_destination_snapshot};
use crate::theme;
use eframe::egui::{self, Align2, Color32, RichText};
use nodes::model::{Mesh, NodeId, Tree};
use nodes::stl_export::{
    BodyStats, Check, ExportOptions, Level, OutputFormat, RepairReport, StoredSettings,
    WriteFailure, WriteSummary, check_bodies, config_path, default_file_name, detect_slicer,
    gather_meshes, launch_slicer, load_stored, numbered_path, prepare_bodies, repair_meshes,
    save_stored, write_bodies_colored,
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

struct SplitOverwrite {
    key: ExportKey,
    base: PathBuf,
    existing: Vec<PathBuf>,
    stamps: Vec<ExportOverwriteSnapshot>,
    destinations_changed: bool,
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
    split_overwrite: Option<SplitOverwrite>,
    stored: StoredSettings,
    config: Option<PathBuf>,
    settings_loaded: bool,
    project_destination: Option<PathBuf>,
    last_files: Vec<PathBuf>,
    slicer_file_index: usize,
    last_export_stamps: std::collections::HashMap<PathBuf, ExportOverwriteSnapshot>,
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
            split_overwrite: None,
            stored: StoredSettings::default(),
            config: None,
            settings_loaded: false,
            project_destination: None,
            last_files: Vec::new(),
            slicer_file_index: 0,
            last_export_stamps: std::collections::HashMap::new(),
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
            OutputFormat::Gltf => FileTask::ExportGltf,
            OutputFormat::Glb => FileTask::ExportGlb,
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
        self.split_overwrite = None;
    }

    pub fn project_changed(&mut self) {
        self.open = false;
        self.repair = None;
        self.analysis = None;
        self.cancel_picker();
        self.project_destination = None;
        self.last_files.clear();
        self.slicer_file_index = 0;
        self.last_export_stamps.clear();
        self.status = None;
        self.notice = None;
        self.output_stl_success = false;
    }

    pub fn finish_picker(&mut self, sources: &StlSources, base: &Path) {
        let pending = self.pending_export.take();
        if let (Some(pending), Ok(current)) = (pending, self.export_key(sources))
            && pending == current
        {
            self.review_split_destination(sources, base, pending, false);
        } else {
            self.changed_export_notice();
        }
    }

    fn changed_export_notice(&mut self) {
        self.say(
            "書き出す形状や設定が変わりました。内容を確認してからもう一度書き出してください。",
            true,
        );
    }

    fn existing_split_destinations(
        &self,
        sources: &StlSources,
        base: &Path,
        include_single_base: bool,
    ) -> Result<Vec<(PathBuf, ExportOverwriteSnapshot)>, String> {
        let mut existing = Vec::new();
        if !self.options.split_bodies {
            // Ordinary picker approval covers this exact base. Quick export
            // bypasses the picker and must check even a single-file destination.
            if include_single_base && let Some(stamp) = export_destination_snapshot(base)? {
                existing.push((base.to_path_buf(), stamp));
            }
            return Ok(existing);
        }
        let (bodies, _) = self.prepared(sources)?;
        if bodies.len() <= 1 && !include_single_base {
            // The ordinary picker already owns overwrite confirmation for this
            // exact unnumbered base. Quick export bypasses that picker.
            return Ok(existing);
        }
        for index in 1..=bodies.len() {
            let target = numbered_path(base, index, bodies.len());
            if let Some(stamp) = export_destination_snapshot(&target)? {
                existing.push((target, stamp));
            }
        }
        Ok(existing)
    }

    fn review_split_destination(
        &mut self,
        sources: &StlSources,
        base: &Path,
        key: ExportKey,
        quick: bool,
    ) {
        let existing = match self.existing_split_destinations(sources, base, quick) {
            Ok(existing) => existing,
            Err(error) => {
                self.say(error, true);
                return;
            }
        };
        let (existing, stamps): (Vec<_>, Vec<_>) = existing.into_iter().unzip();
        let previously_written = if quick && !existing.is_empty() {
            existing
                .iter()
                .zip(&stamps)
                .all(|(path, current)| self.last_export_stamps.get(path) == Some(current))
        } else {
            false
        };
        if existing.is_empty() || previously_written {
            self.export_to(sources, base);
        } else {
            self.open = true;
            self.split_overwrite = Some(SplitOverwrite {
                key,
                base: base.to_owned(),
                existing,
                stamps,
                destinations_changed: false,
            });
        }
    }

    fn approve_split_overwrite(&mut self, sources: &StlSources) {
        let Some(review) = self.split_overwrite.take() else {
            return;
        };
        if self.export_key(sources).as_ref() != Ok(&review.key) {
            self.changed_export_notice();
            return;
        }
        match self.existing_split_destinations(sources, &review.base, true) {
            Ok(snapshots) => {
                let (existing, stamps): (Vec<_>, Vec<_>) = snapshots.into_iter().unzip();
                if (existing == review.existing && stamps == review.stamps) || existing.is_empty() {
                    self.export_to(sources, &review.base);
                } else {
                    self.split_overwrite = Some(SplitOverwrite {
                        existing,
                        stamps,
                        destinations_changed: true,
                        ..review
                    });
                    self.say("書き出し先が変わりました。もう一度確認してください。", true);
                }
            }
            Err(error) => self.say(error, true),
        }
    }

    fn observe_exported_files(&mut self, files: Vec<PathBuf>) {
        // Metadata is read after writing; an unavailable observation never
        // turns a path into a known overwrite target for quick re-export.
        self.last_export_stamps = files
            .iter()
            .filter_map(|path| {
                export_destination_snapshot(path)
                    .ok()
                    .flatten()
                    .map(|stamp| (path.clone(), stamp))
            })
            .collect();
        if self.last_files != files || self.slicer_file_index >= files.len() {
            self.slicer_file_index = 0;
        }
        self.last_files = files;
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
                self.observe_exported_files(summary.files);
                self.say(text, false);
            }
            Err(error) => {
                let message = error.to_string();
                if !error.completed.files.is_empty() {
                    self.observe_exported_files(error.completed.files);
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
        if self.split_overwrite.is_some() {
            return None;
        }
        let reusable = self
            .project_destination
            .clone()
            .filter(|p| has_extension(p, self.options.format.extension()));
        match reusable {
            Some(base) => {
                match self.export_key(sources) {
                    Ok(key) => self.review_split_destination(sources, &base, key, true),
                    Err(error) => self.say(error, true),
                }
                None
            }
            None => self.pick_request(sources),
        }
    }

    fn slicer_target(&self) -> Option<&Path> {
        self.last_files
            .get(self.slicer_file_index)
            .or_else(|| self.last_files.first())
            .map(PathBuf::as_path)
    }

    fn open_slicer(&mut self, sources: &StlSources) -> Option<UiRequest> {
        self.open_slicer_with(sources, launch_slicer)
    }

    fn open_slicer_with(
        &mut self,
        sources: &StlSources,
        launch: impl FnOnce(&Path, &Path) -> Result<(), String>,
    ) -> Option<UiRequest> {
        self.ensure_settings();
        let Some(file) = self.slicer_target().map(Path::to_path_buf) else {
            self.say("先に書き出してから開いてください。", true);
            return None;
        };
        if !file.is_file() {
            self.say(
                format!(
                    "{} を開けません。ファイルが移動・削除されていないか確認してください。",
                    display_name(&file)
                ),
                true,
            );
            return None;
        }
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
        match launch(&exe, &file) {
            Ok(()) => {
                self.stored.slicer_exe = Some(exe);
                self.persist();
                if self.last_files.len() > 1 {
                    self.say(
                        format!(
                            "{} を指定してスライサーを起動しました（ほか{}件は未指定）。",
                            display_name(&file),
                            self.last_files.len() - 1
                        ),
                        false,
                    );
                } else {
                    self.say("スライサーを起動しました。", false);
                }
            }
            Err(error) => self.say(error, true),
        }
        None
    }
}

/// Ctrl+Shift+E: re-export to the last file. Checked by the app before its other shortcuts.
pub fn quick_export_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|input| {
        let shortcut = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        let mut fresh = false;
        input.events.retain(|event| {
            if let egui::Event::Key {
                key: egui::Key::E,
                modifiers,
                pressed: true,
                repeat,
                ..
            } = event
                && modifiers.matches_logically(shortcut)
            {
                fresh |= !repeat;
                return false;
            }
            true
        });
        fresh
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
        OutputFormat::Gltf => 2048 + 64 * t,
        OutputFormat::Glb => 2048 + 48 * t,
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
            self.split_overwrite = None;
        }
        request
    }

    fn body(&mut self, ui: &mut egui::Ui, sources: &StlSources) -> Option<UiRequest> {
        if let Some(review) = &self.split_overwrite {
            ui.heading("書き出し先を上書きしますか？");
            if review.destinations_changed {
                ui.colored_label(
                    warning_color(),
                    "書き出し先が変わりました。もう一度確認してください。",
                );
            }
            ui.label(format!(
                "既存の {} 個のファイルが置き換わります。",
                review.existing.len()
            ));
            ui.add(
                egui::Label::new(
                    review
                        .base
                        .parent()
                        .unwrap_or(Path::new(""))
                        .display()
                        .to_string(),
                )
                .truncate(),
            );
            for path in review.existing.iter().take(8) {
                ui.label(display_name(path));
            }
            if review.existing.len() > 8 {
                ui.label(format!("ほか {} 個", review.existing.len() - 8));
            }
            ui.separator();
            let (approve, cancel) = ui
                .horizontal(|ui| {
                    (
                        ui.button("上書きして書き出す").clicked(),
                        ui.button("キャンセル").clicked(),
                    )
                })
                .inner;
            if approve {
                self.approve_split_overwrite(sources);
            } else if cancel {
                self.split_overwrite = None;
                self.say("書き出しをキャンセルしました。", false);
            }
            return None;
        }
        let mut action: Option<Action> = None;
        let mut request: Option<UiRequest> = None;

        source_mode_row(ui, &mut self.mode);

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
            if !self.last_files.is_empty() {
                let label = if self.last_files.len()>1 {"選んだファイルをスライサーで開く"}else{"スライサーで開く"};
                if ui.button(label).clicked() {
                    action = Some(Action::OpenSlicer);
                }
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
        if self.last_files.len() > 1 {
            let files = &self.last_files;
            let picked = &mut self.slicer_file_index;
            *picked = (*picked).min(files.len() - 1);
            ui.horizontal_wrapped(|ui| {
                ui.label("スライサーに渡すファイル");
                egui::ComboBox::from_id_salt("stl-export-slicer-file")
                    .selected_text(display_name(&files[*picked]))
                    .width(ui.available_width().clamp(100., 220.))
                    .show_ui(ui, |ui| {
                        for (index, path) in files.iter().enumerate() {
                            ui.selectable_value(picked, index, display_name(path));
                        }
                    });
            });
            let label = format!(
                "開くファイル：{}",
                display_name(self.slicer_target().expect("multiple eligible outputs"))
            );
            ui.add(egui::Label::new(theme::small(label.as_str())).truncate())
                .on_hover_text(label);
            ui.label(theme::small(format!(
                "残り{}件は自動で開きません。",
                files.len() - 1
            )));
        }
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
        if matches!(self.options.format, OutputFormat::Gltf | OutputFormat::Glb) {
            ui.label("glTF / GLB は形状のみを書き出します。元の位置を保つには床配置と中心移動を無効にしてください。");
        }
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
            let unit_label =
                if matches!(self.options.format, OutputFormat::Gltf | OutputFormat::Glb) {
                    "作業単位: mm / ファイル内: m（Y-up）"
                } else {
                    "mm で書き出します"
                };
            ui.label(RichText::new(unit_label).strong());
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
        ui.horizontal_wrapped(|ui| {
            ui.label("軸ごとの倍率");
            for (label, value) in ["X", "Y", "Z"]
                .iter()
                .zip(self.options.axis_scale.iter_mut())
            {
                ui.label(*label);
                ui.add(
                    egui::DragValue::new(value)
                        .speed(0.001)
                        .range(1.0e-6..=1.0e6),
                );
            }
        });
        if matches!(
            self.options.format,
            OutputFormat::StlAscii | OutputFormat::StlBinary
        ) {
            ui.label(theme::small(
                "STL には単位が書かれないため、スライサーは mm と見なします。cm のデータなら ×10、inch なら ×25.4 を押してください。",
            ));
        }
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
                let (level, verdict) = if has_error {
                    (
                        Level::Error,
                        "印刷には向かない箇所があります。「自動修復」を試してから書き出してください。",
                    )
                } else if analysis.checks.iter().any(|c| c.level == Level::Warn) {
                    (Level::Warn, "注意があります。内容を確認してください。")
                } else {
                    (
                        Level::Ok,
                        "この検査では問題は見つかりませんでした。自己交差・最小肉厚は未検査です。",
                    )
                };
                let (label, color) = check_presentation(level);
                ui.colored_label(color, format!("{label}：{verdict}"));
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
                ui.colored_label(theme::error(), format!("検査未完了：{error}"));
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

fn source_mode_row(ui: &mut egui::Ui, mode: &mut SourceMode) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("対象").strong());
        ui.radio_value(mode, SourceMode::Output, "完成形（出力ノード）");
        ui.radio_value(mode, SourceMode::Selected, "選択ノード");
        // Read the mode after the controls so the text updates on the same frame.
        ui.label(theme::small(match *mode {
            SourceMode::Output => "選択中：完成形",
            SourceMode::Selected => "選択中：選択ノード",
        }));
    });
}

/// The same explicit severity is shown in the summary and each detail row.
/// Keep the existing palette; text, not hue, distinguishes the three states.
fn check_presentation(level: Level) -> (&'static str, Color32) {
    match level {
        Level::Ok => ("正常", theme::teal()),
        Level::Warn => ("警告", warning_color()),
        Level::Error => ("エラー", theme::error()),
    }
}

fn check_row(ui: &mut egui::Ui, check: &Check) {
    let (label, color) = check_presentation(check.level);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).strong().color(color));
        ui.label(RichText::new(check.title).strong());
        ui.add(egui::Label::new(theme::small(check.detail.as_str())).wrap());
    });
}

#[cfg(test)]
mod status_display_tests;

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
    fn export_placement_draws_units_for_selected_file_format() {
        fn collect(shape: &egui::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }

        for format in [OutputFormat::Gltf, OutputFormat::Glb].into_iter().chain(
            OutputFormat::ALL
                .into_iter()
                .filter(|format| !matches!(format, OutputFormat::Gltf | OutputFormat::Glb)),
        ) {
            let ctx = egui::Context::default();
            let mut dialog = StlExportUi::new();
            dialog.options.format = format;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(950.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        dialog.placement_options(ui);
                    });
                },
            );
            let mut labels = Vec::new();
            for clipped in output.shapes {
                collect(&clipped.shape, &mut labels);
            }
            let gltf = matches!(format, OutputFormat::Gltf | OutputFormat::Glb);
            let expected = if gltf {
                "作業単位: mm / ファイル内: m（Y-up）"
            } else {
                "mm で書き出します"
            };
            assert!(
                labels.iter().any(|label| label == expected),
                "placement must display correct file units for {format:?}; expected {expected}"
            );
            assert_eq!(
                labels.iter().any(|label| label.starts_with("STL には単位")),
                matches!(format, OutputFormat::StlAscii | OutputFormat::StlBinary),
                "STL-only note should only appear for STL: {format:?}"
            );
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
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = format!(
            "{serial}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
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

#[cfg(test)]
mod split_overwrite_tests {
    use super::*;
    use nodes::model::Value;
    use std::sync::Arc;

    struct Temp(PathBuf);
    impl Temp {
        fn new(case: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("nodes-stl-review-{case}-{}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn split_sources(dir: &Path) -> StlSources {
        let trees = [0., 3.]
            .into_iter()
            .map(|x| {
                let mesh = Mesh {
                    vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
                    triangles: vec![[0, 1, 2]],
                };
                Tree::single(Value::Mesh(Arc::new(mesh)))
            })
            .collect();
        StlSources {
            output: Ok(trees),
            selected: Ok(Vec::new()),
            selection: vec![],
            output_follows_selection: false,
            revision: 1,
            base_name: "part".to_owned(),
            start_dir: dir.to_path_buf(),
        }
    }

    fn split_ui() -> StlExportUi {
        let mut ui = StlExportUi::new();
        ui.load_settings_from(None);
        ui.open_dialog();
        ui.options.split_bodies = true;
        ui
    }

    fn assert_binary_stl_triangles(path: &Path, triangles: usize) {
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(b"NODES binary STL"));
        assert_eq!(bytes.len(), 84 + 50 * triangles);
        assert_eq!(
            u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize,
            triangles
        );
    }

    #[test]
    fn normal_split_picker_waits_to_replace_the_actual_numbered_files() {
        let dir = Temp::new("confirm");
        let base = dir.0.join("part.stl");
        let first = dir.0.join("part_01.stl");
        let second = dir.0.join("part_02.stl");
        std::fs::write(&first, b"old first").unwrap();
        std::fs::write(&second, b"old second").unwrap();
        let src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert_eq!(
            ui.split_overwrite.as_ref().unwrap().existing,
            [first.clone(), second.clone()]
        );
        assert_eq!(std::fs::read(&first).unwrap(), b"old first");
        assert_eq!(std::fs::read(&second).unwrap(), b"old second");
        assert!(!ui.take_output_stl_success());
        assert!(ui.quick(&src).is_none());
        assert_eq!(std::fs::read(&first).unwrap(), b"old first");

        ui.approve_split_overwrite(&src);
        assert!(ui.split_overwrite.is_none());
        for path in [&first, &second] {
            assert!(
                std::fs::read(path)
                    .unwrap()
                    .starts_with(b"NODES binary STL")
            );
        }
        assert!(ui.take_output_stl_success());
        assert!(!base.exists());
    }

    #[test]
    fn replaced_numbered_destination_requires_a_new_approval() {
        let dir = Temp::new("same-path-new-numbered");
        let base = dir.0.join("part.stl");
        let first = dir.0.join("part_01.stl");
        let second = dir.0.join("part_02.stl");
        std::fs::write(&first, b"first old file").unwrap();
        std::fs::write(&second, b"second original").unwrap();
        let src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.split_overwrite.is_some());
        std::fs::remove_file(&second).unwrap();
        std::fs::write(&second, b"new same-path target with different bytes").unwrap();

        ui.approve_split_overwrite(&src);
        assert!(
            ui.split_overwrite.is_some(),
            "same-path numbered replacement must require a fresh confirmation"
        );
        assert!(ui.split_overwrite.as_ref().unwrap().destinations_changed);
        assert_eq!(std::fs::read(&first).unwrap(), b"first old file");
        assert_eq!(
            std::fs::read(&second).unwrap(),
            b"new same-path target with different bytes"
        );
        assert!(!ui.take_output_stl_success());

        ui.approve_split_overwrite(&src);
        assert!(ui.split_overwrite.is_none());
        assert_binary_stl_triangles(&first, 1);
        assert_binary_stl_triangles(&second, 1);
        assert!(ui.take_output_stl_success());
        assert!(!base.exists());
    }

    #[test]
    fn new_collision_and_changed_export_key_cannot_pass_old_approval() {
        let dir = Temp::new("stale");
        let base = dir.0.join("part.stl");
        let first = dir.0.join("part_01.stl");
        let second = dir.0.join("part_02.stl");
        std::fs::write(&first, b"old first").unwrap();
        let mut src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert_eq!(
            ui.split_overwrite.as_ref().unwrap().existing.as_slice(),
            std::slice::from_ref(&first)
        );

        std::fs::write(&second, b"late second").unwrap();
        ui.approve_split_overwrite(&src);
        assert_eq!(
            ui.split_overwrite.as_ref().unwrap().existing,
            [first.clone(), second.clone()]
        );
        assert_eq!(std::fs::read(&first).unwrap(), b"old first");
        assert_eq!(std::fs::read(&second).unwrap(), b"late second");

        src.revision += 1;
        ui.approve_split_overwrite(&src);
        assert!(ui.split_overwrite.is_none());
        assert_eq!(std::fs::read(&first).unwrap(), b"old first");
        assert_eq!(std::fs::read(&second).unwrap(), b"late second");
        assert!(!ui.take_output_stl_success());

        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.split_overwrite.is_some());
        ui.cancel_picker();
        ui.approve_split_overwrite(&src);
        assert!(ui.split_overwrite.is_none());
        assert_eq!(std::fs::read(&second).unwrap(), b"late second");
    }

    #[test]
    fn new_split_targets_and_deliberate_quick_reexport_preserve_behavior() {
        let dir = Temp::new("new");
        let base = dir.0.join("part.stl");
        let first = dir.0.join("part_01.stl");
        let second = dir.0.join("part_02.stl");
        let src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.split_overwrite.is_none());
        assert!(ui.take_output_stl_success());
        for path in [&first, &second] {
            assert!(
                std::fs::read(path)
                    .unwrap()
                    .starts_with(b"NODES binary STL")
            );
        }
        assert!(ui.quick(&src).is_none());
        assert!(ui.split_overwrite.is_none());
        assert!(ui.take_output_stl_success());
    }

    #[test]
    fn quick_repeat_does_not_overwrite_a_replaced_known_destination() {
        for split in [false, true] {
            let dir = Temp::new(if split {
                "quick-known-replacement-split"
            } else {
                "quick-known-replacement-single"
            });
            let base = dir.0.join("part.stl");
            let src = split_sources(&dir.0);
            let mut ui = split_ui();
            ui.options.split_bodies = split;
            assert!(ui.pick_request(&src).is_some());
            ui.finish_picker(&src, &base);
            assert!(ui.split_overwrite.is_none() && ui.take_output_stl_success());
            // split_sources has two single-triangle bodies: split exports one
            // triangle per numbered file, while the single file has both.
            let (target, triangles) = if split {
                (dir.0.join("part_02.stl"), 1)
            } else {
                (base, 2)
            };
            // The untouched previous output still has the one-click path.
            assert!(ui.quick(&src).is_none());
            assert!(ui.split_overwrite.is_none() && ui.take_output_stl_success());
            assert_binary_stl_triangles(&target, triangles);

            std::fs::remove_file(&target).unwrap();
            std::fs::write(&target, b"externally replaced output").unwrap();
            assert!(ui.quick(&src).is_none());
            assert!(
                ui.split_overwrite.is_some(),
                "quick must not assume a same-path file is still its own output"
            );
            assert_eq!(
                std::fs::read(&target).unwrap(),
                b"externally replaced output"
            );
            assert!(!ui.take_output_stl_success());
            ui.approve_split_overwrite(&src);
            assert!(ui.split_overwrite.is_none() && ui.take_output_stl_success());
            assert_binary_stl_triangles(&target, triangles);
            assert!(ui.quick(&src).is_none());
            assert!(ui.split_overwrite.is_none() && ui.take_output_stl_success());
        }
    }

    #[test]
    fn held_quick_export_shortcut_writes_once_per_fresh_press() {
        let dir = Temp::new("quick-key-held");
        let base = dir.0.join("part.stl");
        let src = split_sources(&dir.0);
        let mut ui = split_ui();
        ui.options.split_bodies = false;
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.take_output_stl_success());
        let ctx = egui::Context::default();
        let modifiers = egui::Modifiers {
            command: true,
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed,
            repeat: false,
        };
        let dispatch = |ui: &mut StlExportUi, events| {
            let mut seen_repeat = false;
            let mut fired = false;
            let mut remaining = Vec::new();
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    seen_repeat = ctx.input(|i| {
                        i.events.iter().any(|event| {
                            matches!(
                                event,
                                egui::Event::Key {
                                    key: egui::Key::E,
                                    pressed: true,
                                    repeat: true,
                                    ..
                                }
                            )
                        })
                    });
                    fired = quick_export_pressed(ctx);
                    if fired {
                        assert!(ui.quick(&src).is_none());
                    }
                    remaining = ctx.input(|i| i.events.clone());
                },
            );
            (seen_repeat, fired, remaining)
        };
        let (repeat, fired, left) = dispatch(&mut ui, vec![key(egui::Key::E, true)]);
        assert!(!repeat && fired && left.is_empty() && ui.take_output_stl_success());
        let before = std::fs::read(&base).unwrap();
        ui.options.scale = 1.5;
        let (repeat, fired, left) = dispatch(
            &mut ui,
            vec![key(egui::Key::E, true), key(egui::Key::F4, true)],
        );
        assert!(
            repeat,
            "egui must identify the held shortcut before testing the guard"
        );
        assert!(
            !fired,
            "held Quick Export chord must not dispatch another write"
        );
        assert_eq!(
            left,
            [key(egui::Key::F4, true)],
            "consume only the matching keydown"
        );
        assert!(!ui.take_output_stl_success());
        assert_eq!(std::fs::read(&base).unwrap(), before);

        let (repeat, fired, left) = dispatch(
            &mut ui,
            vec![key(egui::Key::E, false), key(egui::Key::F4, false)],
        );
        assert!(!repeat && !fired);
        assert_eq!(left, [key(egui::Key::E, false), key(egui::Key::F4, false)]);
        let (repeat, fired, _) = dispatch(&mut ui, vec![key(egui::Key::E, true)]);
        assert!(!repeat && fired && ui.take_output_stl_success());
        assert_ne!(std::fs::read(&base).unwrap(), before);
    }

    #[test]
    fn split_export_names_the_one_file_opened_by_slicer() {
        fn contains(shape: &egui::Shape, expected: &str, clip: egui::Rect) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.text() == expected && clip.contains(t.pos),
                egui::Shape::Vec(children) => children.iter().any(|c| contains(c, expected, clip)),
                _ => false,
            }
        }

        for split in [false, true] {
            let dir = Temp::new(if split {
                "slicer-scope-split"
            } else {
                "slicer-scope-one"
            });
            let base = dir.0.join("part.stl");
            let src = split_sources(&dir.0);
            let mut ui = split_ui();
            ui.options.split_bodies = split;
            assert!(ui.pick_request(&src).is_some());
            ui.finish_picker(&src, &base);
            assert!(ui.take_output_stl_success());
            assert_eq!(ui.last_files.len(), if split { 2 } else { 1 });
            let files = ui.last_files.clone();
            let before: Vec<_> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();
            let ctx = egui::Context::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(460., 700.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |panel| {
                        assert!(ui.body(panel, &src).is_none());
                    });
                },
            );
            let shown = |text| {
                output
                    .shapes
                    .iter()
                    .any(|s| contains(&s.shape, text, s.clip_rect))
            };
            if split {
                assert!(
                    shown("選んだファイルをスライサーで開く"),
                    "split export must disclose the first-only slicer action"
                );
                assert!(shown("開くファイル：part_01.stl"));
                assert!(shown("残り1件は自動で開きません。"));
                assert!(!shown("スライサーで開く"));
            } else {
                assert!(shown("スライサーで開く"));
                assert!(!shown("選んだファイルをスライサーで開く"));
            }
            assert_eq!(ui.last_files, files);
            assert_eq!(
                files
                    .iter()
                    .map(|f| std::fs::read(f).unwrap())
                    .collect::<Vec<_>>(),
                before
            );
        }
    }

    #[test]
    fn moved_slicer_selection_never_launches_or_falls_back() {
        let d = Temp::new("slicer-moved-selection");
        let mut ui = split_ui();
        let src = split_sources(&d.0);
        let base = d.0.join("part.stl");
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.take_output_stl_success());
        let paths = ui.last_files.clone();
        assert_eq!(paths.len(), 2);
        let first_bytes = std::fs::read(&paths[0]).unwrap();
        let second_bytes = std::fs::read(&paths[1]).unwrap();
        let fake_exe = d.0.join("slicer-stub.exe");
        std::fs::write(&fake_exe, b"never executed").unwrap();
        ui.stored.slicer_exe = Some(fake_exe.clone());
        ui.slicer_file_index = 1;
        let moved = d.0.join("moved-away.stl");
        std::fs::rename(&paths[1], &moved).unwrap();
        let called = std::cell::Cell::new(false);
        assert!(
            ui.open_slicer_with(&src, |_, _| {
                called.set(true);
                Ok(())
            })
            .is_none()
        );
        assert!(
            !called.get(),
            "missing selected export must not reach the launcher"
        );
        let (message, is_error) = ui.take_notice().unwrap();
        assert!(is_error && message.contains(&display_name(&paths[1])));
        assert_eq!(ui.last_files, paths);
        assert_eq!(std::fs::read(&paths[0]).unwrap(), first_bytes);
        assert_eq!(std::fs::read(&moved).unwrap(), second_bytes);
        // Positive control: restoring the same path sends only the second file.
        std::fs::rename(&moved, &paths[1]).unwrap();
        assert!(
            ui.open_slicer_with(&src, |exe, selected| {
                assert_eq!(exe, fake_exe);
                assert_eq!(selected, paths[1]);
                called.set(true);
                Ok(())
            })
            .is_none()
        );
        assert!(called.get());
    }

    #[test]
    fn split_slicer_selector_can_choose_second_export_without_writing() {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(children) => children.iter().find_map(|child| find(child, label)),
                _ => None,
            }
        }
        let d = Temp::new("slicer-second-output");
        let mut ui = split_ui();
        let src = split_sources(&d.0);
        let base = d.0.join("part.stl");
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.take_output_stl_success());
        let paths = ui.last_files.clone();
        assert_eq!(paths.len(), 2);
        let before = paths
            .iter()
            .map(std::fs::read)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.);
        let frame = |ui: &mut StlExportUi, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(550., 750.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |p| {
                        assert!(ui.body(p, &src).is_none());
                    });
                },
            )
        };
        let locate = |frame: &egui::FullOutput, label: &str| {
            frame.shapes.iter().find_map(|shape| {
                find(&shape.shape, label).filter(|p| shape.clip_rect.contains(*p))
            })
        };
        let click = |ui: &mut StlExportUi, at| {
            let mouse = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(ui, vec![egui::Event::PointerMoved(at), mouse(true)]);
            frame(ui, vec![mouse(false)])
        };
        let initial = frame(&mut ui, vec![]);
        let selector = locate(&initial, "part_01.stl")
            .expect("a visible slicer-file selector must offer the current split output");
        let _ = click(&mut ui, selector);
        let menu = frame(&mut ui, vec![]);
        let next = locate(&menu, "part_02.stl").expect("second result must be a real menu option");
        let _ = click(&mut ui, next);
        let final_ui = frame(&mut ui, vec![]);
        assert!(
            locate(&final_ui, "開くファイル：part_02.stl").is_some(),
            "only the chosen path is the indicated launch target"
        );
        assert!(locate(&final_ui, "残り1件は自動で開きません。").is_some());
        assert_eq!(ui.last_files, paths);
        assert_eq!(
            paths
                .iter()
                .map(std::fs::read)
                .collect::<Result<Vec<_>, _>>()
                .unwrap(),
            before
        );
        assert!(!ui.take_output_stl_success());
        assert_eq!(
            ui.slicer_target(),
            Some(paths[1].as_path()),
            "the existing launch path must use the selected receipt"
        );
        ui.observe_exported_files(paths.clone());
        assert_eq!(
            ui.slicer_target(),
            Some(paths[1].as_path()),
            "observing the same output list preserves selection"
        );
        ui.observe_exported_files(vec![paths[0].clone()]);
        assert_eq!(
            ui.slicer_target(),
            Some(paths[0].as_path()),
            "a changed output list resets selection"
        );
        ui.project_changed();
        assert!(ui.slicer_target().is_none());
    }

    #[test]
    fn quick_cannot_replace_a_new_numbered_destination_without_review() {
        let dir = Temp::new("quick-new-target");
        let base = dir.0.join("part.stl");
        let third = dir.0.join("part_03.stl");
        let mut src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.take_output_stl_success());

        std::fs::write(&third, b"unrelated third").unwrap();
        src.output
            .as_mut()
            .unwrap()
            .push(Tree::single(Value::Mesh(Arc::new(Mesh {
                vertices: vec![[6., 0., 0.], [7., 0., 0.], [6., 1., 0.]],
                triangles: vec![[0, 1, 2]],
            }))));
        src.revision += 1;
        assert!(ui.quick(&src).is_none());
        assert!(
            ui.split_overwrite
                .as_ref()
                .unwrap()
                .existing
                .contains(&third)
        );
        assert_eq!(std::fs::read(&third).unwrap(), b"unrelated third");
        assert!(!ui.take_output_stl_success());
        ui.cancel_picker();
    }

    #[test]
    fn split_enabled_quick_after_shrink_reviews_the_unknown_base() {
        let dir = Temp::new("quick-shrink");
        let base = dir.0.join("part.stl");
        let mut src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.take_output_stl_success());
        assert!(!base.exists());

        std::fs::write(&base, b"unrelated base").unwrap();
        src.output.as_mut().unwrap().truncate(1);
        src.revision += 1;
        assert!(ui.quick(&src).is_none());
        assert_eq!(
            ui.split_overwrite.as_ref().unwrap().existing.as_slice(),
            std::slice::from_ref(&base)
        );
        assert_eq!(std::fs::read(&base).unwrap(), b"unrelated base");
        assert!(!ui.take_output_stl_success());
        ui.approve_split_overwrite(&src);
        assert!(ui.take_output_stl_success());
        assert!(
            std::fs::read(&base)
                .unwrap()
                .starts_with(b"NODES binary STL")
        );
        assert_eq!(ui.last_files.as_slice(), std::slice::from_ref(&base));

        // After this project explicitly wrote the base, hot reload is one step again.
        assert!(ui.quick(&src).is_none());
        assert!(ui.split_overwrite.is_none() && ui.take_output_stl_success());
    }

    #[test]
    fn quick_after_disabling_split_requires_approval_for_unwritten_base() {
        let dir = Temp::new("quick-disable-split");
        let base = dir.0.join("part.stl");
        let src = split_sources(&dir.0);
        let mut ui = split_ui();
        assert!(ui.pick_request(&src).is_some());
        ui.finish_picker(&src, &base);
        assert!(ui.take_output_stl_success());
        assert!(!base.exists());

        std::fs::write(&base, b"unrelated base").unwrap();
        ui.options.split_bodies = false;
        assert!(ui.quick(&src).is_none());
        assert_eq!(
            ui.split_overwrite.as_ref().unwrap().existing.as_slice(),
            std::slice::from_ref(&base)
        );
        ui.cancel_picker();
        ui.approve_split_overwrite(&src);
        assert_eq!(std::fs::read(&base).unwrap(), b"unrelated base");
        assert!(!ui.take_output_stl_success());

        assert!(ui.quick(&src).is_none());
        ui.approve_split_overwrite(&src);
        assert!(ui.split_overwrite.is_none());
        assert!(ui.take_output_stl_success());
        assert!(
            std::fs::read(&base)
                .unwrap()
                .starts_with(b"NODES binary STL")
        );
        assert!(ui.quick(&src).is_none());
        assert!(ui.split_overwrite.is_none());
        assert!(ui.take_output_stl_success());
    }

    #[cfg(unix)]
    #[test]
    fn readonly_numbered_targets_are_refused_before_review_and_rechecked_before_write() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Temp::new("readonly");
        let base = dir.0.join("part.stl");
        let first = dir.0.join("part_01.stl");
        let second = dir.0.join("part_02.stl");
        std::fs::write(&first, b"keep first").unwrap();
        std::fs::write(&second, b"keep second").unwrap();
        let src = split_sources(&dir.0);
        let mut ui = split_ui();

        for lock_after_review in [false, true] {
            let orig_mode = if lock_after_review { 0o644 } else { 0o444 };
            std::fs::set_permissions(&second, std::fs::Permissions::from_mode(orig_mode)).unwrap();
            assert!(ui.pick_request(&src).is_some());
            ui.finish_picker(&src, &base);
            assert_eq!(ui.split_overwrite.is_some(), lock_after_review);
            if lock_after_review {
                std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o444)).unwrap();
                ui.approve_split_overwrite(&src);
            }
            assert!(ui.split_overwrite.is_none());
            assert!(ui.take_notice().unwrap().0.contains("読み取り専用"));
            assert_eq!(std::fs::read(&first).unwrap(), b"keep first");
            assert_eq!(std::fs::read(&second).unwrap(), b"keep second");
            assert!(std::fs::metadata(&second).unwrap().permissions().readonly());
            assert!(!ui.take_output_stl_success());
        }
    }
}
