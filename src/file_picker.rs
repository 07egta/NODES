//! A small filesystem picker that needs no desktop portal or native dialog.
//! This module only reads directories and returns a chosen path; the caller writes.

use eframe::egui::{self, RichText};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

// Bound visible rows separately from the raw directory scan. Unrelated files
// must not exhaust the display budget before the extension filter runs.
const DIRECTORY_LIMIT: usize = 2_000;
const DIRECTORY_SCAN_LIMIT: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileTask {
    Open,
    Save,
    SaveCopy,
    ManualBackup,
    ExportStl,
    ExportObj,
    ExportPly,
    ExportGltf,
    ExportGlb,
    ExportGcode,
    ExportThreeMf,
    ExportStep,
    Export3dm,
    PickSlicer,
    SavePart,
    LoadPart,
    /// Mesh file for the ファイル読み込み node: STL, OBJ or 3DM.
    ImportMesh,
    ImportStep,
    /// Planar B-rep body for the 3DM B-rep 読み込み node.
    Import3dmBrep,
}

impl FileTask {
    /// Choose the same importer for a file drop as the explicit open-file dialog.
    pub(crate) fn dropped_import_kind(path: &Path) -> Option<nodes::model::NodeKind> {
        use nodes::model::NodeKind;
        if Self::ImportMesh.accepts(path) {
            Some(NodeKind::ImportMesh)
        } else if Self::ImportStep.accepts(path) {
            Some(NodeKind::ExactStepImport)
        } else {
            None
        }
    }

    /// Geometry and fabrication export only; project and part saving retain their policy.
    fn is_geometry_export(self) -> bool {
        matches!(
            self,
            Self::ExportStl
                | Self::ExportObj
                | Self::ExportPly
                | Self::ExportGcode
                | Self::ExportThreeMf
                | Self::ExportStep
                | Self::Export3dm
        )
    }

    /// Tasks that pick an existing file (the others name a file to write).
    fn picks_existing(self) -> bool {
        matches!(
            self,
            Self::Open
                | Self::LoadPart
                | Self::ImportMesh
                | Self::ImportStep
                | Self::Import3dmBrep
                | Self::PickSlicer
        )
    }
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Open => "作品を開く",
            Self::Save => "名前を付けて保存（保存先を切り替える）",
            Self::SaveCopy => "作品コピーを保存（編集中の作品はそのまま）",
            Self::ManualBackup => "作品のバックアップを作成",
            Self::ExportStl => "STL に書き出す",
            Self::ExportObj => "OBJ に書き出す",
            Self::ExportPly => "PLY に書き出す",
            Self::ExportGltf => "glTF に書き出す",
            Self::ExportGlb => "GLB に書き出す",
            Self::ExportGcode => "G-code に書き出す",
            Self::ExportThreeMf => "3MF に書き出す",
            Self::ExportStep => "STEP を保存",
            Self::Export3dm => "3DM に書き出す",
            Self::PickSlicer => "スライサーを選ぶ",
            Self::SavePart => "部品を書き出す",
            Self::LoadPart => "部品を読み込む",
            Self::ImportMesh => "ファイルを読み込む",
            Self::ImportStep => "STEP を読み込む",
            Self::Import3dmBrep => "3DM の B-rep を読み込む",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Open | Self::Save | Self::SaveCopy | Self::ManualBackup => "morph",
            Self::ExportStl | Self::ImportMesh => "stl",
            Self::ExportObj => "obj",
            Self::ExportPly => "ply",
            Self::ExportGltf => "gltf",
            Self::ExportGlb => "glb",
            Self::ExportGcode => "gcode",
            Self::ExportThreeMf => "3mf",
            Self::ExportStep | Self::ImportStep => "step",
            Self::Export3dm | Self::Import3dmBrep => "3dm",
            Self::PickSlicer => "exe",
            Self::SavePart | Self::LoadPart => "morphpart",
        }
    }

    /// Whether a file in the listing belongs to this task.
    fn accepts(self, path: &Path) -> bool {
        match self {
            Self::ImportMesh => nodes::import::format_of(path).is_some(),
            Self::ExportStep | Self::ImportStep => {
                has_extension(path, "step")
                    || has_extension(path, "stp")
                    || has_extension(path, "iges")
                    || has_extension(path, "igs")
            }
            Self::Export3dm | Self::Import3dmBrep => has_extension(path, "3dm"),
            other => has_extension(path, other.extension()),
        }
    }

    /// Extension text for the footer line.
    fn filter_hint(self) -> &'static str {
        match self {
            Self::Open | Self::Save | Self::SaveCopy | Self::ManualBackup => ".morph",
            Self::ExportStl => ".stl",
            Self::ExportObj => ".obj",
            Self::ExportPly => ".ply",
            Self::ExportGltf => ".gltf",
            Self::ExportGlb => ".glb",
            Self::SavePart | Self::LoadPart => ".morphpart",
            Self::ImportMesh => ".stl / .obj / .3dm / .3mf / .gltf / .glb / .ply",
            Self::ExportStep | Self::ImportStep => ".step / .stp / .iges / .igs",
            Self::ExportGcode => ".gcode",
            Self::ExportThreeMf => ".3mf",
            Self::Export3dm | Self::Import3dmBrep => ".3dm",
            Self::PickSlicer => ".exe",
        }
    }

    fn action_label(self) -> &'static str {
        match self {
            Self::Open => "開く",
            Self::Save => "保存",
            Self::SaveCopy => "コピーを保存",
            Self::ManualBackup => "バックアップを作成",
            Self::LoadPart | Self::ImportMesh | Self::ImportStep | Self::Import3dmBrep => {
                "読み込む"
            }
            Self::PickSlicer => "選ぶ",
            Self::ExportStl
            | Self::ExportObj
            | Self::ExportPly
            | Self::ExportGltf
            | Self::ExportGlb
            | Self::ExportGcode
            | Self::ExportThreeMf
            | Self::ExportStep
            | Self::Export3dm
            | Self::SavePart => "書き出す",
        }
    }
}

/// Re-requests a closed picker's launcher focus at the end of the frame after
/// the close, once egui no longer blocks widgets under the old modal layer.
#[derive(Default)]
struct ReturnFocus {
    pending: Option<(egui::Id, u64)>,
}

impl egui::Plugin for ReturnFocus {
    fn debug_name(&self) -> &'static str {
        "file_picker_return_focus"
    }

    fn on_end_pass(&mut self, ctx: &egui::Context) {
        let Some((id, frame)) = self.pending else {
            return;
        };
        if ctx.cumulative_frame_nr() <= frame {
            return;
        }
        self.pending = None;
        // Respect any focus the user or another widget has taken meanwhile.
        ctx.memory_mut(|memory| {
            if memory.focused().is_none() {
                memory.request_focus(id);
            }
        });
    }
}

#[derive(Debug)]
pub enum PickerEvent {
    Cancelled,
    Chosen(PathBuf),
    ConfirmedSaveCopy { path: PathBuf, revision: Vec<u8> },
}

struct Entry {
    path: PathBuf,
    name: String,
    sort_key: String,
    is_dir: bool,
}

pub struct FilePicker {
    pub task: FileTask,
    directory: PathBuf,
    location: String,
    filename: String,
    // The path, including any non-UTF-8 filename, is kept intact until the user
    // actually edits its lossy display string.
    selected_file: Option<PathBuf>,
    selected_display: String,
    entries: Vec<Entry>,
    shortcuts: Vec<(String, PathBuf)>,
    error: Option<String>,
    truncated: bool,
    overwrite: Option<PathBuf>,
    copy_overwrite_revision: Option<Vec<u8>>,
    focus_filename: bool,
    defer_filename_focus_to_picker: bool,
    filename_enter_must_be_fresh: bool,
    focus_overwrite_back: bool,
    capture_return_focus: bool,
    return_focus: Option<egui::Id>,
    ime_composing: bool,
}

impl FilePicker {
    pub fn new(task: FileTask, directory: PathBuf, filename: String) -> Self {
        let directory = if directory.is_dir() {
            directory
        } else {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        };
        let mut picker = Self {
            task,
            location: directory.to_string_lossy().into_owned(),
            directory,
            filename,
            selected_file: None,
            selected_display: String::new(),
            entries: Vec::new(),
            shortcuts: shortcuts(),
            error: None,
            truncated: false,
            overwrite: None,
            copy_overwrite_revision: None,
            focus_filename: true,
            defer_filename_focus_to_picker: false,
            filename_enter_must_be_fresh: false,
            focus_overwrite_back: false,
            capture_return_focus: true,
            return_focus: None,
            ime_composing: false,
        };
        picker.refresh();
        picker
    }

    /// A Save As launched from another modal cannot claim keyboard focus
    /// during that prior dialog's final egui pass.
    pub(crate) fn defer_filename_focus_to_picker(&mut self) {
        self.defer_filename_focus_to_picker = true;
        self.filename_enter_must_be_fresh = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<PickerEvent> {
        // Capture once, before the modal gives focus to its filename field.
        if std::mem::take(&mut self.capture_return_focus) {
            self.return_focus = ctx.memory(|memory| memory.focused());
        }
        let was_composing = self.ime_composing;
        let held_escape = ctx.input(|input| repeat_only_escape(&input.events));
        let mut composing_this_frame = false;
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::Ime(egui::ImeEvent::Preedit(text)) => {
                        composing_this_frame = true;
                        self.ime_composing = !text.is_empty();
                    }
                    egui::Event::Ime(egui::ImeEvent::Commit(_)) => {
                        composing_this_frame = true;
                        self.ime_composing = false;
                    }
                    egui::Event::Ime(egui::ImeEvent::Disabled) => self.ime_composing = false,
                    _ => {}
                }
            }
        });
        let enter = !was_composing
            && !self.ime_composing
            && !composing_this_frame
            && ctx.input(|input| {
                input.modifiers == egui::Modifiers::NONE
                    && if self.filename_enter_must_be_fresh {
                        input.events.iter().any(|event| matches!(event,
                            egui::Event::Key { key: egui::Key::Enter, pressed: true,
                                repeat: false, modifiers, .. } if *modifiers == egui::Modifiers::NONE))
                    } else {
                        input.key_pressed(egui::Key::Enter)
                    }
            });
        let return_key = enter.then_some(egui::KeyboardShortcut::new(
            egui::Modifiers::NONE,
            egui::Key::Enter,
        ));
        let width = (ctx.content_rect().width() - 64.0).clamp(280.0, 608.0);
        let list_height = (ctx.content_rect().height() - 285.0).clamp(110.0, 240.0);
        let mut event = None;
        let mut navigate = None;
        let mut refresh_current = false;
        let mut selection = None;
        let mut activate_file = false;
        let mut go_to_location = false;
        let mut submit = false;
        let modal = egui::Id::new("morphlet_file_picker");
        let picker_owns_focus = self.defer_filename_focus_to_picker
            && ctx.memory(|memory| {
                memory
                    .top_modal_layer()
                    .is_some_and(|layer| layer.id == modal)
            });
        let response = egui::Modal::new(modal)
            .frame(
                egui::Frame::popup(&ctx.style())
                    .inner_margin(16)
                    .corner_radius(12),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.heading(self.task.title());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("閉じる").clicked() {
                            event = Some(PickerEvent::Cancelled);
                        }
                    });
                });
                ui.add_space(4.0);
                if self.task == FileTask::ManualBackup {
                    ui.label(
                        "編集中の内容を別ファイルに保存します。元の作品は変更せず、上書きも行いません。",
                    );
                }

                if let Some(path) = self.overwrite.clone() {
                    ui.label("同じ名前のファイルがすでにあります。");
                    ui.add(
                        egui::Label::new(RichText::new(display_filename(&path)).strong())
                            .truncate(),
                    )
                    .on_hover_text(path.to_string_lossy());
                    if self.task.is_geometry_export() {
                        ui.add(egui::Label::new(path.display().to_string()).truncate())
                            .on_hover_text(path.to_string_lossy());
                    }
                    ui.label("このファイルの内容を置き換えますか？");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let back = ui.button("名前を変える・戻る");
                        if std::mem::take(&mut self.focus_overwrite_back) {
                            back.request_focus();
                        }
                        if back.clicked() {
                            self.overwrite = None;
                            self.copy_overwrite_revision = None;
                            self.focus_filename = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(
                                    RichText::new("上書きする")
                                        .color(crate::theme::teal())
                                        .strong(),
                                )
                                .clicked()
                            {
                                event = self.confirm_overwrite();
                            }
                        });
                    });
                    return;
                }

                ui.horizontal(|ui| {
                    let parent = self.directory.parent().map(Path::to_path_buf);
                    if ui
                        .add_enabled(parent.is_some(), egui::Button::new("↑"))
                        .on_hover_text("ひとつ上のフォルダー")
                        .clicked()
                    {
                        navigate = parent;
                    }
                    let available = (ui.available_width() - 60.0).max(100.0);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.location)
                            .return_key(return_key)
                            .desired_width(available)
                            .hint_text("フォルダーの場所"),
                    );
                    if ui.button("移動").clicked() || (enter && field.lost_focus()) {
                        go_to_location = true;
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    for (label, directory) in &self.shortcuts {
                        if ui.small_button(label).clicked() {
                            navigate = Some(directory.clone());
                        }
                    }
                    if ui.small_button("更新").clicked() {
                        refresh_current = true;
                    }
                });

                egui::Frame::new()
                    .fill(ui.visuals().extreme_bg_color)
                    .corner_radius(6)
                    .inner_margin(5)
                    .show(ui, |ui| {
                        let reduced_motion = crate::theme::reduce_motion(ctx);
                        let entries_id = if reduced_motion {
                            "morphlet_picker_entries_reduced_motion"
                        } else {
                            "morphlet_picker_entries"
                        };
                        egui::ScrollArea::vertical()
                            .id_salt(entries_id)
                            .animated(!reduced_motion)
                            .auto_shrink([false, false])
                            .max_height(list_height)
                            .min_scrolled_height(list_height)
                            .show(ui, |ui| {
                                ui.set_min_height(list_height);
                                if self.entries.is_empty() {
                                    ui.add_space(16.0);
                                    ui.label(
                                        RichText::new("この場所に対応ファイルはありません").weak(),
                                    );
                                    if !self.task.picks_existing() {
                                        ui.label(
                                            RichText::new(
                                                "下の欄にファイル名を入力して保存できます。",
                                            )
                                            .small()
                                            .weak(),
                                        );
                                    }
                                }
                                for entry in &self.entries {
                                    let selected = self.selected_file.as_ref() == Some(&entry.path);
                                    let label = if entry.is_dir {
                                        RichText::new(format!("▸  {}", entry.name))
                                            .color(crate::theme::teal())
                                    } else if selected {
                                        RichText::new(format!("選択中: {}", entry.name)).strong()
                                    } else {
                                        RichText::new(format!("    {}", entry.name))
                                    };
                                    // A refresh must not transfer keyboard focus to
                                    // another path merely occupying the same row index.
                                    let row_id = ui.make_persistent_id(("file-row", &entry.path));
                                    let row = ui
                                        .scope_builder(egui::UiBuilder::new().id(row_id), |ui| {
                                            ui.add_sized(
                                                [ui.available_width(), 27.0],
                                                egui::Button::new(label)
                                                    .selected(selected)
                                                    .frame(false)
                                                    .truncate(),
                                            )
                                        })
                                        .inner;
                                    if row.has_focus() {
                                        if !ui.clip_rect().contains_rect(row.rect) {
                                            row.scroll_to_me(None);
                                        }
                                        ui.painter().rect_stroke(
                                            row.rect.shrink(1.0),
                                            4,
                                            egui::Stroke::new(
                                                2.0_f32,
                                                ui.visuals().selection.stroke.color,
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let clicked = row.clicked();
                                    let double_clicked = row.double_clicked();
                                    let row = row.on_hover_text(if entry.is_dir {
                                        format!("フォルダーを開く: {}", entry.name)
                                    } else {
                                        entry.path.to_string_lossy().into_owned()
                                    });
                                    if entry.is_dir {
                                        if clicked || double_clicked {
                                            navigate = Some(entry.path.clone());
                                        }
                                    } else if clicked || double_clicked {
                                        selection = Some(entry.path.clone());
                                        // Enter activates an existing file when its row has focus.
                                        // Space and a single mouse click still select, and a
                                        // save-row activation must not enter overwrite flow.
                                        activate_file = double_clicked
                                            || (enter && row.has_focus() && self.task.picks_existing());
                                    }
                                }
                            });
                    });

                if let Some(error) = &self.error {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("エラー: {error}"))
                                .small()
                                .color(ui.visuals().error_fg_color),
                        )
                        .wrap(),
                    );
                } else if self.truncated {
                    ui.label(
                        RichText::new(
                            "警告: 一覧を一部だけ表示しています（最大 2,000 件）。場所欄へ直接入力できます。",
                        )
                        .small()
                        .weak(),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "フォルダーはクリックで開く  ·  {} ファイル",
                            self.task.filter_hint()
                        ))
                        .small()
                        .weak(),
                    );
                }

                ui.horizontal(|ui| {
                    ui.label("ファイル名");
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.filename)
                            .return_key(return_key)
                            .desired_width(ui.available_width())
                            .hint_text(format!("作品.{}", self.task.extension())),
                    );
                    if self.focus_filename
                        && (!self.defer_filename_focus_to_picker
                            || (picker_owns_focus && !ui.is_sizing_pass() && field.enabled()))
                    {
                        field.request_focus();
                        self.focus_filename = false;
                        self.defer_filename_focus_to_picker = false;
                    }
                    if field.changed() {
                        self.selected_file = None;
                        self.error = None;
                    }
                    if enter && field.lost_focus() && !self.filename.trim().is_empty() {
                        submit = true;
                    }
                });
                if self.task.is_geometry_export() {
                    ui.label(
                        RichText::new(format!(
                            "対応形式: {} / 拡張子なしの場合は .{} を追加",
                            self.task.filter_hint(),
                            self.task.extension()
                        ))
                        .small()
                        .weak(),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("キャンセル").clicked() {
                        event = Some(PickerEvent::Cancelled);
                    }
                    if !self.task.is_geometry_export() {
                        ui.label(RichText::new("拡張子がない場合は自動で補います").small().weak());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_submit = !self.filename.trim().is_empty();
                        let action_label = if can_submit {
                            self.task.action_label().to_owned()
                        } else {
                            format!("{}（入力待ち）", self.task.action_label())
                        };
                        if ui
                            .add_enabled(
                                can_submit,
                                egui::Button::new(
                                    RichText::new(action_label)
                                        .strong()
                                        .color(crate::theme::teal()),
                                ),
                            )
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            });

        if event.is_some() {
            self.restore_return_focus(ctx, response.is_top_modal);
            return event;
        }
        // Escape first belongs to Japanese IME candidate cancellation. It must
        // not discard the picker on the frame that ends a composition, even if
        // the backend delivered both its start and end in that same frame.
        // If the first Escape ended IME composition, its later repeat
        // must not close the picker. A fresh keyboard press can still do so.
        let should_close =
            if was_composing || self.ime_composing || composing_this_frame || held_escape {
                response.backdrop_response.clicked() || response.response.should_close()
            } else {
                response.should_close()
            };
        if should_close {
            self.restore_return_focus(ctx, response.is_top_modal);
            return Some(PickerEvent::Cancelled);
        }
        if go_to_location {
            self.move_to_location();
        } else if let Some(directory) = navigate {
            self.navigate(directory);
        } else if refresh_current {
            self.refresh();
        }
        if let Some(path) = selection {
            self.select(path);
        }
        if submit || activate_file {
            let chosen = self.choose();
            if enter && submit && chosen.is_none() && self.overwrite.is_none() {
                self.focus_filename = true;
            }
            if chosen.is_some() {
                self.restore_return_focus(ctx, response.is_top_modal);
            }
            return chosen;
        }
        None
    }

    fn restore_return_focus(&self, ctx: &egui::Context, is_top_modal: bool) {
        // Do not steal focus from another modal. If the launcher disappeared,
        // egui will drop its stale ID rather than focusing an arbitrary widget.
        if is_top_modal && let Some(id) = self.return_focus {
            ctx.memory_mut(|memory| memory.request_focus(id));
            // egui keeps treating this modal as the top layer during the next
            // frame and drops focus from the launcher beneath it; ask once more
            // when that frame ends.
            ctx.add_plugin(ReturnFocus::default());
            let frame = ctx.cumulative_frame_nr();
            ctx.with_plugin(|plugin: &mut ReturnFocus| plugin.pending = Some((id, frame)));
            ctx.request_repaint();
        }
    }

    fn select(&mut self, path: PathBuf) {
        self.filename = display_filename(&path);
        self.selected_display = self.filename.clone();
        self.selected_file = Some(path);
        self.error = None;
    }

    fn refresh(&mut self) {
        match read_directory(&self.directory, self.task) {
            Ok((entries, truncated)) => {
                self.entries = entries;
                self.truncated = truncated;
                self.error = None;
            }
            Err(error) => {
                self.entries.clear();
                self.truncated = false;
                self.error = Some(error);
            }
        }
    }

    fn navigate(&mut self, directory: PathBuf) {
        match read_directory(&directory, self.task) {
            Ok((entries, truncated)) => {
                self.directory = directory;
                self.location = self.directory.to_string_lossy().into_owned();
                self.entries = entries;
                self.truncated = truncated;
                self.selected_file = None;
                self.error = None;
                self.overwrite = None;
                self.copy_overwrite_revision = None;
                if self.task.picks_existing() {
                    self.filename.clear();
                }
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn move_to_location(&mut self) {
        let path = if self.location == self.directory.to_string_lossy() {
            self.directory.clone()
        } else {
            self.resolve_text(&self.location)
        };
        #[cfg(windows)]
        if let Some(error) = windows_path_error(&path) {
            self.error = Some(error.into());
            return;
        }
        if path.is_dir() {
            self.navigate(path);
        } else if path.is_file() {
            if let Some(parent) = path.parent() {
                self.navigate(parent.to_path_buf());
                self.select(path);
            }
        } else {
            self.error =
                Some("指定した場所が見つかりません。フォルダーの場所を確認してください。".into());
        }
    }

    fn resolve_text(&self, text: &str) -> PathBuf {
        if let Some(home) = home_dir() {
            if text == "~" {
                return home;
            }
            if text.starts_with("~/") || text.starts_with("~\\") {
                return home.join(&text[2..]);
            }
        }
        // Windows Explorer's Copy as path wraps one absolute path in quotes.
        // Keep this after home expansion: quotes do not introduce shell syntax.
        let text = if cfg!(windows) {
            quoted_absolute_path(text).unwrap_or(text)
        } else {
            text
        };
        let path = PathBuf::from(text);
        if path.is_absolute() {
            path
        } else {
            self.directory.join(path)
        }
    }

    fn choose(&mut self) -> Option<PickerEvent> {
        if self.filename.trim().is_empty() || self.filename.contains('\0') {
            self.error = Some("ファイル名を入力してください。".into());
            return None;
        }
        let mut path = if self.selected_display == self.filename {
            self.selected_file
                .clone()
                .unwrap_or_else(|| self.resolve_text(&self.filename))
        } else {
            self.resolve_text(&self.filename)
        };
        // Reject DOS device aliases before probing filesystem metadata or
        // appending an extension (NUL.morph is still a device name).
        #[cfg(windows)]
        if let Some(error) = windows_path_error(&path) {
            self.error = Some(error.into());
            return None;
        }
        if path.is_dir() {
            self.navigate(path);
            return None;
        }
        if self.task.is_geometry_export()
            && let Err(error) = validate_export_filename(&path)
        {
            self.error = Some(error);
            return None;
        }
        let extension = self.task.extension();
        if !self.task.accepts(&path) {
            if path.extension().is_some() {
                self.error = Some(format!(
                    "対応する拡張子は {} です。ファイル名を確認してください。",
                    self.task.filter_hint()
                ));
                return None;
            }
            path.set_extension(extension);
        }
        if path.file_name().is_none() {
            self.error = Some("ファイル名を指定してください。".into());
            return None;
        }
        if self.task.picks_existing() {
            if !path.is_file() {
                self.error =
                    Some("この作品ファイルが見つかりません。名前と場所を確認してください。".into());
                return None;
            }
            return Some(PickerEvent::Chosen(path));
        }
        if self.task.is_geometry_export() {
            return match export_destination_exists(&path) {
                Ok(true) => {
                    self.overwrite = Some(path);
                    self.error = None;
                    None
                }
                Ok(false) => Some(PickerEvent::Chosen(path)),
                Err(error) => {
                    self.error = Some(error);
                    None
                }
            };
        }
        let parent_exists = path.parent().is_some_and(Path::is_dir);
        if !parent_exists {
            self.error =
                Some("保存先のフォルダーが見つかりません。場所を選び直してください。".into());
            return None;
        }
        // Never enter overwrite confirmation for a backup, even for a
        // dangling symlink. Publication independently checks for races.
        if self.task == FileTask::ManualBackup {
            return match fs::symlink_metadata(&path) {
                Ok(_) => {
                    self.error = Some(
                        "同じ名前が使われています。バックアップには新しい名前を指定してください。"
                            .into(),
                    );
                    None
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Some(PickerEvent::Chosen(path))
                }
                Err(e) => {
                    self.error = Some(format!("保存先を確認できませんでした: {e}"));
                    None
                }
            };
        }
        if self.task == FileTask::SaveCopy {
            return match copy_destination_revision(&path) {
                Ok(Some(bytes)) => {
                    self.overwrite = Some(path);
                    self.copy_overwrite_revision = Some(bytes);
                    self.focus_overwrite_back = true;
                    self.error = None;
                    None
                }
                Ok(None) => Some(PickerEvent::Chosen(path)),
                Err(error) => {
                    self.error = Some(error);
                    None
                }
            };
        }
        match path.try_exists() {
            Ok(true) if !path.is_file() => {
                self.error = Some(
                    "この名前はフォルダーなどに使われています。別のファイル名を指定してください。"
                        .into(),
                );
                None
            }
            Ok(true) => {
                self.overwrite = Some(path);
                self.focus_overwrite_back = true;
                self.error = None;
                None
            }
            Ok(false) => Some(PickerEvent::Chosen(path)),
            Err(error) => {
                self.error = Some(format!("保存先を確認できませんでした: {error}"));
                None
            }
        }
    }

    fn confirm_overwrite(&mut self) -> Option<PickerEvent> {
        let path = self.overwrite.take()?;
        if self.task == FileTask::SaveCopy {
            let revision = self.copy_overwrite_revision.take();
            if let Some(revision) = revision
                && matches!(copy_destination_revision(&path), Ok(Some(now)) if now == revision)
            {
                return Some(PickerEvent::ConfirmedSaveCopy { path, revision });
            }
            self.error = Some(
                "確認後にコピー先が変わりました。保存先を確認し、もう一度操作してください。".into(),
            );
            self.focus_filename = true;
            return None;
        }
        if self.task.is_geometry_export()
            && let Err(error) = export_destination_exists(&path)
        {
            self.error = Some(error);
            self.focus_filename = true;
            return None;
        }
        Some(PickerEvent::Chosen(path))
    }
}

/// Keep typed export names portable to Windows, including when running on Linux.
/// Absolute paths and nested folders remain supported; only the final name is checked.
fn validate_export_filename(path: &Path) -> Result<(), String> {
    let invalid = || {
        "書き出しのファイル名が不正です。禁止文字・末尾の空白やピリオド・予約名を確認してください。"
            .to_owned()
    };
    let raw = path.as_os_str().to_string_lossy();
    let tail = raw.rsplit(['/', '\\']).next().unwrap_or("");
    if matches!(tail, "" | "." | "..") {
        return Err(invalid());
    }
    let name = path.file_name().ok_or_else(invalid)?.to_string_lossy();
    if name.trim().is_empty()
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err(invalid());
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    {
        return Err(invalid());
    }
    Ok(())
}

fn export_access_error(path: &Path, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        format!(
            "書き出し先へのアクセスが拒否されました。権限を確認してください: {}",
            path.display()
        )
    } else {
        format!(
            "書き出し先を確認できませんでした: {}: {error}",
            path.display()
        )
    }
}

fn copy_destination_revision(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !meta.permissions().readonly() => {
            nodes::persistence::load_with_bytes(path).map(|(_, bytes)| Some(bytes))
        }
        Ok(_) => Err("コピー先が通常の書き込み可能な作品ファイルではありません。".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("コピー先を確認できませんでした: {error}")),
    }
}

/// Read-only GUI preflight; the caller still owns the actual write and its errors.
/// Unlike Path::is_file, a dangling symlink is not mistaken for a new destination.
pub(crate) fn export_destination_exists(path: &Path) -> Result<bool, String> {
    validate_export_filename(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let directory = fs::metadata(parent).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!(
                "書き出し先のフォルダーが見つかりません: {}",
                parent.display()
            )
        } else {
            export_access_error(parent, &error)
        }
    })?;
    if !directory.is_dir() {
        return Err(format!(
            "書き出し先がフォルダーではありません: {}",
            parent.display()
        ));
    }
    // A Windows directory's read-only attribute is not a write permission check.
    #[cfg(unix)]
    if directory.permissions().readonly() {
        return Err(format!(
            "書き出し先フォルダーは読み取り専用です。権限を確認してください: {}",
            parent.display()
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => Err(format!(
            "書き出し先が通常のファイルではありません: {}",
            path.display()
        )),
        Ok(metadata) if metadata.permissions().readonly() => Err(format!(
            "書き出し先が読み取り専用です。権限を確認してください: {}",
            path.display()
        )),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(export_access_error(path, &error)),
    }
}

/// Validate normal Windows file/directory components without opening a device.
/// Drive and UNC prefixes, including verbatim disk/UNC long paths, remain valid.
#[cfg(windows)]
fn windows_path_error(path: &Path) -> Option<&'static str> {
    use std::path::{Component, Prefix};

    for component in path.components() {
        if let Component::Prefix(prefix) = component {
            if matches!(prefix.kind(), Prefix::DeviceNS(_) | Prefix::Verbatim(_)) {
                return Some("Windows のデバイスパスは指定できません。");
            }
            continue;
        }
        let Component::Normal(name) = component else {
            continue;
        };
        // Inspect only; do not round-trip the actual PathBuf through a string.
        let name = name.to_string_lossy();
        let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
        let upper = stem.to_ascii_uppercase();
        let numbered = upper
            .strip_prefix("COM")
            .or_else(|| upper.strip_prefix("LPT"));
        if matches!(
            upper.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || matches!(
            numbered,
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        ) {
            return Some("Windows で予約された名前は指定できません。");
        }
        // Avoid Win32 aliases caused by trimming a trailing space or dot.
        if name.ends_with([' ', '.']) {
            return Some("Windows のファイル名やフォルダー名の末尾に空白やピリオドは使えません。");
        }
    }
    None
}

/// Accept one fully qualified path and a single matching pair of double quotes.
fn quoted_absolute_path(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains(['"', '\r', '\n', '\0']) && Path::new(inner).is_absolute()).then_some(inner)
}

fn display_filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn home_dir() -> Option<PathBuf> {
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE")
    } else {
        std::env::var_os("HOME")
    };
    home.map(PathBuf::from).filter(|path| path.is_dir())
}

fn shortcuts() -> Vec<(String, PathBuf)> {
    let mut result = Vec::new();
    if let Some(home) = home_dir() {
        result.push(("ホーム".into(), home.clone()));
        for (label, candidates) in [
            ("ドキュメント", ["Documents", "ドキュメント"]),
            ("デスクトップ", ["Desktop", "デスクトップ"]),
        ] {
            if let Some(path) = candidates
                .iter()
                .map(|name| home.join(name))
                .find(|p| p.is_dir())
            {
                result.push((label.into(), path));
            } else if let Some(one_drive) = std::env::var_os("OneDrive") {
                let one_drive = PathBuf::from(one_drive);
                if let Some(path) = candidates
                    .iter()
                    .map(|name| one_drive.join(name))
                    .find(|p| p.is_dir())
                {
                    result.push((label.into(), path));
                }
            }
        }
    }
    let mut examples = Vec::new();
    if let Ok(executable) = std::env::current_exe()
        && let Some(parent) = executable.parent()
    {
        examples.push(parent.join("examples"));
    }
    if let Ok(directory) = std::env::current_dir() {
        examples.push(directory.join("examples"));
    }
    if let Some(path) = examples.into_iter().find(|p| p.is_dir()) {
        result.push(("作品例".into(), path));
    }
    result
}

fn read_directory(path: &Path, task: FileTask) -> Result<(Vec<Entry>, bool), String> {
    let directory = fs::read_dir(path).map_err(|e| format!("フォルダーを開けませんでした: {e}"))?;
    let mut entries = Vec::new();
    let mut truncated = false;
    for (index, entry) in directory.enumerate() {
        if index >= DIRECTORY_SCAN_LIMIT {
            truncated = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let is_dir = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());
        let is_file = file_type.is_file() || (file_type.is_symlink() && path.is_file());
        if !is_dir && (!is_file || !task.accepts(&path)) {
            continue;
        }
        entries.push(Entry {
            sort_key: name.to_lowercase(),
            name,
            path,
            is_dir,
        });
        // Periodically keep only the best visible entries. Peak storage is
        // bounded by twice the display limit, even for dense directories.
        if entries.len() >= 2 * DIRECTORY_LIMIT {
            keep_best_entries(&mut entries);
            truncated = true;
        }
    }
    if entries.len() > DIRECTORY_LIMIT {
        keep_best_entries(&mut entries);
        truncated = true;
    }
    entries.sort_unstable_by(compare_entries);
    Ok((entries, truncated))
}

fn compare_entries(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    b.is_dir
        .cmp(&a.is_dir)
        .then_with(|| a.sort_key.cmp(&b.sort_key))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.path.cmp(&b.path))
}

fn keep_best_entries(entries: &mut Vec<Entry>) {
    if entries.len() > DIRECTORY_LIMIT {
        entries.select_nth_unstable_by(DIRECTORY_LIMIT, compare_entries);
        entries.truncate(DIRECTORY_LIMIT);
    }
}

fn repeat_only_escape(events: &[egui::Event]) -> bool {
    let mut repeated = false;
    for event in events {
        if let egui::Event::Key {
            key: egui::Key::Escape,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
            && modifiers.matches_logically(egui::Modifiers::NONE)
        {
            if !repeat {
                return false;
            }
            repeated = true;
        }
    }
    repeated
}

#[cfg(test)]
mod directory_listing_tests {
    use super::*;

    #[test]
    fn escape_does_not_close_picker_after_same_frame_composition() {
        let dir = temp_directory("batched-ime");
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for end in [
            egui::ImeEvent::Commit("作品".into()),
            egui::ImeEvent::Disabled,
        ] {
            let ctx = egui::Context::default();
            let mut picker =
                FilePicker::new(FileTask::Save, dir.0.clone(), "スケッチ.morph".into());
            let mut frame = |events| {
                let mut event = None;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1100., 720.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| event = event.take().or_else(|| picker.show(ctx)),
                );
                event
            };
            assert!(frame(vec![]).is_none());
            assert!(frame(vec![]).is_none());
            assert!(
                frame(vec![
                    egui::Event::Ime(egui::ImeEvent::Enabled),
                    egui::Event::Ime(egui::ImeEvent::Preedit("さくひん".into())),
                    egui::Event::Ime(end),
                    key(true),
                ])
                .is_none()
            );
            assert!(frame(vec![key(false)]).is_none());
            assert!(matches!(
                frame(vec![key(true)]),
                Some(PickerEvent::Cancelled)
            ));
        }
    }

    #[test]
    fn held_escape_after_composition_does_not_close_picker_but_a_fresh_press_does() {
        let dir = temp_directory("batched-ime");
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for end in [
            egui::ImeEvent::Commit("作品".into()),
            egui::ImeEvent::Disabled,
        ] {
            let ctx = egui::Context::default();
            let mut picker =
                FilePicker::new(FileTask::Save, dir.0.clone(), "スケッチ.morph".into());
            let mut frame = |events| {
                let mut event = None;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1100., 720.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| event = event.take().or_else(|| picker.show(ctx)),
                );
                event
            };
            assert!(frame(vec![]).is_none());
            assert!(frame(vec![]).is_none());
            assert!(
                frame(vec![
                    egui::Event::Ime(egui::ImeEvent::Enabled),
                    egui::Event::Ime(egui::ImeEvent::Preedit("さくひん".into())),
                    egui::Event::Ime(end),
                    key(true),
                ])
                .is_none()
            );
            assert!(
                frame(vec![key(true)]).is_none(),
                "a repeated Escape from the stopped composition dismissed the picker"
            );
            // Allow a genuinely fresh logical press in the same frame as
            // the release, even when a repeated press preceded both.
            assert!(matches!(
                frame(vec![key(true), key(false), key(true)]),
                Some(PickerEvent::Cancelled)
            ));
        }
    }

    fn entry(name: String, is_dir: bool) -> Entry {
        Entry {
            path: PathBuf::from(&name),
            sort_key: name.to_lowercase(),
            name,
            is_dir,
        }
    }

    #[test]
    fn bounded_selection_matches_full_sort_in_either_input_order() {
        let make_entries = || {
            (0..4_501)
                .map(|i| entry(format!("item{i:05}.morph"), i % 7 == 0))
                .collect::<Vec<_>>()
        };
        let mut expected = make_entries();
        expected.sort_unstable_by(compare_entries);
        expected.truncate(DIRECTORY_LIMIT);
        let expected: Vec<_> = expected.into_iter().map(|e| e.path).collect();

        for reverse in [false, true] {
            let mut input = make_entries();
            if reverse {
                input.reverse();
            }
            let mut retained = Vec::new();
            for item in input {
                retained.push(item);
                if retained.len() >= 2 * DIRECTORY_LIMIT {
                    keep_best_entries(&mut retained);
                }
            }
            keep_best_entries(&mut retained);
            retained.sort_unstable_by(compare_entries);
            let paths: Vec<_> = retained.into_iter().map(|e| e.path).collect();
            assert_eq!(paths, expected);
        }
    }

    #[test]
    fn sort_is_directory_first_and_breaks_case_ties() {
        let mut entries = [
            entry("a.morph".into(), false),
            entry("A.morph".into(), false),
            entry("zzz".into(), true),
        ];
        entries.sort_unstable_by(compare_entries);
        assert_eq!(
            entries.map(|e| e.name),
            [
                "zzz".to_string(),
                "A.morph".to_string(),
                "a.morph".to_string()
            ]
        );
    }

    struct TempDirectory(PathBuf);

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_directory(label: &str) -> TempDirectory {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-picker-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        TempDirectory(path)
    }

    #[test]
    fn manual_backup_picker_never_offers_overwrite() {
        let directory = temp_directory("manual-backup");
        let original = directory.0.join("作品.morph");
        fs::write(&original, b"original").unwrap();
        let mut picker = FilePicker::new(
            FileTask::ManualBackup,
            directory.0.clone(),
            "作品.morph".into(),
        );
        assert!(picker.choose().is_none());
        assert!(picker.overwrite.is_none());
        assert!(picker.error.as_ref().unwrap().contains("新しい名前"));
        assert_eq!(fs::read(original).unwrap(), b"original");

        picker.filename = "控え".into();
        assert!(matches!(
            picker.choose(),
            Some(PickerEvent::Chosen(path)) if path == directory.0.join("控え.morph")
        ));
        assert!(!directory.0.join("控え.morph").exists());
    }

    #[test]
    fn pasted_quote_unwrapping_requires_one_absolute_path() {
        let path = std::env::temp_dir().join("保存 data").join("shape.morph");
        let path = path.to_str().unwrap();
        assert_eq!(quoted_absolute_path(&format!("\"{path}\"")), Some(path));
        for text in [
            path.to_owned(),
            format!("\"{path}"),
            format!("{path}\""),
            format!("\"\"{path}\"\""),
            format!("\"{path}\"\r\n\"{path}\""),
            format!("\"{path}\" trailing"),
            format!(" \"{path}\""),
            format!("\"{path}\r\""),
            format!("\"{path}\0\""),
            "\"relative.morph\"".into(),
            "\"~\\shape.morph\"".into(),
            "\"%USERPROFILE%\\shape.morph\"".into(),
            "\"\"".into(),
        ] {
            assert_eq!(quoted_absolute_path(&text), None, "{text:?}");
        }
    }

    #[test]
    fn save_copy_overwrite_confirmation_is_bound_to_the_exact_destination_bytes() {
        let folder = temp_directory("stale-save-copy");
        let path = folder.0.join("作品の控え.morph");
        let project = |name| nodes::persistence::Project::new(name, nodes::model::Graph::default());
        nodes::persistence::save(&path, &project("Revision A")).unwrap();
        let original = fs::read(&path).unwrap();
        let mut picker = FilePicker::new(
            FileTask::SaveCopy,
            folder.0.clone(),
            "作品の控え.morph".into(),
        );
        assert!(picker.choose().is_none());
        assert_eq!(picker.overwrite.as_deref(), Some(path.as_path()));
        nodes::persistence::save(&path, &project("Revision B")).unwrap();
        let replacement = fs::read(&path).unwrap();
        assert_eq!(original.len(), replacement.len());
        assert_ne!(original, replacement);
        assert!(
            picker.confirm_overwrite().is_none(),
            "approval cannot apply to a different revision"
        );
        assert!(
            picker
                .error
                .as_deref()
                .unwrap()
                .contains("コピー先が変わりました")
        );
        assert_eq!(fs::read(&path).unwrap(), replacement);
        assert!(picker.choose().is_none());
        assert!(matches!(picker.confirm_overwrite(),
           Some(PickerEvent::ConfirmedSaveCopy {path: p, revision}) if p == path && revision == replacement));
        assert_eq!(fs::read(&path).unwrap(), replacement);
    }

    #[cfg(windows)]
    #[test]
    fn project_save_copy_uses_the_existing_overwrite_confirmation() {
        let directory = temp_directory("project-copy");
        let existing = directory.0.join("copy.morph");
        let project = nodes::persistence::Project::new("previous", nodes::model::Graph::default());
        nodes::persistence::save(&existing, &project).unwrap();
        let existing_bytes = fs::read(&existing).unwrap();

        for task in [FileTask::Save, FileTask::SaveCopy] {
            let mut picker = FilePicker::new(task, directory.0.clone(), "copy".into());
            assert!(picker.choose().is_none());
            assert_eq!(picker.overwrite.as_deref(), Some(existing.as_path()));
            assert_eq!(fs::read(&existing).unwrap(), existing_bytes);

            let mut picker = FilePicker::new(task, directory.0.clone(), "new-copy".into());
            assert!(matches!(picker.choose(), Some(PickerEvent::Chosen(path))
                if path == directory.0.join("new-copy.morph")));
            assert!(!directory.0.join("new-copy.morph").exists());
        }
        assert_ne!(FileTask::Save.title(), FileTask::SaveCopy.title());
        assert_ne!(
            FileTask::Save.action_label(),
            FileTask::SaveCopy.action_label()
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_reserved_path_components_are_rejected_lexically() {
        for name in [
            "CON",
            "prn.morph",
            "Aux .obj",
            "nUl.STL",
            "COM1.morph",
            "lpt9.obj",
            "COM¹.txt",
            "LPT²",
            "COM³.data",
            "CONIN$",
            "CONOUT$",
            "folder.",
            "folder ",
        ] {
            assert!(windows_path_error(Path::new(name)).is_some(), "{name}");
            let nested = Path::new("ordinary").join(name).join("model.morph");
            assert!(windows_path_error(&nested).is_some(), "{nested:?}");
        }
        for name in [
            "console.morph",
            "COM0.morph",
            "COM10.morph",
            "LPT10.obj",
            "日本語 🧩.morph",
            " leading space.obj",
            "AUXiliary.stl",
        ] {
            assert_eq!(windows_path_error(Path::new(name)), None, "{name}");
        }
        for path in [
            r"C:\作品 data\model.morph",
            r"\\?\C:\作品 data\model.morph",
            r"\\server\share\作品 data\model.morph",
            r"\\?\UNC\server\share\作品 data\model.morph",
        ] {
            assert_eq!(windows_path_error(Path::new(path)), None, "{path}");
        }
        // These are strings only: never create or open an actual DOS device.
        for path in [r"\\.\NUL", r"\\?\GLOBALROOT\Device"] {
            assert!(windows_path_error(Path::new(path)).is_some(), "{path}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_picker_rejects_reserved_names_before_selection_or_navigation() {
        let dir = temp_directory("reserved-names");
        for task in [
            FileTask::Open,
            FileTask::Save,
            FileTask::ImportMesh,
            FileTask::ExportStl,
        ] {
            let mut picker = FilePicker::new(task, dir.0.clone(), "NUL".into());
            assert!(picker.choose().is_none());
            assert!(
                picker
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("予約された名前"))
            );
            assert!(picker.overwrite.is_none());
            picker.location = "CON".into();
            picker.move_to_location();
            assert_eq!(picker.directory, dir.0);
            assert!(
                picker
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("予約された名前"))
            );
        }
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn windows_picker_preserves_long_unicode_paths_and_internal_spaces() {
        let dir = temp_directory("long-unicode");
        let mut nested = dir.0.clone();
        for _ in 0..5 {
            nested.push(format!("設計 🧩　（Ａ） {}", "x".repeat(65)));
        }
        fs::create_dir_all(&nested).unwrap();
        let project = nested.join("作品 🧩 data.MORPH");
        assert!(project.to_str().unwrap().encode_utf16().count() > 260);
        fs::write(&project, b"picker fixture").unwrap();
        let mut open = FilePicker::new(
            FileTask::Open,
            dir.0.clone(),
            project.to_str().unwrap().to_owned(),
        );
        assert!(matches!(open.choose(), Some(PickerEvent::Chosen(path)) if path == project));
        let mut save = FilePicker::new(FileTask::Save, nested.clone(), "別名 🧩 data".into());
        assert!(
            matches!(save.choose(), Some(PickerEvent::Chosen(path)) if path == nested.join("別名 🧩 data.morph"))
        );
        let asset = nested.join("素材 🧩 data.OBJ");
        fs::write(&asset, b"picker fixture").unwrap();
        let mut import = FilePicker::new(
            FileTask::ImportMesh,
            nested.clone(),
            "素材 🧩 data.OBJ".into(),
        );
        assert!(matches!(import.choose(), Some(PickerEvent::Chosen(path)) if path == asset));
        let mut export = FilePicker::new(FileTask::ExportStl, nested, "出力 🧩 data".into());
        assert!(
            matches!(export.choose(), Some(PickerEvent::Chosen(path)) if path == project.with_file_name("出力 🧩 data.stl"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn explorer_quoted_path_keeps_open_and_safe_overwrite_behavior() {
        let directory = temp_directory("quoted");
        let folder = directory.0.join("保存 data");
        fs::create_dir(&folder).unwrap();
        let expected = folder.join("作品.MORPH");
        fs::write(&expected, b"original").unwrap();
        let quoted = |path: &Path| format!("\"{}\"", path.display());

        let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), quoted(&expected));
        assert!(matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == expected));
        picker.location = quoted(&folder);
        picker.move_to_location();
        assert_eq!(picker.directory, folder);
        picker.location = quoted(&expected);
        picker.move_to_location();
        assert_eq!(picker.selected_file.as_deref(), Some(expected.as_path()));
        assert!(matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == expected));

        let wrong_extension = folder.join("作品.stl");
        let mut picker = FilePicker::new(
            FileTask::Save,
            directory.0.clone(),
            quoted(&wrong_extension),
        );
        assert!(picker.choose().is_none());
        assert!(picker.error.as_ref().unwrap().contains("対応する拡張子"));
        assert!(picker.overwrite.is_none());
        assert!(!wrong_extension.exists());

        let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), quoted(&expected));
        assert!(picker.choose().is_none());
        assert_eq!(picker.overwrite.as_deref(), Some(expected.as_path()));
        let ctx = egui::Context::default();
        let mut event = None;
        for events in [
            vec![],
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| event = event.take().or_else(|| picker.show(ctx)),
            );
        }
        assert!(matches!(event, Some(PickerEvent::Cancelled)));
        assert_eq!(fs::read(&expected).unwrap(), b"original");
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_picker_preserves_literal_quote_names() {
        let directory = temp_directory("literal-quotes");
        let folder = directory.0.join("\"quoted folder\"");
        fs::create_dir(&folder).unwrap();
        let path = folder.join("test\"shape.morph");
        fs::write(&path, b"original").unwrap();

        let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), String::new());
        picker.location = "\"quoted folder\"".into();
        picker.move_to_location();
        assert_eq!(picker.directory, folder);
        picker.filename = "test\"shape.morph".into();
        assert!(matches!(picker.choose(), Some(PickerEvent::Chosen(chosen)) if chosen == path));
    }

    #[test]
    fn dropped_cad_paths_use_the_same_node_kind_as_the_picker() {
        use nodes::model::NodeKind;
        for name in ["model.STEP", "model.stp", "模型.IGES", "model.IgS"] {
            let p = Path::new(name);
            assert!(FileTask::ImportStep.accepts(p));
            assert_eq!(
                FileTask::dropped_import_kind(p),
                Some(NodeKind::ExactStepImport)
            );
        }
        for name in [
            "model.STL",
            "model.OBJ",
            "model.3mf",
            "model.3dm",
            "model.GLTF",
            "model.glb",
            "model.PLY",
        ] {
            let p = Path::new(name);
            assert!(FileTask::ImportMesh.accepts(p));
            assert_eq!(FileTask::dropped_import_kind(p), Some(NodeKind::ImportMesh));
        }
        for name in ["project.morph", "part.step.txt", "part.igs.old", "part"] {
            assert_eq!(FileTask::dropped_import_kind(Path::new(name)), None);
        }
    }

    #[test]
    fn export_3dm_accepts_only_3dm_and_names_a_3dm_file() {
        for name in ["model.3dm", "模型.3DM"] {
            assert!(FileTask::Export3dm.accepts(Path::new(name)));
        }
        for name in ["model.stl", "model.step", "model", "model.3dm.bak"] {
            assert!(!FileTask::Export3dm.accepts(Path::new(name)));
        }
        assert_eq!(FileTask::Export3dm.extension(), "3dm");
        assert_eq!(FileTask::Export3dm.filter_hint(), ".3dm");
        let default_name = format!("模型.{}", FileTask::Export3dm.extension());
        assert!(default_name.ends_with(".3dm"));
    }

    #[test]
    fn step_picker_accepts_both_extensions_and_prompts_for_overwrite() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = format!(
            "{id}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!("nodes-picker-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let directory = TempDirectory(path);
        let existing = directory.0.join("part.STP");
        fs::File::create(&existing).unwrap();

        let mut picker =
            FilePicker::new(FileTask::ImportStep, directory.0.clone(), "part.STP".into());
        assert!(matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == existing));

        let mut picker =
            FilePicker::new(FileTask::ExportStep, directory.0.clone(), "part.STP".into());
        assert!(picker.choose().is_none());
        assert_eq!(picker.overwrite, Some(existing));

        let mut picker = FilePicker::new(FileTask::ExportStep, directory.0.clone(), "new".into());
        assert!(
            matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == directory.0.join("new.step"))
        );
    }

    #[test]
    fn project_save_as_path_and_overwrite_fixture() {
        let directory = temp_directory("project-save-as");
        let existing = directory.0.join("既存作品.morph");
        fs::write(&existing, b"do not change before confirmation").unwrap();

        for (name, expected) in [
            ("新規作品", "新規作品.morph"),
            ("mixed.MORPH", "mixed.MORPH"),
            ("my work 2026", "my work 2026.morph"),
        ] {
            let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), name.into());
            assert!(
                matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == directory.0.join(expected))
            );
            assert!(picker.overwrite.is_none());
        }

        for name in ["既存作品", "既存作品.morph"] {
            let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), name.into());
            assert!(picker.choose().is_none());
            assert_eq!(picker.overwrite.as_deref(), Some(existing.as_path()));
            assert_eq!(
                fs::read(&existing).unwrap(),
                b"do not change before confirmation"
            );
        }

        for name in ["other.stl", "trailing.morph.bak", "invalid.txt"] {
            let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), name.into());
            assert!(picker.choose().is_none());
            assert!(picker.error.is_some());
            assert!(picker.overwrite.is_none());
        }

        // "bad\0name" holds a real NUL, which every platform rejects.
        for name in ["", "  ", "bad\0name"] {
            let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), name.into());
            assert!(picker.choose().is_none());
            assert!(picker.overwrite.is_none());
        }
    }

    #[test]
    fn save_as_overwrite_escape_retains_existing_bytes() {
        let directory = temp_directory("save-as-cancel");
        let existing = directory.0.join("作品.morph");
        fs::write(&existing, b"unchanged").unwrap();
        let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), "作品".into());
        assert!(picker.choose().is_none());
        assert_eq!(picker.overwrite.as_deref(), Some(existing.as_path()));
        let ctx = egui::Context::default();
        assert!(keyboard_picker_frame(&ctx, &mut picker, egui::Modifiers::NONE, vec![]).is_none());
        let cancelled = keyboard_picker_frame(
            &ctx,
            &mut picker,
            egui::Modifiers::NONE,
            vec![picker_key_event(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(matches!(cancelled, Some(PickerEvent::Cancelled)));
        assert_eq!(fs::read(existing).unwrap(), b"unchanged");
    }

    #[test]
    fn explicit_wrong_extension_never_redirects_save_to_another_file() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = format!(
            "{id}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path =
            std::env::temp_dir().join(format!("nodes-picker-ext-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let directory = TempDirectory(path);
        for (task, wrong, bare, expected) in [
            (FileTask::Save, "model.stl", "model", "model.morph"),
            (FileTask::ExportStl, "model.obj", "model", "model.stl"),
            (FileTask::ExportStep, "model.txt", "model", "model.step"),
            (FileTask::Export3dm, "model.stl", "model", "model.3dm"),
        ] {
            let mut picker = FilePicker::new(task, directory.0.clone(), wrong.into());
            assert!(picker.choose().is_none());
            assert!(picker.error.is_some());
            assert!(picker.overwrite.is_none());
            let mut picker = FilePicker::new(task, directory.0.clone(), bare.into());
            assert!(
                matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == directory.0.join(expected))
            );
        }
        let mut picker = FilePicker::new(
            FileTask::ExportStep,
            directory.0.clone(),
            "model.IGS".into(),
        );
        assert!(
            matches!(picker.choose(), Some(PickerEvent::Chosen(path)) if path == directory.0.join("model.IGS"))
        );
    }

    #[test]
    fn export_destination_names_and_extensions_are_format_specific() {
        let directory = temp_directory("export-destination-names");
        for (task, suffix) in [
            (FileTask::ExportStl, "stl"),
            (FileTask::ExportObj, "obj"),
            (FileTask::ExportPly, "ply"),
            (FileTask::ExportGcode, "gcode"),
            (FileTask::ExportThreeMf, "3mf"),
            (FileTask::ExportStep, "step"),
            (FileTask::Export3dm, "3dm"),
        ] {
            for (input, expected) in [
                ("日本語の作品".to_owned(), format!("日本語の作品.{suffix}")),
                (
                    format!("模型.{}", suffix.to_ascii_uppercase()),
                    format!("模型.{}", suffix.to_ascii_uppercase()),
                ),
            ] {
                let mut picker = FilePicker::new(task, directory.0.clone(), input);
                assert!(matches!(
                    picker.choose(),
                    Some(PickerEvent::Chosen(path)) if path == directory.0.join(expected)
                ));
            }
            for invalid in [
                "bad?.stl",
                "bad*.stl",
                "bad|name",
                "bad\u{0001}name",
                "part.",
                "part ",
                "CON",
                "NUL.stl",
                "LPT1.stl",
                "COM².stl",
                "wrong.txt",
            ] {
                let mut picker = FilePicker::new(task, directory.0.clone(), invalid.into());
                assert!(picker.choose().is_none(), "{task:?}: {invalid:?}");
                assert!(picker.error.is_some());
                assert!(picker.overwrite.is_none());
            }
        }
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
    }

    #[test]
    fn export_destination_overwrite_rechecks_permissions_and_preserves_bytes() {
        let directory = temp_directory("export-destination-overwrite");
        let path = directory.0.join("作品.stl");
        fs::write(&path, b"original").unwrap();
        let mut picker = FilePicker::new(FileTask::ExportStl, directory.0.clone(), "作品".into());
        assert!(picker.choose().is_none());
        assert_eq!(picker.overwrite.as_deref(), Some(path.as_path()));

        let original_permissions = fs::metadata(&path).unwrap().permissions();
        let mut readonly = original_permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        assert!(picker.confirm_overwrite().is_none());
        assert!(picker.error.as_ref().unwrap().contains("読み取り専用"));
        assert!(picker.overwrite.is_none());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert!(picker.choose().is_none());
        assert!(picker.overwrite.is_none());
        fs::set_permissions(&path, original_permissions).unwrap();

        assert!(picker.choose().is_none());
        assert_eq!(picker.overwrite.as_deref(), Some(path.as_path()));
        assert!(matches!(picker.confirm_overwrite(), Some(PickerEvent::Chosen(p)) if p == path));
        // The picker only hands off a path; even approval does not write.
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert!(picker.confirm_overwrite().is_none());
    }

    #[test]
    fn export_destination_cancel_and_directory_collision_never_choose_a_file() {
        let directory = temp_directory("export-destination-cancel");
        let path = directory.0.join("existing.stl");
        fs::write(&path, b"keep").unwrap();
        let mut picker =
            FilePicker::new(FileTask::ExportStl, directory.0.clone(), "existing".into());
        assert!(picker.choose().is_none());
        let ctx = egui::Context::default();
        assert!(keyboard_picker_frame(&ctx, &mut picker, egui::Modifiers::NONE, vec![]).is_none());
        assert!(matches!(
            keyboard_picker_frame(
                &ctx,
                &mut picker,
                egui::Modifiers::NONE,
                vec![picker_key_event(egui::Key::Escape, egui::Modifiers::NONE)]
            ),
            Some(PickerEvent::Cancelled)
        ));
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        drop(picker);

        fs::create_dir(directory.0.join("collision.stl")).unwrap();
        let mut picker =
            FilePicker::new(FileTask::ExportStl, directory.0.clone(), "collision".into());
        assert!(picker.choose().is_none());
        assert!(picker.error.as_ref().unwrap().contains("通常のファイル"));
        assert!(picker.overwrite.is_none());
    }

    #[test]
    fn export_destination_distinguishes_permission_denied_from_not_found() {
        let error = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(export_access_error(Path::new("part.stl"), &error).contains("アクセスが拒否"));
        let directory = temp_directory("export-destination-missing");
        assert!(
            export_destination_exists(&directory.0.join("missing/part.stl"))
                .unwrap_err()
                .contains("見つかりません")
        );
    }

    #[cfg(unix)]
    #[test]
    fn export_destination_refuses_readonly_folder_and_dangling_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = temp_directory("export-destination-unix");
        let parent = directory.0.join("readonly");
        fs::create_dir(&parent).unwrap();
        let original_permissions = fs::metadata(&parent).unwrap().permissions();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
        let result = export_destination_exists(&parent.join("part.stl"));
        fs::set_permissions(&parent, original_permissions).unwrap();
        assert!(result.unwrap_err().contains("読み取り専用"));
        assert!(!parent.join("part.stl").exists());

        let missing = directory.0.join("missing.stl");
        let link = directory.0.join("link.stl");
        symlink(&missing, &link).unwrap();
        assert!(
            export_destination_exists(&link)
                .unwrap_err()
                .contains("通常のファイル")
        );
        assert!(!missing.exists());
    }

    #[test]
    fn filename_enter_submits_after_ime_and_prompts_for_existing_file() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = format!(
            "{id}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path =
            std::env::temp_dir().join(format!("nodes-picker-enter-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let directory = TempDirectory(path);
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |ctx: &egui::Context, picker: &mut FilePicker, events| {
            let mut event = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| event = event.take().or_else(|| picker.show(ctx)),
            );
            event
        };
        let ctx = egui::Context::default();
        let mut picker = FilePicker::new(FileTask::ExportStl, directory.0.clone(), "part".into());
        assert!(frame(&ctx, &mut picker, vec![]).is_none());
        assert!(
            frame(
                &ctx,
                &mut picker,
                vec![egui::Event::Ime(egui::ImeEvent::Preedit("か".into()))]
            )
            .is_none()
        );
        assert!(
            frame(
                &ctx,
                &mut picker,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Commit("形".into())),
                    enter.clone()
                ]
            )
            .is_none()
        );
        assert!(
            matches!(frame(&ctx, &mut picker, vec![enter.clone()]), Some(PickerEvent::Chosen(path)) if path == directory.0.join("part形.stl"))
        );

        let ctx = egui::Context::default();
        let existing = directory.0.join("existing.stl");
        fs::File::create(&existing).unwrap();
        let mut picker = FilePicker::new(
            FileTask::ExportStl,
            directory.0.clone(),
            "existing.stl".into(),
        );
        assert!(frame(&ctx, &mut picker, vec![]).is_none());
        assert!(frame(&ctx, &mut picker, vec![enter]).is_none());
        assert_eq!(picker.overwrite, Some(existing));
    }

    fn picker_key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn keyboard_picker_frame(
        ctx: &egui::Context,
        picker: &mut FilePicker,
        modifiers: egui::Modifiers,
        events: Vec<egui::Event>,
    ) -> Option<PickerEvent> {
        let mut event = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 720.),
                )),
                modifiers,
                events,
                ..Default::default()
            },
            |ctx| event = event.take().or_else(|| picker.show(ctx)),
        );
        event
    }

    fn focus_previous_file_row(ctx: &egui::Context, picker: &mut FilePicker) {
        picker.shortcuts.clear();
        for _ in 0..2 {
            assert!(keyboard_picker_frame(ctx, picker, egui::Modifiers::NONE, vec![]).is_none());
        }
        let filename_id = ctx
            .memory(|m| m.focused())
            .expect("filename is initially focused");
        assert!(
            keyboard_picker_frame(
                ctx,
                picker,
                egui::Modifiers::SHIFT,
                vec![picker_key_event(egui::Key::Tab, egui::Modifiers::SHIFT)],
            )
            .is_none()
        );
        // egui resolves backward traversal at the next pass.
        assert!(keyboard_picker_frame(ctx, picker, egui::Modifiers::NONE, vec![]).is_none());
        assert_ne!(ctx.memory(|m| m.focused()).unwrap(), filename_id);
    }

    #[test]
    fn reduced_picker_reopen_does_not_inherit_an_older_smooth_scroll_target() {
        fn visible(output: &egui::FullOutput, expected: &str) -> bool {
            fn contains(clip: egui::Rect, shape: &egui::Shape, expected: &str) -> bool {
                match shape {
                    egui::Shape::Text(text) => {
                        text.galley.text().trim() == expected
                            && clip.contains(text.pos + text.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().any(|shape| contains(clip, shape, expected))
                    }
                    _ => false,
                }
            }
            output
                .shapes
                .iter()
                .any(|shape| contains(shape.clip_rect, &shape.shape, expected))
        }
        let directory = temp_directory("picker-motion-toggle");
        for i in 0..6 {
            fs::write(directory.0.join(format!("作品{i:02}.morph")), b"keep").unwrap();
        }
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Melt);
        crate::theme::set_reduce_motion(&ctx, false);
        let new_picker = || {
            let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), String::new());
            picker.shortcuts.clear();
            picker
        };
        let mut picker = new_picker();
        let frame = |picker: &mut FilePicker, time, height, modifiers, events| {
            let mut result = None;
            let output = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    modifiers,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., height),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| result = result.take().or_else(|| picker.show(ctx)),
            );
            (output, result)
        };
        let plain = egui::Modifiers::NONE;
        let shift = egui::Modifiers::SHIFT;
        for time in [0., 0.1, 0.2] {
            assert!(frame(&mut picker, time, 680., plain, vec![]).1.is_none());
        }
        frame(
            &mut picker,
            0.21,
            680.,
            shift,
            vec![picker_key_event(egui::Key::Tab, shift)],
        );
        let (wide, result) = frame(&mut picker, 0.22, 680., plain, vec![]);
        assert!(result.is_none());
        assert!(visible(&wide, "作品05.morph"));
        let (resized, _) = frame(&mut picker, 0.23, 432., plain, vec![]);
        assert!(!visible(&resized, "作品05.morph"));
        assert!(matches!(
            frame(
                &mut picker,
                0.231,
                432.,
                plain,
                vec![picker_key_event(egui::Key::Escape, plain)]
            )
            .1,
            Some(PickerEvent::Cancelled)
        ));
        let mut released = picker_key_event(egui::Key::Escape, plain);
        if let egui::Event::Key { pressed, .. } = &mut released {
            *pressed = false;
        }
        let _ = ctx.run(
            egui::RawInput {
                time: Some(0.232),
                events: vec![released],
                ..Default::default()
            },
            |_| {},
        );
        crate::theme::set_reduce_motion(&ctx, true);
        let mut picker = new_picker();
        let (_, result) = frame(&mut picker, 0.24, 432., plain, vec![]);
        assert!(result.is_none());
        let (early, _) = frame(&mut picker, 0.25, 432., plain, vec![]);
        frame(&mut picker, 0.6, 432., plain, vec![]);
        let (late, result) = frame(&mut picker, 0.61, 432., plain, vec![]);
        assert!(result.is_none());
        assert!(picker.selected_file.is_none());
        assert_eq!(
            (
                visible(&early, "作品00.morph"),
                visible(&late, "作品00.morph"),
                visible(&late, "作品05.morph")
            ),
            (true, true, false),
            "new reduced-motion picker must not animate to the previous modal's focused row",
        );
    }

    #[test]
    fn opening_with_reduced_motion_reveals_keyboard_focused_file_without_tween() {
        fn visible(output: &egui::FullOutput, expected: &str) -> bool {
            fn contains(clip: egui::Rect, shape: &egui::Shape, expected: &str) -> bool {
                match shape {
                    egui::Shape::Text(text) => {
                        text.galley.text().trim() == expected
                            && clip.contains(text.pos + text.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().any(|shape| contains(clip, shape, expected))
                    }
                    _ => false,
                }
            }
            output
                .shapes
                .iter()
                .any(|shape| contains(shape.clip_rect, &shape.shape, expected))
        }
        fn probe(enabled: bool) -> (bool, bool) {
            let directory = temp_directory("open-picker-motion");
            for i in 0..6 {
                fs::write(directory.0.join(format!("作品{i:02}.morph")), b"keep").unwrap();
            }
            let target = directory.0.join("作品05.morph");
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            crate::theme::set_reduce_motion(&ctx, enabled);
            let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), String::new());
            picker.shortcuts.clear();
            let frame = |picker: &mut FilePicker, time, height, mods, events| {
                let mut result = None;
                let output = ctx.run(
                    egui::RawInput {
                        time: Some(time),
                        modifiers: mods,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(700., height),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| result = result.take().or_else(|| picker.show(ctx)),
                );
                (output, result)
            };
            let plain = egui::Modifiers::NONE;
            for time in [0., 0.1, 0.2] {
                let (_, event) = frame(&mut picker, time, 680., plain, vec![]);
                assert!(event.is_none());
            }
            let initial = ctx.memory(|memory| memory.focused()).unwrap();
            let shift = egui::Modifiers::SHIFT;
            let tab = picker_key_event(egui::Key::Tab, shift);
            assert!(frame(&mut picker, 0.21, 680., shift, vec![tab]).1.is_none());
            let (wide, event) = frame(&mut picker, 0.22, 680., plain, vec![]);
            assert!(event.is_none());
            assert!(visible(&wide, "作品05.morph"));
            let file_focus = ctx.memory(|memory| memory.focused()).unwrap();
            assert_ne!(file_focus, initial);
            let (resized, event) = frame(&mut picker, 0.23, 432., plain, vec![]);
            assert!(!visible(&resized, "作品05.morph"));
            assert!(event.is_none());
            let (early, event) = frame(&mut picker, 0.231, 432., plain, vec![]);
            assert!(event.is_none());
            frame(&mut picker, 0.6, 432., plain, vec![]);
            let (late, event) = frame(&mut picker, 0.61, 432., plain, vec![]);
            assert!(event.is_none());
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(file_focus));
            let (_, choice) = frame(
                &mut picker,
                0.62,
                432.,
                plain,
                vec![picker_key_event(egui::Key::Enter, plain)],
            );
            assert!(
                matches!(&choice, Some(PickerEvent::Chosen(path)) if path == &target),
                "choice={choice:?}"
            );
            assert_eq!(fs::read(&target).unwrap(), b"keep");
            (
                visible(&early, "作品05.morph"),
                visible(&late, "作品05.morph"),
            )
        }
        assert_eq!(
            probe(false),
            (false, true),
            "default smooth scroll must stay"
        );
        assert_eq!(
            probe(true),
            (true, true),
            "reduced motion should reveal the row on its next draw"
        );
    }

    #[test]
    fn enter_on_focused_existing_file_row_opens_it_without_a_mouse() {
        let directory = temp_directory("open-focused-file");
        let path = directory.0.join("作品.morph");
        fs::write(&path, b"fixture").unwrap();
        let ctx = egui::Context::default();
        let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), String::new());
        focus_previous_file_row(&ctx, &mut picker);

        // Space selects the row without dispatching Open.
        assert!(
            keyboard_picker_frame(
                &ctx,
                &mut picker,
                egui::Modifiers::NONE,
                vec![picker_key_event(egui::Key::Space, egui::Modifiers::NONE)],
            )
            .is_none()
        );
        assert_eq!(picker.selected_file.as_ref(), Some(&path));
        assert!(matches!(keyboard_picker_frame(
            &ctx,
            &mut picker,
            egui::Modifiers::NONE,
            vec![picker_key_event(egui::Key::Enter, egui::Modifiers::NONE)],
        ), Some(PickerEvent::Chosen(chosen)) if chosen == path));
    }

    #[test]
    fn focused_import_row_waits_for_a_separate_enter_after_ime_commit() {
        let directory = temp_directory("import-focused-file");
        let path = directory.0.join("形状.step");
        fs::write(&path, b"fixture").unwrap();
        let ctx = egui::Context::default();
        let mut picker = FilePicker::new(FileTask::ImportStep, directory.0.clone(), String::new());
        focus_previous_file_row(&ctx, &mut picker);
        let enter = || picker_key_event(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(
            keyboard_picker_frame(
                &ctx,
                &mut picker,
                egui::Modifiers::NONE,
                vec![egui::Event::Ime(egui::ImeEvent::Preedit("形".into()))],
            )
            .is_none()
        );
        assert!(
            keyboard_picker_frame(
                &ctx,
                &mut picker,
                egui::Modifiers::NONE,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Commit("形".into())),
                    enter()
                ],
            )
            .is_none()
        );
        let mut released = enter();
        if let egui::Event::Key { pressed, .. } = &mut released {
            *pressed = false;
        }
        assert!(
            keyboard_picker_frame(&ctx, &mut picker, egui::Modifiers::NONE, vec![released],)
                .is_none()
        );
        assert!(matches!(keyboard_picker_frame(
            &ctx, &mut picker, egui::Modifiers::NONE, vec![enter()],
        ), Some(PickerEvent::Chosen(chosen)) if chosen == path));
    }

    #[test]
    fn focused_save_row_enter_only_selects_and_cannot_confirm_overwrite() {
        let directory = temp_directory("save-focused-file");
        let path = directory.0.join("既存.morph");
        fs::write(&path, b"original").unwrap();
        let ctx = egui::Context::default();
        let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), String::new());
        focus_previous_file_row(&ctx, &mut picker);
        assert!(
            keyboard_picker_frame(
                &ctx,
                &mut picker,
                egui::Modifiers::NONE,
                vec![picker_key_event(egui::Key::Enter, egui::Modifiers::NONE)],
            )
            .is_none()
        );
        assert_eq!(picker.selected_file.as_ref(), Some(&path));
        assert!(picker.overwrite.is_none());
        assert_eq!(fs::read(path).unwrap(), b"original");
    }

    #[test]
    fn keyboard_picker_restores_launcher_after_cancel_and_accept() {
        let directory = temp_directory("picker-return-focus");
        let path = directory.0.join("test.morph");
        fs::write(&path, b"fixture").unwrap();
        for key in [egui::Key::Escape, egui::Key::Enter] {
            let ctx = egui::Context::default();
            let mut picker = None;
            let frame = |picker: &mut Option<FilePicker>, events, focus_launcher| {
                let mut launcher = None;
                let mut event = None;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1100., 720.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let button = ui.button("Open");
                            launcher = Some(button.id);
                            if focus_launcher {
                                button.request_focus();
                            }
                        });
                        if let Some(picker) = picker.as_mut() {
                            event = event.take().or_else(|| picker.show(ctx));
                        }
                    },
                );
                (launcher.unwrap(), event)
            };
            let (launcher, _) = frame(&mut picker, vec![], true);
            picker = Some(FilePicker::new(
                FileTask::Open,
                directory.0.clone(),
                "test.morph".into(),
            ));
            assert!(frame(&mut picker, vec![], false).1.is_none());
            assert!(frame(&mut picker, vec![], false).1.is_none());
            assert_ne!(ctx.memory(|memory| memory.focused()), Some(launcher));

            let (_, event) = frame(
                &mut picker,
                vec![picker_key_event(key, egui::Modifiers::NONE)],
                false,
            );
            if key == egui::Key::Escape {
                assert!(matches!(event, Some(PickerEvent::Cancelled)));
            } else {
                assert!(matches!(event, Some(PickerEvent::Chosen(chosen)) if chosen == path));
            }
            picker = None;
            frame(&mut picker, vec![], false);
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(launcher));
        }
    }

    #[test]
    fn keyboard_overwrite_starts_on_back_and_returns_to_filename() {
        let directory = temp_directory("overwrite-keyboard-back");
        let path = directory.0.join("test.morph");
        fs::write(&path, b"original").unwrap();
        let ctx = egui::Context::default();
        let mut picker = FilePicker::new(FileTask::Save, directory.0.clone(), "test.morph".into());
        let frame = |picker: &mut FilePicker, events| {
            keyboard_picker_frame(&ctx, picker, egui::Modifiers::NONE, events)
        };
        let enter = || picker_key_event(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(frame(&mut picker, vec![]).is_none());
        let filename = ctx.memory(|memory| memory.focused()).unwrap();
        assert!(frame(&mut picker, vec![enter()]).is_none());
        assert_eq!(picker.overwrite.as_ref(), Some(&path));
        let mut release = enter();
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        assert!(frame(&mut picker, vec![release.clone()]).is_none());
        let back = ctx.memory(|memory| memory.focused()).unwrap();
        assert_ne!(back, filename);
        // Enter activates Back, not the destructive overwrite action.
        assert!(frame(&mut picker, vec![enter()]).is_none());
        assert!(picker.overwrite.is_none());
        assert!(frame(&mut picker, vec![release]).is_none());
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(filename));
        assert_eq!(fs::read(path).unwrap(), b"original");
    }

    #[test]
    fn keyboard_file_row_focus_survives_insertion_and_draws_a_ring() {
        let directory = temp_directory("picker-focus-stable-row");
        let path = directory.0.join("z.morph");
        fs::write(&path, b"fixture").unwrap();
        let ctx = egui::Context::default();
        // Compare the ring at full opacity, not part-way through the modal fade-in.
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), String::new());
        focus_previous_file_row(&ctx, &mut picker);
        let focused = ctx.memory(|memory| memory.focused()).unwrap();
        fs::write(directory.0.join("a.morph"), b"other").unwrap();
        picker.refresh();

        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 720.),
                )),
                ..Default::default()
            },
            |ctx| assert!(picker.show(ctx).is_none()),
        );
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(focused));
        let stroke = egui::Stroke::new(2.0_f32, ctx.style().visuals.selection.stroke.color);
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Rect(rect)
                if rect.stroke == stroke && rect.fill == egui::Color32::TRANSPARENT)
        }));
        assert!(matches!(keyboard_picker_frame(
            &ctx,
            &mut picker,
            egui::Modifiers::NONE,
            vec![picker_key_event(egui::Key::Enter, egui::Modifiers::NONE)],
        ), Some(PickerEvent::Chosen(chosen)) if chosen == path));
    }

    #[test]
    fn unrelated_files_do_not_consume_the_display_limit() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = format!(
            "{id}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!("nodes-picker-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let directory = TempDirectory(path);
        for i in 0..=DIRECTORY_LIMIT {
            fs::File::create(directory.0.join(format!("ignored{i:05}.txt"))).unwrap();
        }
        fs::File::create(directory.0.join("project.MORPH")).unwrap();
        fs::create_dir(directory.0.join("subdirectory")).unwrap();

        let (entries, truncated) = read_directory(&directory.0, FileTask::Open).unwrap();
        assert!(!truncated);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].name, "project.MORPH");
    }
    fn find_refresh_qa_label(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.pos + text.galley.size() / 2.0)
            }
            egui::Shape::Vec(children) => children
                .iter()
                .find_map(|shape| find_refresh_qa_label(shape, label)),
            _ => None,
        }
    }

    // Inspect the text actually submitted to egui's painter, not a parallel
    // status model or a screenshot whose colours alone could differ.
    #[test]
    fn file_picker_non_color_state_cues() {
        let directory = temp_directory("non-color-states");
        let first = directory.0.join("a.morph");
        let second = directory.0.join("b.morph");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();

        for visuals in [egui::Visuals::light(), egui::Visuals::dark()] {
            let ctx = egui::Context::default();
            ctx.set_visuals(visuals);
            let mut picker = FilePicker::new(FileTask::Open, directory.0.clone(), String::new());
            picker.shortcuts.clear();
            let render = |picker: &mut FilePicker| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1100., 720.),
                        )),
                        ..Default::default()
                    },
                    |ctx| assert!(picker.show(ctx).is_none()),
                )
            };
            let has_label = |output: &egui::FullOutput, label: &str| {
                output
                    .shapes
                    .iter()
                    .any(|shape| find_refresh_qa_label(&shape.shape, label).is_some())
            };
            let _ = render(&mut picker);
            let output = render(&mut picker);
            assert!(has_label(&output, "開く（入力待ち）"));
            assert!(!has_label(&output, "選択中: a.morph"));
            assert!(!has_label(&output, "選択中: b.morph"));

            // Exercise the actual validation path, not a made-up error string.
            assert!(picker.choose().is_none());
            let output = render(&mut picker);
            assert!(has_label(&output, "エラー: ファイル名を入力してください。"));

            // The existing scan-limit flag is set directly to keep this fixture
            // small; read_directory's own tests cover the scan limits.
            picker.truncated = true;
            let output = render(&mut picker);
            assert!(!has_label(
                &output,
                "警告: 一覧を一部だけ表示しています（最大 2,000 件）。場所欄へ直接入力できます。"
            ));

            picker.select(first.clone());
            let output = render(&mut picker);
            assert!(has_label(&output, "開く"));
            assert!(!has_label(&output, "開く（入力待ち）"));
            assert!(has_label(&output, "選択中: a.morph"));
            assert!(!has_label(&output, "選択中: b.morph"));
            assert!(!has_label(
                &output,
                "エラー: ファイル名を入力してください。"
            ));
            assert!(has_label(
                &output,
                "警告: 一覧を一部だけ表示しています（最大 2,000 件）。場所欄へ直接入力できます。"
            ));

            picker.select(second.clone());
            let output = render(&mut picker);
            assert!(!has_label(&output, "選択中: a.morph"));
            assert!(has_label(&output, "選択中: b.morph"));
            assert_eq!(picker.selected_file.as_ref(), Some(&second));
        }
        assert_eq!(fs::read(first).unwrap(), b"first");
        assert_eq!(fs::read(second).unwrap(), b"second");
    }

    #[test]
    fn refresh_preserves_filename_but_navigation_clears_it() {
        let folder = temp_directory("refresh-filename");
        let other_folder = folder.0.join("別フォルダー");
        fs::create_dir(&other_folder).unwrap();
        let mut p = FilePicker::new(FileTask::Open, folder.0.clone(), "日本語の新作".into());
        let ctx = egui::Context::default();
        let mut tick = 0;
        let mut frame = |p: &mut FilePicker, events| {
            let mut event = None;
            tick += 1;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    events,
                    time: Some(tick as f64 * 0.1),
                    ..Default::default()
                },
                |ctx| event = event.take().or_else(|| p.show(ctx)),
            );
            (output, event)
        };
        let label_pos = |out: &egui::FullOutput, label| {
            out.shapes
                .iter()
                .find_map(|shape| find_refresh_qa_label(&shape.shape, label))
                .expect("button label")
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };

        frame(&mut p, vec![]);
        let (out, _) = frame(&mut p, vec![]);
        let refresh = label_pos(&out, "更新");
        let target = folder.0.join("日本語の新作.morph");
        // Simulate another process supplying the file after the listing was read.
        fs::write(&target, b"untouched by picker").unwrap();
        assert!(!p.entries.iter().any(|entry| entry.path == target));
        frame(
            &mut p,
            vec![egui::Event::PointerMoved(refresh), button(refresh, true)],
        );
        let (_, result) = frame(&mut p, vec![button(refresh, false)]);
        assert!(result.is_none());
        assert!(p.entries.iter().any(|entry| entry.path == target));
        assert_eq!(p.filename, "日本語の新作");
        assert!(matches!(p.choose(), Some(PickerEvent::Chosen(path)) if path == target));
        assert_eq!(fs::read(target).unwrap(), b"untouched by picker");

        let (out, _) = frame(&mut p, vec![]);
        let directory = label_pos(&out, "▸  別フォルダー");
        frame(
            &mut p,
            vec![
                egui::Event::PointerMoved(directory),
                button(directory, true),
            ],
        );
        let (_, result) = frame(&mut p, vec![button(directory, false)]);
        assert!(result.is_none());
        assert_eq!(p.directory, other_folder);
        assert!(p.filename.is_empty());
    }
}
