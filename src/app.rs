mod cad_layer_menu;
mod node_default_name;

use crate::file_picker::{FilePicker, FileTask, PickerEvent};
use crate::stl_export_ui::{self, StlExportUi, StlSources, UiRequest};
use crate::{
    canvas::{CoordinateIntent, GraphCanvas},
    command_palette::{self, AppCommandContext, CommandAction, CommandPalette},
    control_panel::ControlPanelWindow,
    data_view,
    diagnostics_ui::DiagnosticsWindow,
    gcode_ui::GcodeDialog,
    help::HelpWindow,
    melt, node_icons, node_search_view,
    node_shelf::{self, LibraryPurpose, ShelfAction},
    theme,
    ui_polish::{self, Recent},
    viewport::{PreviewItem, Viewport, ViewportContextAction},
};
use eframe::egui::{self, Align, FontId, Layout, RichText, Sense, Stroke};
#[cfg(test)]
use nodes::graph_clipboard::duplicate_selection;
use nodes::{
    annotations, cad_parameter_reference, cluster,
    diagnostics::{self, DiagnosticReport},
    engine::{Evaluation, Evaluator},
    gcode,
    graph_clipboard::{GraphClipboard, duplicate_selection_in_project},
    latest_channel::{self, LatestReceiver, LatestSender},
    model::{DataType, Graph, InputSpec, Node, NodeId, NodeKind, Tree},
    persistence::{self, History, Project},
    templates,
    timeline::{self, FrameRange, PlaybackMode, Timeline},
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

mod about;
mod cad_command_ui;
mod cad_workspace;
mod cluster_editor;
mod cold_open;
mod evolution_ui;
mod gui_ipc;
mod ime_input;
mod keyboard_bindings;
mod new_project;
mod node_name_edit;

use keyboard_bindings::{Action as KeyboardAction, Bindings, Chord, Mods};
mod laptop_perf;
mod layers;
mod manual_backup;
mod multi_selection_properties;
mod operation_status;
mod palette_activation;
mod palette_type_filter;
#[cfg(test)]
#[path = "panel_layout_tests.rs"]
mod panel_layout_tests;
mod project_open_error;
mod project_properties;
mod release_info;
mod toast;
mod undo_redo_display;
mod unsaved_presentation;
#[cfg(test)]
mod visual_regression_tests;
mod work_plane_ui;

mod design_study;
#[cfg(test)]
mod save_filesystem_boundary_tests;
#[path = "statusbar_metrics.rs"]
mod statusbar_metrics;

struct ComputeRequest {
    revision: u64,
    document_generation: u64,
    // The UI may reject a finished worker result even when it did not cancel it.
    accepted_revision: Option<u64>,
    graph: Graph,
    performance: laptop_perf::Settings,
    document_epoch: u64,
}
struct ComputeResult {
    revision: u64,
    evaluation: Evaluation,
    diagnostics: DiagnosticReport,
    performance: laptop_perf::Report,
}
// The worker may terminate without publishing a result (including on unwind).
// Wake the UI after its result sender has been dropped, not before.
struct WakeOnWorkerExit<F: FnMut()>(F);

impl<F: FnMut()> Drop for WakeOnWorkerExit<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

struct Worker {
    sender: LatestSender<ComputeRequest>,
    receiver: LatestReceiver<ComputeResult>,
    latest: Arc<AtomicU64>,
}
impl Worker {
    fn new(ctx: egui::Context) -> Self {
        let (sender, requests) = latest_channel::channel::<ComputeRequest>();
        let (results, receiver) = latest_channel::channel::<ComputeResult>();
        let latest = Arc::new(AtomicU64::new(0));
        let revision = latest.clone();
        // If the OS refuses the thread, the sender fails on the first request and the
        // app reports the stopped worker instead of panicking at startup.
        let _ = std::thread::Builder::new()
            .name("nodes-evaluator".into())
            .spawn(move || {
                let _wake_on_exit = WakeOnWorkerExit(|| ctx.request_repaint());
                // Drop this local before the wake guard so the UI can observe
                // Disconnected even when an evaluation unwinds.
                let result_sender = results;
                let mut evaluator = Evaluator::default();
                let mut policy = laptop_perf::Policy::default();
                let mut document_generation = None;
                let mut pending_dam_checkpoint = None;
                while let Ok(request) = requests.recv() {
                    if revision.load(Ordering::Relaxed) != request.revision {
                        continue;
                    }
                    let mut performance = policy.prepare(
                        &mut evaluator,
                        request.performance,
                        request.document_epoch,
                        request.revision,
                        request.graph.nodes.len(),
                    );
                    if document_generation != Some(request.document_generation) {
                        evaluator.reset_recorders();
                        evaluator.reset_data_dams();
                        document_generation = Some(request.document_generation);
                    } else if let Some((previous, checkpoint)) = pending_dam_checkpoint.take()
                        && request.accepted_revision != Some(previous)
                    {
                        evaluator.restore_data_dam_checkpoint(checkpoint);
                    }
                    // A completed calculation is not necessarily an adopted one:
                    // edits coalesce while work is in flight, and diagnostics can
                    // also be cancelled after evaluate() has returned.
                    pending_dam_checkpoint =
                        Some((request.revision, evaluator.data_dam_checkpoint()));
                    let checkpoint = evaluator.recorder_checkpoint();
                    // A newer edit also stops the kernel inside a long tessellation or
                    // boolean, not only between nodes.
                    let latest = revision.clone();
                    let wanted = request.revision;
                    let result = solidcraft_kernel::watch::cancellable(
                        Arc::new(move || latest.load(Ordering::Relaxed) != wanted),
                        || {
                            evaluator.evaluate(&request.graph, &|| {
                                revision.load(Ordering::Relaxed) != request.revision
                            })
                        },
                    );
                    if !result.cancelled && revision.load(Ordering::Relaxed) == request.revision {
                        // Derive diagnostics once from the matching graph snapshot, away
                        // from the UI thread. Stop obsolete analysis so a newer edit can
                        // reach the evaluator without waiting for the whole report.
                        let diagnosis_start = request.performance.profile.then(Instant::now);
                        let Some(diagnostics) =
                            diagnostics::diagnose_cancellable(&request.graph, &result, || {
                                revision.load(Ordering::Relaxed) != request.revision
                            })
                        else {
                            evaluator.restore_recorders(checkpoint);
                            continue;
                        };
                        if revision.load(Ordering::Relaxed) != request.revision {
                            evaluator.restore_recorders(checkpoint);
                            continue;
                        }
                        performance.finish(
                            &evaluator,
                            &result,
                            diagnosis_start.map(|start| start.elapsed()),
                        );
                        if revision.load(Ordering::Relaxed) != request.revision {
                            evaluator.restore_recorders(checkpoint);
                            continue;
                        }
                        if result_sender
                            .send(ComputeResult {
                                revision: request.revision,
                                evaluation: result,
                                diagnostics,
                                performance,
                            })
                            .is_err()
                        {
                            break;
                        }
                        ctx.request_repaint();
                    } else {
                        evaluator.restore_recorders(checkpoint);
                    }
                }
            });
        Self {
            sender,
            receiver,
            latest,
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // Cooperatively cancel active evaluation/diagnosis when the UI is destroyed.
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod data_dam_worker_tests {
    use super::*;
    use nodes::model::Value;

    fn request(
        worker: &Worker,
        revision: u64,
        epoch: u64,
        accepted_revision: Option<u64>,
        graph: &Graph,
    ) -> Evaluation {
        worker.latest.store(revision, Ordering::Relaxed);
        assert!(
            worker
                .sender
                .send(ComputeRequest {
                    revision,
                    // A new document bumps both, as install_document does.
                    document_generation: epoch,
                    accepted_revision,
                    graph: graph.clone(),
                    performance: laptop_perf::Settings::default(),
                    document_epoch: epoch,
                })
                .is_ok()
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match worker.receiver.try_recv() {
                Ok(result) => {
                    assert_eq!(result.revision, revision);
                    assert!(!result.evaluation.cancelled);
                    return result.evaluation;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "worker did not return");
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    panic!("worker disconnected");
                }
            }
        }
    }

    #[test]
    fn dam_worker_keeps_only_ui_accepted_releases_and_removals() {
        let worker = Worker::new(egui::Context::default());
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let dam = graph.add(NodeKind::DataDam, [0., 0.]).unwrap();
        graph.connect(source, dam, "data").unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 2.);
        let initial = request(&worker, 1, 0, None, &graph);
        let two = Tree::single(Value::Number(2.));
        assert_eq!(initial.outputs[&dam].as_ref().unwrap(), &two);

        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 7.);
        let obsolete = request(&worker, 2, 0, Some(1), &graph);
        assert_eq!(
            obsolete.outputs[&dam].as_ref().unwrap(),
            &Tree::single(Value::Number(7.))
        );

        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 0.);
        // The owner rejected revision 2 after it finished; close must keep 2.
        let held = request(&worker, 3, 0, Some(1), &graph);
        assert_eq!(held.outputs[&dam].as_ref().unwrap(), &two);

        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 1.);
        let opened = request(&worker, 4, 0, Some(3), &graph);
        let seven = Tree::single(Value::Number(7.));
        assert_eq!(opened.outputs[&dam].as_ref().unwrap(), &seven);
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 0.);
        let held = request(&worker, 5, 0, Some(4), &graph);
        assert_eq!(held.outputs[&dam].as_ref().unwrap(), &seven);

        graph.node_mut(dam).unwrap().off = true;
        let disabled = request(&worker, 6, 0, Some(5), &graph);
        assert_eq!(disabled.outputs[&dam].as_ref().unwrap(), &Tree::default());
        graph.node_mut(dam).unwrap().off = false;
        let restored = request(&worker, 7, 0, Some(5), &graph);
        assert_eq!(restored.outputs[&dam].as_ref().unwrap(), &seven);

        // A new document never inherits a hold even with the same node IDs.
        let new_doc = request(&worker, 8, 1, None, &graph);
        assert_eq!(new_doc.outputs[&dam].as_ref().unwrap(), &Tree::default());
    }
}

#[derive(Clone)]
enum PendingAction {
    New,
    NewInWorkspace(WorkspaceMode),
    Template(usize),
    Open(PathBuf),
    Exit,
}

#[derive(Clone)]
enum DraftIntent {
    Save {
        save_as: bool,
        then: Option<PendingAction>,
    },
    Departure(PendingAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryNavigation {
    Undo,
    Redo,
}

impl HistoryNavigation {
    fn label(self) -> &'static str {
        match self {
            Self::Undo => "元に戻る（Undo）",
            Self::Redo => "やり直す（Redo）",
        }
    }
}

#[derive(Clone)]
struct DeleteDraftIntent {
    /// Node IDs frozen when the delete confirmation opened.
    targets: BTreeSet<NodeId>,
    gcode: usize,
    script: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceMode {
    Cad,
    Nodes,
    Mixed,
    Easy,
    Advanced,
    Expert,
    Parametric,
    Generative,
    Architecture,
    Mechanical,
    Mathematical,
    Physics,
    Printing,
    Analysis,
    Presentation,
}

impl WorkspaceMode {
    const ALL: [Self; 15] = [
        Self::Cad,
        Self::Nodes,
        Self::Mixed,
        Self::Easy,
        Self::Advanced,
        Self::Expert,
        Self::Parametric,
        Self::Generative,
        Self::Architecture,
        Self::Mechanical,
        Self::Mathematical,
        Self::Physics,
        Self::Printing,
        Self::Analysis,
        Self::Presentation,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Cad => "通常CAD",
            Self::Nodes => "ノード",
            Self::Mixed => "混合",
            Self::Easy => "かんたん",
            Self::Advanced => "標準",
            Self::Expert => "詳細",
            Self::Parametric => "パラメトリック設計",
            Self::Generative => "生成デザイン",
            Self::Architecture => "建築",
            Self::Mechanical => "機械設計",
            Self::Mathematical => "数理造形",
            Self::Physics => "物理シミュレーション",
            Self::Printing => "3Dプリント",
            Self::Analysis => "形状解析",
            Self::Presentation => "プレゼンテーション",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Cad => "cad",
            Self::Nodes => "nodes",
            Self::Mixed => "mixed",
            Self::Easy => "beginner",
            Self::Advanced => "standard",
            Self::Expert => "professional",
            Self::Parametric => "parametric",
            Self::Generative => "generative",
            Self::Architecture => "architecture",
            Self::Mechanical => "mechanical",
            Self::Mathematical => "mathematical",
            Self::Physics => "physics",
            Self::Printing => "printing",
            Self::Analysis => "analysis",
            Self::Presentation => "presentation",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }

    /// A saved preference wins; file and screenshot launches stay predictable.
    /// A fresh normal launch keeps the guided Easy workspace (and its first-run
    /// tutorial); the CAD workspace is one click away in the switcher.
    fn initial(saved: Option<&str>, normal_launch: bool, screenshot: bool) -> Self {
        if screenshot {
            return Self::Advanced;
        }
        saved.and_then(Self::from_key).unwrap_or(if normal_launch {
            Self::Easy
        } else {
            Self::Advanced
        })
    }

    fn recommendation_purpose(self) -> Option<LibraryPurpose> {
        match self {
            Self::Parametric => Some(LibraryPurpose::Transform),
            Self::Generative | Self::Physics => Some(LibraryPurpose::Pattern),
            Self::Architecture | Self::Mechanical => Some(LibraryPurpose::Shape),
            Self::Mathematical => Some(LibraryPurpose::Data),
            Self::Printing => Some(LibraryPurpose::Files),
            Self::Analysis => Some(LibraryPurpose::Measure),
            _ => None,
        }
    }

    fn is_cad(self) -> bool {
        self == Self::Cad
    }

    fn panels(self) -> (bool, bool) {
        match self {
            Self::Cad | Self::Easy => (false, true),
            Self::Nodes => (true, false),
            Self::Presentation => (false, true),
            _ => (true, true),
        }
    }
}

/// Preview items kept between frames: the viewport would otherwise get a deep copy of every
/// shown tree each frame and hash it again.
struct PreviewCache {
    serial: u64,
    /// Shown node ids with their selected flag, in display order.
    key: Vec<(NodeId, bool)>,
    items: Arc<Vec<PreviewItem>>,
}

/// Only the outstanding request for the current graph revision may publish.
/// An obsolete completion may release its own in-flight slot, but must not
/// replace the last accepted evaluation or its diagnostics.
fn adoptable_result(
    current_revision: u64,
    result_revision: u64,
    result_was_in_flight: bool,
) -> bool {
    result_was_in_flight && result_revision == current_revision
}

const COMPUTE_SUBMIT_INTERVAL: Duration = Duration::from_millis(35);
const RECOVERY_INTERVAL: Duration = Duration::from_secs(20);

/// Keeping one snapshot in flight is what lets a drag coalesce into the next
/// request instead of cancelling the running one on every frame.
fn may_submit(pending_compute: bool, in_flight: Option<u64>, elapsed: Duration) -> bool {
    pending_compute && in_flight.is_none() && elapsed >= COMPUTE_SUBMIT_INTERVAL
}

/// Only the debounce deadline needs a timer. An in-flight worker wakes the
/// UI when publishing its result or exiting; an idle worker blocks on recv.
fn compute_wake_delay(
    pending_compute: bool,
    in_flight: Option<u64>,
    elapsed: Duration,
) -> Option<Duration> {
    (pending_compute && in_flight.is_none())
        .then(|| COMPUTE_SUBMIT_INTERVAL.saturating_sub(elapsed))
}

fn toast_wake_delay(error: bool, elapsed: Duration) -> Option<Duration> {
    Duration::from_secs(if error { 9 } else { 4 })
        .checked_sub(elapsed)
        .filter(|remaining| !remaining.is_zero())
}

fn recovery_wake_delay(dirty: bool, elapsed: Duration) -> Option<Duration> {
    dirty.then(|| RECOVERY_INTERVAL.saturating_sub(elapsed))
}

/// Ordinary edits coalesce while a snapshot runs. A document boundary clears
/// `in_flight` first, so its first edit publishes the new revision and cancels
/// the previous document's work.
fn queue_publishes_latest(evaluation_present: bool, in_flight: Option<u64>) -> bool {
    !evaluation_present && in_flight.is_none()
}

/// The viewport always renders the last adopted result, but only a result that
/// matches the latest revision is safe to pick or edit.
fn interactions_are_current(stale: bool) -> bool {
    !stale
}

fn stale_state(
    worker_failed: bool,
    result_revision: u64,
    revision: u64,
    pending_compute: bool,
) -> bool {
    worker_failed || result_revision != revision || pending_compute
}

/// Describes the adopted preview snapshot, not an unevaluated graph edit.
/// A retained older scene is never reported as a current successful result.
fn preview_result_label(
    stale: bool,
    worker_failed: bool,
    evaluation: Option<&Evaluation>,
    visible_nodes: &[(NodeId, bool)],
) -> &'static str {
    if worker_failed {
        return "計算停止（前回の結果）";
    }
    if stale {
        return if evaluation.is_some() {
            "更新中（前回の結果）"
        } else {
            "更新中（未計算）"
        };
    }
    let Some(evaluation) = evaluation else {
        return "未計算";
    };
    let mut has_result = false;
    let mut has_error = false;
    for &(id, _) in visible_nodes {
        match evaluation.outputs.get(&id) {
            Some(Ok(tree)) => has_result |= tree.item_count() > 0,
            Some(Err(_)) => has_error = true,
            None => {}
        }
    }
    match (has_result, has_error) {
        (true, true) => "一部失敗",
        (false, true) => "計算失敗",
        (true, false) => "評価完了",
        (false, false) => "出力なし",
    }
}

pub struct NodesApp {
    project: Project,
    cad_object_list: cad_layer_menu::ObjectListState,
    history: History,
    canvas: GraphCanvas,
    cluster_editor: cluster_editor::ClusterEditor,
    viewport: Viewport,
    work_plane: work_plane_ui::Panel,
    worker: Worker,
    evaluation: Option<Evaluation>,
    /// Bumped whenever `evaluation` is replaced; keys the preview-item cache.
    evaluation_serial: u64,
    document_generation: u64,
    /// Preview items of the last frame, reused while nothing they depend on changed.
    preview_cache: Option<PreviewCache>,
    layers: layers::Layers,
    temporary_preview_cache: Option<PreviewCache>,
    diagnostics: Option<DiagnosticReport>,
    diagnostics_window: DiagnosticsWindow,
    performance: laptop_perf::Panel,
    document_epoch: u64,
    control_panel: ControlPanelWindow,
    evolution_panel: evolution_ui::Panel,
    study_window: design_study::StudyWindow,
    revision: u64,
    result_revision: u64,
    in_flight: Option<u64>,
    pending_compute: bool,
    /// The evaluator thread is gone; nothing can be recomputed until restart.
    worker_failed: bool,
    last_submit: Instant,
    timeline: Timeline,
    timeline_open: bool,
    file_path: Option<PathBuf>,
    recent_projects: crate::recent_projects_ui::RecentProjects,
    file_source_bytes: Option<Vec<u8>>,
    external_open_failure: Option<cold_open::Failure>,
    project_open_failure: Option<project_open_error::Failure>,
    file_picker: Option<FilePicker>,
    after_save: Option<PendingAction>,
    dirty: bool,
    // The last successful save (or the untouched initial document). Recovery
    // has no clean baseline until explicitly saved. Evaluation revisions are
    // not document revisions: renames and layout edits do not recalculate.
    saved_document: Option<Project>,
    /// Cached once per completed graph edit; status painting must never scan every node.
    status_edges: usize,
    /// Number of diagnosed output errors from the last adopted evaluation.
    status_errors: usize,
    project_properties_name: Option<String>,
    search: String,
    palette_query: String,
    palette_ime: bool,
    library_purpose: Option<LibraryPurpose>,
    library_filter: u8,
    show_library: bool,
    workspace_mode: WorkspaceMode,
    cad_workspace: cad_workspace::CadWorkspace,
    show_workspace: bool,
    sidebar_widths: sidebar_width::SidebarWidths,
    show_inspector: bool,
    /// Session-only selection for independent CAD objects.
    cad_object_selection: BTreeSet<nodes::cad_scene::ObjectId>,
    /// Temporary overlay; never overwrites a workspace's saved panel choices.
    focus_mode: bool,
    saved_workspace: (bool, bool, bool),
    /// Last layout per workspace, even when preferences cannot be written to disk.
    workspace_layouts: BTreeMap<&'static str, (bool, bool, bool)>,
    clipboard: GraphClipboard,
    clipboard_marker: Option<String>,
    palette_open: bool,
    palette_focus: bool,
    palette_position: [f32; 2],
    /// 作品内検索 (Ctrl+F): open state, query, match cursor, focus and IME composition.
    find_open: bool,
    find_query: String,
    find_cursor: usize,
    find_focus: bool,
    find_ime: bool,
    template_open: bool,
    new_project_open: bool,
    help_open: bool,
    /// Offline, self-contained Japanese operation manual.
    manual_open: bool,
    /// Advanced: G-code (vase mode) from the その他の書き出し menu.
    gcode: GcodeDialog,
    printer_link: crate::gcode_ui::PrinterLinkPanel,
    /// The Gコード書き出し node whose file the picker is choosing.
    gcode_node: Option<NodeId>,
    cage_edit: crate::cage_edit::CageEdit,
    cad_commands: cad_command_ui::CommandUi,
    /// STEP export node and graph revision captured when its picker opens.
    step_export: Option<(NodeId, u64)>,
    /// Selected geometry waiting for the 3DM write, after the status toast paints.
    pending_3dm_export: Option<(PathBuf, nodes::export_3dm::SceneSelection)>,
    partial_3dm_notices: Vec<(PathBuf, String)>,
    partial_3dm_notice_open: bool,
    stl_export: StlExportUi,
    toast: toast::ToastQueue,
    confirm_action: Option<PendingAction>,
    allow_close: bool,
    preview_mode: u8,
    /// Completed evaluation represented by the viewport, including an empty scene.
    preview_revision: Option<u64>,
    /// Explicit, document-bound external AI connection; disabled by default.
    gui_ipc: Option<gui_ipc::Session>,
    edits: EditTracker,
    last_autosave: Instant,
    recovery: Vec<PathBuf>,
    recovery_inspection: Option<(PathBuf, String)>,
    recovery_slot: Option<persistence::RecoverySlot>,
    /// A save/departure waiting on an explicit oversized-draft decision.
    oversized_pending: Option<DraftIntent>,
    /// A save/departure waiting on an explicit decision for changed drafts that
    /// cannot be applied to the current graph (changed base or missing node).
    changed_drafts_pending: Option<DraftIntent>,
    /// An undo/redo waiting on an explicit decision for drafts it would retire.
    history_drafts_pending: Option<HistoryNavigation>,
    /// A delete waiting on an explicit decision for the targets' changed drafts.
    delete_drafts_pending: Option<DeleteDraftIntent>,
    /// A recovered document must first be published at a new, unused path.
    recovered_copy: bool,
    ui_scale: f32,
    screenshot: Option<PathBuf>,
    started: Instant,
    screenshot_requested: bool,
    suppress_history: bool,
    history_restored_this_frame: bool,
    replaced_document_this_frame: bool,
    /// Cluster definition waiting for a `.morphpart` file name.
    part_target: Option<u64>,
    /// Offline node dictionary (F1 / ?).
    help_window: HelpWindow,
    about_open: bool,
    /// 値を見る window for the selected node.
    values_open: bool,
    /// File import node waiting for the picker.
    import_target: Option<NodeId>,
    /// Node whose output wire was dropped on empty canvas; the search connects to it.
    wire_source: Option<NodeId>,
    /// Nodes added recently, shown first in the search popup.
    recent: Recent,
    /// Last successfully created node kind in this session, independent of persisted recents.
    last_added_kind: Option<NodeKind>,
    /// Highlighted row of the search popup (↑ ↓ move it, Enter adds it).
    palette_cursor: usize,
    /// Selected compatible input when a wire is dropped (Alt + ←/→ to switch).
    palette_wire_port: usize,
    /// ショートカット一覧 window (?).
    shortcuts_open: bool,
    keyboard_bindings: Bindings,
    /// Search text used only by the read-only shortcut help.
    shortcuts_search: String,
    /// Selected theme (saved in the settings file).
    theme_mode: theme::Mode,
    /// Node shelf: tabs, favourites, and the drag / Space state.
    shelf: node_shelf::Shelf,
    /// Ctrl+Shift+P operation search. Separate from the Ctrl+K node search.
    command_palette: CommandPalette,
    /// Favourites and recent nodes as last written to the settings file.
    saved_lists: node_shelf::ListPersistence,
    /// First-run guide (3 steps).
    tutorial: crate::tutorial::Tutorial,
}

impl NodesApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        open_file: Option<PathBuf>,
        screenshot: Option<PathBuf>,
    ) -> Self {
        Self::new_with_recovery_path(cc, open_file, screenshot, recovery_path())
    }

    /// `recovery_legacy` is injectable so tests can enumerate a temporary
    /// recovery directory instead of the user's application-data folder.
    fn new_with_recovery_path(
        cc: &eframe::CreationContext<'_>,
        open_file: Option<PathBuf>,
        screenshot: Option<PathBuf>,
        recovery_legacy: Option<PathBuf>,
    ) -> Self {
        // One read of the settings file for everything the constructor needs.
        let (settings, settings_warning) = ui_polish::SettingsSnapshot::load_with_warning();
        let theme_mode = ui_polish::load_theme_from(&settings);
        ui_polish::set_nav_preset(ui_polish::load_nav_preset(&settings));
        ui_polish::set_hover_labels(ui_polish::load_hover_labels(&settings));
        theme::configure(&cc.egui_ctx, theme_mode);
        theme::set_reduce_motion(&cc.egui_ctx, ui_polish::load_reduce_motion(&settings));
        let ui_scale = if screenshot.is_some() {
            1.
        } else {
            ui_polish::load_ui_scale(&settings)
        };
        cc.egui_ctx.set_zoom_factor(ui_scale);
        // The demo project is only built when no project was opened successfully.
        let mut opened = None;
        let mut file_path = None;
        let mut file_source_bytes = None;
        let mut external_open_failure = None;
        let (keyboard_bindings, mut initial_error) = Bindings::load(&settings);
        let normal_launch = open_file.is_none() && screenshot.is_none();
        if let Some(path) = open_file {
            match cold_open::load(path) {
                Ok((project, path, bytes)) => {
                    opened = Some(project);
                    file_path = Some(path);
                    file_source_bytes = Some(bytes);
                }
                Err(failure) => external_open_failure = Some(failure),
            }
        }
        let workspace_mode = WorkspaceMode::initial(
            settings.get("workspace_mode").as_deref(),
            normal_launch,
            screenshot.is_some(),
        );
        let project = opened.unwrap_or_else(|| {
            if normal_launch && workspace_mode.is_cad() {
                Project::new("新しい作品", Graph::default())
            } else {
                templates::create(0)
            }
        });
        let status_edges = statusbar_metrics::count_connections(&project.graph);
        let mut canvas = GraphCanvas::default();
        canvas.fit_requested = file_path.is_none() || screenshot.is_some();
        if let Some(n) = project
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Vase)
        {
            canvas.select_only(n.id);
        }
        // Offer recovery after every interactive launch, including one that
        // opened a project file. The dialog is explicit: the opened document
        // stays in place until the user chooses a snapshot, and the original
        // file is never modified by recovery.
        let recovery = if screenshot.is_none() {
            match recovery_legacy
                .map(|path| persistence::list_recovery_paths(&path))
                .transpose()
            {
                Ok(paths) => paths.unwrap_or_default(),
                Err(error) => {
                    initial_error.get_or_insert(error);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let (favorites, recent, saved_lists) =
            node_shelf::restore_lists(&settings, ui_polish::load_favorites);
        let show_tutorial = normal_launch && !workspace_mode.is_cad();
        let layout = if screenshot.is_some() {
            (true, true, true)
        } else {
            Self::workspace_layout_from(&settings, workspace_mode)
        };
        let mut app = Self {
            edits: EditTracker::new(&project),
            saved_document: Some(project.clone()),
            project,
            cad_object_list: Default::default(),
            history: History::default(),
            canvas,
            cluster_editor: cluster_editor::ClusterEditor::default(),
            viewport: Viewport::default().with_view_cube(ui_polish::load_view_cube(&settings)),
            work_plane: work_plane_ui::Panel::default(),
            worker: Worker::new(cc.egui_ctx.clone()),
            evaluation: None,
            evaluation_serial: 0,
            document_generation: 0,
            preview_cache: None,
            layers: layers::Layers::default(),
            temporary_preview_cache: None,
            diagnostics: None,
            diagnostics_window: DiagnosticsWindow::default(),
            performance: laptop_perf::Panel::default(),
            document_epoch: 0,
            control_panel: ControlPanelWindow::default(),
            evolution_panel: evolution_ui::Panel::default(),
            study_window: design_study::StudyWindow::default(),
            revision: 0,
            result_revision: u64::MAX,
            in_flight: None,
            pending_compute: true,
            worker_failed: false,
            last_submit: Instant::now() - Duration::from_secs(1),
            timeline: Timeline::default(),
            timeline_open: false,
            file_path,
            recent_projects: crate::recent_projects_ui::RecentProjects::load(
                &settings,
                screenshot.is_none(),
            ),
            file_source_bytes,
            external_open_failure,
            project_open_failure: None,
            file_picker: None,
            after_save: None,
            dirty: false,
            status_edges,
            status_errors: 0,
            project_properties_name: None,
            search: String::new(),
            palette_query: String::new(),
            palette_ime: false,
            library_filter: 0,
            show_library: layout.0,
            workspace_mode,
            cad_workspace: cad_workspace::CadWorkspace::default(),
            show_workspace: layout.1,
            sidebar_widths: Default::default(),
            show_inspector: layout.2,
            cad_object_selection: BTreeSet::new(),
            focus_mode: false,
            saved_workspace: layout,
            workspace_layouts: BTreeMap::new(),
            clipboard: GraphClipboard::default(),
            clipboard_marker: None,
            library_purpose: None,
            palette_open: false,
            palette_focus: false,
            find_open: false,
            find_query: String::new(),
            find_cursor: 0,
            find_focus: false,
            find_ime: false,
            palette_position: [0., 0.],
            template_open: false,
            new_project_open: false,
            help_open: false,
            manual_open: false,
            gcode: GcodeDialog::default(),
            printer_link: Default::default(),
            gcode_node: None,
            cage_edit: Default::default(),
            cad_commands: Default::default(),
            step_export: None,
            pending_3dm_export: None,
            partial_3dm_notices: Vec::new(),
            partial_3dm_notice_open: false,
            stl_export: StlExportUi::new(),
            toast: toast::ToastQueue::default(),
            confirm_action: None,
            allow_close: false,
            preview_mode: 0,
            preview_revision: None,
            gui_ipc: None,
            last_autosave: Instant::now() - Duration::from_secs(20),
            recovery,
            recovery_inspection: None,
            recovery_slot: None,
            oversized_pending: None,
            changed_drafts_pending: None,
            history_drafts_pending: None,
            delete_drafts_pending: None,
            recovered_copy: false,
            ui_scale,
            screenshot,
            started: Instant::now(),
            screenshot_requested: false,
            suppress_history: false,
            history_restored_this_frame: false,
            replaced_document_this_frame: false,
            part_target: None,
            help_window: HelpWindow::default(),
            about_open: false,
            values_open: false,
            import_target: None,
            wire_source: None,
            recent,
            last_added_kind: None,
            palette_cursor: 0,
            palette_wire_port: 0,
            shortcuts_open: false,
            keyboard_bindings,
            shortcuts_search: String::new(),
            theme_mode,
            shelf: node_shelf::Shelf::new(favorites, &settings),
            saved_lists,
            command_palette: CommandPalette::default(),
            tutorial: crate::tutorial::Tutorial::first_run_from(show_tutorial, &settings),
        };
        app.canvas.hide_grid = settings.get("grid").is_some_and(|v| v == "off");
        app.canvas.wire_focus = settings
            .get("wire_focus")
            .and_then(|v| crate::canvas::WireFocus::parse(&v))
            .unwrap_or_default();
        if let Some(path) = app.file_path.clone() {
            app.record_recent_project(&path);
        }
        match (settings_warning, initial_error) {
            (Some(warning), Some(error)) => app.notify(format!("{warning}\n{error}"), true),
            (Some(warning), None) => app.notify(warning, true),
            (None, Some(error)) => app.notify(error, true),
            (None, None) => {}
        }
        app
    }
    fn record_recent_project(&mut self, path: &Path) {
        if let Err(error) = self.recent_projects.record(path) {
            self.notify(
                format!("作品は開きましたが、履歴を更新できません: {error}"),
                true,
            );
        }
    }
    fn notify(&mut self, message: impl Into<String>, error: bool) {
        self.toast.notify(message, error, Instant::now());
    }
    fn notify_latest_success(&mut self, message: impl Into<String>) {
        self.toast.notify_latest_success(message, Instant::now());
    }
    fn stale(&self) -> bool {
        stale_state(
            self.worker_failed,
            self.result_revision,
            self.revision,
            self.pending_compute,
        )
    }
    fn queue_compute(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.evolution_panel.invalidate();
        // Edits while an evaluation runs only mark the latest revision pending.
        // Publishing here would cancel the running snapshot on every edit.
        // Document replacement clears `in_flight` before calling this, so its
        // first edit still publishes enough to cancel the old document's work.
        if queue_publishes_latest(self.evaluation.is_some(), self.in_flight) {
            self.worker.latest.store(self.revision, Ordering::Relaxed);
        }
        self.pending_compute = !self.worker_failed;
    }
    fn compute_tick(&mut self, ctx: &egui::Context) {
        if self.worker_failed {
            return;
        }
        loop {
            match self.worker.receiver.try_recv() {
                Ok(result) => {
                    let result_was_in_flight = self.in_flight == Some(result.revision);
                    if result_was_in_flight {
                        self.in_flight = None;
                    }
                    // Keep the last accepted preview while edits coalesce, but
                    // never publish a newly completed obsolete snapshot.
                    if adoptable_result(self.revision, result.revision, result_was_in_flight) {
                        let primary_busy = ctx.input(|i| {
                            i.pointer.primary_down()
                                || i.pointer.button_released(egui::PointerButton::Primary)
                        });
                        self.cage_edit.reconcile_evaluation(
                            &self.project.graph,
                            self.evaluation.as_ref(),
                            &result.evaluation,
                            primary_busy,
                        );
                        self.status_errors = result
                            .evaluation
                            .outputs
                            .values()
                            .filter(|r| r.is_err())
                            .count();
                        self.evaluation = Some(result.evaluation);
                        self.evaluation_serial = self.evaluation_serial.wrapping_add(1);
                        self.diagnostics = Some(result.diagnostics);
                        self.performance.report = Some(result.performance);
                        self.result_revision = result.revision;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // The evaluator thread is gone for good (e.g. a node panicked).
                // Do not keep a spinner running or retry every frame.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.mark_worker_failed();
                    return;
                }
            }
        }
        // Never enqueue a timer tick while ordinary work is pending or in flight.
        if self.timeline.playing() {
            if !timeline::has_live_targets(&self.project.graph) {
                self.timeline.pause();
            } else if let Some(wait) = self.timeline.auto_wait(
                !self.stale() && self.in_flight.is_none(),
                self.last_submit.elapsed(),
            ) {
                if wait.is_zero() {
                    if self.timeline.advance(Instant::now()) {
                        self.queue_compute();
                    } else if self.timeline.playing() {
                        ctx.request_repaint_after(self.timeline.auto_interval());
                    }
                } else {
                    ctx.request_repaint_after(wait);
                }
            }
        }
        if may_submit(
            self.pending_compute,
            self.in_flight,
            self.last_submit.elapsed(),
        ) {
            self.worker.latest.store(self.revision, Ordering::Relaxed);
            if self
                .worker
                .sender
                .send(ComputeRequest {
                    revision: self.revision,
                    document_generation: self.document_generation,
                    accepted_revision: self.evaluation.as_ref().map(|_| self.result_revision),
                    graph: self.timeline.snapshot(&self.project.graph),
                    performance: self.performance.settings,
                    document_epoch: self.document_epoch,
                })
                .is_ok()
            {
                self.pending_compute = false;
                self.in_flight = Some(self.revision);
                self.last_submit = Instant::now();
            } else {
                self.mark_worker_failed();
            }
        }
    }
    fn mark_worker_failed(&mut self) {
        self.timeline.pause();
        self.worker_failed = true;
        self.in_flight = None;
        self.pending_compute = false;
        self.notify(
            "計算スレッドが停止しました。作品を保存して再起動してください。",
            true,
        );
    }
    /// The G-code job a node produced, once the evaluation is up to date.
    fn gcode_node_job(&self, id: NodeId) -> Result<Arc<nodes::gcode_job::GcodeJob>, String> {
        if self.stale() {
            return Err("形状を更新中です。更新が終わってから書き出してください。".into());
        }
        let e = self.evaluation.as_ref().ok_or("計算が完了していません。")?;
        match e.outputs.get(&id) {
            Some(Ok(tree)) => nodes::gcode_nodes::first_job(tree)
                .ok_or_else(|| "Gコードがありません。上流のノードを確認してください。".to_string()),
            Some(Err(error)) => Err(error.clone()),
            None => Err("このノードの結果がまだありません。".into()),
        }
    }
    fn result_trees(&self) -> Result<Vec<Tree>, String> {
        if self.stale() {
            return Err("形状を更新中です。更新が終わってから書き出してください。".into());
        }
        let Some(e) = &self.evaluation else {
            return Err("形状の計算が完了していません。".into());
        };
        collect_export_trees(&self.project.graph, e, &self.canvas.selected)
    }
    /// Render the last adopted result even while a newer revision is pending, so
    /// a drag never blanks the scene. A completed empty/error result is Some([])
    /// and clears it. None only before any result has been adopted (initial load
    /// or document switch), which keeps the viewport's reset/previous behavior.
    fn previews(&mut self) -> Option<Arc<Vec<PreviewItem>>> {
        self.previews_for(None)
    }

    fn previews_for(&mut self, temporary: Option<NodeId>) -> Option<Arc<Vec<PreviewItem>>> {
        let Some(e) = &self.evaluation else {
            return None;
        };
        // CAD presents all preview-enabled geometry without changing the node
        // workspace's saved preview filter or falsely highlighting every object.
        let preview_mode = if self.workspace_mode.is_cad() {
            2
        } else {
            self.preview_mode
        };
        let ids: Vec<_> = match (temporary, preview_mode) {
            (Some(id), _) => vec![id],
            (None, 1) => self.canvas.selected.iter().copied().collect(),
            (None, 2) => self
                .project
                .graph
                .nodes
                .iter()
                .filter(|n| n.preview)
                .map(|n| n.id)
                .collect(),
            (None, _) => {
                let outs: Vec<_> = self
                    .project
                    .graph
                    .nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::Output)
                    .map(|n| n.id)
                    .collect();
                if outs.is_empty() {
                    self.canvas.selected.iter().copied().collect()
                } else {
                    outs
                }
            }
        };
        let key: Vec<(NodeId, bool)> = ids
            .into_iter()
            .filter(|&id| self.layers.visible(id))
            .map(|id| {
                (
                    id,
                    self.layers.selectable(id)
                        && (temporary.is_some()
                            || self.canvas.selected.contains(&id)
                            || preview_mode == 0),
                )
            })
            .collect();
        let cache_slot = if temporary.is_some() {
            &mut self.temporary_preview_cache
        } else {
            self.temporary_preview_cache = None;
            &mut self.preview_cache
        };
        if let Some(cache) = cache_slot.as_ref()
            && cache.serial == self.evaluation_serial
            && cache.key == key
        {
            return Some(Arc::clone(&cache.items));
        }
        let items: Arc<Vec<PreviewItem>> = Arc::new(
            key.iter()
                .filter_map(|&(id, selected)| {
                    e.outputs
                        .get(&id)
                        .and_then(|r| r.as_ref().ok())
                        .map(|tree| PreviewItem {
                            node_id: id,
                            tree: tree.clone(),
                            selected,
                        })
                })
                .collect(),
        );
        *cache_slot = Some(PreviewCache {
            serial: self.evaluation_serial,
            key,
            items: Arc::clone(&items),
        });
        Some(items)
    }
    fn discard_outdated_preview(&mut self) {
        // An evaluation may finish while the 3D panel is hidden. If another edit
        // is pending when it reopens, never resurrect a scene older than that
        // completed result (which may now be empty or an error).
        if self
            .preview_revision
            .is_some_and(|revision| revision != self.result_revision)
        {
            self.viewport.clear();
            self.preview_revision = None;
        }
    }
    fn fit_preview(&mut self) {
        if let Some(items) = self.previews() {
            self.viewport.fit(&items);
            if self.workspace_mode.is_cad() && self.cad_workspace.quad {
                self.cad_workspace.fit(&items);
            }
            self.preview_revision = Some(self.result_revision);
        } else {
            self.discard_outdated_preview();
            self.viewport.fit_previous();
        }
    }
    fn refresh_dirty(&mut self) {
        self.dirty = self
            .saved_document
            .as_ref()
            .is_none_or(|saved| document_changed(saved, &self.project));
    }

    fn finish_document_edits(&mut self, pointer_down: bool) -> bool {
        let suppress_checkpoint = self.suppress_history
            && (!self.history_restored_this_frame || self.replaced_document_this_frame);
        let (edited, recalculate) = self.edits.finish(
            &self.project,
            pointer_down,
            suppress_checkpoint,
            &mut self.history,
        );
        if edited || self.suppress_history {
            self.refresh_dirty();
        }
        if edited {
            // Reuse the existing edit signal; never compare or traverse the
            // complete graph solely for the status bar on an idle frame.
            self.status_edges = statusbar_metrics::count_connections(&self.project.graph);
        }
        if recalculate {
            self.queue_compute();
        }
        edited
    }

    fn save(&mut self, save_as: bool) -> bool {
        if save_as || self.file_path.is_none() {
            self.refresh_dirty();
            let suffix = if self.recovered_copy { "-復元" } else { "" };
            self.file_picker = Some(FilePicker::new(
                FileTask::Save,
                self.start_directory(),
                format!("{}{suffix}.morph", safe_name(&self.project.name)),
            ));
            return false;
        }
        let Some(path) = self.file_path.clone() else {
            return false;
        };
        self.save_to(path)
    }
    fn open_save_copy(&mut self) {
        // A copy is never the save required by a pending document departure.
        if self.after_save.is_some() || self.confirm_action.is_some() {
            return;
        }
        self.file_picker = Some(FilePicker::new(
            FileTask::SaveCopy,
            self.start_directory(),
            format!("{}-copy.morph", safe_name(&self.project.name)),
        ));
    }

    fn save_copy_to(&mut self, path: PathBuf) -> bool {
        self.save_copy_to_revision(path, None)
    }

    fn save_copy_to_revision(&mut self, path: PathBuf, approved_revision: Option<&[u8]>) -> bool {
        // Do not let a copy overwrite the currently edited document, even if
        // it was reached through a different spelling or a directory symlink.
        if self
            .file_path
            .as_ref()
            .is_some_and(|source| same_project_path(source, &path))
            || self.recovery_slot.as_ref().is_some_and(|slot| {
                same_project_path(slot.path(), &path)
                    || same_project_path(&slot.path().with_file_name("previous.morph"), &path)
            })
        {
            self.notify("コピーは別のファイル名で保存してください。", true);
            return false;
        }
        // Reuse the manual-save codec, atomic replacement and destination
        // backup, but do not change the active document, dirty flag, autosave
        // timer, history or recovery slot.
        let result = persistence::save_with_backup_checked(&path, &self.project, approved_revision)
            .map(|_| ());
        match result {
            Ok(()) => {
                self.notify(
                    "作品コピーを保存しました。編集中の作品は変更されません。",
                    false,
                );
                true
            }
            Err(error) => {
                self.notify(error, true);
                false
            }
        }
    }

    fn save_to(&mut self, path: PathBuf) -> bool {
        // A save can occur before the frame's edit tracker has run. A failed
        // write must not hide such an edit or advance the clean baseline.
        self.refresh_dirty();
        let current = self.file_path.as_ref().is_some_and(|open| {
            open == &path
                || open
                    .canonicalize()
                    .ok()
                    .zip(path.canonicalize().ok())
                    .is_some_and(|(a, b)| a == b)
        });
        let result = if self.recovered_copy {
            // A recovered snapshot publishes only to an unused path; the
            // published bytes become the new source baseline.
            persistence::save_recovered_copy(&path, &self.project)
                .and_then(|()| persistence::encode_normal_copy(&self.project))
        } else if current {
            match self.file_source_bytes.as_deref() {
                Some(bytes) => {
                    persistence::save_with_backup_checked(&path, &self.project, Some(bytes))
                }
                // A document that never had a file may still create one; an
                // existing file whose source bytes were never read is refused.
                None => match std::fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        persistence::save_with_backup_checked(&path, &self.project, None)
                    }
                    _ => Err("保存元を確認できません。別名で保存してください。".into()),
                },
            }
        } else {
            match std::fs::symlink_metadata(&path) {
                Ok(_) => persistence::load_with_bytes(&path).and_then(|(_, bytes)| {
                    persistence::save_with_backup_checked(&path, &self.project, Some(&bytes))
                }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    persistence::save_with_backup_checked(&path, &self.project, None)
                }
                Err(e) => Err(format!("保存先を確認できませんでした: {e}")),
            }
        };
        match result {
            Ok(bytes) => {
                let history_error = self.recent_projects.record(&path).err();
                self.recovered_copy = false;
                self.file_path = Some(path);
                self.saved_document = Some(self.project.clone());
                self.file_source_bytes = Some(bytes);
                self.dirty = false;
                self.last_autosave = Instant::now() - Duration::from_secs(20);
                if let Some(slot) = self.recovery_slot.take()
                    && let Err(error) = slot.clear()
                {
                    self.notify(format!("作品は保存済みですが、{error}"), true);
                } else if let Some(error) = history_error {
                    self.notify(
                        format!("作品は保存済みですが、履歴を更新できません: {error}"),
                        true,
                    );
                } else {
                    self.notify("作品を保存しました", false);
                }
                true
            }
            Err(e) => {
                self.notify(e, true);
                false
            }
        }
    }
    fn finish_save_picker(&mut self, path: PathBuf, ctx: &egui::Context) {
        let action = self.after_save.take();
        if self.save_to(path) {
            if let Some(action) = action {
                self.perform(action, ctx);
            }
        } else if let Some(action) = action {
            self.confirm_action = Some(action);
        }
    }

    fn has_oversized_drafts(&self, ctx: &egui::Context) -> bool {
        crate::gcode_ui::oversized_script_draft_count(ctx, &self.project.graph) > 0
            || crate::script_ui::oversized_script_draft_count(ctx, &self.project.graph) > 0
    }

    fn has_changed_script_drafts(&self, ctx: &egui::Context) -> bool {
        crate::gcode_ui::changed_script_draft_count(ctx) > 0
            || crate::script_ui::changed_script_draft_count(ctx) > 0
    }

    fn peek_history_target(&self, direction: HistoryNavigation) -> Option<Project> {
        match direction {
            HistoryNavigation::Undo => self.history.peek_undo(),
            HistoryNavigation::Redo => self.history.peek_redo(),
        }
    }

    /// True when moving to `target` would make a changed Script or G-code
    /// draft unusable. Only the same node, kind, and saved source may keep it.
    fn history_retires_script_drafts(&self, ctx: &egui::Context, target: &Project) -> bool {
        crate::gcode_ui::affected_script_draft_count(ctx, &self.project.graph, &target.graph) > 0
            || crate::script_ui::affected_script_draft_count(
                ctx,
                &self.project.graph,
                &target.graph,
            ) > 0
    }

    /// Modals that own the frame regardless of draft decisions: the unsaved
    /// confirmation, Save As outcome, recovery prompt and the like.
    fn base_modal_blocks(&self) -> bool {
        self.confirm_action.is_some()
            || self.after_save.is_some()
            || self.new_project_open
            || self.project_properties_name.is_some()
            || !self.recovery.is_empty()
            || self.file_picker.is_some()
    }

    fn existing_modal_blocks_history(&self) -> bool {
        self.base_modal_blocks()
            || self.oversized_pending.is_some()
            || self.changed_drafts_pending.is_some()
    }

    fn delete_blocked_by_modal(&self) -> bool {
        self.departure_modal_active()
            || self.new_project_open
            || self.project_properties_name.is_some()
            || !self.recovery.is_empty()
    }

    fn block_history_for_drafts(
        &mut self,
        ctx: &egui::Context,
        direction: HistoryNavigation,
    ) -> bool {
        if self.history_drafts_pending.is_some() {
            return true;
        }
        if !self.has_changed_script_drafts(ctx) {
            return false;
        }
        let Some(target) = self.peek_history_target(direction) else {
            return false;
        };
        if !self.history_retires_script_drafts(ctx, &target) {
            return false;
        }
        self.history_drafts_pending = Some(direction);
        ctx.request_repaint();
        true
    }

    fn block_for_oversized_drafts(&mut self, ctx: &egui::Context, intent: DraftIntent) -> bool {
        if self.oversized_pending.is_some() {
            return true;
        }
        if !self.has_oversized_drafts(ctx) {
            return false;
        }
        self.oversized_pending = Some(intent);
        // The dialog is painted earlier in this frame; ask for the next paint.
        ctx.request_repaint();
        true
    }

    /// Stop a departure on drafts that survived `apply_departing_script_drafts`:
    /// a changed base or a missing node makes them unappliable, so replacing or
    /// closing would silently drop the user's text. Only an explicit discard
    /// may give them up; returning to the editor keeps them.
    fn block_for_changed_drafts(&mut self, ctx: &egui::Context, intent: DraftIntent) -> bool {
        if self.changed_drafts_pending.is_some() {
            return true;
        }
        if !self.has_changed_script_drafts(ctx) {
            return false;
        }
        self.changed_drafts_pending = Some(intent);
        ctx.request_repaint();
        true
    }

    fn save_with_drafts(&mut self, save_as: bool, ctx: &egui::Context) -> bool {
        self.apply_departing_script_drafts(ctx);
        if self.block_for_oversized_drafts(
            ctx,
            DraftIntent::Save {
                save_as,
                then: None,
            },
        ) {
            return false;
        }
        self.save(save_as)
    }

    fn save_before_pending_action(&mut self, action: PendingAction, ctx: &egui::Context) {
        self.apply_departing_script_drafts(ctx);
        if self.block_for_oversized_drafts(
            ctx,
            DraftIntent::Save {
                save_as: false,
                then: Some(action.clone()),
            },
        ) {
            return;
        }
        if self.block_for_changed_drafts(
            ctx,
            DraftIntent::Save {
                save_as: false,
                then: Some(action.clone()),
            },
        ) {
            return;
        }
        if self.save(false) {
            self.perform(action, ctx);
        } else if self.file_picker.is_some() {
            self.after_save = Some(action);
        } else {
            self.confirm_action = Some(action);
        }
    }

    fn apply_departing_script_drafts(&mut self, ctx: &egui::Context) {
        let mut changed = crate::gcode_ui::apply_valid_script_drafts(ctx, &mut self.project.graph);
        changed |= crate::script_ui::apply_valid_script_drafts(ctx, &mut self.project.graph);
        if changed {
            self.dirty = true;
            self.queue_compute();
        }
    }

    // A confirmation or Save As picker owns its original departure. In
    // particular, an OS close or file drop must not install a second action
    // behind that modal (which could later discard a different document).
    fn departure_modal_active(&self) -> bool {
        self.confirm_action.is_some()
            || self.after_save.is_some()
            || self.oversized_pending.is_some()
            || self.changed_drafts_pending.is_some()
            || self.history_drafts_pending.is_some()
            || self.delete_drafts_pending.is_some()
            || self
                .file_picker
                .as_ref()
                .is_some_and(|picker| picker.task == FileTask::Save)
    }

    fn request(&mut self, action: PendingAction, ctx: &egui::Context) {
        if self.departure_modal_active() {
            return;
        }
        self.new_project_open = false;
        self.apply_departing_script_drafts(ctx);
        if self.has_oversized_drafts(ctx) {
            self.block_for_oversized_drafts(ctx, DraftIntent::Departure(action));
            return;
        }
        if self.block_for_changed_drafts(ctx, DraftIntent::Departure(action.clone())) {
            return;
        }
        // Menus, commands and drops can request departure before finish().
        self.refresh_dirty();
        if self.dirty {
            self.confirm_action = Some(action);
        } else {
            self.perform(action, ctx);
        }
    }
    fn perform(&mut self, action: PendingAction, ctx: &egui::Context) {
        let start_mode = match &action {
            PendingAction::NewInWorkspace(mode) => Some(*mode),
            _ => None,
        };
        let new = match action {
            PendingAction::New | PendingAction::NewInWorkspace(_) => {
                Some((Project::new("新しい作品", Graph::default()), None, None))
            }
            PendingAction::Template(index) => Some((templates::create(index), None, None)),
            PendingAction::Open(path) => match persistence::load_with_bytes(&path) {
                Ok((p, bytes)) => Some((p, Some(path), Some(bytes))),
                Err(e) => {
                    self.project_open_failure = Some(project_open_error::Failure::new(&path, &e));
                    None
                }
            },
            PendingAction::Exit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                None
            }
        };
        if let Some((project, path, source)) = new {
            self.install_document(project, path, false, ctx);
            self.file_source_bytes = source;
            if let Some(mode) = start_mode {
                self.focus_mode = false;
                self.switch_workspace(mode);
            }
        }
    }

    /// Install a successfully opened, created or recovered document. Only
    /// called after a successful replacement, not on undo/redo, failed opens,
    /// or ordinary evaluation revisions. Every document-owned CPU cache and
    /// pending target is retired here, even when its window is hidden.
    fn install_document(
        &mut self,
        project: Project,
        path: Option<PathBuf>,
        recovered: bool,
        ctx: &egui::Context,
    ) {
        crate::gcode_ui::script_project_changed(ctx);
        crate::script_ui::script_project_changed(ctx);
        self.replaced_document_this_frame = true;
        self.study_window = Default::default();
        // An unaccepted picker or pending target still references the
        // outgoing document. An accepted 3DM export owns its snapshot and may
        // finish independently.
        self.file_picker = None;
        self.after_save = None;
        self.confirm_action = None;
        // Pending draft dialogs belong to the outgoing document. Direct
        // replacement is not reachable while they are active through the
        // normal UI, but install must never carry that state to a new document.
        self.oversized_pending = None;
        self.changed_drafts_pending = None;
        self.delete_drafts_pending = None;
        self.history_drafts_pending = None;
        self.gcode_node = None;
        self.step_export = None;
        self.part_target = None;
        self.import_target = None;
        self.gcode.project_changed();
        self.project = project;
        self.layers = layers::Layers::default();
        self.timeline = Timeline::default();
        self.timeline_open = false;
        self.document_generation = self.document_generation.wrapping_add(1);
        self.cluster_editor.clear();
        self.status_edges = statusbar_metrics::count_connections(&self.project.graph);
        self.project_properties_name = None;
        // A recovered snapshot's first save must publish to an unused path.
        self.recovered_copy = recovered;
        self.cad_object_list = Default::default();
        self.cad_object_selection.clear();
        self.file_path = path;
        // Callers that opened a file record its source bytes afterwards.
        self.file_source_bytes = None;
        self.project_open_failure = None;
        if !recovered && let Some(path) = self.file_path.clone() {
            self.record_recent_project(&path);
        }
        self.dirty = recovered;
        // A recovered snapshot has no saved baseline until it is saved again.
        self.saved_document = (!recovered).then(|| self.project.clone());
        self.stl_export.project_changed();
        self.tutorial.project_changed();
        // Keep the private clipboard across document replacement.
        self.wire_source = None;
        self.palette_open = false;
        self.command_palette.close();
        // Preserve the departing document's recovery file, but not its slot.
        self.recovery_slot = None;
        self.last_autosave = Instant::now() - Duration::from_secs(20);
        self.history = History::default();
        self.edits = EditTracker::new(&self.project);
        self.suppress_history = true;
        self.canvas.project_changed(&self.project.graph, ctx);
        self.cage_edit = Default::default();
        self.canvas.fit_requested = !recovered && self.file_path.is_none();
        self.viewport = Viewport::default().with_view_cube(self.viewport.view_cube_enabled());
        self.work_plane = work_plane_ui::Panel::default();
        self.cad_workspace.reset_views();
        self.preview_revision = None;
        self.evaluation = None;
        self.status_errors = 0;
        // The next queue_compute must publish the new revision even though
        // the old document may still have a snapshot in flight.
        self.in_flight = None;
        self.evaluation_serial = self.evaluation_serial.wrapping_add(1);
        self.preview_cache = None;
        self.temporary_preview_cache = None;
        self.diagnostics = None;
        self.diagnostics_window.project_changed();
        self.diagnostics_window.reset_debugger();
        self.performance.report = None;
        // The worker clears its evaluator cache on the first request of a
        // new epoch (laptop_perf::Policy::prepare).
        self.document_epoch = self.document_epoch.wrapping_add(1);
        self.queue_compute();
        if recovered {
            self.recovery.clear();
        } else {
            self.preview_mode = 0;
            if let Some(n) = self.project.graph.nodes.first() {
                self.canvas.select_only(n.id);
            }
        }
    }

    fn open_dialog(&mut self, _ctx: &egui::Context) {
        if self.departure_modal_active() {
            return;
        }
        self.file_picker = Some(FilePicker::new(
            FileTask::Open,
            self.start_directory(),
            String::new(),
        ));
    }
    fn start_directory(&self) -> PathBuf {
        self.file_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(PathBuf::from)
                    .map(|p| {
                        if p.join("Documents").is_dir() {
                            p.join("Documents")
                        } else {
                            p
                        }
                    })
            })
            .unwrap_or_else(|| PathBuf::from("."))
    }
    fn file_dialog(&mut self, ctx: &egui::Context) {
        // An unaccepted backup belongs to the document for which it was opened.
        if self
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.task == FileTask::ManualBackup)
            && (self.replaced_document_this_frame
                || self.confirm_action.is_some()
                || self.after_save.is_some()
                || ctx.input(|i| i.viewport().close_requested()))
        {
            self.file_picker = None;
            return;
        }
        let response = self
            .file_picker
            .as_mut()
            .and_then(|picker| picker.show(ctx).map(|r| (picker.task, r)));
        if let Some((task, event)) = response {
            self.file_picker = None;
            match event {
                PickerEvent::Cancelled if task == FileTask::SaveCopy => {}
                PickerEvent::Cancelled if task == FileTask::ManualBackup => {}
                PickerEvent::Cancelled => {
                    self.after_save = None;
                    self.import_target = None;
                    self.step_export = None;
                    self.stl_export.cancel_picker();
                }
                PickerEvent::ConfirmedSaveCopy { path, revision } => {
                    self.apply_departing_gcode_drafts(ctx);
                    self.save_copy_to_revision(path, Some(&revision));
                }
                PickerEvent::Chosen(path) => match task {
                    FileTask::Open => self.request(PendingAction::Open(path), ctx),
                    FileTask::SaveCopy => {
                        self.apply_departing_script_drafts(ctx);
                        self.save_copy_to(path);
                    }
                    FileTask::ManualBackup => {
                        self.apply_departing_script_drafts(ctx);
                        self.manual_backup_to(&path);
                    }
                    FileTask::Save => self.finish_save_picker(path, ctx),
                    FileTask::SavePart => {
                        let result = self
                            .part_target
                            .take()
                            .ok_or_else(|| "書き出す部品が選ばれていません。".to_string())
                            .and_then(|id| cluster::save_part(&path, &self.project.graph, id));
                        match result {
                            Ok(()) => self.notify("部品を書き出しました", false),
                            Err(e) => self.notify(e, true),
                        }
                    }
                    FileTask::LoadPart => self.load_part_from(&path),
                    FileTask::ImportMesh | FileTask::ImportStep | FileTask::Import3dmBrep => {
                        let Some(target) = self.import_target.take() else {
                            self.notify("再指定するノードが見つかりません。", true);
                            return;
                        };
                        let kind = match task {
                            FileTask::ImportStep => NodeKind::ExactStepImport,
                            FileTask::Import3dmBrep => NodeKind::Exact3dmImport,
                            _ => NodeKind::ImportMesh,
                        };
                        self.set_import_file(&path, kind, Some(target), None);
                    }
                    FileTask::ExportStep => {
                        let result = self
                            .step_export
                            .take()
                            .ok_or_else(|| "書き出すノードが選ばれていません。".to_string())
                            .and_then(|(id, revision)| self.save_step(&path, id, revision));
                        match result {
                            Ok(bytes) => {
                                self.notify(format!("STEP を保存しました（{bytes} バイト）"), false)
                            }
                            Err(e) => self.notify(e, true),
                        }
                    }
                    FileTask::Export3dm => match self.stage_3dm_export(path) {
                        Ok(()) => {
                            self.notify("3DM を書き出しています…", false);
                            ctx.request_repaint();
                        }
                        Err(error) => self.notify(error, true),
                    },
                    FileTask::ExportGcode if self.gcode_node.is_some() => {
                        let id = self.gcode_node.take();
                        let result = id
                            .ok_or_else(|| "書き出すノードが選ばれていません。".to_string())
                            .and_then(|id| self.gcode_node_job(id))
                            .and_then(|job| nodes::gcode_nodes::write_job(&path, &job));
                        match result {
                            Ok(s) => self.notify(
                                format!(
                                    "G-code を書き出しました（約 {:.0} 分・{:.1} m）",
                                    s.seconds / 60.0,
                                    s.filament_mm / 1000.0
                                ),
                                false,
                            ),
                            Err(e) => self.notify(e, true),
                        }
                    }
                    FileTask::ExportGcode => {
                        let settings = self.gcode.settings().clone();
                        let result = self
                            .result_trees()
                            .and_then(|trees| gcode::export(&path, &trees, &settings));
                        match result {
                            Ok(r) => self.notify(
                                format!(
                                    "G-code を書き出しました（約 {:.0} 分・{:.1} m）",
                                    r.print_seconds / 60.0,
                                    r.filament_mm / 1000.0
                                ),
                                false,
                            ),
                            Err(e) => self.notify(e, true),
                        }
                    }
                    FileTask::ExportStl
                    | FileTask::ExportObj
                    | FileTask::ExportPly
                    | FileTask::ExportGltf
                    | FileTask::ExportGlb
                    | FileTask::ExportThreeMf => {
                        let sources = self.stl_sources();
                        self.stl_export.finish_picker(&sources, &path);
                        self.flush_stl_notice();
                    }
                    FileTask::PickSlicer => {
                        self.stl_export.set_slicer(path);
                        self.flush_stl_notice();
                    }
                },
            }
        }
    }
    fn stage_3dm_export(&mut self, path: PathBuf) -> Result<(), String> {
        // A drop or widget edit can change the graph before the end-of-frame
        // edit tracker queues its revision. Do not capture earlier geometry.
        if !same_calculation(&self.edits.previous.graph, &self.project.graph) {
            return Err("形状を更新中です。更新が終わってから書き出してください。".into());
        }
        let scene = self
            .result_trees()
            .and_then(|trees| nodes::export_3dm::SceneSelection::from_trees(&trees))?;
        self.pending_3dm_export = Some((path, scene));
        Ok(())
    }

    fn finish_pending_3dm_export(&mut self) {
        let Some((path, scene)) = self.pending_3dm_export.take() else {
            return;
        };
        match scene.write(&path) {
            Ok((bytes, summary)) => {
                let mut message = format!(
                    "3DM に書き出しました（メッシュ {} 件・B-rep {} 件・{bytes} バイト）",
                    summary.meshes_written, summary.breps_written
                );
                if summary.meshes_skipped > 0 {
                    message.push_str(&format!(
                        "。メッシュ {} 件を省略しました",
                        summary.meshes_skipped
                    ));
                }
                if summary.breps_skipped > 0 {
                    message.push_str(&format!(
                        "。B-rep {} 件を省略しました",
                        summary.breps_skipped
                    ));
                }
                for warning in &summary.warnings {
                    message.push(' ');
                    message.push_str(warning);
                }
                let partial = summary.meshes_skipped > 0
                    || summary.breps_skipped > 0
                    || !summary.warnings.is_empty();
                self.partial_3dm_notices
                    .retain(|(reported, _)| reported != &path);
                if partial {
                    self.partial_3dm_notices.push((path, message));
                    self.partial_3dm_notice_open = true;
                    self.toast
                        .remove_message("3DM を書き出しています…", Instant::now());
                } else {
                    if self.partial_3dm_notices.is_empty() {
                        self.partial_3dm_notice_open = false;
                    }
                    self.notify(message, false);
                }
            }
            Err(error) => self.notify(error, true),
        }
    }
    fn save_step(&self, path: &Path, id: NodeId, revision: u64) -> Result<usize, String> {
        if self.stale()
            || self.revision != revision
            || !same_calculation(&self.edits.previous.graph, &self.project.graph)
        {
            return Err("形状が更新されました。計算が終わってから保存し直してください。".into());
        }
        let evaluation = self.evaluation.as_ref().ok_or("計算が完了していません。")?;
        let node = self
            .project
            .graph
            .node(id)
            .ok_or("STEP 書き出しノードが見つかりません。")?;
        nodes::nurbs_nodes::write_step(path, node, evaluation)
    }

    /// Points an existing import node at its file. A targetless geometry drop
    /// creates a node; a stale explicit target must not create one.
    fn set_import_file(
        &mut self,
        path: &Path,
        kind: NodeKind,
        target: Option<NodeId>,
        at: Option<[f32; 2]>,
    ) {
        let Some(text) = path.to_str().map(str::to_owned) else {
            self.notify(
                "ファイル名を文字として読めませんでした。英数字の名前に変えてから選び直してください。",
                true,
            );
            return;
        };
        if text.len() > nodes::script::MAX_SCRIPT_BYTES {
            self.notify(
                "ファイルのパスが長すぎます。フォルダーを近くへ移すか、名前を短くしてください。",
                true,
            );
            return;
        }
        let valid_target =
            target.filter(|id| self.project.graph.node(*id).is_some_and(|n| n.kind == kind));
        if target.is_some() && valid_target.is_none() {
            self.notify("再指定するノードが見つかりません。", true);
            return;
        }
        let id = match valid_target {
            Some(id) => id,
            None => {
                let at = at.unwrap_or_else(|| self.canvas.center_for_add(&self.project));
                match self.project.graph.add(kind, at) {
                    Ok(id) => {
                        self.canvas.select_only(id);
                        id
                    }
                    Err(e) => {
                        self.notify(e, true);
                        return;
                    }
                }
            }
        };
        if let Some(node) = self.project.graph.node_mut(id) {
            // Dropping a project later in this frame must see the import as
            // unsaved, before the end-of-frame tracker records its undo entry.
            self.dirty |= valid_target.is_none() || node.script != text;
            node.script = text;
        }
        self.notify(
            format!("「{}」にファイルを設定しました", kind.spec().label),
            false,
        );
    }

    fn add_node(&mut self, kind: NodeKind, position: Option<[f32; 2]>) {
        // A wire dropped on the canvas takes precedence over the selection.
        let wire = self.wire_source.take();
        // Avoid cloning a graph of thousands of nodes just to insert one wire.
        // Graph::connect validates before mutation; a failed new node can be removed.
        let wire_next_id = self.project.graph.next_id;
        let selected = self.canvas.selected.iter().next_back().copied();
        let at = position.unwrap_or_else(|| {
            selected
                .and_then(|id| self.project.graph.node(id))
                .map(|n| [n.position[0] + 280., n.position[1] + 40.])
                .unwrap_or_else(|| self.canvas.center_for_add(&self.project))
        });
        match self.project.graph.add(kind, at) {
            Ok(id) => {
                if let Some(source) = wire {
                    let output = ui_polish::wire_output_type(&self.project.graph, source);
                    let chosen_port = output.and_then(|t| {
                        ui_polish::compatible_inputs(kind, t)
                            .get(self.palette_wire_port)
                            .map(|input| input.key)
                    });
                    match chosen_port {
                        Some(key) => {
                            if let Err(e) = self.project.graph.connect(source, id, key) {
                                // Keep a wire-drop operation transactional: never leave a half-added node.
                                self.project.graph.remove(id);
                                self.project.graph.next_id = wire_next_id;
                                self.notify(e, true);
                                self.palette_open = false;
                                return;
                            }
                        }
                        None => {
                            self.project.graph.remove(id);
                            self.project.graph.next_id = wire_next_id;
                            self.notify(
                                "接続できる入力がありません。別のノードを選んでください。",
                                true,
                            );
                            self.palette_open = false;
                            return;
                        }
                    }
                } else if let Some(source) = selected {
                    let output = self
                        .project
                        .graph
                        .node(source)
                        .map(|n| n.kind.spec().output);
                    if let Some(port) =
                        kind.spec().inputs.iter().find(|s| {
                            s.default.is_none() && output.is_some_and(|t| s.kind.accepts(t))
                        })
                    {
                        let _ = self.project.graph.connect(source, id, port.key);
                    }
                }
                self.recent.record(kind);
                if let Err(e) = self.recent.save_frequency() {
                    self.notify(e, true);
                }
                self.shelf.record_usage(kind);
                self.last_added_kind = Some(kind);
                self.canvas.select_only(id);
                self.palette_open = false;
                self.palette_query.clear();
                self.notify(format!("「{}」を追加しました", kind.spec().label), false);
            }
            Err(e) => self.notify(e, true),
        }
    }
    /// Node shelf strip above the canvas (see `node_shelf.rs`).
    fn shelf_panel(&mut self, ctx: &egui::Context) {
        let selected = if self.canvas.selected.len() == 1 {
            self.canvas.selected.iter().next().copied()
        } else {
            None
        };
        let selected = selected.and_then(|id| {
            self.project
                .graph
                .node(id)
                .map(|n| (id, n.kind.spec().output))
        });
        if self.file_picker.is_some() {
            self.shelf.cover_with_file_picker_once();
        }
        let Some(action) = self.shelf.show(
            ctx,
            self.recent.kinds(),
            selected,
            self.workspace_mode.recommendation_purpose(),
            self.canvas.last_rect,
        ) else {
            return;
        };
        match action {
            ShelfAction::Add(kind) => match selected {
                Some((source, output)) if node_shelf::first_input_accepts(kind, output) => {
                    self.add_suggestion(source, kind)
                }
                _ => self.add_node(kind, None),
            },
            ShelfAction::Suggest(source, kind) => self.add_suggestion(source, kind),
        }
    }
    /// Adds a node after `source` and connects it to the first input (shelf and suggestions).
    fn add_suggestion(&mut self, source: NodeId, kind: NodeKind) {
        match node_shelf::add_suggested(&mut self.project.graph, source, kind) {
            Ok(id) => {
                self.recent.record(kind);
                if let Err(e) = self.recent.save_frequency() {
                    self.notify(e, true);
                }
                self.shelf.record_usage(kind);
                self.last_added_kind = Some(kind);
                self.canvas.select_only(id);
                self.notify(
                    format!("「{}」を追加して線をつなぎました", kind.spec().label),
                    false,
                );
            }
            Err(e) => self.notify(e, true),
        }
    }
    /// Adds a dropped node exactly where it was released, without connecting it.
    fn add_node_at(&mut self, kind: NodeKind, at: [f32; 2]) {
        match self.project.graph.add(kind, at) {
            Ok(id) => {
                self.recent.record(kind);
                if let Err(e) = self.recent.save_frequency() {
                    self.notify(e, true);
                }
                self.shelf.record_usage(kind);
                self.last_added_kind = Some(kind);
                self.canvas.select_only(id);
                self.notify(format!("「{}」を配置しました", kind.spec().label), false);
            }
            Err(e) => self.notify(e, true),
        }
    }
    /// Repeat the last successful node creation, without copying its values or wiring.
    fn repeat_last_add(&mut self) {
        if self.canvas.connecting.is_some() {
            return;
        }
        let Some(kind) = self.last_added_kind else {
            self.notify("先にノードを追加してください", false);
            return;
        };
        let at = self
            .canvas
            .selected
            .iter()
            .next_back()
            .and_then(|id| self.project.graph.node(*id))
            .map(|n| [n.position[0] + 280., n.position[1] + 40.])
            .unwrap_or_else(|| self.canvas.center_for_add(&self.project));
        self.add_node_at(kind, at);
    }
    /// Where a keyboard-opened search puts its node: under the pointer on the canvas, else the centre.
    fn palette_anchor(&self, ctx: &egui::Context) -> [f32; 2] {
        node_shelf::pointer_in(ctx, self.canvas.last_rect)
            .and_then(|p| self.canvas.world_at(&self.project, p))
            .unwrap_or_else(|| self.canvas.center_for_add(&self.project))
    }
    /// Writes favourites and recent nodes to the settings file when they change.
    fn persist_shelf_lists(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if let Some(error) = self.saved_lists.flush(
            self.shelf.favorites(),
            self.recent.kinds(),
            Instant::now(),
            close_requested,
            node_shelf::save_lists,
        ) {
            self.notify(error, true);
        }
        if let Some(delay) = self.saved_lists.retry_delay(Instant::now()) {
            ctx.request_repaint_after(delay);
        }
    }
    fn group_selected(&mut self) {
        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
        let name = format!("部品 {}", self.project.graph.clusters.len() + 1);
        let result = cluster::group_nodes_in_project(&mut self.project, &ids, &name);
        match result {
            Ok(id) => {
                self.canvas.select_only(id);
                self.notify("選択したノードを 1 つの部品にまとめました", false);
            }
            Err(e) => self.notify(e, true),
        }
    }
    fn load_part_from(&mut self, path: &Path) {
        let at = self.canvas.center_for_add(&self.project);
        let result = persistence::commit_candidate(
            &mut self.project,
            "部品を読み込めません",
            "読み込む部品を小さくするか、大きな値を削除してから再試行してください。",
            |candidate| {
                let def_id = cluster::load_part(path, &mut candidate.graph)?;
                cluster::instantiate(&mut candidate.graph, def_id, at)
            },
        );
        match result {
            Ok(id) => {
                self.canvas.select_only(id);
                self.notify("部品を読み込みました", false);
            }
            Err(e) => self.notify(e, true),
        }
    }
    fn add_part_instance(&mut self, def_id: u64, looped: bool) {
        let at = self.canvas.center_for_add(&self.project);
        let (action, advice) = if looped {
            (
                "部品を反復追加できません",
                "追加する部品を減らすか、大きな値を削除してから再試行してください。",
            )
        } else {
            (
                "部品を追加できません",
                "追加する部品を減らすか、大きな値を削除してから再試行してください。",
            )
        };
        let result =
            persistence::commit_candidate(&mut self.project, action, advice, |candidate| {
                if looped {
                    cluster::instantiate_loop(&mut candidate.graph, def_id, at)
                } else {
                    cluster::instantiate(&mut candidate.graph, def_id, at)
                }
            });
        match result {
            Ok(id) => self.canvas.select_only(id),
            Err(e) => self.notify(e, true),
        }
    }
    fn part_action(&mut self, action: crate::script_ui::PartAction) {
        use crate::script_ui::PartAction;
        match action {
            PartAction::Add(def_id) => self.add_part_instance(def_id, false),
            PartAction::AddLoop(def_id) => self.add_part_instance(def_id, true),
            PartAction::Export(def_id) => {
                let name = self
                    .project
                    .graph
                    .clusters
                    .iter()
                    .find(|d| d.id == def_id)
                    .map(|d| safe_name(&d.name))
                    .unwrap_or_else(|| "部品".into());
                self.part_target = Some(def_id);
                self.file_picker = Some(FilePicker::new(
                    FileTask::SavePart,
                    self.start_directory(),
                    format!("{name}.morphpart"),
                ));
            }
            PartAction::Import => {
                self.file_picker = Some(FilePicker::new(
                    FileTask::LoadPart,
                    self.start_directory(),
                    String::new(),
                ));
            }
        }
    }
    fn delete_selected(&mut self, ctx: &egui::Context) {
        self.delete_nodes(None, ctx);
    }
    fn delete_nodes(&mut self, clicked: Option<NodeId>, ctx: &egui::Context) {
        if self.delete_blocked_by_modal() {
            return;
        }
        let targets = if let Some(id) = clicked {
            BTreeSet::from([id])
        } else {
            self.canvas.selected.clone()
        };
        if targets.is_empty() {
            return;
        }
        let gcode =
            crate::gcode_ui::changed_script_draft_ids_for_nodes(ctx, &self.project.graph, &targets);
        let script = crate::script_ui::changed_script_draft_ids_for_nodes(
            ctx,
            &self.project.graph,
            &targets,
        );
        if !gcode.is_empty() || !script.is_empty() {
            self.delete_drafts_pending = Some(DeleteDraftIntent {
                targets,
                gcode: gcode.len(),
                script: script.len(),
            });
            ctx.request_repaint();
            return;
        }
        self.delete_nodes_now(ctx, &targets);
    }
    fn delete_nodes_now(&mut self, ctx: &egui::Context, targets: &BTreeSet<NodeId>) {
        // `nodes_deleted` clears canvas gestures and selection for atomicity.
        // Keep any unrelated nodes that were selected while a frozen delete
        // confirmation targeted only other nodes.
        let surviving_selection: BTreeSet<NodeId> = self
            .canvas
            .selected
            .iter()
            .copied()
            .filter(|id| !targets.contains(id))
            .collect();
        match Self::apply_canvas_delete_ids(&mut self.project.graph, &mut self.canvas, targets) {
            Ok(true) => {
                self.canvas.selected = surviving_selection
                    .into_iter()
                    .filter(|&id| self.project.graph.node(id).is_some())
                    .collect();
                if self
                    .wire_source
                    .is_some_and(|id| self.project.graph.node(id).is_none())
                {
                    self.wire_source = None;
                    self.palette_open = false;
                }
                // A deleted node (or a surviving dependent) may still be in the
                // adopted result. Do not show it or accept a pre-delete snapshot.
                self.evaluation = None;
                self.evaluation_serial = self.evaluation_serial.wrapping_add(1);
                self.diagnostics = None;
                self.preview_cache = None;
                self.preview_revision = None;
                self.cage_edit = Default::default();
                self.viewport.cage_overlay = None;
                self.viewport.cage_events.clear();
                let _ = self.viewport.take_box_selection();
                self.viewport.clear();
                // Like a document boundary, cancel the old request immediately.
                // The normal edit tracker still owns history and dirty state.
                self.in_flight = None;
                self.queue_compute();
                // Retire editor state only after the graph deletion committed.
                crate::gcode_ui::retire_script_drafts_for_nodes(ctx, targets);
                crate::script_ui::retire_script_drafts_for_nodes(ctx, targets);
            }
            Ok(false) => {}
            Err(error) => self.notify(format!("削除できません。{error}"), true),
        }
    }
    fn apply_canvas_delete(
        graph: &mut Graph,
        canvas: &mut GraphCanvas,
        clicked: Option<NodeId>,
    ) -> Result<bool, String> {
        let ids = if let Some(id) = clicked {
            BTreeSet::from([id])
        } else {
            canvas.selected.clone()
        };
        Self::apply_canvas_delete_ids(graph, canvas, &ids)
    }
    fn apply_canvas_delete_ids(
        graph: &mut Graph,
        canvas: &mut GraphCanvas,
        ids: &BTreeSet<NodeId>,
    ) -> Result<bool, String> {
        let before = graph.nodes.len();
        graph.remove_nodes_checked(ids)?;
        if graph.nodes.len() == before {
            return Ok(false);
        }
        annotations::prune(graph);
        canvas.nodes_deleted(graph);
        Ok(true)
    }
    /// Current key text for an action, shown in tooltips. Follows user rebinding.
    fn shortcut_hint(&self, action: KeyboardAction) -> String {
        self.keyboard_bindings
            .hint(action)
            .unwrap_or_else(|| "未割り当て".to_owned())
    }
    /// Suffix for a status message that says how to undo an action.
    fn undo_hint(&self, action: KeyboardAction) -> String {
        self.keyboard_bindings
            .hint(action)
            .map(|keys| format!(" · {keys} で戻せます"))
            .unwrap_or_default()
    }
    /// Apply a finished box selection from the current 3D preview, ignoring
    /// any node IDs no longer present in the graph.
    fn apply_box_selection(&mut self, selection: crate::viewport::BoxSelection) {
        let live: BTreeSet<_> = self.project.graph.nodes.iter().map(|n| n.id).collect();
        let nodes: BTreeSet<_> = selection
            .nodes
            .into_iter()
            .filter(|id| live.contains(id) && self.layers.selectable(*id))
            .collect();
        match selection.mode {
            crate::viewport::BoxSelectMode::Replace => self.canvas.selected = nodes,
            crate::viewport::BoxSelectMode::Add => self.canvas.selected.extend(nodes),
            crate::viewport::BoxSelectMode::Subtract => {
                for id in nodes {
                    self.canvas.selected.remove(&id);
                }
            }
        }
    }
    fn copy_selected(&mut self, ctx: &egui::Context) {
        let fragment = match GraphClipboard::capture(&self.project.graph, &self.canvas.selected) {
            Ok(fragment) => fragment,
            Err(error) => {
                self.notify(error, true);
                return;
            }
        };
        if !fragment.is_empty() {
            self.clipboard = fragment;
            // eframe emits Paste only when its OS clipboard contains nonempty text.
            // Put a reference marker there, never the graph or its parameters.
            static NEXT_MARKER: AtomicU64 = AtomicU64::new(0);
            let marker = format!(
                "NODES: ノードをコピーしました（アプリ内のみ） [{}-{}]",
                std::process::id(),
                NEXT_MARKER.fetch_add(1, Ordering::Relaxed),
            );
            ctx.copy_text(marker.clone());
            self.clipboard_marker = Some(marker);
            self.notify(
                format!("{} ノードをコピーしました", self.clipboard.len()),
                false,
            );
        }
    }
    fn paste_selected(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let at = self.canvas.center_for_add(&self.project);
        match self.clipboard.paste_at_project(&mut self.project, at) {
            Ok(ids) => {
                self.canvas.selected = ids;
                self.notify_latest_success(format!(
                    "{} ノードを貼り付けました",
                    self.canvas.selected.len()
                ));
            }
            Err(e) => self.notify(e, true),
        }
    }
    fn duplicate_selected(&mut self) {
        if self.canvas.selected.is_empty() {
            return;
        }
        match duplicate_selection_in_project(&mut self.project, &self.canvas.selected, [35., 40.]) {
            Ok(ids) => self.canvas.selected = ids,
            Err(e) => self.notify(e, true),
        }
    }
    fn connection_source(&self) -> Option<&Node> {
        single_connection_source(&self.project.graph, &self.canvas.selected)
    }

    fn open_connected_palette(&mut self) {
        let Some(node) = self.connection_source() else {
            self.notify(
                "有効なノードを1つ選ぶと、つなげられる処理を探せます。",
                false,
            );
            return;
        };
        let source = node.id;
        let at = [node.position[0] + 280., node.position[1] + 40.];
        self.open_palette(at, Some(source));
    }

    fn select_adjacent_node(&mut self, forward: bool) {
        let current = if self.canvas.selected.len() == 1 {
            self.canvas.selected.iter().next().copied()
        } else {
            None
        };
        if let Some(id) = adjacent_node(&self.project.graph, current, forward) {
            self.canvas.select_only(id);
        }
    }

    fn open_palette(&mut self, at: [f32; 2], source: Option<NodeId>) {
        // A canvas outcome can contain a wire drop from the same frame as a
        // deletion. Never open a connection picker for an absent source.
        if source.is_some_and(|id| self.project.graph.node(id).is_none()) {
            return;
        }
        if self.workspace_mode.is_cad() {
            return;
        }
        self.wire_source = source;
        self.palette_open = true;
        self.palette_focus = true;
        self.palette_position = at;
        self.palette_query.clear();
        self.palette_ime = false;
        self.palette_cursor = 0;
        self.palette_wire_port = 0;
    }
    fn toggle_favorite(&mut self, kind: NodeKind) {
        self.shelf.toggle(kind);
    }
    /// 「値として固定」 / 「固定を解除」 on the selection. Fixing uses each node's output from
    /// the last finished calculation and is all-or-nothing.
    fn bake_selected(&mut self, unbake: bool) {
        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
        if ids.is_empty() {
            self.notify("固定するノードを選んでください", true);
            return;
        }
        let mut candidate = self.project.graph.clone();
        if unbake {
            for id in ids {
                if let Err(e) = candidate.unbake_node(id) {
                    self.notify(e, true);
                    return;
                }
            }
            self.project.graph = candidate;
            self.notify("固定を解除しました。上流の接続を戻しました", false);
            return;
        }
        if self.stale() {
            self.notify("計算が終わってから固定してください", true);
            return;
        }
        for id in ids {
            let output = self
                .evaluation
                .as_ref()
                .and_then(|e| e.outputs.get(&id))
                .cloned();
            let tree = match output {
                Some(Ok(tree)) => tree,
                Some(Err(e)) => {
                    self.notify(e, true);
                    return;
                }
                None => {
                    self.notify("このノードの出力がありません", true);
                    return;
                }
            };
            if let Err(e) = candidate.bake_node(id, &tree) {
                self.notify(e, true);
                return;
            }
        }
        // GUI Bake is a discrete commit, so pay the whole-project checks here
        // rather than on every edit frame. Clone only the document metadata;
        // the candidate graph is moved in, not cloned again.
        let candidate_project = Project {
            schema_version: self.project.schema_version,
            name: self.project.name.clone(),
            graph: candidate,
            pan: self.project.pan,
            zoom: self.project.zoom,
            controls: self.project.controls.clone(),
            cad_scene: self.project.cad_scene.clone(),
        };
        if let Err(error) = candidate_project.validate() {
            self.notify(
                format!("固定できません。固定後の作品を検証できませんでした: {error}"),
                true,
            );
            return;
        }
        if let Err(error) = persistence::check_encoded_size(&candidate_project) {
            self.notify(
                format!(
                    "固定できません。固定後の作品ファイルが上限（8 MB）を超えるためです。固定するノードを減らすか、大きな値を削除してから再試行してください（{error}）"
                ),
                true,
            );
            return;
        }
        self.project.graph = candidate_project.graph;
        self.notify(
            "値として固定しました。上流との接続を切り離しました（Ctrl+Z で戻せます）",
            false,
        );
    }
    /// Toggle 無効 on the selection: if any selected node is on, turn all off; else on.
    fn toggle_off_selected(&mut self) {
        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
        if ids.is_empty() {
            self.notify("無効にするノードを選んでください", true);
            return;
        }
        let turn_off = ids
            .iter()
            .any(|id| self.project.graph.node(*id).is_some_and(|n| !n.off));
        for id in &ids {
            if let Some(n) = self.project.graph.node_mut(*id) {
                n.off = turn_off;
            }
        }
        self.notify(
            if turn_off {
                format!(
                    "選択したノードを無効にしました（出力なし）{}",
                    self.undo_hint(KeyboardAction::ToggleOff)
                )
            } else {
                "選択したノードを有効に戻しました".to_owned()
            },
            false,
        );
    }
    /// Ctrl+Q: show or hide the viewport preview of the selected nodes
    /// (Grasshopper's "Preview" toggle). The data is still computed.
    fn toggle_preview_selected(&mut self) {
        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
        if ids.is_empty() {
            self.notify("プレビューを切り替えるノードを選んでください", true);
            return;
        }
        let show = ids
            .iter()
            .any(|id| self.project.graph.node(*id).is_some_and(|n| !n.preview));
        for id in &ids {
            if let Some(n) = self.project.graph.node_mut(*id) {
                n.preview = show;
            }
        }
        self.notify(
            if show {
                "選択したノードのプレビューを表示します".to_owned()
            } else {
                format!(
                    "選択したノードのプレビューを隠しました（計算は続きます）{}",
                    self.undo_hint(KeyboardAction::TogglePreview)
                )
            },
            false,
        );
    }
    fn make_group(&mut self) {
        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
        let name = format!("グループ {}", self.project.graph.groups.len() + 1);
        match persistence::commit_candidate(
            &mut self.project,
            "グループを作成できません",
            "グループにするノードを減らすか、大きな値を削除してから再試行してください。",
            |candidate| annotations::add_group(&mut candidate.graph, &ids, &name),
        ) {
            Ok(_) => self.notify(
                "グループを作りました。見出しを右クリックで名前・色を変更できます",
                false,
            ),
            Err(e) => self.notify(e, true),
        }
    }
    /// Ctrl+Shift+U: take the groups that hold a selected node apart.
    fn ungroup_selected(&mut self) {
        let ids: Vec<_> = self.canvas.selected.iter().copied().collect();
        let removed = annotations::ungroup(&mut self.project.graph, &ids);
        if removed == 0 {
            self.notify("選んだノードはグループに入っていません", true);
        } else {
            self.notify(format!("{removed} 個のグループを解除しました"), false);
        }
    }
    /// Ctrl+I: select every node that is not selected now.
    fn invert_selection(&mut self) {
        let selected = &self.canvas.selected;
        self.canvas.selected = self
            .project
            .graph
            .nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| !selected.contains(id))
            .collect();
    }
    /// Ctrl+Left / Ctrl+Right: move the selection to the nodes wired directly
    /// upstream (left) or downstream (right) of the current selection.
    fn select_neighbours(&mut self, downstream: bool) {
        let next = if downstream {
            self.project.graph.direct_downstream(&self.canvas.selected)
        } else {
            self.project.graph.direct_upstream(&self.canvas.selected)
        };
        if next.is_empty() {
            self.notify(
                if downstream {
                    "下流につながるノードがありません"
                } else {
                    "上流につながるノードがありません"
                },
                false,
            );
        } else {
            self.canvas.selected = next;
        }
    }
    fn add_note(&mut self, at: [f32; 2]) {
        match annotations::add_note(&mut self.project.graph, "", at) {
            Ok(index) => self.canvas.edit_note(index),
            Err(e) => self.notify(e, true),
        }
    }
    fn open_help(&mut self) {
        match self
            .canvas
            .selected
            .iter()
            .next_back()
            .and_then(|id| self.project.graph.node(*id))
        {
            Some(n) => self.help_window.open_for(n.kind),
            None => self.help_window.open_index(),
        }
    }
    fn toggle_snap(&mut self) {
        self.canvas.snap = !self.canvas.snap;
        let text = if self.canvas.snap {
            "格子に吸着: ON（ノードは離したときに格子点へ揃います）"
        } else {
            "格子に吸着: OFF"
        };
        self.notify(text, false);
    }
    fn set_theme(&mut self, mode: theme::Mode, ctx: &egui::Context) {
        if self.theme_mode == mode {
            return;
        }
        self.theme_mode = mode;
        theme::set_mode(mode);
        theme::apply_style(ctx);
        if let Err(e) = ui_polish::save_theme(mode) {
            self.notify(e, true);
        }
    }
    // An open pointer gesture is not on the history stack until release.
    // Compare against its start, not its most recent intermediate frame.
    fn pending_history_edit(&self) -> bool {
        if self.suppress_history {
            return false;
        }
        // Only an open gesture can be pending here: ordinary edits are sealed by
        // `EditTracker::finish` at the end of every frame. Falling back to
        // `edits.previous` would treat an already checkpointed document as a
        // pending edit and consume one extra undo entry.
        self.edits
            .gesture
            .as_ref()
            .and_then(|gesture| gesture.before.as_ref())
            .is_some_and(|before| document_changed(before, &self.project))
    }
    fn can_undo_edit(&self) -> bool {
        self.history.can_undo() || self.pending_history_edit()
    }
    fn can_redo_edit(&self) -> bool {
        self.history.can_redo() && !self.pending_history_edit()
    }
    fn start_history_restore(&mut self) {
        // The restored graph itself is not a new edit. Later actions in this
        // frame (for example, dropping a mesh) are edits to the restored graph.
        self.edits = EditTracker::new(&self.project);
        self.history_restored_this_frame = true;
        self.suppress_history = true;
    }
    fn undo(&mut self, ctx: &egui::Context) {
        // Existing confirmation, picker, and draft modals own the frame and
        // must not be bypassed by a history shortcut.
        if self.existing_modal_blocks_history()
            || self.history_drafts_pending.is_some()
            || self.delete_drafts_pending.is_some()
        {
            return;
        }
        // Seal an in-progress edit as one entry before traversing history.
        // Otherwise Ctrl+Z can skip that edit and restore an older snapshot.
        let mut recalculate = false;
        if self.pending_history_edit() {
            let (edited, needs_compute) =
                self.edits
                    .finish(&self.project, false, false, &mut self.history);
            self.dirty |= edited;
            recalculate = needs_compute;
        }
        if self.block_history_for_drafts(ctx, HistoryNavigation::Undo) {
            if recalculate {
                self.queue_compute();
            }
            return;
        }
        self.undo_now(ctx, recalculate);
    }
    fn undo_now(&mut self, ctx: &egui::Context, recalculate: bool) {
        if let Some(replaced) = self.history.undo_replacing(&mut self.project) {
            crate::gcode_ui::script_graph_restored(ctx, &replaced.graph, &self.project.graph);
            crate::script_ui::script_graph_restored(ctx, &replaced.graph, &self.project.graph);
            self.layers.graph_restored();
            self.suppress_history = true;
            self.start_history_restore();
            self.refresh_dirty();
            self.queue_compute();
            self.canvas.restore_graph(&self.project.graph);
            self.cluster_editor.reset_canvas();
            self.cluster_editor.refresh_parent(&self.project);
            self.wire_source = None;
            self.cage_edit = Default::default();
        } else if recalculate {
            self.queue_compute();
        }
    }
    fn redo(&mut self, ctx: &egui::Context) {
        if self.existing_modal_blocks_history()
            || self.history_drafts_pending.is_some()
            || self.delete_drafts_pending.is_some()
        {
            return;
        }
        // A real pending edit forks the history. Do not replay an obsolete
        // redo over it, and let the gesture finish normally as one entry.
        if self.pending_history_edit() {
            return;
        }
        if self.block_history_for_drafts(ctx, HistoryNavigation::Redo) {
            return;
        }
        self.redo_now(ctx);
    }
    fn redo_now(&mut self, ctx: &egui::Context) {
        if let Some(replaced) = self.history.redo_replacing(&mut self.project) {
            crate::gcode_ui::script_graph_restored(ctx, &replaced.graph, &self.project.graph);
            crate::script_ui::script_graph_restored(ctx, &replaced.graph, &self.project.graph);
            self.layers.graph_restored();
            self.suppress_history = true;
            self.start_history_restore();
            self.refresh_dirty();
            self.queue_compute();
            self.canvas.restore_graph(&self.project.graph);
            self.cluster_editor.reset_canvas();
            self.cluster_editor.refresh_parent(&self.project);
            self.wire_source = None;
            self.cage_edit = Default::default();
        }
    }
    /// While editing a definition, never route root-canvas shortcuts to inner IDs.
    /// Only save and undo/redo are available, through the user's key bindings.
    fn cluster_editor_keyboard(&mut self, ctx: &egui::Context) -> Option<bool> {
        use KeyboardAction as A;
        if self.keyboard_bindings.ime_blocked {
            return None;
        }
        let wants = ctx.wants_keyboard_input();
        let save = if self.keyboard_bindings.take(ctx, A::SaveAs, wants) {
            Some(true)
        } else if self.keyboard_bindings.take(ctx, A::Save, wants) {
            Some(false)
        } else {
            None
        };
        if !wants && !egui::Popup::is_any_open(ctx) {
            if self.keyboard_bindings.take(ctx, A::Redo, false) {
                self.redo(ctx);
            } else if self.keyboard_bindings.take(ctx, A::Undo, false) {
                self.undo(ctx);
            }
        }
        save
    }

    fn keyboard(&mut self, ctx: &egui::Context) -> Option<bool> {
        use KeyboardAction as A;
        // A pointer press may move focus to a text field later in this frame.
        // Do not dispatch graph commands against the previous panel's focus.
        let wants = ctx.wants_keyboard_input()
            || self.find_open
            || ctx.input(|input| input.pointer.any_pressed());
        if self.keyboard_bindings.ime_blocked {
            return None;
        }
        let save_shortcut = if self.keyboard_bindings.take(ctx, A::SaveAs, wants) {
            Some(true)
        } else if self.keyboard_bindings.take(ctx, A::Save, wants) {
            Some(false)
        } else {
            None
        };
        if self.keyboard_bindings.take(ctx, A::Open, wants) {
            self.open_dialog(ctx);
            return save_shortcut;
        }
        // Finds nodes already in the work; Tab / Ctrl+K add new nodes.
        if !self.workspace_mode.is_cad() && self.keyboard_bindings.take(ctx, A::Find, wants) {
            self.find_open = true;
            self.find_focus = true;
            return save_shortcut;
        }
        if !wants {
            if self.keyboard_bindings.take(ctx, A::Redo, false) {
                self.redo(ctx);
            } else if self.keyboard_bindings.take(ctx, A::Undo, false) {
                self.undo(ctx);
            }
            if self.workspace_mode.is_cad() {
                // Do not route hidden-canvas editing shortcuts into the graph.
                if self.keyboard_bindings.take(ctx, A::FitAll, false) {
                    self.fit_preview();
                }
                if command_palette::shortcut_allowed(
                    ctx.input(|i| i.focused),
                    wants,
                    self.command_palette.open,
                ) && self.keyboard_bindings.take(ctx, A::CommandSearch, false)
                {
                    self.command_palette.request_open();
                }
                return save_shortcut;
            }
            if self.keyboard_bindings.take(ctx, A::Duplicate, false) {
                self.duplicate_selected();
            }
            if self.keyboard_bindings.take(ctx, A::RepeatAdd, false) {
                self.repeat_last_add();
            }
            // Keep native Copy/Paste and its clipboard marker semantics.
            let (copy, paste) = ctx.input_mut(|input| {
                let mut copy = Chord::new(egui::Key::C, Mods::Command).take(input);
                let mut paste = Chord::new(egui::Key::V, Mods::Command).take(input);
                input.events.retain(|event| match event {
                    egui::Event::Copy => {
                        copy = true;
                        false
                    }
                    egui::Event::Paste(text)
                        if self.clipboard_marker.as_deref() == Some(text.as_str()) =>
                    {
                        paste = true;
                        false
                    }
                    _ => true,
                });
                (copy, paste)
            });
            if copy {
                self.copy_selected(ctx);
            }
            if paste {
                self.paste_selected();
            }
            if self.keyboard_bindings.take(ctx, A::ToggleOff, false) {
                self.toggle_off_selected();
            }
            if self.keyboard_bindings.take(ctx, A::TogglePreview, false) {
                self.toggle_preview_selected();
            }
            if self.keyboard_bindings.take(ctx, A::Snap, false) {
                self.toggle_snap();
            } else if self.keyboard_bindings.take(ctx, A::Group, false) {
                self.make_group();
            }
            if self.keyboard_bindings.take(ctx, A::Ungroup, false) {
                self.ungroup_selected();
            }
            if self.keyboard_bindings.take(ctx, A::Invert, false) {
                self.invert_selection();
            }
            if self.keyboard_bindings.take(ctx, A::Upstream, false) {
                self.select_neighbours(false);
            } else if self.keyboard_bindings.take(ctx, A::Downstream, false) {
                self.select_neighbours(true);
            }
            if self.keyboard_bindings.take(ctx, A::FitCanvas, false) {
                self.canvas.fit_requested = true;
            }
            if self.keyboard_bindings.take(ctx, A::Delete, false) {
                self.delete_selected(ctx);
            }
            if self.keyboard_bindings.take(ctx, A::SelectAll, false) {
                self.canvas.select_all(&self.project.graph);
            }
            if self.keyboard_bindings.take(ctx, A::FitSelection, false) {
                self.canvas.fit_selection_requested = true;
            } else if self.keyboard_bindings.take(ctx, A::FitAll, false) {
                self.fit_preview();
                self.canvas.fit_requested = true;
            }
            if self.keyboard_bindings.take(ctx, A::NextNode, false) {
                self.select_adjacent_node(true);
            } else if self.keyboard_bindings.take(ctx, A::PreviousNode, false) {
                self.select_adjacent_node(false);
            }
            // Tab, question mark and Space-tap remain fixed gestures. Never
            // activate both palettes in the same frame.
            if self.keyboard_bindings.take(ctx, A::ConnectedSearch, false) {
                self.open_connected_palette();
            } else {
                let question = ctx.input_mut(|input| {
                    let mut pressed = false;
                    input.events.retain(|event| {
                        if matches!(event, egui::Event::Text(t) if t == "?" || t == "？") {
                            pressed = true;
                            false
                        } else {
                            true
                        }
                    });
                    pressed
                });
                let tab = plain_palette_tab_pressed(ctx)
                    && ctx.input_mut(|input| Chord::new(egui::Key::Tab, Mods::Plain).take(input));
                let node_search = self.keyboard_bindings.take(ctx, A::NodeSearch, false);
                if question || tab || node_search {
                    self.open_palette(self.palette_anchor(ctx), None);
                }
            }
            if !self.palette_open
                && command_palette::shortcut_allowed(
                    ctx.input(|i| i.focused),
                    wants,
                    self.command_palette.open,
                )
                && self.keyboard_bindings.take(ctx, A::CommandSearch, false)
            {
                self.command_palette.request_open();
            }
            let space = self.shelf.space_opens_search(ctx, self.canvas.last_rect);
            if space && !self.palette_open && !self.command_palette.open {
                self.open_palette(self.palette_anchor(ctx), None);
            }
            if !self.palette_open
                && !self.command_palette.open
                && self.keyboard_bindings.take(ctx, A::Help, false)
            {
                if self.help_window.open {
                    self.help_window.open = false;
                } else {
                    self.open_help();
                }
            }
        }
        save_shortcut
    }
    fn load_workspace_layout(mode: WorkspaceMode) -> (bool, bool, bool) {
        Self::workspace_layout_from(&ui_polish::SettingsSnapshot::load(), mode)
    }
    fn workspace_layout_from(
        settings: &ui_polish::SettingsSnapshot,
        mode: WorkspaceMode,
    ) -> (bool, bool, bool) {
        let defaults = mode.panels();
        settings
            .get(&format!("workspace_{}", mode.key()))
            .as_deref()
            .and_then(parse_workspace_layout)
            .unwrap_or((defaults.0, defaults.1, mode != WorkspaceMode::Presentation))
    }

    fn persist_workspace(&mut self) {
        if self.screenshot.is_some() {
            return;
        }
        let now = (self.show_library, self.show_workspace, self.show_inspector);
        if now != self.saved_workspace {
            let line = format!(
                "workspace_{}={},{},{}",
                self.workspace_mode.key(),
                u8::from(now.0),
                u8::from(now.1),
                u8::from(now.2)
            );
            if let Err(e) = ui_polish::save_setting_line(&line) {
                self.notify(e, true);
            }
            self.saved_workspace = now;
        }
    }

    /// Restore only the current workspace's panel choices and remembered geometry.
    fn reset_panel_layout(&mut self, ctx: &egui::Context) {
        self.focus_mode = false;
        (self.show_library, self.show_workspace) = self.workspace_mode.panels();
        self.show_inspector = self.workspace_mode != WorkspaceMode::Presentation;
        crate::panel_layout::reset_geometry(ctx);
        // The ordinary persist_workspace path saves only this mode's visibility.
        // A palette command runs after the side panels, so request another frame.
        ctx.request_repaint();
    }

    fn switch_workspace(&mut self, mode: WorkspaceMode) {
        if self.workspace_mode == mode {
            return;
        }
        self.workspace_layouts.insert(
            self.workspace_mode.key(),
            (self.show_library, self.show_workspace, self.show_inspector),
        );
        self.focus_mode = false;
        self.persist_workspace();
        self.workspace_mode = mode;
        let layout = self
            .workspace_layouts
            .get(mode.key())
            .copied()
            .unwrap_or_else(|| {
                if self.screenshot.is_some() {
                    let (library, preview) = mode.panels();
                    (library, preview, mode != WorkspaceMode::Presentation)
                } else {
                    Self::load_workspace_layout(mode)
                }
            });
        (self.show_library, self.show_workspace, self.show_inspector) = layout;
        if mode.is_cad() {
            self.palette_open = false;
            self.find_open = false;
            self.wire_source = None;
            self.canvas.connecting = None;
        }
        self.saved_workspace = layout;
        if self.screenshot.is_none()
            && let Err(e) = ui_polish::save_setting_line(&format!("workspace_mode={}", mode.key()))
        {
            self.notify(e, true);
        }
    }

    fn topbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(44.)
            .frame(
                egui::Frame::new()
                    .fill(theme::toolbar_bg())
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                let full = ui.available_rect_before_wrap();
                let wide = full.width() >= 1100.;
                let labels = full.width() >= 900.;
                // File commands on the left, view controls on the right.
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(full)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(22., 22.), Sense::hover());
                        let a = r.left_bottom() + egui::vec2(3., -4.);
                        let b = r.center_top() + egui::vec2(0., 4.);
                        let c = r.right_bottom() - egui::vec2(3., 4.);
                        for pair in [[a, b], [b, c], [a, c]] {
                            ui.painter()
                                .line_segment(pair, Stroke::new(1.8_f32, theme::teal()));
                        }
                        for p in [a, b, c] {
                            ui.painter().circle_filled(p, 2.6, theme::teal());
                        }
                        ui.label(
                            RichText::new("NODES")
                                .strong()
                                .size(18.)
                                .color(theme::ink()),
                        );
                        ui.separator();
                        ui.menu_button("ファイル", |ui| {
                            if ui.button("新規作品…").clicked() {
                                self.open_new_project_dialog();
                                ui.close();
                            }
                            if ui.button("開く  Ctrl+O").clicked() {
                                self.open_dialog(ctx);
                                ui.close();
                            }
                            ui.menu_button("最近開いた作品", |ui| {
                                use crate::recent_projects_ui::Action;
                                if let Some(action) = self.recent_projects.menu(ui) {
                                    let result = match action {
                                        Action::Open(path) => {
                                            self.request(PendingAction::Open(path), ctx);
                                            Ok(())
                                        }
                                        Action::Remove(path) => self.recent_projects.remove(&path),
                                        Action::Clear => self.recent_projects.clear(),
                                    };
                                    if let Err(error) = result {
                                        self.notify(format!("履歴を更新できません: {error}"), true);
                                    }
                                    ui.close();
                                }
                            });
                            if ui.button("保存  Ctrl+S").clicked() {
                                self.save_with_drafts(false, ctx);
                                ui.close();
                            }
                            if ui
                                .button("名前を付けて保存")
                                .on_hover_text("保存後は新しいファイルを編集します。")
                                .clicked()
                            {
                                self.save_with_drafts(true, ctx);
                                ui.close();
                            }
                            if ui
                                .button("作品コピーを保存")
                                .on_hover_text("現在の編集先と未保存状態は変わりません。")
                                .clicked()
                            {
                                self.open_save_copy();
                                ui.close();
                            }
                            if ui.button("バックアップを作成").clicked() {
                                self.open_manual_backup_dialog();
                                ui.close();
                            }
                            if ui.button("作品プロパティ…").clicked() {
                                self.project_properties_name = Some(self.project.name.clone());
                                self.palette_open = false;
                                self.command_palette.close();
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("書き出し（STL・OBJ・3MF）").clicked() {
                                self.stl_export.open_dialog();
                                ui.close();
                            }
                            if ui.button("3DM に書き出す").clicked() {
                                self.file_picker = Some(FilePicker::new(
                                    FileTask::Export3dm,
                                    self.start_directory(),
                                    export_3dm_file_name(&self.project.name),
                                ));
                                ui.close();
                            }
                            if ui.button("G-code（花瓶モード・未検証）").clicked() {
                                self.gcode.open();
                                ui.close();
                            }
                        });
                        ui.menu_button("編集", |ui| {
                            use undo_redo_display::{Direction, HistoryActionDisplay};
                            let undo = HistoryActionDisplay::from_availability(self.can_undo_edit(), Direction::Undo);
                            let redo = HistoryActionDisplay::from_availability(self.can_redo_edit(), Direction::Redo);
                            if ui.button("直接モデリング…").clicked() {
                                self.execute_command(CommandAction::DirectCad, ctx);
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(undo.enabled, egui::Button::new(&undo.menu_label))
                                .on_disabled_hover_text(&undo.tooltip)
                                .on_hover_text(&undo.tooltip)
                                .clicked()
                            {
                                self.undo(ctx);
                                ui.close();
                            }
                            if ui
                                .add_enabled(redo.enabled, egui::Button::new(&redo.menu_label))
                                .on_disabled_hover_text(&redo.tooltip)
                                .on_hover_text(&redo.tooltip)
                                .clicked()
                            {
                                self.redo(ctx);
                                ui.close();
                            }
                            ui.separator();
                            let selected = !self.workspace_mode.is_cad()
                                && !self.canvas.selected.is_empty();
                            if ui
                                .add_enabled(
                                    !self.workspace_mode.is_cad()
                                        && !self.project.graph.nodes.is_empty(),
                                    egui::Button::new("全ノードを選択  Ctrl+A"),
                                )
                                .clicked()
                            {
                                self.canvas.select_all(&self.project.graph);
                                ui.close();
                            }
                            if ui
                                .add_enabled(selected, egui::Button::new("ノード選択を解除"))
                                .clicked()
                            {
                                self.canvas.clear_selection();
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(selected, egui::Button::new("コピー  Ctrl+C"))
                                .clicked()
                            {
                                self.copy_selected(ctx);
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !self.workspace_mode.is_cad() && !self.clipboard.is_empty(),
                                    egui::Button::new("貼り付け  Ctrl+V"),
                                )
                                .clicked()
                            {
                                self.paste_selected();
                                ui.close();
                            }
                            if ui
                                .add_enabled(selected, egui::Button::new("複製  Ctrl+D"))
                                .clicked()
                            {
                                self.duplicate_selected();
                                ui.close();
                            }
                            if ui
                                .add_enabled(selected, egui::Button::new("グループ  Ctrl+G"))
                                .clicked()
                            {
                                self.make_group();
                                ui.close();
                            }
                            if ui
                                .add_enabled(selected, egui::Button::new("削除  Delete"))
                                .clicked()
                            {
                                self.delete_selected(ui.ctx());
                                ui.close();
                            }
                        });
                        ui.menu_button("表示", |ui| {
                            if let Some(error) = cad_layer_menu::show(
                                ui,
                                &mut self.project,
                                &mut self.cad_object_list,
                                &mut self.cad_object_selection,
                            ) {
                                self.notify(error, true);
                            }
                            ui.separator();
                            ui.label("操作モード");
                            for mode in WorkspaceMode::ALL {
                                if ui
                                    .selectable_label(self.workspace_mode == mode, mode.label())
                                    .clicked()
                                {
                                    self.switch_workspace(mode);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            ui.add_enabled(
                                !self.workspace_mode.is_cad(),
                                egui::Checkbox::new(&mut self.focus_mode, "ノード編集に集中"),
                            )
                                .on_hover_text("一時的に棚・ライブラリ・3Dを隠す。解除すると元の配置へ");
                            let mut hover_labels = ui_polish::hover_labels_enabled();
                            if ui
                                .checkbox(&mut hover_labels, "カーソル下の種類を表示")
                                .on_hover_text("3Dの点・曲線や経路・面と、ノードやポートの種類を表示")
                                .changed()
                            {
                                ui_polish::set_hover_labels(hover_labels);
                                if let Err(error) = ui_polish::save_hover_labels(hover_labels) {
                                    self.notify(error, true);
                                }
                            }
                            ui.add_enabled_ui(!self.focus_mode, |ui| {
                                ui.add_enabled_ui(!self.workspace_mode.is_cad(), |ui| {
                                    ui.checkbox(&mut self.show_library, "ノードライブラリ");
                                    ui.checkbox(&mut self.show_workspace, "3D と設定");
                                });
                                ui.checkbox(&mut self.show_inspector, "詳細設定");
                            });
                            ui.separator();
                            ui.menu_button("選択外の配線表示", |ui| {
                                for (mode, label) in [
                                    (crate::canvas::WireFocus::Off, "そのまま"),
                                    (crate::canvas::WireFocus::Faint, "うっすら（既定）"),
                                    (crate::canvas::WireFocus::Fainter, "かなり薄く"),
                                    (crate::canvas::WireFocus::SelectedOnly, "非表示"),
                                ] {
                                    let response = ui
                                        .selectable_value(&mut self.canvas.wire_focus, mode, label)
                                        .on_hover_text(
                                            "ノードを選ぶと関係する線を目立たせます。選択を解除すると個別の配線表示に戻ります。計算結果には影響しません",
                                        );
                                    if response.changed() {
                                        let line = format!("wire_focus={}", mode.setting());
                                        if let Err(e) = ui_polish::save_setting_line(&line) {
                                            self.notify(e, true);
                                        }
                                    }
                                }
                            });
                            let mut recommendations = self.shelf.recommendations_enabled();
                            if ui
                                .checkbox(&mut recommendations, "ローカル推薦")
                                .on_hover_text("使用頻度・選択・作業モードから候補を表示。無効時は頻度を記録しません")
                                .changed()
                            {
                                self.shelf.set_recommendations(recommendations);
                            }
                            if ui.button("推薦の使用頻度を消去").clicked() {
                                self.shelf.clear_usage();
                                ui.close();
                            }
                            if ui
                                .button("配置を初期化")
                                .on_hover_text("パネルの表示・幅・位置だけを標準に戻します")
                                .clicked()
                            {
                                self.reset_panel_layout(ctx);
                                ui.close();
                            }
                            if ui.button("レイヤー管理").clicked() {
                                self.layers.open = true;
                                ui.close();
                            }
                            if ui.button("設計比較・時間軸").clicked() {
                                self.study_window.open = true;
                                ui.close();
                            }
                            if ui.button("操作盤").clicked() {
                                self.control_panel.open = true;
                                ui.close();
                            }
                            if ui.button("診断と処理時間").clicked() {
                                self.diagnostics_window.open = true;
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !self.canvas.selected.is_empty(),
                                    egui::Button::new("選択にズーム  Shift+F"),
                                )
                                .clicked()
                            {
                                self.canvas.fit_selection_requested = true;
                                ui.close();
                            }
                            if ui.button("キャンバス全体を表示  Home").clicked() {
                                self.canvas.fit_requested = true;
                                ui.close();
                            }
                            if ui.button("形とキャンバスの全体表示  F").clicked() {
                                self.canvas.fit_requested = true;
                                self.fit_preview();
                                ui.close();
                            }
                            ui.menu_button("テーマ", |ui| {
                                for mode in theme::Mode::ALL {
                                    if ui
                                        .selectable_label(self.theme_mode == mode, mode.label())
                                        .clicked()
                                    {
                                        self.set_theme(mode, ctx);
                                        ui.close();
                                    }
                                }
                            });
                        });
                        ui.menu_button("ヘルプ", |ui| {
                            if ui.button("作品例を開く").clicked() {
                                self.template_open = true;
                                ui.close();
                            }
                            if ui.button("5ステップで覚える").clicked() {
                                self.tutorial.start();
                                ui.close();
                            }
                            if ui.button("操作マニュアル（オフライン）").clicked() {
                                self.manual_open = true;
                                ui.close();
                            }
                            if ui.button("ノード辞典  F1").clicked() {
                                self.help_window.open_index();
                                ui.close();
                            }
                            if ui.button("はじめての使い方").clicked() {
                                self.help_open = true;
                                ui.close();
                            }
                            if ui.button("ショートカット一覧").clicked() {
                                self.shortcuts_open = true;
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("NODES について").clicked() {
                                self.about_open = true;
                                ui.close();
                            }
                            release_info::show(ui);
                        });
                        ui.separator();
                        if !self.workspace_mode.is_cad()
                            && melt::tool_button(
                            ui,
                            melt::Tool::Plus,
                            "ノード",
                            "ノードを追加  Tab / Ctrl+K",
                            false,
                            labels,
                        )
                        .clicked()
                        {
                            self.open_palette(self.canvas.center_for_add(&self.project), None);
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Open,
                            "開く",
                            "開く  Ctrl+O",
                            false,
                            labels,
                        )
                        .clicked()
                        {
                            self.open_dialog(ctx);
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Save,
                            "保存",
                            "保存  Ctrl+S",
                            false,
                            labels,
                        )
                        .clicked()
                        {
                            self.save_with_drafts(false, ctx);
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Export,
                            "書き出し",
                            "形をファイルに書き出す（STL・OBJ・3MF）",
                            false,
                            labels,
                        )
                        .clicked()
                        {
                            self.stl_export.open_dialog();
                        }
                        // Compact windows keep the same launcher in Edit / command search.
                        if full.width() >= 1500.
                            && ui
                                .button("CAD")
                                .on_hover_text("直接モデリング：CAD コマンド入力")
                                .clicked()
                        {
                            self.execute_command(CommandAction::DirectCad, ctx);
                        }
                        let name_width = (full.width() * 0.5 - ui.cursor().left() + full.left()
                            - 150.)
                            .clamp(0., 170.);
                        if name_width >= 80. {
                            // Edit a draft and accept it only when the exact
                            // byte limit enforced by Project::validate holds.
                            // The sentinel character lets an oversized paste be
                            // rejected instead of silently truncated.
                            let mut draft = self.project.name.clone();
                            let edit = ui
                                .add(
                                    egui::TextEdit::singleline(&mut draft)
                                        .desired_width(name_width)
                                        .frame(false)
                                        .char_limit(persistence::MAX_PROJECT_NAME_BYTES + 1),
                                )
                                .on_hover_text("作品名を編集（1024バイトまで）");
                            if edit.changed() {
                                if persistence::valid_project_name(&draft) {
                                    self.project.name = draft;
                                } else {
                                    self.notify(
                                        "作品名は1024バイトまでです。変更前の名前を保持しました。",
                                        true,
                                    );
                                }
                            }
                            unsaved_presentation::project_indicator(
                                ui,
                                &self.project.name,
                                self.dirty,
                                self.file_path.as_deref(),
                            );
                        }
                    },
                );
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(full)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        if melt::tool_button(
                            ui,
                            melt::Tool::Fit,
                            "全体",
                            "すべてのノードを画面に収める  F",
                            false,
                            wide,
                        )
                        .clicked()
                        {
                            self.canvas.fit_requested = true;
                            self.fit_preview();
                        }
                        if self.workspace_mode.is_cad() {
                            return;
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Diag,
                            "診断",
                            "エラーの原因と、時間のかかったノードを見る",
                            self.diagnostics_window.open,
                            labels,
                        )
                        .clicked()
                        {
                            self.diagnostics_window.open = !self.diagnostics_window.open;
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Map,
                            "地図",
                            "全体の小さな地図を出す・隠す",
                            !self.canvas.hide_minimap,
                            wide,
                        )
                        .clicked()
                        {
                            self.canvas.hide_minimap = !self.canvas.hide_minimap;
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Grid,
                            "格子",
                            "背景の点（格子）を出す・隠す",
                            !self.canvas.hide_grid,
                            wide,
                        )
                        .clicked()
                        {
                            self.canvas.hide_grid = !self.canvas.hide_grid;
                            let line = if self.canvas.hide_grid {
                                "grid=off"
                            } else {
                                "grid=on"
                            };
                            if let Err(e) = ui_polish::save_setting_line(line) {
                                self.notify(e, true);
                            }
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Cube,
                            "3D",
                            "3D プレビューと設定パネルを出す・隠す",
                            self.show_workspace && !self.focus_mode,
                            labels,
                        )
                        .clicked()
                        {
                            if self.focus_mode {
                                self.focus_mode = false;
                                self.show_workspace = true;
                            } else {
                                self.show_workspace = !self.show_workspace;
                            }
                        }
                        if melt::tool_button(
                            ui,
                            melt::Tool::Library,
                            "ライブラリ",
                            "ノード一覧（ライブラリ）を出す・隠す",
                            self.show_library && !self.focus_mode,
                            labels,
                        )
                        .clicked()
                        {
                            if self.focus_mode {
                                self.focus_mode = false;
                                self.show_library = true;
                            } else {
                                self.show_library = !self.show_library;
                            }
                        }
                    },
                );
            });
    }
    fn library(&mut self, ctx: &egui::Context) {
        let bounds = sidebar_width::library(ctx.available_rect().width());
        self.sidebar_widths.prepare(ctx, "library", bounds);
        egui::SidePanel::left("library")
            .default_width(bounds.initial)
            .width_range(bounds.range())
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(theme::panel_bg())
                    .inner_margin(egui::Margin::symmetric(9, 10)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("ライブラリ").strong().size(13.));
                let search_changed = ui
                    .horizontal(|ui| {
                        let width = (ui.available_width()
                            - ui.spacing().interact_size.x
                            - ui.spacing().item_spacing.x)
                            .max(32.0);
                        let id = ui.make_persistent_id("library_node_search");
                        let (response, committed) =
                            ime_input::singleline(ui, id, &self.search, |ui, text, id| {
                                ui.add_sized(
                                    [width, ui.spacing().interact_size.y],
                                    egui::TextEdit::singleline(text)
                                        .id(id)
                                        .hint_text("ノードを検索"),
                                )
                                .on_hover_text("日本語・英語で検索。例: 円を作る、Construct Point")
                            });
                        let query_changed = committed.is_some();
                        if let Some(text) = committed {
                            self.search = text;
                        }
                        let cleared = ui
                            .add_enabled(!self.search.is_empty(), egui::Button::new("消去"))
                            .on_hover_text("検索文字を消去")
                            .clicked();
                        if cleared {
                            self.search.clear();
                            ime_input::discard(ui, id);
                            response.request_focus();
                        }
                        query_changed || cleared
                    })
                    .inner;
                let previous_filter = self.library_filter;
                let previous_purpose = self.library_purpose;
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.library_filter, 0, "すべて")
                        .on_hover_text("すべてのノードを表示");
                    ui.selectable_value(&mut self.library_filter, 1, "★")
                        .on_hover_text("★をつけたノードだけ表示");
                    ui.selectable_value(&mut self.library_filter, 2, "最近")
                        .on_hover_text("最近使ったノードだけ表示");
                    ui.selectable_value(&mut self.library_filter, 3, "よく使う")
                        .on_hover_text("追加回数が多い順に表示");
                });
                ui.horizontal_wrapped(|ui| {
                    for purpose in LibraryPurpose::ALL {
                        let active = self.library_purpose == Some(purpose);
                        if ui.selectable_label(active, purpose.label()).clicked() {
                            self.library_purpose = (!active).then_some(purpose);
                        }
                    }
                });
                let saved_order =
                    self.search.trim().is_empty() && matches!(self.library_filter, 1 | 2);
                let mut base = match (saved_order, self.library_filter) {
                    (true, 1) => self.shelf.favorites().to_vec(),
                    (true, 2) => self.recent.kinds().to_vec(),
                    _ => ordered_kinds().to_vec(),
                };
                if !saved_order && self.library_filter == 1 {
                    base.retain(|k| self.shelf.is_favorite(*k));
                }
                if !saved_order && self.library_filter == 2 {
                    base.retain(|k| self.recent.kinds().contains(k));
                }
                if let Some(purpose) = self.library_purpose {
                    base.retain(|kind| LibraryPurpose::of(*kind) == purpose);
                    let primary_category = match purpose {
                        LibraryPurpose::Shape | LibraryPurpose::Measure | LibraryPurpose::Files => {
                            "立体"
                        }
                        LibraryPurpose::Transform => "変形",
                        LibraryPurpose::Pattern => "配列",
                        LibraryPurpose::Data => "数値",
                    };
                    if !saved_order {
                        base.sort_by_key(|kind| kind.spec().category != primary_category);
                    }
                }
                let ordered = if self.library_filter == 3 {
                    ui_polish::rank_frequent(&base, &self.search, &self.recent)
                } else if self.search.trim().is_empty() {
                    base
                } else {
                    ui_polish::rank(&base, &self.search, &self.recent, None)
                };
                let mut add = None;
                let mut favorite = None;
                ui.label(theme::small(format!("{} 件", ordered.len())));
                if ordered.is_empty()
                    && self.library_purpose.is_some()
                    && ui.small_button("全カテゴリーで探す").clicked()
                {
                    self.library_purpose = None;
                    ui.ctx().request_repaint();
                }
                let mut list = egui::ScrollArea::vertical().auto_shrink([false, false]);
                if search_changed
                    || previous_purpose != self.library_purpose
                    || previous_filter != self.library_filter
                {
                    list = list.vertical_scroll_offset(0.);
                }
                list.show(ui, |ui| {
                    let mut last = "";
                    for kind in ordered {
                        let spec = kind.spec();
                        if self.search.trim().is_empty()
                            && self.library_filter == 0
                            && last != spec.category
                        {
                            ui.add_space(5.);
                            ui.label(theme::small(spec.category));
                            last = spec.category;
                        }
                        ui.horizontal(|ui| {
                            let starred = self.shelf.is_favorite(kind);
                            if ui
                                .small_button(if starred { "★" } else { "☆" })
                                .on_hover_text(if starred {
                                    "お気に入りから外す"
                                } else {
                                    "お気に入りに追加"
                                })
                                .clicked()
                            {
                                favorite = Some(kind);
                            }
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(6., 17.), Sense::hover());
                            ui.painter()
                                .rect_filled(r, 2, theme::category_color(spec.category));
                            if ui
                                .add(
                                    egui::Button::new(ui_polish::one_line(spec.label, 10))
                                        .frame(false),
                                )
                                .on_hover_text(format!(
                                    "{}\n{}\n{}\n{}",
                                    spec.label,
                                    spec.description,
                                    ui_polish::signature(kind),
                                    node_shelf::palette_metadata::category_hint(kind)
                                ))
                                .clicked()
                            {
                                add = Some(kind);
                            }
                        });
                    }
                    if let Some(action) = crate::script_ui::library_parts(ui, &self.project.graph) {
                        self.part_action(action);
                    }
                    ui.separator();
                    if ui.button("作品例").clicked() {
                        self.template_open = true;
                    }
                    if ui.small_button("新規作品…").clicked() {
                        self.open_new_project_dialog();
                    }
                });
                if let Some(kind) = favorite {
                    self.toggle_favorite(kind);
                }
                if let Some(kind) = add
                    && !self.palette_open
                {
                    self.add_node(kind, None);
                }
            });
    }
    fn show_partial_3dm_notice(&mut self, ctx: &egui::Context) {
        let Some((path, details)) = self.partial_3dm_notices.last() else {
            return;
        };
        if !self.partial_3dm_notice_open {
            return;
        }
        let mut open = true;
        let mut acknowledged = false;
        egui::Window::new("3DM は一部のみ書き出しました")
            .id(egui::Id::new("partial-3dm-export"))
            .open(&mut open)
            .collapsible(false)
            .default_width(480.)
            .show(ctx, |ui| {
                let unresolved = self.partial_3dm_notices.len();
                if unresolved > 1 {
                    ui.label(format!("未確認の書き出し: {unresolved} 件"));
                }
                ui.label(path.to_string_lossy().into_owned());
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| ui.label(details));
                ui.label("省略された形状は、書き出したファイルには含まれません。");
                acknowledged = ui.button("確認しました").clicked();
            });
        if acknowledged {
            self.partial_3dm_notices.pop();
        }
        self.partial_3dm_notice_open = open && !self.partial_3dm_notices.is_empty();
    }
    fn statusbar(&mut self, ctx: &egui::Context) {
        let metrics = statusbar_metrics::StatusMetrics {
            selected: self.canvas.selected.len(),
            nodes: self.project.graph.nodes.len(),
            connections: self.status_edges,
            evaluation: statusbar_metrics::evaluation_status(
                self.worker_failed,
                self.pending_compute,
                self.in_flight.is_some(),
                self.stale(),
                self.evaluation.as_ref().map(|report| report.cancelled),
                self.status_errors,
            ),
            dirty: self.dirty,
            has_path: self.file_path.is_some(),
        };
        egui::TopBottomPanel::bottom("status")
            .exact_height(30.)
            .frame(
                egui::Frame::new()
                    .fill(theme::status_bg())
                    .inner_margin(egui::Margin::symmetric(14, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    use statusbar_metrics::EvaluationStatus as Status;
                    if metrics.evaluation == Status::Stopped {
                        ui.colored_label(theme::error(), metrics.evaluation_label());
                    } else if metrics.evaluation.is_running() {
                        // A static busy indicator does not drive the render loop.
                        ui.label(theme::small(metrics.evaluation_label()))
                            .on_hover_text("グラフを評価中です。進捗率は取得できません。");
                    } else if metrics.evaluation.has_final_report()
                        && let Some(e) = &self.evaluation
                    {
                        let errors = self.status_errors;
                        if errors == 0 {
                            ui.label(RichText::new("●").size(9.).color(theme::teal()));
                            ui.label(theme::small(metrics.evaluation_label()));
                        } else {
                            ui.colored_label(theme::error(), metrics.evaluation_label());
                            ui.label(
                                RichText::new(format!("!  {} 個の入力を確認", errors))
                                    .size(11.)
                                    .color(theme::error()),
                            );
                            if let Some(line) = self.error_line(e) {
                                let short = ui_polish::one_line(
                                    &line,
                                    if ui.available_width() > 700. { 42 } else { 12 },
                                );
                                ui.label(RichText::new(short).size(11.).color(theme::error()))
                                    .on_hover_text(line);
                            }
                        }
                        if ui.available_width() > 460. {
                            ui.label(theme::small(format!(
                                "{:.1} ms · 計算 {} / 再利用 {}",
                                e.elapsed_ms, e.computed, e.cached
                            )));
                        } else {
                            ui.label(theme::small(format!("{:.1} ms", e.elapsed_ms)));
                        }
                    } else {
                        ui.label(theme::small(metrics.evaluation_label()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ctrl = ui.input(|i| i.modifiers.ctrl && i.pointer.primary_down());
                        let snap_status = self.canvas.snap_status(ctrl);
                        ui.menu_button(snap_status, |ui| {
                            let toggle = if self.canvas.snap {
                                "吸着をOFF"
                            } else {
                                "吸着をON"
                            };
                            if ui.button(toggle).clicked() {
                                self.toggle_snap();
                            }
                            ui.label("キャンバス格子間隔（ノード座標）");
                            let mut step = self.canvas.grid_step();
                            if ui
                                .add(egui::DragValue::new(&mut step).range(1..=1024))
                                .changed()
                            {
                                self.canvas.set_grid_step(step);
                            }
                            if ui.small_button("既定の24に戻す").clicked() {
                                self.canvas.set_grid_step(24);
                            }
                            ui.label(theme::small("Ctrlを押して離すと一時的に吸着しません"));
                        });
                        if ui
                            .small_button(if self.timeline.playing() {
                                "時間 ▶"
                            } else {
                                "時間"
                            })
                            .on_hover_text("タイマーとアニメーションの時間制御")
                            .clicked()
                        {
                            self.timeline_open = true;
                        }
                        if ui
                            .small_button("診断")
                            .on_hover_text("エラーの原因と、時間のかかったノードを見る")
                            .clicked()
                        {
                            self.diagnostics_window.open = true;
                        }
                        self.gui_ipc_menu(ui, ctx);
                        if ui.small_button("性能").clicked() {
                            self.performance.open = true;
                        }
                        if !self.partial_3dm_notices.is_empty()
                            && ui
                                .small_button("3DM 一部省略")
                                .on_hover_text(format!(
                                    "未確認の書き出し: {} 件",
                                    self.partial_3dm_notices.len()
                                ))
                                .clicked()
                        {
                            self.partial_3dm_notice_open = true;
                        }
                        if ui.available_width() > 260. {
                            ui.label(theme::small("mm / °"));
                            ui.separator();
                            ui.label(theme::small("オフライン"));
                            ui.separator();
                        }
                        ui.label(theme::small(metrics.save_label()))
                            .on_hover_text("保存状態は手動保存を基準に表示します");
                        ui.separator();
                        ui.label(theme::small(metrics.counts_label()))
                            .on_hover_text("選択中 / 全ノード / 接続数");
                        if self.focus_mode && ui.small_button("集中モードを終了").clicked()
                        {
                            self.focus_mode = false;
                        }
                    });
                });
            });
    }
    fn gui_ipc_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.screenshot.is_some() {
            return;
        }
        let label = if self.gui_ipc.is_some() {
            "AI接続 ON"
        } else {
            "AI接続"
        };
        ui.menu_button(label, |ui| {
            ui.label(format!("対象作品: {}", self.project.name));
            ui.label("このウィンドウのグラフを外部AIが参照・編集できます。");
            if let Some(session) = &self.gui_ipc {
                if let Some(connection) = session.connection_json() {
                    ui.label(
                        "接続情報は秘密です。信頼するローカルクライアントだけに渡してください。",
                    );
                    if ui.button("接続情報をコピー（秘密）").clicked() {
                        ctx.copy_text(connection);
                        ui.close();
                    }
                } else {
                    ui.label("接続準備中…");
                }
                if ui.button("切断・トークン失効").clicked() {
                    self.gui_ipc = None;
                    ui.close();
                }
            } else if ui.button("この作品へのローカル接続を許可").clicked() {
                match gui_ipc::Session::start(ctx.clone()) {
                    Ok(session) => self.gui_ipc = Some(session),
                    Err(error) => self.notify(format!("IPC 開始失敗: {error}"), true),
                }
            }
        });
    }

    fn gui_ipc_tick(&mut self, ctx: &egui::Context, changed: bool, saving: bool) {
        // A connection never follows a newly opened or recovered document.
        if self.replaced_document_this_frame
            || self.allow_close
            || ctx.input(|i| i.viewport().close_requested())
        {
            self.gui_ipc = None;
            return;
        }
        let busy = saving
            || self.suppress_history
            || self.edits.gesture.is_some()
            || self.confirm_action.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.project_open_failure.is_some()
            || self.file_picker.is_some()
            || self.palette_open
            || self.command_palette.open
            || self.template_open
            || self.help_open
            || self.gcode.is_open()
            || self.wire_source.is_some()
            || ctx.wants_keyboard_input()
            || ctx.input(|i| i.pointer.any_down() || i.pointer.any_pressed());
        let pending = self.stale();
        let Some(session) = &mut self.gui_ipc else {
            return;
        };
        let document = gui_ipc::DocumentState {
            name: self.project.name.clone(),
            dirty: self.dirty,
            evaluation_revision: self.revision,
            result_revision: self.evaluation.as_ref().map(|_| self.result_revision),
            in_flight_revision: self.in_flight,
            queued: self.pending_compute,
            worker_failed: self.worker_failed,
        };
        match session.tick_live(
            &mut self.project.graph,
            &mut self.canvas.selected,
            changed,
            busy,
            pending,
            document,
        ) {
            Ok(gui_ipc::Change::Graph) => {
                // Use exactly the existing human edit checkpoint and evaluator.
                // No second history implementation or special AI persistence.
                self.canvas.restore_graph(&self.project.graph);
                self.wire_source = None;
                self.cage_edit = Default::default();
                let (edited, recalculate) =
                    self.edits
                        .finish(&self.project, false, false, &mut self.history);
                self.dirty |= edited;
                if recalculate {
                    self.queue_compute();
                }
                self.notify("外部AIの変更を適用しました。", false);
                ctx.request_repaint();
            }
            Ok(gui_ipc::Change::Selection) => {
                self.cage_edit = Default::default();
                ctx.request_repaint();
            }
            Ok(gui_ipc::Change::None) => {}
            Err(error) => {
                self.gui_ipc = None;
                self.notify(error, true);
            }
        }
    }

    fn timeline_window(&mut self, ctx: &egui::Context) {
        if !self.timeline_open {
            return;
        }
        let mut open = self.timeline_open;
        egui::Window::new("時間 / アニメーション")
            .open(&mut open)
            .collapsible(false)
            .default_width(340.)
            .show(ctx, |ui| {
                let range = self.timeline.range();
                let mut start = range.start();
                let mut end = range.end();
                let mut fps = range.fps();
                let mut mode = self.timeline.mode();
                let mut looping = self.timeline.looping();
                ui.add_enabled_ui(!self.timeline.playing(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("開始");
                        if ui
                            .add(egui::DragValue::new(&mut start).range(0..=timeline::MAX_FRAME))
                            .changed()
                        {
                            end = end.max(start);
                        }
                        ui.label("終了");
                        if ui
                            .add(egui::DragValue::new(&mut end).range(0..=timeline::MAX_FRAME))
                            .changed()
                        {
                            start = start.min(end);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("FPS");
                        ui.add(egui::DragValue::new(&mut fps).range(1..=timeline::MAX_FPS));
                        ui.checkbox(&mut looping, "ループ");
                    });
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut mode, PlaybackMode::RealTime, "実時間");
                        ui.selectable_value(&mut mode, PlaybackMode::FixedStep, "固定刻み");
                    });
                });
                if let Ok(new_range) = FrameRange::new(start, end, fps)
                    && (new_range != range
                        || mode != self.timeline.mode()
                        || looping != self.timeline.looping())
                {
                    self.timeline.configure(new_range, mode, looping);
                    if self.timeline.frame().is_some() {
                        self.queue_compute();
                    }
                }
                let range = self.timeline.range();
                let active = self.timeline.frame().is_some();
                let mut frame = self.timeline.frame().unwrap_or(range.start());
                ui.horizontal(|ui| {
                    ui.label("フレーム");
                    let changed = ui
                        .add_enabled(
                            !self.timeline.playing(),
                            egui::DragValue::new(&mut frame).range(range.start()..=range.end()),
                        )
                        .changed();
                    if changed && self.timeline.seek(frame).is_ok() {
                        self.queue_compute();
                    }
                    ui.label(format!(
                        "{:.3} 秒",
                        f64::from(frame) / f64::from(range.fps())
                    ));
                });
                let live = timeline::has_live_targets(&self.project.graph);
                ui.horizontal_wrapped(|ui| {
                    if self.timeline.playing() {
                        if ui.button("一時停止").clicked() {
                            self.timeline.pause();
                        }
                    } else if ui
                        .add_enabled(live && !self.worker_failed, egui::Button::new("再生"))
                        .clicked()
                    {
                        self.timeline.play(Instant::now());
                        self.queue_compute();
                    }
                    if ui.button("停止 / 巻き戻し").clicked() {
                        self.timeline.stop();
                        self.queue_compute();
                    }
                    if ui.button("手入力に戻す").clicked() {
                        self.timeline.manual();
                        self.queue_compute();
                    }
                });
                if !live {
                    ui.label(
                        "有効な未接続の時間入力がありません。タイマーの動作は 1 にしてください。",
                    );
                } else if !active {
                    ui.label("手入力モード：保存された値を使用しています。");
                }
                ui.label("自動評価は最大 10 回/秒。計算中のフレームは蓄積しません。");
                ui.label("未接続の時間入力のみ上書きし、作品ファイルは変更しません。");
            });
        if !open {
            self.timeline.pause();
        }
        self.timeline_open = open;
    }
    fn import_panel(&mut self, ui: &mut egui::Ui, node: &Node) {
        let (task, hint) = match node.kind {
            NodeKind::ExactStepImport => (
                FileTask::ImportStep,
                ".step または .stp ファイルを選んでください",
            ),
            NodeKind::Exact3dmImport => (
                FileTask::Import3dmBrep,
                ".3dm ファイルの平面 B-rep（立体またはシート）を選びます。曲面・NURBS と複数シェルは読み込めません",
            ),
            _ => (
                FileTask::ImportMesh,
                "STL・OBJ・3MF・3DM・glTF・GLB のメッシュを選びます。glTF は埋込バッファのみ、形状のみ読み込みます。",
            ),
        };
        let file = node.script.as_str();
        let display = import_path_display(file);
        ui.add_space(6.);
        ui.label(RichText::new("ファイル").strong());
        ui.add(egui::Label::new(theme::small(&display.name)).truncate())
            .on_hover_text(if file.is_empty() { hint } else { file });
        if display.missing {
            ui.colored_label(
                theme::error(),
                "ファイルが見つかりません。移動・削除された場合は選び直してください。",
            );
        }
        if ui
            .button(if file.is_empty() {
                "ファイルを選ぶ"
            } else {
                "ファイルを変更"
            })
            .on_hover_text(hint)
            .clicked()
        {
            self.import_target = Some(node.id);
            self.file_picker = Some(FilePicker::new(
                task,
                import_picker_directory(file, &self.start_directory()),
                String::new(),
            ));
        }
    }

    fn multi_selection_tools(&mut self, ui: &mut egui::Ui, kind: NodeKind) {
        let selected = self.canvas.selected.clone();
        ui.label(RichText::new(format!("{} ノードを一括編集", selected.len())).strong());
        let (mut enabled, mut visible) = (0, 0);
        for node in self
            .project
            .graph
            .nodes
            .iter()
            .filter(|node| selected.contains(&node.id))
        {
            enabled += usize::from(!node.off);
            visible += usize::from(node.preview);
        }
        ui.label(theme::small(format!(
            "有効 {enabled}/{} · 3D表示 {visible}/{}",
            selected.len(),
            selected.len()
        )));
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("有効 / 無効")
                .on_hover_text(self.shortcut_hint(KeyboardAction::ToggleOff))
                .clicked()
            {
                self.toggle_off_selected();
            }
            if ui
                .small_button("表示 / 非表示")
                .on_hover_text(self.shortcut_hint(KeyboardAction::TogglePreview))
                .clicked()
            {
                self.toggle_preview_selected();
            }
        });
        let _ = multi_selection_properties::show(ui, &mut self.project.graph, &selected);
        if nodes::cluster::is_definition_node(kind)
            || self
                .project
                .graph
                .nodes
                .iter()
                .filter(|n| selected.contains(&n.id) && n.kind == kind)
                .count()
                != selected.len()
        {
            ui.label(theme::small(
                "数値の一括編集には同じ種類のノードを選択してください。",
            ));
        } else {
            ui.label(theme::small(
                "全選択ノードで未接続の数値入力だけを変更します。",
            ));
            let mut count = 0;
            let selection_key: Vec<_> = selected.iter().copied().collect();
            ui.push_id(("batch_parameters", selection_key), |ui| {
                for input in kind.spec().inputs {
                    let Some((contract, mut value, mixed)) =
                        batch_parameter_state(&self.project.graph, &selected, kind, input.key)
                    else {
                        continue;
                    };
                    count += 1;
                    ui.push_id(input.key, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(inspector_parameter_label(kind, input));
                            ui.label(theme::small(if mixed {
                                "異なる値"
                            } else {
                                "共通値"
                            }));
                        });
                        let before = value.to_bits();
                        ui.horizontal_wrapped(|ui| {
                            inspector_drag_value(ui, &mut value, &contract)
                                .on_hover_text("数値入力は確定時、ドラッグは操作中に反映");
                            let unify = ui
                                .add_enabled(
                                    mixed && inspector_number_valid(value, &contract),
                                    egui::Button::new("この値に統一"),
                                )
                                .clicked();
                            if unify || before != value.to_bits() {
                                apply_batch_parameter(
                                    &mut self.project.graph,
                                    &selected,
                                    kind,
                                    input.key,
                                    value,
                                );
                            }
                        });
                    });
                }
            });
            if count == 0 {
                ui.label(theme::small(
                    "共通の未接続入力または一致する数値制約がありません。",
                ));
            }
        }
        ui.separator();
    }
    fn inspector(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.canvas.selected.iter().next_back().copied() else {
            ui.add_space(15.);
            ui.label(RichText::new("ノードを選んで調整").strong());
            ui.label(theme::small(
                "左のキャンバスでノードをクリックすると、\nパラメータと処理の結果を確認できます。",
            ));
            return;
        };
        let Some(mut node) = self.project.graph.node(id).cloned() else {
            return;
        };
        if self.canvas.selected.len() > 1 {
            crate::cad_multi_properties::show(ui, &self.project.graph, &self.canvas.selected);
            self.multi_selection_tools(ui, node.kind);
            // A bulk action can change the node inspected below in this frame.
            if let Some(current) = self.project.graph.node(id) {
                node = current.clone();
            }
            ui.label(theme::small(format!("以下は個別設定（#{id} のみ）")));
        }
        let spec = node.kind.spec();
        ui.horizontal(|ui| {
            theme::pill(ui, spec.category, theme::category_color(spec.category));
            ui.label(RichText::new(spec.label).strong().size(15.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(theme::small(format!("#{id:02}")));
                if ui.small_button("?").on_hover_text("ヘルプ · F1").clicked() {
                    self.help_window.open_for(node.kind);
                }
            });
        });
        ui.add_space(3.);
        ui.label(RichText::new(node.name.as_str()).strong());
        ui.label(theme::small(format!(
            "型: {} · 出力型: {}",
            spec.label,
            spec.output.label()
        )));
        ui.label(theme::small(spec.description));
        if self.workspace_mode == WorkspaceMode::Easy {
            let tip = crate::help::tip(node.kind);
            if tip != crate::help::FALLBACK_TIP {
                egui::CollapsingHeader::new("使い方のヒント")
                    .id_salt(("beginner_tip", id))
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.label(theme::small(tip));
                    });
            }
        }
        if node.kind == NodeKind::Number {
            let mut marked = self.project.is_control(id);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut marked, "操作盤に出す")
                    .on_hover_text("よく使う数値を「表示 → 操作盤」にまとめます")
                    .changed()
                {
                    self.project.toggle_control(id);
                }
                if marked && ui.small_button("操作盤を開く").clicked() {
                    self.control_panel.open = true;
                }
            });
        }
        if let Some(timing) = self
            .evaluation
            .as_ref()
            .and_then(|e| e.node_timings.get(&id))
        {
            let state = if self.stale() {
                "前回の評価"
            } else if node.off {
                "無効"
            } else if timing.cached {
                "キャッシュ"
            } else {
                "計算"
            };
            ui.label(theme::small(format!("{state} · {:.3} ms", timing.elapsed_ms)))
                .on_hover_text("このノードの入力準備・計算またはキャッシュ取得・出力検査にかかった時間です。クラスターは内部の処理を含みます。");
        }
        if node.off {
            ui.colored_label(
                theme::error(),
                "このノードは無効です（出力なし）。Ctrl+E または下の設定で戻せます。",
            );
        }
        if let Some(Err(message)) = self.evaluation.as_ref().and_then(|e| e.outputs.get(&id)) {
            egui::Frame::new()
                .fill(theme::error_fill())
                .corner_radius(6)
                .inner_margin(8)
                .show(ui, |ui| {
                    let friendly = nodes::friendly::explain(message);
                    ui.label(
                        RichText::new(format!("何が: {}", friendly.what))
                            .size(12.)
                            .strong()
                            .color(theme::error()),
                    );
                    ui.label(RichText::new(format!("なぜ: {}", friendly.why)).size(12.));
                    ui.label(RichText::new(format!("直し方: {}", friendly.fix)).size(12.));
                });
        }
        ui.add_space(9.);
        let mut disconnect = None;
        let mut inspect_source = None;
        let mut cad_selection = None;
        let shown = cluster::real_input_count(&self.project.graph, &node);
        let linked_count = spec
            .inputs
            .iter()
            .take(shown)
            .filter(|input| node.inputs.contains_key(input.key))
            .count();
        ui.label(theme::small(format!(
            "入力 {linked_count}/{shown} 接続済み"
        )));
        if node.baked.is_some() {
            ui.label(theme::small(
                "出力固定中：入力を編集しても現在の固定形状は更新されません。",
            ));
        }
        let input_values_stale = self.stale();
        for (index, input) in spec.inputs.iter().enumerate().take(shown) {
            let linked = node.inputs.get(input.key).copied();
            let label = cluster::input_label(&self.project.graph, &node, index, input);
            let needs_link = cluster::input_needs_link(&self.project.graph, &node, index, input);
            let optional = cluster::input_is_optional(&node, input);
            // Stable widget IDs preserve text editing even when an error appears
            // above this row while the user is still typing a multi-digit value.
            ui.scope_builder(
                egui::UiBuilder::new().id(("inspector_parameter", id, input.key)),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [100., 23.],
                            egui::Label::new(RichText::new(label).size(12.)),
                        )
                        .on_hover_text(format!(
                            "{} · {}\n{}",
                            input.kind.label(),
                            nodes::node_access::for_input(node.kind, index)
                                .map_or("Custom", |a| a.label()),
                            nodes::node_access::for_input(node.kind, index)
                                .map_or("", |a| a.description())
                        ));
                        if let Some(source) = linked {
                            let name = self
                                .project
                                .graph
                                .node(source)
                                .map(|n| n.name.as_str())
                                .unwrap_or("不明");
                            if ui
                                .small_button(
                                    RichText::new(format!("← {name}"))
                                        .size(11.)
                                        .color(theme::teal()),
                                )
                                .on_hover_text("接続元ノードを選択")
                                .clicked()
                            {
                                inspect_source = Some(source);
                            }
                            if ui.small_button("切断").clicked() {
                                disconnect = Some(input.key);
                            }
                        } else if let (Some(default), false) = (input.default, needs_link) {
                            let control = inspector_numeric_spec(&self.project.graph, &node, input);
                            let edit_spec = control.as_ref().unwrap_or(input);
                            if let Some(n) = self.project.graph.node_mut(id)
                                && !display_color_parameter(ui, n, edit_spec, default)
                            {
                                inspector_numeric_parameter(ui, n, edit_spec, default);
                            }
                        } else if optional {
                            ui.label(theme::small("つながなくても動きます（任意）"));
                        } else {
                            ui.label(
                                RichText::new(format!("{}を接続してください", input.kind.label()))
                                    .size(11.)
                                    .color(theme::error()),
                            );
                        }
                    });
                    if let Some(source) = linked {
                        let summary = if input_values_stale {
                            "接続元の更新待ち".into()
                        } else {
                            match self
                                .evaluation
                                .as_ref()
                                .and_then(|e| e.outputs.get(&source))
                            {
                                Some(Ok(tree)) => inspector_source_summary(tree),
                                Some(Err(_)) => "接続元にエラー".into(),
                                None => "接続元は未計算".into(),
                            }
                        };
                        ui.label(theme::small(format!("読み取り専用 · {summary}")))
                            .on_hover_text("接続元の出力（入力変換・データマッチング前）");
                    } else if !needs_link && let Some(default) = input.default {
                        let control = inspector_numeric_spec(&self.project.graph, &node, input);
                        let edit_spec = control.as_ref().unwrap_or(input);
                        let value = self
                            .project
                            .graph
                            .node(id)
                            .and_then(|n| n.params.get(input.key))
                            .copied()
                            .unwrap_or(default);
                        ui.label(theme::small(inspector_numeric_hint(node.kind, edit_spec)));
                        if !inspector_number_valid(value, edit_spec) {
                            ui.colored_label(
                                theme::error(),
                                "現在値が入力範囲または整数条件に適合しません。",
                            );
                        }
                    }

                    if self.canvas.selected.len() == 1
                        && !self.replaced_document_this_frame
                        && linked.is_none()
                        && node.baked.is_none()
                        && cad_parameter_reference::supports(input.kind)
                    {
                        // A document/graph revision change invalidates an open picker.
                        ui.push_id(("cad_reference_picker", self.revision), |ui| {
                            ui.menu_button("CAD 参照を設定…", |ui| {
                                ui.label(format!("必要な型: {}", input.kind.label()));
                                ui.label("選択した形状の現在値を参照ノードに固定します。");
                                if self.project.cad_scene.objects().is_empty() {
                                    ui.label("参照できる独立 CAD オブジェクトがありません。");
                                }
                                egui::ScrollArea::vertical()
                                    .max_height(260.)
                                    .show(ui, |ui| {
                                        for object in self.project.cad_scene.objects() {
                                            let name = &object.metadata().name;
                                            let name = if name.is_empty() {
                                                "名称なし"
                                            } else {
                                                name.as_str()
                                            };
                                            if ui
                                                .button(format!("#{} {name}", object.id().0))
                                                .clicked()
                                            {
                                                cad_selection = Some((input.key, object.id()));
                                            }
                                        }
                                    });
                                if cad_selection.is_some() || ui.button("取消").clicked() {
                                    ui.close();
                                }
                            });
                        });
                    }
                },
            );
        }
        if let Some(key) = disconnect {
            self.project.graph.disconnect(id, key);
        }
        if let Some((key, object)) = cad_selection {
            match cad_parameter_reference::assign(&mut self.project, id, key, Some(object), &|| {
                false
            }) {
                Ok(Some(_)) => self.notify("CAD 参照を設定しました。", false),
                Ok(None) => {}
                Err(error) => self.notify(error, true),
            }
        }
        if let Some(source) = inspect_source
            && self.project.graph.node(source).is_some()
        {
            self.canvas.select_only(source);
            self.canvas.fit_selection_requested = true;
        }
        if nodes::data_tree_nodes::supports_transform(node.kind) {
            egui::CollapsingHeader::new("データツリー設定")
                .id_salt(("tree_settings", id))
                .show(ui, |ui| {
                    use nodes::data_tree::MATCH_PARAM;
                    if let Some(n) = self.project.graph.node_mut(id) {
                        if nodes::data_tree_nodes::supports_matching(node.kind) {
                            let mut choice =
                                n.params.get(MATCH_PARAM).copied().unwrap_or(-1.) as i32;
                            let previous = choice;
                            let default_name =
                                if nodes::node_access::uses_ordinal_matching(node.kind) {
                                    "既定（枝順・Longest）"
                                } else {
                                    "旧互換（同じパス）"
                                };
                            let names = [default_name, "Longest", "Shortest", "Cross"];
                            egui::ComboBox::from_id_salt(("matching", id))
                                .selected_text(names[(choice + 1).clamp(0, 3) as usize])
                                .show_ui(ui, |ui| {
                                    for (i, name) in names.iter().enumerate() {
                                        ui.selectable_value(&mut choice, i as i32 - 1, *name);
                                    }
                                });
                            if choice != previous {
                                if choice < 0 {
                                    n.params.remove(MATCH_PARAM);
                                } else {
                                    n.params.insert(MATCH_PARAM.into(), choice as f64);
                                }
                            }
                        }
                        for (index, input) in spec.inputs.iter().enumerate().take(shown) {
                            ui.label(format!(
                                "{} · {} · {}",
                                input.label,
                                input.kind.label(),
                                nodes::data_tree_nodes::access_label(node.kind, index)
                            ));
                            inspector_input_transform(ui, n, input.key);
                        }
                    }
                });
        }
        if node.kind == NodeKind::PathMapper {
            ui.label(theme::small("例: {A;B}->{B;A}（変数・非負整数のみ）"));
            if let Some(n) = self.project.graph.node_mut(id) {
                ime_input::text_parameter(ui, id, "path_mapper", &mut n.script, 1024);
            }
        }
        if node.kind == NodeKind::SplitTree {
            ui.label(theme::small(
                "例: {0;*} は同じ段数。GH1:{0;*;9} は * が0段以上、? が1段。",
            ));
            if let Some(n) = self.project.graph.node_mut(id) {
                ime_input::text_parameter(ui, id, "split_tree", &mut n.script, 1024);
            }
        }
        if node.kind == NodeKind::ManualTrigger
            && let Some(n) = self.project.graph.node_mut(id)
        {
            use nodes::gh_params_mesh::{TRIGGER_MAX_PRESSES, TRIGGER_PRESS_KEY};
            let count = n.params.get(TRIGGER_PRESS_KEY).copied().unwrap_or(0.);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(count < TRIGGER_MAX_PRESSES, egui::Button::new("押す"))
                    .on_hover_text("押した回数を 1 増やします")
                    .clicked()
                {
                    n.params.insert(
                        TRIGGER_PRESS_KEY.to_string(),
                        (count + 1.).min(TRIGGER_MAX_PRESSES),
                    );
                }
                ui.label(theme::small(format!("{} 回", count.round())));
            });
        }
        if node.kind == NodeKind::DataRecorder
            && let Some(n) = self.project.graph.node_mut(id)
        {
            let reset = n.params.get("reset").copied().unwrap_or(0.);
            if ui
                .add_enabled(
                    !n.inputs.contains_key("reset"),
                    egui::Button::new("記録をリセット"),
                )
                .clicked()
            {
                let next = if reset >= 1_000_000. { 0. } else { reset + 1. };
                n.params.insert("reset".into(), next);
            }
            ui.label(theme::small(
                "記録はセッション内のみ。再読込時には初期化されます。",
            ));
        }
        if node.kind == NodeKind::Script {
            crate::script_ui::script_editor(ui, &mut self.project.graph, id);
        }
        if matches!(node.kind, NodeKind::RemoteSend | NodeKind::RemoteReceive) {
            ui.label(theme::small(
                "送信名（同じ名前の送信と受信を結びます。送信名は1つだけ）",
            ));
            #[derive(Clone)]
            struct ChannelDraft {
                revision: u64,
                original: String,
                text: String,
                error: Option<String>,
            }
            let key = ui.make_persistent_id(("remote_channel_draft", id));
            let focused = ui.memory(|memory| memory.has_focus(key));
            let revision = self.revision;
            let mut draft = ui
                .data(|data| data.get_temp::<ChannelDraft>(key))
                .filter(|draft| {
                    focused && draft.revision == revision && draft.original == node.script
                })
                .unwrap_or_else(|| ChannelDraft {
                    revision,
                    original: node.script.clone(),
                    text: node.script.clone(),
                    error: None,
                });
            let (field, committed) = ime_input::singleline(ui, key, &draft.text, |ui, text, id| {
                ui.add(egui::TextEdit::singleline(text).id(id).char_limit(256))
            });
            if let Some(text) = committed {
                draft.text = text;
                match nodes::remote_nodes::set_channel(&mut self.project.graph, id, &draft.text) {
                    Ok(()) => {
                        draft.original.clone_from(&draft.text);
                        draft.error = None;
                    }
                    Err(error) => draft.error = Some(error),
                }
            }
            if let Some(error) = &draft.error {
                ui.colored_label(theme::error(), error);
            }
            if field.has_focus() {
                ui.data_mut(|data| data.insert_temp(key, draft));
            } else {
                ui.data_mut(|data| data.remove::<ChannelDraft>(key));
            }
        }
        if matches!(node.kind, NodeKind::Expression | NodeKind::ImplicitFormula) {
            crate::script_ui::expression_editor(ui, &mut self.project.graph, id, self.revision);
        }
        if nodes::optimization_nodes::default_expression(node.kind).is_some() {
            let editor_node = self
                .project
                .graph
                .node(id)
                .cloned()
                .unwrap_or_else(|| node.clone());
            // A wired method must keep selecting the multiline editor while the
            // script itself is being edited; only a document replacement makes
            // the previous evaluation unsafe to consult.
            let evaluation = if self.replaced_document_this_frame {
                None
            } else {
                self.evaluation.as_ref()
            };
            let multiline = node.kind == NodeKind::OptEvolution
                && nodes::optimization_nodes::evolution_editor_method(&editor_node, evaluation)
                    == 2.;
            if multiline {
                ui.label(theme::small(
                    "NSGA-II: 目的式を1行に1つ、1〜8行で入力します。空行は無視され、パレート前線を枝ごとに返します。",
                ));
            } else if node.kind == NodeKind::OptEvolution {
                ui.label(theme::small(
                    "最適化: x は探索変数。method が 2 のときは複数目的を改行で入力します。",
                ));
            } else {
                ui.label(theme::small(
                    "最適化: x は探索変数。反復: x は前回の値、y は反復番号。",
                ));
            }
            if let Some(n) = self.project.graph.node_mut(id) {
                // Keep one stable id so switching single-line/multiline keeps
                // the keyboard focus and text-edit state on the same node.
                let editor_id = ui.make_persistent_id(("optimization_script", id));
                if multiline {
                    ui.add(
                        egui::TextEdit::multiline(&mut n.script)
                            .id(editor_id)
                            .desired_width(f32::INFINITY)
                            .desired_rows(3)
                            .char_limit(nodes::expr::MAX_EXPR_LEN),
                    );
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut n.script)
                            .id(editor_id)
                            .char_limit(nodes::expr::MAX_EXPR_LEN),
                    );
                }
                let validation = if multiline {
                    nodes::optimization_nodes::validate_evolution_objectives(&n.script).err()
                } else {
                    nodes::expr::parse(&n.script).err()
                };
                if let Some(err) = validation {
                    ui.label(theme::small(err));
                }
            }
        }
        if node.kind == NodeKind::OptEvolution {
            // Also check changes earlier in this frame, before EditTracker
            // publishes the new revision at the end of update().
            let current = !self.stale()
                && !self.replaced_document_this_frame
                && same_calculation(&self.edits.previous.graph, &self.project.graph);
            let evaluation = if current {
                self.evaluation.as_ref()
            } else {
                None
            };
            self.evolution_panel.show(
                ui,
                &node,
                &mut self.project.graph,
                evaluation,
                self.revision,
            );
        }
        if node.kind == NodeKind::GraphMapper
            && let Some(n) = self.project.graph.node_mut(id)
        {
            crate::math_mapper_ui::show(ui, n);
        }
        if matches!(
            node.kind,
            NodeKind::ImportMesh | NodeKind::ExactStepImport | NodeKind::Exact3dmImport
        ) {
            self.import_panel(ui, &node);
        }
        if node.kind == NodeKind::ExactSketch {
            crate::sketch_ui::editor(ui, &mut self.project.graph, id);
        }
        if node.kind == NodeKind::SubdCageEdit {
            if !self.layers.selectable(id) {
                ui.label("レイヤーが非表示またはロック中です。");
            } else if self.stale() {
                ui.label("ケージの更新を待っています。");
            } else {
                self.cage_edit
                    .panel(ui, &mut self.project.graph, id, self.evaluation.as_ref());
            }
        }
        if node.kind == NodeKind::ExactStepExport {
            let ready = !node.off
                && !self.stale()
                && self
                    .evaluation
                    .as_ref()
                    .and_then(|e| e.outputs.get(&id))
                    .is_some_and(Result::is_ok);
            if ui
                .add_enabled(ready, egui::Button::new("STEP を保存"))
                .clicked()
            {
                self.step_export = Some((id, self.revision));
                self.file_picker = Some(FilePicker::new(
                    FileTask::ExportStep,
                    self.start_directory(),
                    format!("{}.step", safe_name(&self.project.name)),
                ));
            }
        }
        if nodes::gcode_nodes::uses_script(node.kind) {
            crate::gcode_ui::script_editor(ui, &mut self.project.graph, id);
        }
        if node.kind == NodeKind::TextPanel {
            crate::text_ui::panel_editor(ui, &mut self.project.graph, id, self.revision);
        }
        if node.kind == NodeKind::GcodeWrite {
            let job = self.gcode_node_job(id).ok();
            let file_name = format!("{}.gcode", safe_name(&self.project.name));
            if crate::gcode_ui::write_panel(ui, job.as_deref(), &mut self.printer_link, &file_name)
            {
                self.gcode_node = Some(id);
                self.file_picker = Some(FilePicker::new(
                    FileTask::ExportGcode,
                    self.start_directory(),
                    format!("{}.gcode", safe_name(&self.project.name)),
                ));
            }
        }
        if nodes::cluster::is_definition_node(node.kind)
            && let Some(action) = crate::script_ui::cluster_panel(ui, &mut self.project.graph, id)
        {
            self.part_action(action);
        }
        ui.add_space(9.);
        let stale = self.stale();
        let mut open_values = false;
        let evaluation = self.evaluation.as_ref();
        egui::CollapsingHeader::new("値を見る")
            .id_salt("data_inspector")
            .default_open(true)
            .show(ui, |ui| {
                if ui
                    .small_button("別ウィンドウで開く")
                    .on_hover_text("選択中のノードの値を、大きなウィンドウで表示します")
                    .clicked()
                {
                    open_values = true;
                }
                if stale {
                    ui.label(theme::small("更新を待っています…"));
                    return;
                }
                match evaluation.and_then(|e| e.outputs.get(&id)) {
                    Some(Ok(tree)) => {
                        inspector_output_overview(ui, tree);
                        if nodes::gh_display::is_color_output(node.kind) {
                            show_display_colors(ui, tree);
                        }
                        data_view::show_tree(ui, tree, "inspector", 240.);
                    }
                    Some(Err(e)) => {
                        ui.colored_label(theme::error(), e);
                    }
                    None => {
                        ui.label(theme::small("未計算"));
                    }
                }
            });
        if open_values {
            self.values_open = true;
        }
        egui::CollapsingHeader::new("ノードの設定（編集可能）")
            .id_salt("node_settings")
            .show(ui, |ui| {
                if let Some(n) = self.project.graph.node_mut(id) {
                    let name_before = n.name.clone();
                    node_name_edit::show(ui, id, self.revision, &mut n.name);
                    if n.name != name_before {
                        self.performance.labels_changed();
                    }
                    ui.checkbox(&mut n.preview, "3D に出す（「表示中」モードで表示）");
                    ui.checkbox(&mut n.off, "無効にする（出力なし） · Ctrl+E");
                }
                if node_default_name::show(ui, &mut self.project.graph, id).clicked() {
                    self.performance.labels_changed();
                }
                ui.horizontal(|ui| {
                    if ui.button("複製").clicked() {
                        self.duplicate_selected();
                    }
                    if ui.button("削除").clicked() {
                        self.delete_selected(ui.ctx());
                    }
                    if ui
                        .button("グループ")
                        .on_hover_text("選択中のノードを色つきの枠で囲みます · Ctrl+G")
                        .clicked()
                    {
                        self.make_group();
                    }
                    if ui
                        .button("まとめる")
                        .on_hover_text("選択中のノードを 1 つの部品（まとめノード）にして、配線をすっきりさせます")
                        .clicked()
                    {
                        self.group_selected();
                    }
                });
            });
    }
    fn right_panel(&mut self, ctx: &egui::Context) {
        let bounds = sidebar_width::workspace(ctx.available_rect().width());
        self.sidebar_widths.prepare(ctx, "workspace", bounds);
        egui::SidePanel::right("workspace")
            .default_width(bounds.initial)
            .width_range(bounds.range())
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::workspace_bg()))
            .show(ctx, |ui| {
                let status_slot = egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        let status_slot = ui
                            .horizontal(|ui| {
                                ui.label(RichText::new("3D プレビュー").strong().size(13.));
                                // Status is filled in below, after the preview
                                // mode controls; reserve the rest of this row.
                                ui.available_rect_before_wrap()
                            })
                            .inner;
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.preview_mode, 0, "完成形");
                            ui.selectable_value(&mut self.preview_mode, 1, "選択ノード");
                            ui.selectable_value(&mut self.preview_mode, 2, "表示中");
                            self.viewport.gumball.toggle(ui);
                            // Node preview flags affect the "表示中" filter, not the
                            // explicit selected-node or final-output inspection modes.
                            // Reuse the same Ctrl+Q action for mixed multi-selection.
                            if self.preview_mode == 2 {
                                let show_selected = self.canvas.selected.iter().any(|id| {
                                    self.project
                                        .graph
                                        .node(*id)
                                        .is_some_and(|node| !node.preview)
                                });
                                let label = if self.canvas.selected.is_empty() {
                                    "ノードを選択"
                                } else if show_selected {
                                    "選択を表示"
                                } else {
                                    "選択を隠す"
                                };
                                if ui
                                    .add_enabled(
                                        !self.canvas.selected.is_empty(),
                                        egui::Button::new(label),
                                    )
                                    .on_hover_text(
                                        "選択した各ノードの表示だけを変更 · 計算結果と配線は保持",
                                    )
                                    .clicked()
                                {
                                    self.toggle_preview_selected();
                                }
                            }
                            if ui
                                .small_button("全体")
                                .on_hover_text("形を画面に収める · F")
                                .clicked()
                            {
                                self.fit_preview();
                            }
                            let current = interactions_are_current(self.stale());
                            self.viewport.selected_camera_controls(
                                ui,
                                &self.canvas.selected,
                                current,
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button("表示切替")
                                .on_hover_text("シェーディングと従来のワイヤー表示を切り替えます")
                                .clicked()
                            {
                                self.viewport.wireframe = !self.viewport.wireframe;
                            }
                            let current = if self.viewport.wireframe {
                                "現在: ワイヤー（面＋辺）"
                            } else {
                                "現在: シェーディング"
                            };
                            ui.label(theme::small(current))
                                .on_hover_text("ワイヤーは半透明面とメッシュ辺の表示です");
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.viewport.wireframe, false, "シェード")
                                .on_hover_text("面をシェーディング表示します");
                            ui.selectable_value(&mut self.viewport.wireframe, true, "ワイヤー")
                                .on_hover_text("従来の半透明面とメッシュの辺を表示します");
                            ui.label(theme::small(if self.viewport.wireframe {
                                "現在：ワイヤー"
                            } else {
                                "現在：シェード"
                            }));
                        });
                        status_slot
                    })
                    .inner;
                // Read-only, current geometry only. Never change Node.preview,
                // selection or the ordinary preview cache for a held key.
                let hovered = if self.coordinate_popup_allowed()
                    && !self.command_palette.open
                    && !self.stale()
                {
                    self.canvas.temporary_preview_target(ctx, &self.project)
                } else {
                    None
                };
                let temporary = hovered.filter(|id| {
                    same_calculation(&self.edits.previous.graph, &self.project.graph)
                        && self
                            .evaluation
                            .as_ref()
                            .and_then(|e| e.outputs.get(id))
                            .and_then(|result| result.as_ref().ok())
                            .is_some_and(crate::diagnostics_ui::temporary_preview_tree_fits)
                });
                // Read the mode after its controls so a completed snapshot uses
                // the current selection/filter immediately.
                let items = self.previews_for(temporary);
                let result_label = if let Some(id) = temporary {
                    format!("一時表示 #{id} · P を離して戻る")
                } else if hovered.is_some() {
                    "一時表示できる形状がないか、表示上限を超えています。".to_owned()
                } else {
                    preview_result_label(
                        self.stale(),
                        self.worker_failed,
                        self.evaluation.as_ref(),
                        self.preview_cache
                            .as_ref()
                            .map(|cache| cache.key.as_slice())
                            .unwrap_or(&[]),
                    )
                    .to_string()
                };
                // Place the status in the header row reserved above. Laying it
                // out here would add a row (or, as a bare right-to-left layout,
                // centre it in the remaining height) and push the viewport down.
                ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(status_slot)
                        .layout(Layout::right_to_left(Align::Center)),
                )
                .label(theme::small(result_label));
                // Rendering follows the last adopted result even while a newer
                // revision is pending; interaction and picking stay on the
                // latest revision only.
                let current = temporary.is_none() && interactions_are_current(self.stale());
                if items.is_none() {
                    self.discard_outdated_preview();
                }
                self.refresh_cage_overlay(current);
                let gumball_current = current
                    && self.viewport.gumball.enabled()
                    && self.viewport.cage_overlay.is_none()
                    && !self.suppress_history
                    && !self.replaced_document_this_frame
                    && self.coordinate_popup_allowed()
                    && !self.command_palette.open
                    && same_calculation(&self.edits.previous.graph, &self.project.graph);
                let gumball_selected =
                    crate::viewport::gumball::single_selected(&self.canvas.selected);
                let candidate = if gumball_current {
                    gumball_selected.and_then(|id| {
                        items
                            .as_ref()?
                            .iter()
                            .find(|item| item.node_id == id)
                            .map(|item| {
                                (
                                    crate::viewport::gumball::Key {
                                        id,
                                        revision: self.revision,
                                    },
                                    &self.project.graph,
                                    &item.tree,
                                )
                            })
                    })
                } else {
                    None
                };
                self.viewport.gumball.sync(candidate);
                self.viewport.gumball.controls(ui);
                let fraction = if self.show_inspector { 0.48 } else { 0.90 };
                let h = (ui.available_height() * fraction).max(48.);
                let available = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(available, h), Sense::hover());
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    self.show_primary_preview(ui, rect, &items, current, gumball_current);
                });
                ui.add_space(2.);
                ui.checkbox(&mut self.show_inspector, "詳細設定を表示");
                if self.show_inspector {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Frame::new().inner_margin(8).show(ui, |ui| {
                                let before = self.viewport.view_cube_enabled();
                                egui::CollapsingHeader::new("ビュー設定")
                                    .default_open(self.workspace_mode != WorkspaceMode::Easy)
                                    .show(ui, |ui| self.viewport.controls(ui));
                                let shown = self.viewport.view_cube_enabled();
                                if shown != before
                                    && self.screenshot.is_none()
                                    && let Err(error) = ui_polish::save_view_cube(shown)
                                {
                                    self.notify(error, true);
                                }
                                egui::CollapsingHeader::new("作業平面")
                                    .show(ui, |ui| self.work_plane_panel(ui));
                                ui.separator();
                                self.inspector(ui);
                            });
                        });
                }
            });
    }
    /// Recompute the cage overlay for the current interaction state. Shared by
    /// the node workspace preview and the CAD workspace views.
    fn refresh_cage_overlay(&mut self, current: bool) {
        self.viewport.cage_overlay = if current {
            self.cage_edit
                .overlay(&self.project.graph, self.evaluation.as_ref())
        } else {
            None
        };
    }

    /// Callers refresh the cage overlay first (see `refresh_cage_overlay`).
    /// `gumball_current` gates committing a pending gumball transform.
    fn show_primary_preview(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        items: &Option<Arc<Vec<PreviewItem>>>,
        current: bool,
        gumball_current: bool,
    ) {
        self.viewport.box_select_enabled = current;
        self.viewport.keyboard_orbit_enabled = self.coordinate_popup_allowed()
            && !self.command_palette.open
            && !ui.input(|input| input.viewport().close_requested());
        let picked = if let Some(items) = items {
            let picked = self.viewport.show_shared(ui, items);
            self.preview_revision = Some(self.result_revision);
            picked
        } else {
            self.viewport.show_previous(ui)
        };
        let box_selection = self.viewport.take_box_selection();
        let context_selection = self.viewport.take_context_selection();
        let context_action = self.viewport.take_context_action();
        if current && let Some(selection) = box_selection {
            self.apply_box_selection(selection);
        }
        let events = std::mem::take(&mut self.viewport.cage_events);
        if current && !events.is_empty() {
            self.cage_edit
                .handle(events, &mut self.project.graph, self.evaluation.as_ref());
        }
        // Undo can reuse a previous shape's node ID for a different
        // node. Only a completed current preview may select nodes;
        // camera controls remain live while showing adopted geometry.
        if current
            && let Some(id) = picked
                .filter(|id| self.layers.selectable(*id) && self.project.graph.node(*id).is_some())
        {
            self.canvas.select_only(id);
        }
        if let Some(commit) = self.viewport.gumball.take_commit()
            && gumball_current
            && commit.key.revision == self.revision
            && crate::viewport::gumball::single_selected(&self.canvas.selected)
                == Some(commit.key.id)
            && same_calculation(&self.edits.previous.graph, &self.project.graph)
        {
            let id = commit.key.id;
            match commit.apply(&mut self.project.graph) {
                Ok(Some(new_id)) => {
                    self.canvas.select_only(new_id);
                    if new_id != id {
                        self.preview_mode = 1;
                    }
                    self.notify("変換をグラフに追加しました。", false);
                }
                Ok(None) => {}
                Err(error) => self.notify(error, true),
            }
        }
        // Right-click selects the rendered source without conflating its
        // node ID with an independent CAD object ID. Preserve an existing
        // multi-selection when the clicked source already belongs to it.
        let context_live = |id: u64| {
            current
                && self.layers.selectable(id)
                && self.project.graph.node(id).is_some()
                && items
                    .as_ref()
                    .is_some_and(|items| items.iter().any(|item| item.node_id == id))
        };
        if let Some(id) = context_selection.filter(|id| context_live(*id))
            && !self.canvas.selected.contains(&id)
        {
            self.canvas.select_only(id);
        }
        if let Some((_id, action)) =
            context_action.filter(|(id, _)| context_live(*id) && self.canvas.selected.contains(id))
        {
            match action {
                ViewportContextAction::LocateSourceNode => {
                    self.canvas.fit_selection_requested = true;
                    self.notify(
                        "元ノードをキャンバスに表示します。ノードの移動は形状の移動ではありません。",
                        false,
                    );
                }
                ViewportContextAction::DuplicateSourceNode => {
                    self.duplicate_selected();
                }
                ViewportContextAction::DeleteSourceNode => {
                    self.delete_selected(ui.ctx());
                }
                ViewportContextAction::ToggleSourcePreview => {
                    self.toggle_preview_selected();
                }
                ViewportContextAction::OpenSourceProperties => {
                    self.show_inspector = true;
                    self.show_workspace = true;
                }
            }
        }
        if items.is_none() {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if self.preview_revision.is_some() {
                    "更新中\n前回の形状を表示"
                } else {
                    "形を更新しています…"
                },
                FontId::proportional(13.),
                theme::muted(),
            );
        }
    }

    fn coordinate_popup_allowed(&self) -> bool {
        !self.workspace_mode.is_cad()
            && !self.new_project_open
            && self.confirm_action.is_none()
            && self.project_properties_name.is_none()
            && self.recovery.is_empty()
            && self.external_open_failure.is_none()
            && self.project_open_failure.is_none()
            && self.file_picker.is_none()
            && !self.find_open
            && !self.palette_open
            && !self.template_open
            && !self.help_open
            && !self.help_window.open
            && !self.shortcuts_open
            && !self.stl_export.is_open()
            && !self.gcode.is_open()
    }

    fn center_panel(&mut self, ctx: &egui::Context) -> Option<CoordinateIntent> {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::canvas_bg()))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::toolbar_bg())
                    .inner_margin(egui::Margin::symmetric(15, 10))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("キャンバス").size(13.).strong());
                            if self.coordinate_popup_allowed()
                                && !self.command_palette.open
                                && !self.values_open
                                && !self.diagnostics_window.open
                                && self.canvas.selected.len() == 1
                                && let Some(&id) = self.canvas.selected.iter().next()
                                && self
                                    .project
                                    .graph
                                    .node(id)
                                    .is_some_and(|node| node.kind == NodeKind::Cluster)
                                && ui.small_button("部品の中へ").clicked()
                            {
                                match self.cluster_editor.open(&self.project, id) {
                                    Ok(()) => {
                                        self.canvas.restore_graph(&self.project.graph);
                                        ctx.request_repaint();
                                    }
                                    Err(error) => self.notify(error, true),
                                }
                            }
                            if self.workspace_mode == WorkspaceMode::Easy {
                                if ui.small_button("作品例を開く").clicked() {
                                    self.template_open = true;
                                }
                                if ui.small_button("5ステップで覚える").clicked() {
                                    self.tutorial.start();
                                }
                                let can_connect = self.connection_source().is_some();
                                if ui
                                    .add_enabled(can_connect, egui::Button::new("つないで追加"))
                                    .on_hover_text(if can_connect {
                                        "選んだノードにつながる処理を検索 · Ctrl+Shift+K"
                                    } else {
                                        "有効なノードを1つ選んでください"
                                    })
                                    .clicked()
                                {
                                    self.open_connected_palette();
                                }
                            } else if self.workspace_mode == WorkspaceMode::Expert {
                                if ui.small_button("値の一覧").clicked() {
                                    self.values_open = true;
                                }
                                if ui.small_button("診断").clicked() {
                                    self.diagnostics_window.open = true;
                                }
                            }
                            if ui
                                .small_button("＋")
                                .on_hover_text("ノードを検索して追加 · Tab")
                                .clicked()
                            {
                                self.open_palette(self.canvas.center_for_add(&self.project), None);
                            }
                            if ui
                                .add_enabled(
                                    self.last_added_kind.is_some()
                                        && self.canvas.connecting.is_none(),
                                    egui::Button::new("再追加"),
                                )
                                .on_hover_text("直前に追加した種類を未接続で再配置 · Ctrl+R")
                                .clicked()
                            {
                                self.repeat_last_add();
                            }
                            use undo_redo_display::{Direction, HistoryActionDisplay};
                            let undo = HistoryActionDisplay::from_availability(
                                self.can_undo_edit(),
                                Direction::Undo,
                            );
                            let redo = HistoryActionDisplay::from_availability(
                                self.can_redo_edit(),
                                Direction::Redo,
                            );
                            if ui
                                .add_enabled(undo.enabled, egui::Button::new("↩"))
                                .on_disabled_hover_text(&undo.tooltip)
                                .on_hover_text(&undo.tooltip)
                                .clicked()
                            {
                                self.undo(ctx);
                            }
                            if ui
                                .add_enabled(redo.enabled, egui::Button::new("↪"))
                                .on_disabled_hover_text(&redo.tooltip)
                                .on_hover_text(&redo.tooltip)
                                .clicked()
                            {
                                self.redo(ctx);
                            }
                            if ui
                                .small_button("全体")
                                .on_hover_text("すべてのノードを画面に収める · Home")
                                .clicked()
                            {
                                self.canvas.fit_requested = true;
                            }
                            if ui
                                .add_enabled(
                                    !self.canvas.selected.is_empty(),
                                    egui::Button::new("選択").small(),
                                )
                                .on_hover_text("選んだノードにズーム · Shift+F")
                                .clicked()
                            {
                                self.canvas.fit_selection_requested = true;
                            }
                            ui.menu_button("整列ほか", |ui| {
                                if ui.button("全体を自動整列").clicked() {
                                    self.canvas.auto_arrange(&mut self.project);
                                    ui.close();
                                }
                                ui.separator();
                                let n = self.canvas.selected.len();
                                if ui
                                    .add_enabled(n >= 2, egui::Button::new("選択：自動整列"))
                                    .clicked()
                                {
                                    if let Err(reason) =
                                        self.canvas.auto_arrange_selected(&mut self.project)
                                    {
                                        self.notify(reason, true);
                                    }
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(n >= 2, egui::Button::new("選択：左端を揃える"))
                                    .clicked()
                                {
                                    self.canvas.align_selected(&mut self.project, 0);
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(n >= 2, egui::Button::new("選択：上端を揃える"))
                                    .clicked()
                                {
                                    self.canvas.align_selected(&mut self.project, 1);
                                    ui.close();
                                }
                                for (label, axis, edge) in [
                                    ("選択：右端を揃える", 0, 2),
                                    ("選択：左右の中央を揃える", 0, 1),
                                    ("選択：下端を揃える", 1, 2),
                                    ("選択：上下の中央を揃える", 1, 1),
                                ] {
                                    if ui.add_enabled(n >= 2, egui::Button::new(label)).clicked() {
                                        self.canvas.align_selected_edge(
                                            &mut self.project,
                                            axis,
                                            edge,
                                        );
                                        ui.close();
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        n >= 3,
                                        egui::Button::new("選択：横方向の均等間隔"),
                                    )
                                    .clicked()
                                {
                                    self.canvas.distribute_selected(&mut self.project, 0);
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(
                                        n >= 3,
                                        egui::Button::new("選択：縦方向の均等間隔"),
                                    )
                                    .clicked()
                                {
                                    self.canvas.distribute_selected(&mut self.project, 1);
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(
                                        self.canvas.can_grid_arrange_selection(&self.project),
                                        egui::Button::new("選択：格子状に配置"),
                                    )
                                    .clicked()
                                {
                                    self.canvas.grid_arrange_selected(&mut self.project);
                                    ui.close();
                                }
                                ui.separator();
                                let mut minimap = !self.canvas.hide_minimap;
                                if ui
                                    .checkbox(&mut minimap, "ミニマップ（10ノード以上）")
                                    .changed()
                                {
                                    self.canvas.hide_minimap = !minimap;
                                }
                                if ui.button("メモを追加").clicked() {
                                    let at = self.canvas.center_for_add(&self.project);
                                    self.add_note(at);
                                    ui.close();
                                }
                                if ui.button("値の一覧").clicked() {
                                    self.values_open = !self.values_open;
                                    ui.close();
                                }
                            });
                            let percent = self.project.zoom * 100.;
                            let zoom_label = if percent < 1. {
                                format!("{percent:.4}%")
                            } else {
                                format!("{percent:.0}%")
                            };
                            ui.label(theme::small(zoom_label));
                        });
                    });
                let stale = self.stale();
                self.canvas.set_evaluation_activity(
                    self.pending_compute,
                    self.in_flight.is_some(),
                    self.worker_failed,
                );
                if self.file_picker.is_some() {
                    self.canvas.cover_with_file_picker_once();
                }
                let outcome = if let Some(report) = self.diagnostics.as_ref() {
                    let keyboard_allowed = self.coordinate_popup_allowed();
                    self.canvas.show_with_diagnostics(
                        ui,
                        &mut self.project,
                        self.evaluation.as_ref(),
                        stale,
                        keyboard_allowed,
                        Some(report),
                    )
                } else if self.coordinate_popup_allowed() {
                    self.canvas.show_with_coordinate_keys(
                        ui,
                        &mut self.project,
                        self.evaluation.as_ref(),
                        stale,
                        true,
                    )
                } else {
                    self.canvas
                        .show(ui, &mut self.project, self.evaluation.as_ref(), stale)
                };
                if let Some(e) = outcome.error {
                    self.notify(e, true);
                }
                if let Some(id) = outcome.delete {
                    self.delete_nodes(Some(id), ui.ctx());
                }
                if outcome.name_changed {
                    self.performance.labels_changed();
                }
                if outcome.duplicate {
                    self.duplicate_selected();
                }
                if outcome.toggle_off {
                    self.toggle_off_selected();
                }
                if outcome.bake {
                    self.bake_selected(false);
                }
                if outcome.unbake {
                    self.bake_selected(true);
                }
                if outcome.group {
                    self.make_group();
                }
                if outcome.view_values {
                    self.values_open = true;
                }
                if outcome.open_templates {
                    self.template_open = true;
                }
                if let Some(kind) = outcome.help {
                    self.help_window.open_for(kind);
                }
                if outcome.help_index {
                    self.help_window.open_index();
                }
                if let Some(at) = outcome.add_note_at {
                    self.add_note(at);
                }
                if let Some(at) = outcome.add_at {
                    self.open_palette(at, None);
                }
                if let Some((from, at)) = outcome.drop_wire {
                    // Released on empty canvas: search, then connect the chosen node to `from`.
                    self.open_palette(at, Some(from));
                }
                outcome.coordinates
            })
            .inner
    }
    /// 作品内検索 (Ctrl+F). Finds nodes of the open work and frames them; it never adds
    /// a node. Enter / ↓ moves to the next match, Shift+Enter / ↑ to the previous one,
    /// and Esc closes it. Keys are ignored while an IME composition is in progress.
    fn find_window(&mut self, ctx: &egui::Context) {
        if !self.find_open {
            self.find_ime = false;
            return;
        }
        let composing = ime_input::search_guard(ctx, &mut self.find_ime);
        let shift_enter = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter));
        let enter =
            !composing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let down = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
        let up = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        let escape = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut open = true;
        let mut goto = None;
        egui::Window::new("作品内を検索")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(300.)
            .anchor(egui::Align2::RIGHT_TOP, [-16., 56.])
            .show(ctx, |ui| {
                ui.set_width(300.);
                let (r, committed) = ime_input::singleline(
                    ui,
                    egui::Id::new("graph_find_query"),
                    &self.find_query,
                    |ui, text, id| {
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .id(id)
                                .hint_text("名前・数値・種類で探す")
                                .char_limit(160)
                                .desired_width(f32::INFINITY),
                        )
                    },
                );
                let query_changed = committed.is_some();
                if let Some(text) = committed {
                    self.find_query = text;
                }
                if self.find_focus {
                    r.request_focus();
                    self.find_focus = false;
                }
                // Matches are read after the edit so that this frame shows the new query.
                let matches = ui_polish::find_in_graph(&self.project.graph, &self.find_query);
                let count = matches.len();
                let mut moved = false;
                if query_changed {
                    self.find_cursor = 0;
                    moved = true;
                } else if count > 0 {
                    if enter || down {
                        self.find_cursor = (self.find_cursor + 1) % count;
                        moved = true;
                    }
                    if shift_enter || up {
                        self.find_cursor = (self.find_cursor + count - 1) % count;
                        moved = true;
                    }
                }
                self.find_cursor = self.find_cursor.min(count.saturating_sub(1));
                if moved {
                    goto = matches.get(self.find_cursor).copied();
                }
                if self.find_query.trim().is_empty() {
                    ui.label(theme::small(
                        "Enter で次へ · Shift+Enter で前へ · Esc で閉じる",
                    ));
                } else if count == 0 {
                    ui.colored_label(theme::error(), "一致するノードはありません。");
                } else {
                    ui.label(theme::small(format!(
                        "{} 件 · {} / {}",
                        count,
                        self.find_cursor + 1,
                        count
                    )));
                }
            });
        if let Some(id) = goto {
            self.canvas.select_only(id);
            self.canvas.fit_selection_requested = true;
            self.focus_mode = false;
            self.show_workspace = true;
        }
        if !open || escape {
            self.find_open = false;
        }
    }
    /// Node search popup (Tab / Ctrl+K / double-click / a wire dropped on empty canvas).
    /// Fuzzy ranking, recently used nodes first, ↑ ↓ to move and Enter to add.
    fn palette(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            self.wire_source = None;
            self.palette_ime = false;
            return;
        }
        let mut open = true;
        let mut add = None;
        let mut command = None;
        // Right-click on a row toggles its favourite (applied after the window closes).
        let mut star: Option<NodeKind> = None;
        let ordered = ordered_kinds();
        let wire_source = self.wire_source.and_then(|id| self.project.graph.node(id));
        let wire_type: Option<DataType> = self
            .wire_source
            .and_then(|id| ui_polish::wire_output_type(&self.project.graph, id));
        let wire_name: Option<String> = wire_source.map(|n| n.name.clone());
        let composing = ime_input::search_guard(ctx, &mut self.palette_ime);
        let down = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
        let up = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        let escape = !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        // Keep plain left/right available for moving the search caret.
        let port_next = wire_type.is_some()
            && !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight));
        let port_previous = wire_type.is_some()
            && !composing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft));
        let width = (ctx.content_rect().width() - 40.).clamp(180., 480.);
        let max_height = (ctx.content_rect().height() * 0.52).clamp(80., 390.);
        egui::Window::new("ノードを追加")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(width)
            .anchor(egui::Align2::CENTER_CENTER, [0., 0.])
            .show(ctx, |ui| {
                ui.set_width(width);
                let first = self.palette_focus;
                let mut query_changed = false;
                let id = ui.make_persistent_id("node_palette_query");
                palette_activation::preserve_query_arrow_focus(
                    ui,
                    id,
                    up || down || port_next || port_previous,
                );
                let enter = !composing && palette_activation::take_query_enter(ui, id);
                let (r, committed) = ui
                    .horizontal(|ui| {
                        let edited =
                            ime_input::singleline(ui, id, &self.palette_query, |ui, text, id| {
                                ui.add(
                                    egui::TextEdit::singleline(text)
                                        .id(id)
                                        .hint_text(if wire_type.is_some() {
                                            "円 / twist / 出力:曲線"
                                        } else {
                                            "箱 / move / 入力:数値 / > 保存"
                                        })
                                        .desired_width((width - 85.).max(80.)),
                                )
                            });
                        if !composing
                            && node_search_view::clear_button(
                                ui,
                                &mut self.palette_query,
                                &mut self.palette_cursor,
                            )
                        {
                            query_changed = true;
                            self.palette_focus = true;
                        }
                        edited
                    })
                    .inner;
                // A clear in the same frame wins over the stale committed text.
                if let Some(text) = committed
                    && !query_changed
                {
                    self.palette_query = text;
                    query_changed = true;
                }
                if first {
                    r.request_focus();
                    self.palette_focus = false;
                }
                if query_changed {
                    self.palette_cursor = 0;
                    self.palette_wire_port = 0;
                }
                if let Some(name) = &wire_name {
                    ui.label(theme::small(format!(
                        "{} · {} と接続できる候補のみ",
                        name,
                        wire_type.map(DataType::label).unwrap_or("データ")
                    )));
                }
                if wire_type.is_none()
                    && let Some(commands) = ui_polish::rank_commands(&self.palette_query)
                {
                    let last = commands.len().saturating_sub(1);
                    if down && !query_changed {
                        self.palette_cursor = (self.palette_cursor + 1).min(last);
                    }
                    if up && !query_changed {
                        self.palette_cursor = self.palette_cursor.saturating_sub(1);
                    }
                    self.palette_cursor = self.palette_cursor.min(last);
                    if enter && !query_changed {
                        command = commands.get(self.palette_cursor).copied();
                    }
                    ui.label(theme::small(format!(
                        "操作 {} 件 · ↑↓ / Enter",
                        commands.len()
                    )));
                    egui::ScrollArea::vertical()
                        .max_height(max_height)
                        .show(ui, |ui| {
                            for (index, item) in commands.iter().enumerate() {
                                let response =
                                    ui.selectable_label(index == self.palette_cursor, item.label());
                                if index == self.palette_cursor
                                    && (first || up || down || query_changed)
                                {
                                    response.scroll_to_me(None);
                                }
                                if palette_activation::visible_result_clicked(ui, &response) {
                                    command = Some(*item);
                                }
                            }
                            if commands.is_empty() {
                                ui.label("操作が見つかりません。「>」だけで一覧を表示します。");
                            }
                        });
                    return;
                }
                if wire_type.is_none() {
                    ui.label(theme::small(
                        "「>」から保存・書き出しなどの操作を検索できます。",
                    ));
                }
                let matches = palette_type_filter::rank(
                    ordered,
                    &self.palette_query,
                    &self.recent,
                    wire_type,
                );
                let last = matches.len().saturating_sub(1);
                if down && !query_changed {
                    self.palette_cursor = (self.palette_cursor + 1).min(last);
                    self.palette_wire_port = 0;
                }
                if up && !query_changed {
                    self.palette_cursor = self.palette_cursor.saturating_sub(1);
                    self.palette_wire_port = 0;
                }
                self.palette_cursor = self.palette_cursor.min(last);
                if let Some(source) = wire_type
                    && let Some(kind) = matches.get(self.palette_cursor)
                {
                    let ports = ui_polish::compatible_inputs(*kind, source);
                    if port_next {
                        self.palette_wire_port =
                            (self.palette_wire_port + 1).min(ports.len().saturating_sub(1));
                    }
                    if port_previous {
                        self.palette_wire_port = self.palette_wire_port.saturating_sub(1);
                    }
                    self.palette_wire_port =
                        self.palette_wire_port.min(ports.len().saturating_sub(1));
                    if let Some(port) = ports.get(self.palette_wire_port) {
                        ui.label(theme::small(format!(
                            "接続先: {}（{}） · Alt + ←/→ で端子切替 {}/{}",
                            port.label,
                            port.kind.label(),
                            self.palette_wire_port + 1,
                            ports.len()
                        )));
                    }
                }
                if enter && !query_changed {
                    add = matches.get(self.palette_cursor).copied();
                }
                let state = node_search_view::view(false, matches.len());
                node_search_view::show_status(ui, state, wire_type.is_some());
                let cursor = self.palette_cursor;
                node_search_view::results_scroll(ui, max_height, |ui| {
                    for (index, kind) in matches.iter().enumerate() {
                        let spec = kind.spec();
                        let favorite = self.shelf.is_favorite(*kind);
                        let response = ui
                            .horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(egui::vec2(26., 26.), Sense::hover());
                                node_icons::paint(
                                    ui.painter(),
                                    r,
                                    *kind,
                                    spec.category,
                                    theme::category_color(spec.category),
                                );
                                let star = if favorite { "★ " } else { "" };
                                let row = ui
                                    .selectable_label(
                                        index == cursor,
                                        format!("{star}{}", spec.label),
                                    )
                                    .on_hover_text(spec.description);
                                theme::pill(
                                    ui,
                                    spec.category,
                                    theme::category_color(spec.category),
                                );
                                ui.label(theme::small(ui_polish::signature(*kind)));
                                row
                            })
                            .inner;
                        response.context_menu(|ui| {
                            let text = if favorite {
                                "★ お気に入りから外す"
                            } else {
                                "★ お気に入りに追加"
                            };
                            if ui.button(text).clicked() {
                                star = Some(*kind);
                                ui.close();
                            }
                        });
                        if index == cursor && (first || up || down || query_changed) {
                            response.scroll_to_me(None);
                        }
                        if palette_activation::visible_result_clicked(ui, &response) {
                            if self.palette_cursor != index {
                                self.palette_wire_port = 0;
                            }
                            self.palette_cursor = index;
                            add = Some(*kind);
                        }
                    }
                });
            });
        // Cancel before applying same-frame keyboard or mouse actions, and
        // do not leave a disconnected palette's wire for another Add action.
        if !open || escape {
            self.palette_open = false;
            self.wire_source = None;
            self.palette_wire_port = 0;
            return;
        }
        if let Some(kind) = star {
            self.toggle_favorite(kind);
        }
        if let Some(command) = command {
            self.palette_open = false;
            self.wire_source = None;
            self.execute_palette_command(command, ctx);
        } else if let Some(kind) = add {
            self.add_node(kind, Some(self.palette_position));
        }
    }

    fn execute_palette_command(&mut self, command: ui_polish::PaletteCommand, ctx: &egui::Context) {
        use ui_polish::PaletteCommand::*;
        match command {
            New => self.open_new_project_dialog(),
            Open => self.open_dialog(ctx),
            Save => {
                self.save_with_drafts(false, ctx);
            }
            SaveAs => {
                self.save_with_drafts(true, ctx);
            }
            SaveCopy => self.open_save_copy(),
            Export => self.stl_export.open_dialog(),
            Help => self.open_help(),
            Tutorial => self.tutorial.start(),
            Examples => self.template_open = true,
            Shortcuts => self.shortcuts_open = true,
            Diagnostics => self.diagnostics_window.open = true,
            Fit => {
                self.canvas.fit_requested = true;
                self.fit_preview();
            }
        }
    }

    fn command_context(&self) -> AppCommandContext {
        let single = if self.canvas.selected.len() == 1 {
            self.canvas.selected.iter().next().copied()
        } else {
            None
        };
        let step_export_ready = single.is_some_and(|id| {
            self.project
                .graph
                .node(id)
                .is_some_and(|node| node.kind == NodeKind::ExactStepExport && !node.off)
                && !self.stale()
                && self
                    .evaluation
                    .as_ref()
                    .and_then(|evaluation| evaluation.outputs.get(&id))
                    .is_some_and(Result::is_ok)
        });
        AppCommandContext {
            can_undo: self.can_undo_edit(),
            can_redo: self.can_redo_edit(),
            has_selection: !self.canvas.selected.is_empty(),
            stale: self.stale(),
            step_export_ready,
        }
    }

    fn cycle_theme(&mut self, ctx: &egui::Context) {
        let all = theme::Mode::ALL;
        let next = all
            .iter()
            .position(|mode| *mode == self.theme_mode)
            .and_then(|index| all.get((index + 1) % all.len()))
            .copied()
            .unwrap_or(theme::Mode::Melt);
        self.set_theme(next, ctx);
    }

    fn toggle_canvas_grid(&mut self) {
        self.canvas.hide_grid = !self.canvas.hide_grid;
        let line = if self.canvas.hide_grid {
            "grid=off"
        } else {
            "grid=on"
        };
        if let Err(error) = ui_polish::save_setting_line(line) {
            self.notify(error, true);
        }
    }

    fn open_3dm_export(&mut self) {
        self.file_picker = Some(FilePicker::new(
            FileTask::Export3dm,
            self.start_directory(),
            export_3dm_file_name(&self.project.name),
        ));
    }

    fn open_step_export_from_selection(&mut self) {
        let mut selected = self.canvas.selected.iter().copied();
        let Some(id) = selected.next() else {
            self.notify("STEP 書き出しノードを1つ選んでください。", false);
            return;
        };
        if selected.next().is_some() {
            self.notify("STEP 書き出しノードを1つだけ選んでください。", false);
            return;
        }
        let ready = self.project.graph.node(id).is_some_and(|node| {
            node.kind == NodeKind::ExactStepExport
                && !node.off
                && !self.stale()
                && self
                    .evaluation
                    .as_ref()
                    .and_then(|evaluation| evaluation.outputs.get(&id))
                    .is_some_and(Result::is_ok)
        });
        if !ready {
            self.notify(
                "STEP 書き出しノードを選び、計算が終わってから実行してください。",
                false,
            );
            return;
        }
        self.step_export = Some((id, self.revision));
        self.file_picker = Some(FilePicker::new(
            FileTask::ExportStep,
            self.start_directory(),
            format!("{}.step", safe_name(&self.project.name)),
        ));
    }

    fn execute_command(&mut self, action: CommandAction, ctx: &egui::Context) {
        use CommandAction::*;
        if self.workspace_mode.is_cad()
            && matches!(
                action,
                Duplicate
                    | Delete
                    | FitSelection
                    | ToggleCanvasGrid
                    | ToggleSnap
                    | ToggleMinimap
                    | ToggleLibrary
                    | ToggleWorkspacePanel
                    | ToggleFocusMode
                    | Tutorial
            )
        {
            self.notify(
                "ノード操作はノード・混合ワークスペースで実行してください。",
                false,
            );
            return;
        }
        match action {
            NewProject => self.open_new_project_dialog(),
            OpenProject => self.open_dialog(ctx),
            SaveProject => {
                self.save_with_drafts(false, ctx);
            }
            SaveProjectAs => {
                self.save_with_drafts(true, ctx);
            }
            SaveProjectCopy => self.open_save_copy(),
            ExportStl => self.stl_export.open_dialog(),
            ExportStep => self.open_step_export_from_selection(),
            Export3dm => self.open_3dm_export(),
            Templates => self.template_open = true,
            Undo => self.undo(ctx),
            Redo => self.redo(ctx),
            Duplicate => self.duplicate_selected(),
            Delete => self.delete_selected(ctx),
            DirectCad => self.cad_commands.open(),
            FitAll => {
                self.canvas.fit_requested = true;
                self.fit_preview();
            }
            FitSelection => self.canvas.fit_selection_requested = true,
            ToggleCanvasGrid => self.toggle_canvas_grid(),
            ToggleViewportGrid => self.viewport.show_grid = !self.viewport.show_grid,
            ToggleWireframe => self.viewport.wireframe = !self.viewport.wireframe,
            ToggleSnap => self.toggle_snap(),
            ViewTop => self.viewport.set_view("top"),
            ViewFront => self.viewport.set_view("front"),
            ViewRight => self.viewport.set_view("right"),
            ViewIso => self.viewport.set_view("iso"),
            ToggleMinimap => self.canvas.hide_minimap = !self.canvas.hide_minimap,
            ToggleLibrary => {
                if self.focus_mode {
                    self.focus_mode = false;
                    self.show_library = true;
                } else {
                    self.show_library = !self.show_library;
                }
            }
            ToggleWorkspacePanel => {
                if self.focus_mode {
                    self.focus_mode = false;
                    self.show_workspace = true;
                } else {
                    self.show_workspace = !self.show_workspace;
                }
            }
            ToggleInspector => self.show_inspector = !self.show_inspector,
            ToggleFocusMode => self.focus_mode = !self.focus_mode,
            ResetPanelLayout => self.reset_panel_layout(ctx),
            PresentationMode => self.switch_workspace(WorkspaceMode::Presentation),
            CycleTheme => self.cycle_theme(ctx),
            Diagnostics => self.diagnostics_window.open = true,
            ControlPanel => self.control_panel.open = true,
            ValuesWindow => self.values_open = true,
            HelpDictionary => self.help_window.open_index(),
            HelpGettingStarted => self.help_open = true,
            Shortcuts => self.shortcuts_open = true,
            Tutorial => self.tutorial.start(),
        }
    }
    /// Configurable app shortcuts (panel-local input stays in its own handler),
    /// plus a searchable, read-only catalog of default keys and gestures.
    fn shortcuts_dialog(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        let mut open = true;
        let mut error = None;
        egui::Window::new("キーボードショートカット / Keyboard shortcuts")
            .open(&mut open)
            .collapsible(false)
            .default_width(560.)
            .max_width((ctx.content_rect().width() - 48.0).clamp(260.0, 560.0))
            .anchor(egui::Align2::CENTER_CENTER, [0., 0.])
            .show(ctx, |ui| {
                ui.label(theme::small(
                    "Windows: Ctrl 表記。? はノード検索です。ヘルプはメニューや操作検索から開けます。",
                ));
                ui.add_space(6.);
                egui::ScrollArea::vertical()
                    .id_salt("keyboard_shortcuts_body")
                    .max_height((ctx.content_rect().height() - 190.0).max(120.0))
                    .show(ui, |ui| {
                        if let Err(message) = self.keyboard_bindings.editor(ui) {
                            error = Some(message);
                        }
                        ui.separator();
                        ui.collapsing("固定操作と既定の操作一覧", |ui| {
                            ui.label("一覧の変更可能なキーは既定値です。現在の割り当ては上の設定欄を参照してください。");
                            ui.horizontal(|ui| {
                                ui.label("検索 / Search");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.shortcuts_search)
                                        .hint_text("操作名・English・Ctrl+S・未割当"),
                                );
                                if ui.small_button("クリア").clicked() {
                                    self.shortcuts_search.clear();
                                }
                            });
                            let entries = crate::shortcut_help::rows();
                            let matches =
                                crate::shortcut_help::search(&entries, &self.shortcuts_search);
                            ui.label(theme::small(format!(
                                "{} / {} 件（未割当操作も表示）",
                                matches.len(),
                                entries.len(),
                            )));
                            ui.add_space(6.);
                            egui::Grid::new("shortcut_grid")
                                .num_columns(2)
                                .spacing([16., 7.])
                                .striped(true)
                                .show(ui, |ui| {
                                    for row in matches {
                                        let color = if row.assigned {
                                            theme::teal()
                                        } else {
                                            ui.visuals().weak_text_color()
                                        };
                                        ui.label(RichText::new(row.keys.as_str()).size(12.).color(color));
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&row.label_ja).size(12.))
                                                .on_hover_text(&row.keywords_en);
                                            if row.duplicate {
                                                ui.label(RichText::new("同じキーの登録あり / Duplicate")
                                                    .size(10.).color(ui.visuals().warn_fg_color));
                                            }
                                        });
                                        ui.end_row();
                                    }
                                });
                        });
                    });
            });
        self.shortcuts_open = open;
        if let Some(message) = error {
            self.notify(message, true);
        }
    }
    fn template_dialog(&mut self, ctx: &egui::Context) {
        if !self.template_open
            || self.departure_modal_active()
            || self.new_project_open
            || self.project_properties_name.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.project_open_failure.is_some()
            || self.file_picker.is_some()
            || ctx.input(|input| input.viewport().close_requested())
        {
            return;
        }
        let keyboard_allowed = !self.keyboard_bindings.ime_blocked
            && !self.find_open
            && !egui::Popup::is_any_open(ctx);
        let focus_was_taken = ctx.wants_keyboard_input();
        let mut gallery_has_focus = false;
        let mut open = true;
        let mut chosen = None;
        let viewport = ctx.content_rect();
        let width = (viewport.width() - 48.).clamp(160., 570.);
        // Reserve space for the title bar, introduction and window margins.
        let list_height = (viewport.height() - 128.).max(64.);
        egui::Window::new("作品例からはじめる")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(width)
            .max_width(width)
            .anchor(egui::Align2::CENTER_CENTER, [0., 0.])
            .show(ctx, |ui| {
                ui.label("完成したグラフを開いて、ひとつ数値を変えてみよう。");
                ui.add_space(12.);
                egui::ScrollArea::vertical()
                    .id_salt("template_cards")
                    .max_height(list_height)
                    .show(ui, |ui| {
                        for (index, t) in templates::TEMPLATES.iter().enumerate() {
                            egui::Frame::new()
                                .fill(theme::card_bg())
                                .corner_radius(8)
                                .inner_margin(14)
                                .show(ui, |ui| {
                                    // Reserve the action's width before wrapping the description.
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let button = ui.button("開く →");
                                        let focused = button.has_focus();
                                        gallery_has_focus |= focused;
                                        let clip = ui.clip_rect();
                                        let keyboard_activation = ui.input(|input| {
                                            input.key_pressed(egui::Key::Enter)
                                                || input.key_pressed(egui::Key::Space)
                                        });
                                        if keyboard_allowed
                                            && focused
                                            && !clip.contains_rect(button.rect)
                                            && (button.gained_focus() || keyboard_activation)
                                        {
                                            button.scroll_to_me_animation(
                                                None,
                                                egui::style::ScrollAnimation::none(),
                                            );
                                        }
                                        if button.clicked_by(egui::PointerButton::Primary)
                                            || (button.clicked()
                                                && (!keyboard_activation
                                                    || (keyboard_allowed
                                                        && clip.contains(button.rect.center()))))
                                        {
                                            chosen = Some(index);
                                        }
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(t.name).strong().size(15.));
                                            ui.label(theme::small(t.description));
                                        });
                                    });
                                });
                            ui.add_space(3.);
                        }
                    });
            });
        let escape = keyboard_allowed
            && (!focus_was_taken || gallery_has_focus)
            && ctx.input_mut(|input| {
                let mut fresh = false;
                input.events.retain(|event| {
                    let matched = matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            modifiers: egui::Modifiers::NONE,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    );
                    fresh |= matched;
                    !matched
                });
                fresh
            });
        self.template_open = open && !escape;
        if self.template_open
            && let Some(index) = chosen
        {
            self.template_open = false;
            self.request(PendingAction::Template(index), ctx);
        }
    }
    fn stl_sources(&self) -> StlSources {
        // File dialogs can accept a path before this frame's graph edits queue a revision.
        let edited =
            !self.stale() && !same_calculation(&self.edits.previous.graph, &self.project.graph);
        let (output, selected) = if edited {
            let message = "形状を更新中です。更新が終わってから書き出してください。";
            (Err(message.into()), Err(message.into()))
        } else {
            (self.result_trees(), self.selected_trees())
        };
        StlSources {
            output,
            selected,
            selection: self.canvas.selected.iter().copied().collect(),
            output_follows_selection: !self
                .project
                .graph
                .nodes
                .iter()
                .any(|n| n.kind == NodeKind::Output),
            revision: self.result_revision,
            base_name: safe_name(&self.project.name),
            start_dir: self.start_directory(),
        }
    }
    /// Trees of the nodes selected on the canvas (選択ノード mode).
    fn selected_trees(&self) -> Result<Vec<Tree>, String> {
        if self.stale() {
            return Err("形状を更新中です。更新が終わってから書き出してください。".into());
        }
        let Some(e) = &self.evaluation else {
            return Err("形状の計算が完了していません。".into());
        };
        if self.canvas.selected.is_empty() {
            return Err("書き出すノードを選んでください。".into());
        }
        let mut trees = Vec::new();
        for id in &self.canvas.selected {
            match e.outputs.get(id) {
                Some(Ok(tree)) => trees.push(tree.clone()),
                Some(Err(error)) => {
                    return Err(format!("選んだノードを計算できません: {error}"));
                }
                None => return Err("選んだノードの計算結果がまだありません。".into()),
            }
        }
        Ok(trees)
    }
    fn stl_request(&mut self, request: Option<UiRequest>) {
        match request {
            Some(UiRequest::Pick {
                task,
                directory,
                file_name,
            }) => {
                self.file_picker = Some(FilePicker::new(task, directory, file_name));
            }
            Some(UiRequest::PickSlicer { directory }) => {
                self.file_picker = Some(FilePicker::new(
                    FileTask::PickSlicer,
                    directory,
                    String::new(),
                ));
            }
            None => {}
        }
    }
    fn flush_stl_notice(&mut self) {
        if self.stl_export.take_output_stl_success()
            && let Some(evaluation) = &self.evaluation
        {
            self.tutorial
                .record_stl_export(&self.project.graph, evaluation);
        }
        if let Some((text, error)) = self.stl_export.take_notice() {
            self.notify(text, error);
        }
    }
    fn stl_quick_shortcut(&mut self, ctx: &egui::Context) {
        if stl_export_ui::quick_export_pressed(ctx) {
            let sources = self.stl_sources();
            let request = self.stl_export.quick(&sources);
            self.stl_request(request);
            self.flush_stl_notice();
        }
    }
    fn stl_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.stl_export.is_open() {
            return;
        }
        let sources = self.stl_sources();
        let request = self.stl_export.show(ctx, &sources);
        self.stl_request(request);
        self.flush_stl_notice();
    }
    fn gcode_dialog(&mut self, ctx: &egui::Context) {
        if !self.gcode.is_open() {
            return;
        }
        let trees = self.result_trees();
        if self.gcode.show(ctx, &trees) {
            self.file_picker = Some(FilePicker::new(
                FileTask::ExportGcode,
                self.start_directory(),
                format!("{}.gcode", safe_name(&self.project.name)),
            ));
        }
    }
    fn help_dialog(&mut self, ctx: &egui::Context) {
        let (action, scale_committed) =
            crate::getting_started::show(ctx, &mut self.help_open, &mut self.ui_scale);
        if scale_committed
            && self.screenshot.is_none()
            && let Err(e) = ui_polish::save_setting_line(&format!("ui_scale={:.2}", self.ui_scale))
        {
            self.notify(e, true);
        }
        match action {
            Some(crate::getting_started::Action::Examples) => self.template_open = true,
            Some(crate::getting_started::Action::Dictionary) => self.help_window.open_index(),
            Some(crate::getting_started::Action::Shortcuts) => self.shortcuts_open = true,
            None => {}
        }
    }
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm_action.clone() else {
            return;
        };
        // A focused egui button can synthesize a click from a held key.
        // Do not let a key already down when this dialog opened discard edits.
        let activated = |response: egui::Response| {
            if !response.clicked() || response.clicked_by(egui::PointerButton::Primary) {
                return response.clicked();
            }
            ctx.input(|input| {
                let mut saw_repeat = false;
                for event in &input.events {
                    if let egui::Event::Key {
                        key: egui::Key::Enter | egui::Key::Space,
                        pressed: true,
                        repeat,
                        ..
                    } = event
                    {
                        if !repeat {
                            return true;
                        }
                        saw_repeat = true;
                    }
                }
                !saw_repeat
            })
        };
        let modal = egui::Modal::new(egui::Id::new("unsaved_changes")).show(ctx, |ui| {
            ui.set_width(390.);
            ui.heading("作品に未保存の変更があります");
            ui.add_space(9.);
            unsaved_presentation::departure_message(
                ui,
                &self.project.name,
                self.dirty,
                self.file_path.as_deref(),
                &action,
            );
            ui.add_space(14.);
            let (save, discard, back) = ui
                .horizontal(|ui| {
                    let save = activated(ui.button("保存して進む"));
                    let discard = activated(ui.button("保存せず進む"));
                    let back = activated(ui.button("戻る"));
                    (save, discard, back)
                })
                .inner;
            let save_as = self.file_path.is_some()
                && !self.recovered_copy
                && activated(ui.button("名前を付けて保存して進む"));
            (save, discard, back, save_as)
        });
        let (save, discard, back, save_as) = modal.inner;
        // Escape is equivalent to Back, without changing backdrop behavior.
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if back || escape {
            self.confirm_action = None;
        } else if save {
            self.confirm_action = None;
            self.save_before_pending_action(action, ctx);
        } else if save_as {
            self.confirm_action = None;
            self.save(true);
            if let Some(picker) = &mut self.file_picker {
                picker.defer_filename_focus_to_picker();
            }
            self.after_save = Some(action);
        } else if discard {
            self.confirm_action = None;
            self.perform(action, ctx);
        }
    }
    fn oversized_drafts_dialog(&mut self, ctx: &egui::Context) {
        if self.oversized_pending.is_none() {
            return;
        }
        // An existing confirmation, recovery or picker modal owns the frame.
        // The history and delete dialogs already wait behind this one, so only
        // the base modals can take precedence here.
        if self.base_modal_blocks() {
            return;
        }
        let gcode = crate::gcode_ui::oversized_script_draft_count(ctx, &self.project.graph);
        let script = crate::script_ui::oversized_script_draft_count(ctx, &self.project.graph);
        let modal = egui::Modal::new(egui::Id::new("oversized_script_drafts")).show(ctx, |ui| {
            ui.set_width(480.);
            ui.heading("上限を超えた未適用の下書きがあります");
            ui.label(format!(
                "Gコード {gcode} 件 / スクリプト {script} 件が上限（8,192 バイト）を超えています。"
            ));
            ui.label(
                "文字数を上限内に直して「適用」するか、下書きを破棄してから保存・終了してください。保存済みの文章は変更していません。",
            );
            ui.add_space(12.);
            ui.horizontal_wrapped(|ui| {
                let back = ui.button("編集に戻る（下書きを保持）").clicked();
                let discard = ui
                    .button("未適用の下書きを破棄して続行")
                    .clicked();
                (back, discard)
            })
            .inner
        });
        let (back, discard) = modal.inner;
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if back || escape {
            self.oversized_pending = None;
        } else if discard {
            let Some(intent) = self.oversized_pending.take() else {
                return;
            };
            crate::gcode_ui::discard_oversized_script_drafts(ctx, &self.project.graph);
            crate::script_ui::discard_oversized_script_drafts(ctx, &self.project.graph);
            match intent {
                DraftIntent::Save {
                    then: Some(action), ..
                } => self.save_before_pending_action(action, ctx),
                DraftIntent::Save {
                    save_as,
                    then: None,
                } => {
                    self.save_with_drafts(save_as, ctx);
                }
                DraftIntent::Departure(action) => self.request(action, ctx),
            }
        }
    }

    /// Changed drafts that no longer match the current node cannot be applied,
    /// so leaving the document would silently drop them. Keep them by default;
    /// only an explicit discard resumes the interrupted save or departure.
    fn changed_drafts_dialog(&mut self, ctx: &egui::Context) {
        if self.changed_drafts_pending.is_none() {
            return;
        }
        // The oversized dialog keeps precedence; the history and delete
        // dialogs already wait behind both draft dialogs.
        if self.base_modal_blocks() || self.oversized_pending.is_some() {
            return;
        }
        let gcode = crate::gcode_ui::changed_script_draft_count(ctx);
        let script = crate::script_ui::changed_script_draft_count(ctx);
        if gcode + script == 0 {
            self.changed_drafts_pending = None;
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("unapplied_script_drafts")).show(ctx, |ui| {
            ui.set_width(500.);
            ui.heading("未適用の下書きが残っています");
            ui.label(format!(
                "Gコード {gcode} 件 / スクリプト {script} 件の未適用の下書きは、現在のノードに適用できません（編集開始時の文章から変わっているか、対象のノードがありません）。"
            ));
            ui.label(
                "保存済みの文章は変更していません。下書きを保持して編集を続けるか、下書きを破棄して続行してください。",
            );
            ui.add_space(12.);
            ui.horizontal_wrapped(|ui| {
                let back = ui.button("編集に戻る（下書きを保持）").clicked();
                let discard = ui.button("未適用の下書きを破棄して続行").clicked();
                (back, discard)
            })
            .inner
        });
        let (back, discard) = modal.inner;
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if back || escape {
            self.changed_drafts_pending = None;
        } else if discard {
            let Some(intent) = self.changed_drafts_pending.take() else {
                return;
            };
            crate::gcode_ui::discard_changed_script_drafts(ctx);
            crate::script_ui::discard_changed_script_drafts(ctx);
            match intent {
                DraftIntent::Save {
                    then: Some(action), ..
                } => self.save_before_pending_action(action, ctx),
                DraftIntent::Save {
                    save_as,
                    then: None,
                } => {
                    self.save_with_drafts(save_as, ctx);
                }
                DraftIntent::Departure(action) => self.request(action, ctx),
            }
        }
    }

    fn history_drafts_dialog(&mut self, ctx: &egui::Context) {
        let Some(direction) = self.history_drafts_pending else {
            return;
        };
        // Existing confirmation, recovery, and oversized-draft modals keep precedence.
        if self.existing_modal_blocks_history() || self.delete_drafts_pending.is_some() {
            return;
        }
        let Some(target) = self.peek_history_target(direction) else {
            self.history_drafts_pending = None;
            return;
        };
        let gcode =
            crate::gcode_ui::affected_script_draft_count(ctx, &self.project.graph, &target.graph);
        let script =
            crate::script_ui::affected_script_draft_count(ctx, &self.project.graph, &target.graph);
        if gcode + script == 0 {
            self.history_drafts_pending = None;
            return;
        }
        let action = direction.label();
        let modal = egui::Modal::new(egui::Id::new("history_script_drafts")).show(ctx, |ui| {
            ui.set_width(500.);
            ui.heading("履歴を移動すると未適用の下書きが失われます");
            ui.label(format!(
                "Gコード {gcode} 件 / スクリプト {script} 件の未適用の下書きが、{action} の移動先では使えません。"
            ));
            ui.label(
                "保存済みの文章は変更していません。対象の下書きだけを破棄して履歴を移動するか、移動を中止して編集を続けてください。",
            );
            ui.add_space(12.);
            ui.horizontal_wrapped(|ui| {
                let back = ui
                    .button("履歴移動を中止（下書きを保持）")
                    .clicked();
                let discard = ui
                    .button("対象の下書きを破棄して履歴移動")
                    .clicked();
                (back, discard)
            })
            .inner
        });
        let (back, discard) = modal.inner;
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if back || escape {
            self.history_drafts_pending = None;
        } else if discard {
            let Some(direction) = self.history_drafts_pending.take() else {
                return;
            };
            let Some(target) = self.peek_history_target(direction) else {
                return;
            };
            crate::gcode_ui::discard_affected_script_drafts(
                ctx,
                &self.project.graph,
                &target.graph,
            );
            crate::script_ui::discard_affected_script_drafts(
                ctx,
                &self.project.graph,
                &target.graph,
            );
            match direction {
                HistoryNavigation::Undo => self.undo_now(ctx, false),
                HistoryNavigation::Redo => self.redo_now(ctx),
            }
        }
    }

    fn delete_drafts_dialog(&mut self, ctx: &egui::Context) {
        let Some(intent) = self.delete_drafts_pending.as_ref() else {
            return;
        };
        if self.existing_modal_blocks_history() || self.history_drafts_pending.is_some() {
            return;
        }
        let gcode = intent.gcode;
        let script = intent.script;
        let modal = egui::Modal::new(egui::Id::new("delete_script_drafts")).show(ctx, |ui| {
            ui.set_width(500.);
            ui.heading("削除すると未適用の下書きが失われます");
            ui.label(format!(
                "削除対象のノードに、未適用の下書きが Gコード {gcode} 件 / スクリプト {script} 件あります。"
            ));
            ui.label(
                "保存済みの文章は変更していません。対象の下書きだけを破棄してノードを削除するか、削除を中止して編集を続けてください。",
            );
            ui.add_space(12.);
            ui.horizontal_wrapped(|ui| {
                let back = ui.button("削除を中止（下書きを保持）").clicked();
                let discard = ui.button("対象の下書きを破棄して削除").clicked();
                (back, discard)
            })
            .inner
        });
        let (back, discard) = modal.inner;
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if back || escape {
            self.delete_drafts_pending = None;
        } else if discard {
            let Some(intent) = self.delete_drafts_pending.take() else {
                return;
            };
            self.delete_nodes_now(ctx, &intent.targets);
        }
    }

    fn recovery_dialog(&mut self, ctx: &egui::Context) {
        if self.recovery.is_empty() {
            return;
        }
        let (selected, skip, inspect) =
            recovery_modal_choice(ctx, &self.recovery, self.recovery_inspection.as_ref());
        if skip {
            self.recovery.clear();
            self.recovery_inspection = None;
        } else if let Some(path) = selected {
            if let Err(error) = self.restore_recovery(&path, ctx) {
                self.notify(format!("復旧できませんでした: {error}"), true);
            }
        } else if let Some(path) = inspect {
            let summary = persistence::recovery_comparison_label(&path)
                .unwrap_or_else(|error| format!("復旧できません: {error}"));
            self.recovery_inspection = Some((path, summary));
            ctx.request_repaint();
        }
    }

    fn restore_recovery(&mut self, path: &Path, ctx: &egui::Context) -> Result<(), String> {
        // Validate (including the recovery checksum) before mutating the
        // active document or any UI state.
        let recovery = persistence::load_recovery(path)?;
        self.install_document(recovery, None, true, ctx);
        self.recovery_inspection = None;
        Ok(())
    }
    /// 「名前」: message for the selected node's error, else the first error.
    fn error_line(&self, e: &Evaluation) -> Option<String> {
        let selected = self.canvas.selected.iter().next_back().copied();
        let pick = selected
            .and_then(|id| {
                e.outputs
                    .get(&id)
                    .and_then(|r| r.as_ref().err())
                    .map(|m| (id, m))
            })
            .or_else(|| {
                e.outputs
                    .iter()
                    .find_map(|(id, r)| r.as_ref().err().map(|m| (*id, m)))
            })?;
        let name = self
            .project
            .graph
            .node(pick.0)
            .map(|n| n.name.as_str())
            .unwrap_or("?");
        let message: String = pick.1.chars().take(90).collect();
        Some(format!("「{name}」: {message}"))
    }
    fn values_window(&mut self, ctx: &egui::Context, stale: bool) {
        if !self.values_open {
            return;
        }
        let mut open = true;
        let id = self.canvas.selected.iter().next_back().copied();
        let title = id
            .and_then(|id| self.project.graph.node(id))
            .map(|n| format!("値を見る · {}", n.name))
            .unwrap_or_else(|| "値を見る".into());
        crate::panel_layout::FloatingPanel::Values
            .window(ctx)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(RichText::new(title).strong());
                let Some(id) = id else {
                    ui.label(theme::small(
                        "キャンバスでノードを選ぶと、その出力が表示されます。",
                    ));
                    return;
                };
                show_values_window_result(
                    ui,
                    stale,
                    self.evaluation.as_ref().and_then(|e| e.outputs.get(&id)),
                );
            });
        self.values_open = open;
    }
    fn write_recovery_snapshot(&mut self) -> Result<(), String> {
        if self.recovery_slot.is_none() {
            let legacy_path =
                recovery_path().ok_or_else(|| "自動保存先が見つかりません。".to_string())?;
            self.recovery_slot = Some(persistence::RecoverySlot::new(&legacy_path)?);
        }
        // The shutdown checkpoint needs the same recovery guarantee as the
        // periodic autosave: never fail forever because the latest snapshot
        // became unreadable or read-only. Rotation keeps that old snapshot.
        // There is no notification target during shutdown, so the rotation
        // flag from the checksum-aware save is intentionally discarded.
        self.recovery_slot
            .as_mut()
            .ok_or_else(|| "自動保存先が見つかりません。".to_string())?
            .save_rotating(&self.project)?;
        Ok(())
    }

    fn save_recovery(&mut self) {
        if !self.dirty || self.last_autosave.elapsed() < RECOVERY_INTERVAL {
            return;
        }
        let result = (|| {
            if self.recovery_slot.is_none() {
                let legacy_path =
                    recovery_path().ok_or_else(|| "自動保存先が見つかりません。".to_string())?;
                self.recovery_slot = Some(persistence::RecoverySlot::new(&legacy_path)?);
            }
            self.recovery_slot
                .as_mut()
                .ok_or_else(|| "自動保存先が見つかりません。".to_string())?
                .save_rotating_with_reason(&self.project)
        })();
        match result {
            Ok(Some(reason)) => {
                let message = match reason {
                    persistence::RecoveryRotationReason::UnusableCheckpoint => {
                        "破損した復旧ファイルを保持し、新しい自動保存を作成しました。"
                    }
                    persistence::RecoveryRotationReason::ReadOnlyPrevious => {
                        "読み取り専用の復旧ファイルを保持し、新しい自動保存を作成しました。"
                    }
                };
                self.notify(message, false);
            }
            Ok(None) => {}
            Err(error) => self.notify(autosave_failure_message(&error), true),
        }
        self.last_autosave = Instant::now();
    }
}

fn autosave_failure_message(error: &str) -> String {
    if persistence::is_project_too_large(error) {
        // Saving manually cannot succeed while the encoded project is over
        // the same hard limit. Name the actionable cause instead of sending
        // the user to an impossible Save/Save As retry.
        "自動保存できません。作品が 8 MB の上限を超えています。ノード、スクリプト、大きな形状を減らしてから保存してください。現在の変更はまだ保護されていません。".into()
    } else {
        format!("自動保存に失敗しました。手動で保存してください: {error}")
    }
}

// An unexpected renderer/event-loop exit can bypass a user-approved close.
// Reuse the existing recovery slot, never the original project file.
// This is not GPU-loss detection or OpenGL context recreation: it protects
// committed in-memory edits only when eframe reaches its shutdown callback.
fn checkpoint_unexpected_exit(
    dirty: bool,
    allow_close: bool,
    screenshot_active: bool,
    checkpoint: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if dirty && !allow_close && !screenshot_active {
        checkpoint()?;
    }
    Ok(())
}

#[cfg(test)]
mod unexpected_exit_checkpoint_tests {
    use super::*;
    use std::cell::Cell;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn injected_checkpoint_failure_is_returned_without_retry() {
        let calls = Cell::new(0);
        let result = checkpoint_unexpected_exit(true, false, false, || {
            calls.set(calls.get() + 1);
            Err("injected recovery write failure".into())
        });
        assert_eq!(result, Err("injected recovery write failure".into()));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn clean_approved_and_screenshot_exits_skip_checkpoint() {
        for (dirty, allow_close, screenshot_active) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let result = checkpoint_unexpected_exit(dirty, allow_close, screenshot_active, || {
                panic!("unexpected recovery write")
            });
            assert!(result.is_ok());
        }
    }

    #[test]
    fn unexpected_exit_without_gl_preserves_latest_edit_and_original_file() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-unexpected-exit-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let original_path = root.0.join("original.morph");
        let original = Project::new("Original", Graph::default());
        persistence::save(&original_path, &original).unwrap();
        let original_bytes = std::fs::read(&original_path).unwrap();
        let legacy_path = root.0.join("recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy_path).unwrap();
        slot.save(&original).unwrap();
        let recovery_file = slot.path().to_path_buf();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        // Suppress normal profile settings writes while constructing the app.
        let mut app = NodesApp::new(
            &cc,
            Some(original_path.clone()),
            Some(root.0.join("unused.png")),
        );
        app.recovery_slot = Some(slot);
        app.screenshot = None;
        app.project.graph.add(NodeKind::Add, [90., 120.]).unwrap();
        app.dirty = true;
        app.last_autosave = Instant::now();
        let latest = app.project.clone();

        // The ordinary autosave would skip this edit: the timer is not due.
        app.save_recovery();
        assert_eq!(persistence::load(&recovery_file).unwrap(), original);
        // Inject the shutdown callback with no usable GL context. No driver
        // reset, OS crash or actual context loss is simulated by this fixture.
        eframe::App::on_exit(&mut app, None);
        assert_eq!(persistence::load(&recovery_file).unwrap(), latest);
        assert_eq!(
            persistence::load(&recovery_file.with_file_name("previous.morph")).unwrap(),
            original
        );
        assert_eq!(std::fs::read(&original_path).unwrap(), original_bytes);
        assert!(app.dirty);
        assert!(
            persistence::list_recovery_paths(&legacy_path)
                .unwrap()
                .contains(&recovery_file)
        );

        // An explicit discard/close must not overwrite the last snapshot.
        app.project.graph.add(NodeKind::Add, [180., 120.]).unwrap();
        app.allow_close = true;
        eframe::App::on_exit(&mut app, None);
        assert_eq!(persistence::load(&recovery_file).unwrap(), latest);
    }

    #[test]
    fn unexpected_exit_rotates_when_latest_recovery_is_unreadable() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-unexpected-exit-corrupt-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let original_path = root.0.join("original.morph");
        let original = Project::new("Original", Graph::default());
        persistence::save(&original_path, &original).unwrap();
        let original_bytes = std::fs::read(&original_path).unwrap();
        let legacy_path = root.0.join("recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy_path).unwrap();
        slot.save(&original).unwrap();
        let broken = slot.path().to_path_buf();
        std::fs::write(&broken, b"{broken").unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(
            &cc,
            Some(original_path.clone()),
            Some(root.0.join("unused.png")),
        );
        app.recovery_slot = Some(slot);
        app.screenshot = None;
        app.project.graph.add(NodeKind::Add, [90., 120.]).unwrap();
        app.dirty = true;
        let latest = app.project.clone();

        eframe::App::on_exit(&mut app, None);

        let rotated = app
            .recovery_slot
            .as_ref()
            .expect("the shutdown checkpoint keeps a recovery slot")
            .path()
            .to_path_buf();
        assert_ne!(rotated, broken);
        assert_eq!(std::fs::read(&broken).unwrap(), b"{broken");
        assert!(rotated.with_extension("morph.checksum").is_file());
        assert_eq!(persistence::load_recovery(&rotated).unwrap(), latest);
        assert_eq!(std::fs::read(&original_path).unwrap(), original_bytes);
        let candidates = persistence::list_recovery_paths(&legacy_path).unwrap();
        assert!(candidates.contains(&broken));
        assert!(candidates.contains(&rotated));
    }
}

#[cfg(test)]
mod autosave_guidance_tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn oversized_project() -> Project {
        let mut graph = Graph::default();
        let payload = format!("{}1", "// linked worksheet revision\n".repeat(265));
        for index in 0..1150 {
            let id = graph
                .add(
                    NodeKind::Script,
                    [(index % 20) as f32 * 200., (index / 20) as f32 * 100.],
                )
                .unwrap();
            graph.node_mut(id).unwrap().script.clone_from(&payload);
        }
        let project = Project::new("oversized autosave", graph);
        project.validate().unwrap();
        let error = persistence::encode_normal_copy(&project).unwrap_err();
        assert!(persistence::is_project_too_large(&error), "{error}");
        project
    }

    #[test]
    fn oversized_autosave_actionable_guidance_keeps_prior_snapshot() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-autosave-guidance-{}-{nonce}",
            std::process::id()
        )));
        fs::create_dir(&root.0).unwrap();
        let prior = Project::new("prior", Graph::default());
        let slot = persistence::RecoverySlot::new(&root.0.join("recovery.morph")).unwrap();
        slot.save(&prior).unwrap();
        let prior_path = slot.path().to_path_buf();
        let prior_bytes = fs::read(&prior_path).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, None, None);
        app.recovery_slot = Some(slot);
        app.project = oversized_project();
        app.dirty = true;
        app.last_autosave = Instant::now() - Duration::from_secs(30);

        app.save_recovery();

        let (message, is_error) = app
            .toast
            .active()
            .map(|toast| (&toast.message, toast.error))
            .unwrap();
        assert!(is_error);
        assert!(message.contains("8 MB"), "{message}");
        assert!(message.contains("減らして"), "{message}");
        assert!(message.contains("保護されていません"), "{message}");
        assert!(!message.contains("手動で保存してください"), "{message}");
        assert!(
            app.dirty,
            "the failed autosave must not claim edits are safe"
        );
        assert_eq!(fs::read(&prior_path).unwrap(), prior_bytes);
        assert_eq!(persistence::load(&prior_path).unwrap(), prior);
    }

    #[test]
    fn non_size_autosave_failure_keeps_generic_io_advice() {
        let error = "保存先を確認できませんでした: disk full";
        let message = autosave_failure_message(error);
        assert_eq!(
            message,
            format!("自動保存に失敗しました。手動で保存してください: {error}")
        );
        assert!(!message.contains("8 MB"));
    }

    #[test]
    fn unexpected_exit_recovers_latest_edit_if_current_checkpoint_is_corrupt() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-unexpected-exit-corrupt-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let source = root.0.join("original.morph");
        let original = Project::new("Original", Graph::default());
        persistence::save(&source, &original).unwrap();
        let source_bytes = std::fs::read(&source).unwrap();
        let legacy = root.0.join("legacy-recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy).unwrap();
        slot.save(&original).unwrap();
        slot.save(&Project::new("Earlier edit", Graph::default()))
            .unwrap();
        let corrupt = slot.path().to_path_buf();
        let fallback = corrupt.with_file_name("previous.morph");
        std::fs::write(&corrupt, b"corrupt recovery payload").unwrap();
        let protected = [
            corrupt.clone(),
            corrupt.with_extension("morph.checksum"),
            fallback.clone(),
            fallback.with_extension("morph.checksum"),
        ];
        let old_bytes = protected
            .each_ref()
            .map(|path| std::fs::read(path).unwrap());
        assert!(persistence::load_recovery(&corrupt).is_err());
        assert_eq!(persistence::load_recovery(&fallback).unwrap(), original);

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        app.recovery_slot = Some(slot);
        app.screenshot = None;
        app.project.graph.add(NodeKind::Add, [190., 210.]).unwrap();
        app.dirty = true;
        app.last_autosave = Instant::now();
        let latest = app.project.clone();

        app.save_recovery();
        assert_eq!(app.recovery_slot.as_ref().unwrap().path(), corrupt);
        // Drive the real shutdown callback before the periodic interval.
        eframe::App::on_exit(&mut app, None);
        let new = app.recovery_slot.as_ref().unwrap().path();
        assert_ne!(new, corrupt);
        assert_eq!(persistence::load_recovery(new).unwrap(), latest);
        assert!(
            persistence::list_recovery_paths(&legacy)
                .unwrap()
                .iter()
                .any(|path| path == new)
        );
        assert_eq!(
            protected
                .each_ref()
                .map(|path| std::fs::read(path).unwrap()),
            old_bytes
        );
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
        assert!(app.dirty);
    }
}

impl eframe::App for NodesApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // No GL calls: the renderer may already be unavailable. Do not wait
        // for the autosave timer or override an explicit discard/close.
        if let Err(error) = checkpoint_unexpected_exit(
            self.dirty,
            self.allow_close,
            self.screenshot.is_some(),
            || self.write_recovery_snapshot(),
        ) {
            eprintln!("Emergency recovery snapshot failed: {error}");
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let departure_modal_at_start = self.departure_modal_active();
        let cold_open_modal_at_start = self.external_open_failure.is_some();
        // Capture focus before earlier widgets can relinquish it mid-frame.
        self.keyboard_bindings.observe_frame(ctx);
        self.canvas.allow_keyboard_zoom_once(
            self.project_properties_name.is_none()
                && !ctx.wants_keyboard_input()
                && !self.cad_commands.is_open()
                && !self.shortcuts_open
                && !self.keyboard_bindings.ime_blocked,
        );
        let _ui_sample = crate::ui_profile::begin(ctx);
        self.compute_tick(ctx);
        self.finish_pending_3dm_export();
        self.cage_edit
            .begin_viewport_frame(ctx.input(|i| i.pointer.primary_down()));
        self.suppress_history = false;
        self.history_restored_this_frame = false;
        self.replaced_document_this_frame = false;
        self.work_plane.clear_pending();
        let mut save_shortcut = None;
        self.edits
            .begin(&self.project, ctx.input(|i| i.pointer.any_pressed()));
        if self.confirm_action.is_none()
            && self.oversized_pending.is_none()
            && self.changed_drafts_pending.is_none()
            && self.history_drafts_pending.is_none()
            && self.delete_drafts_pending.is_none()
            && !self.new_project_open
            && self.project_properties_name.is_none()
            && self.recovery.is_empty()
            && self.external_open_failure.is_none()
            && self.project_open_failure.is_none()
            && !self.palette_open
            && !self.command_palette.open
            && !self.cad_commands.is_open()
            && !self.template_open
            && !self.help_open
            && !self.gcode.is_open()
            && !self.stl_export.is_open()
            && !self.shortcuts_open
            && self.file_picker.is_none()
            && !ctx.input(|input| input.viewport().close_requested())
        {
            if self.cluster_editor.is_open() {
                save_shortcut = self.cluster_editor_keyboard(ctx);
            } else {
                if !self.keyboard_bindings.ime_blocked
                    && !ctx.wants_keyboard_input()
                    && !self.find_open
                    && !ctx.input(|input| input.pointer.any_pressed())
                {
                    self.stl_quick_shortcut(ctx);
                }
                save_shortcut = self.keyboard(ctx);
            }
        }
        let coordinate_intent = if self.cluster_editor.is_open() {
            let allowed = self.coordinate_popup_allowed()
                && !self.command_palette.open
                && !ctx.input(|input| input.viewport().close_requested());
            if let Err(error) = self
                .cluster_editor
                .show(ctx, &mut self.project.graph, allowed)
            {
                self.notify(error, true);
            }
            self.temporary_preview_cache = None;
            None
        } else {
            self.topbar(ctx);
            self.workspace_switcher(ctx);
            self.layers.prune(&self.project.graph);
            if self.confirm_action.is_none()
                && self.recovery.is_empty()
                && self.file_picker.is_none()
                && self.external_open_failure.is_none()
                && self.project_open_failure.is_none()
                && self
                    .layers
                    .show(ctx, &self.project.graph, &mut self.canvas.selected)
            {
                // Layer-only changes must not commit a cage drag or invalidate evaluation.
                self.cage_edit = Default::default();
            }
            if !self.workspace_mode.is_cad()
                && !self.focus_mode
                && self.workspace_mode != WorkspaceMode::Easy
            {
                self.shelf_panel(ctx);
            }
            self.statusbar(ctx);
            self.operation_statusbar(ctx);
            self.timeline_window(ctx);
            self.show_partial_3dm_notice(ctx);
            let (library, workspace) = visible_panels(
                self.focus_mode,
                self.show_library,
                self.show_workspace,
                ctx.available_rect().width(),
            );
            if self.workspace_mode.is_cad() {
                // The CAD workspace has no gumball controls; drop any node target.
                if self.viewport.gumball.enabled() {
                    self.viewport.gumball.suspend();
                }
                self.temporary_preview_cache = None;
                self.cad_panels(ctx);
                None
            } else {
                if library {
                    self.library(ctx);
                } else {
                    self.sidebar_widths.hidden("library");
                }
                if workspace {
                    self.right_panel(ctx);
                } else {
                    self.sidebar_widths.hidden("workspace");
                    self.temporary_preview_cache = None;
                    if self.viewport.gumball.enabled() {
                        self.viewport.gumball.suspend();
                    }
                }
                self.center_panel(ctx)
            }
        };
        // A shelf card released over empty canvas space places the node there.
        if let Some((kind, pos)) = self.shelf.take_drop(ctx)
            && self.file_picker.is_none()
            && !self.workspace_mode.is_cad()
            && let Some(at) = self.canvas.empty_drop_world_at(&self.project, pos)
        {
            self.add_node_at(kind, at);
        }
        if !self.new_project_open {
            self.palette(ctx);
        }
        // A dialog or native close can arrive after the palette was opened.
        // Do not let its explicit Enter/Escape routing run behind the dialog.
        if self.confirm_action.is_some()
            || self.new_project_open
            || self.project_properties_name.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.project_open_failure.is_some()
            || self.file_picker.is_some()
            || self.cad_commands.is_open()
            || ctx.input(|input| input.viewport().close_requested())
        {
            self.command_palette.close();
        } else {
            let command_context =
                palette_context(self.command_palette.open, || self.command_context());
            if let Some(action) = self.command_palette.show(ctx, &command_context) {
                self.execute_command(action, ctx);
            }
        }
        // Find consumes Enter and Escape before the file picker is drawn.
        // Preserve the committed search, but let the front picker own keys
        // and end any transient Find composition while it is out of focus.
        if self.file_picker.is_some() {
            self.find_ime = false;
        } else if !self.new_project_open && self.project_properties_name.is_none() {
            self.find_window(ctx);
        }
        if self.screenshot.is_none()
            && let Err(e) = self.shelf.persist_usage()
        {
            self.notify(e, true);
        }
        self.persist_workspace();
        self.shortcuts_dialog(ctx);
        self.template_dialog(ctx);
        let tutorial_evaluation =
            if !self.stale() && same_calculation(&self.edits.previous.graph, &self.project.graph) {
                self.evaluation.as_ref()
            } else {
                None
            };
        match if self.workspace_mode.is_cad()
            || self.new_project_open
            || self.cluster_editor.is_open()
        {
            None
        } else {
            self.tutorial
                .show(ctx, &self.project.graph, tutorial_evaluation)
        } {
            Some(crate::tutorial::Action::Examples) => self.template_open = true,
            Some(crate::tutorial::Action::NewPractice) => {
                self.request(PendingAction::New, ctx);
            }
            Some(crate::tutorial::Action::ExportStl) => {
                self.stl_export.open_tutorial_stl();
            }
            None => {}
        }
        self.gcode_dialog(ctx);
        self.stl_export_dialog(ctx);
        match about::show(ctx, &mut self.about_open) {
            Some(about::Action::Examples) => self.template_open = true,
            Some(about::Action::Dictionary) => self.help_window.open_index(),
            Some(about::Action::GettingStarted) => self.help_open = true,
            None => {}
        }
        self.help_dialog(ctx);
        crate::operation_manual::show(ctx, &mut self.manual_open);
        if let Some(kind) = self.help_window.show(ctx)
            && !self.workspace_mode.is_cad()
        {
            self.add_node(kind, None);
        }
        // Edits earlier in this frame queue their revision below. Neither
        // result window should act on the previous result during that interval.
        let stale = self.stale()
            || ((self.values_open
                || self.diagnostics_window.open
                || self.performance.open
                || self.diagnostics_window.is_recording())
                && !same_calculation(&self.edits.previous.graph, &self.project.graph));
        self.values_window(ctx, stale);
        let selection = if self.canvas.selected.len() == 1 {
            self.canvas.selected.first().copied()
        } else {
            None
        };
        self.diagnostics_window.observe_selection(
            selection,
            self.evaluation.as_ref(),
            stale,
            self.evaluation_serial,
        );
        if let Some(id) = self.diagnostics_window.show(
            ctx,
            self.diagnostics.as_ref(),
            self.evaluation.as_ref(),
            &self.project.graph,
            stale,
            self.revision,
            self.viewport
                .scene_diagnostics()
                .filter(|_| self.preview_revision.is_some()),
        ) {
            self.canvas.select_only(id);
            self.canvas.fit_selection_requested = true;
            self.focus_mode = false;
            self.show_workspace = true;
        }
        let evaluation = self.evaluation.as_ref();
        let graph = &self.project.graph;
        if self
            .performance
            .show(ctx, stale, self.evaluation_serial, evaluation, graph)
        {
            self.queue_compute();
        }
        if !self.cluster_editor.is_open() {
            self.control_panel.show(ctx, &mut self.project);
        }
        if self.study_window.open
            && self.confirm_action.is_none()
            && self.recovery.is_empty()
            && self.external_open_failure.is_none()
            && self.file_picker.is_none()
            && !self.replaced_document_this_frame
            && !self.suppress_history
            && !ctx.input(|i| i.viewport().close_requested())
        {
            let current = !self.stale()
                && self.in_flight.is_none()
                && same_calculation(&self.edits.previous.graph, &self.project.graph);
            let evaluation = self.evaluation.as_ref().filter(|_| current);
            self.study_window.show(
                ctx,
                &mut self.project,
                evaluation,
                self.file_path.as_deref(),
                self.canvas.selected.iter().next().copied(),
            );
        }
        self.new_project_dialog(ctx);
        self.project_properties_dialog(ctx);
        self.confirm_dialog(ctx);
        let showing_recovery = !self.recovery.is_empty();
        self.recovery_dialog(ctx);
        self.oversized_drafts_dialog(ctx);
        self.changed_drafts_dialog(ctx);
        self.history_drafts_dialog(ctx);
        self.delete_drafts_dialog(ctx);
        if !showing_recovery
            && self.confirm_action.is_none()
            && self.oversized_pending.is_none()
            && self.changed_drafts_pending.is_none()
            && self.history_drafts_pending.is_none()
            && self.delete_drafts_pending.is_none()
            && self.file_picker.is_none()
            && let Some(failure) = &self.external_open_failure
            && let Some(action) = failure.show(ctx)
        {
            self.external_open_failure = None;
            if action == cold_open::Action::Retry {
                self.open_dialog(ctx);
            }
        }
        // A recovery or departure modal owns this frame. Dismissing the
        // recovery prompt clears `self.recovery`; restoring it also installs
        // the recovered document. A departure modal can likewise complete in
        // this frame. A drop delivered in the same frame must not import into,
        // or open behind, the document being dismissed or restored, and must
        // not replace a confirmation or Save As action that is still pending.
        // Use the frame-start departure state plus the live state for a modal
        // opened earlier in this frame, not the post-dialog state.
        let departure_blocked = departure_modal_at_start || self.departure_modal_active();
        // Priority is modal > native close > OS drops. Even a clean close has
        // no drop target: do not import geometry or open a project behind it.
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        // A failed cold open is also a modal, including the frame that dismisses it.
        let cold_open_blocked = cold_open_modal_at_start || self.external_open_failure.is_some();
        if !showing_recovery && !departure_blocked && !cold_open_blocked && !close_requested {
            // Handle geometry drops on the visible document before a project
            // replacement can change it. The OS order of a mixed drop should
            // not decide which project receives the geometry or discard the
            // new node.
            let mut project_drops = Vec::new();
            for dropped in ctx.input(|i| i.raw.dropped_files.clone()) {
                if let Some(path) = dropped.path {
                    if let Some(kind) = FileTask::dropped_import_kind(&path) {
                        if self.cluster_editor.is_open() {
                            self.notify(
                                "部品の中ではファイルをドロップできません。ホームに戻ってください。",
                                true,
                            );
                            continue;
                        }
                        if self.workspace_mode.is_cad() {
                            self.notify(
                                "形状の読み込みは現在、混合モードで行ってください。",
                                false,
                            );
                            continue;
                        }
                        // The drop itself carries no position; the last pointer position is used.
                        let at = ctx
                            .input(|i| i.pointer.latest_pos())
                            .and_then(|p| self.canvas.world_at(&self.project, p));
                        self.set_import_file(&path, kind, None, at);
                    } else {
                        project_drops.push(path);
                    }
                }
            }
            for path in project_drops {
                if self.confirm_action.is_some() {
                    break;
                }
                self.request(PendingAction::Open(path), ctx);
            }
        } else if ctx.input(|i| i.raw.dropped_files.iter().any(|d| d.path.is_some())) {
            self.notify(
                if showing_recovery || departure_blocked || cold_open_blocked {
                    "確認画面を閉じてから、もう一度ファイルをドロップしてください。"
                } else {
                    "アプリを閉じようとしているため、ファイルをドロップできませんでした。"
                },
                false,
            );
        }
        self.file_dialog(ctx);
        self.cad_commands.poll(ctx);
        if self.confirm_action.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.project_open_failure.is_some()
            || self.file_picker.is_some()
            || self.replaced_document_this_frame
            || self.suppress_history
            || ctx.input(|input| input.viewport().close_requested())
        {
            self.cad_commands.cancel();
        } else if self.cad_commands.is_open() {
            let evaluation = if self.cad_commands.needs_current_evaluation()
                && !self.stale()
                && same_calculation(&self.edits.previous.graph, &self.project.graph)
            {
                self.evaluation.as_ref()
            } else {
                None
            };
            let selected = if self.canvas.selected.len() == 1 {
                self.canvas.selected.iter().next().copied()
            } else {
                None
            };
            let at = self.canvas.center_for_add(&self.project);
            if let Some(result) = self.cad_commands.show(
                ctx,
                &mut self.project.graph,
                self.revision,
                evaluation,
                selected,
                at,
            ) {
                match result {
                    Ok(id) => {
                        self.canvas.select_only(id);
                        self.notify("コマンドを確定しました。", false);
                    }
                    Err(error) => self.notify(error, true),
                }
            }
        }
        if self.external_open_failure.is_none()
            && self.recovery.is_empty()
            && self.confirm_action.is_none()
            && self.file_picker.is_none()
            && let Some(failure) = &mut self.project_open_failure
            && failure.show(ctx)
        {
            self.project_open_failure = None;
        }
        let allowed = !self.cluster_editor.is_open()
            && self.coordinate_popup_allowed()
            && !self.cad_commands.is_open()
            && !self.suppress_history
            && !ctx.input(|i| i.viewport().close_requested());
        if !allowed {
            self.canvas.close_coordinate_keyboard_popup(ctx);
        } else if let Some(intent) = coordinate_intent
            && !document_changed(&self.edits.previous, &self.project)
            && (!intent.keyboard
                || (self.edits.gesture.is_none()
                    && ctx.input(|i| i.raw.focused && !i.pointer.any_down())))
        {
            match self
                .canvas
                .commit_coordinates(&mut self.project.graph, intent)
            {
                Ok(Some(ids)) => {
                    self.canvas
                        .reveal_coordinates(&mut self.project, intent.source, ids);
                    self.canvas.selected = ids.into_iter().collect();
                    self.notify("X・Y・Z の座標ノードを追加しました。", false);
                }
                Ok(None) => {}
                Err(error) => self.notify(error, true),
            }
        }
        self.finish_work_plane_point(ctx, allowed);
        // The script editor defers changes while it has focus. Commit valid
        // keyboard-save drafts before taking the edit/history snapshot.
        let save_shortcut = save_shortcut.filter(|_| {
            !self.replaced_document_this_frame
                && !self.new_project_open
                && self.confirm_action.is_none()
                && self.project_open_failure.is_none()
                && self.file_picker.is_none()
        });
        if save_shortcut.is_some() {
            crate::gcode_ui::apply_valid_script_drafts(ctx, &mut self.project.graph);
            crate::script_ui::apply_valid_script_drafts(ctx, &mut self.project.graph);
        }
        // The ordinary canvas edits Graph directly. Validate potential CAD
        // refresh dependencies before recording or evaluating the graph edit.
        if !self.suppress_history
            && !self.project.cad_scene.references().is_empty()
            && self.project.graph != self.edits.previous.graph
            && let Err(error) = self.project.cad_scene.validate_cycles(&self.project.graph)
        {
            self.project.graph = self.edits.previous.graph.clone();
            self.project.controls = self.edits.previous.controls.clone();
            self.project.cad_scene = self.edits.previous.cad_scene.clone();
            self.canvas
                .selected
                .retain(|id| self.project.graph.node(*id).is_some());
            self.canvas.connecting = None;
            self.notify(error, true);
        }
        let edited = self.finish_document_edits(ctx.input(|i| i.pointer.any_down()));
        self.gui_ipc_tick(
            ctx,
            edited || self.suppress_history,
            save_shortcut.is_some(),
        );
        // Text widgets receive this frame's remaining input after keyboard().
        // Save their edits, not the previous frame. If another action opened
        // a modal or replaced the document, leave that action in control.
        if let Some(save_as) = save_shortcut {
            self.save_with_drafts(save_as, ctx);
            ctx.request_repaint();
        }
        // Include additions from help and other late-frame UI actions before saving.
        if self.screenshot.is_none() {
            self.persist_shelf_lists(ctx);
        }
        // Schedule after all edit, undo, document replacement and close paths.
        // An edit in this frame must not wait for another input event.
        if let Some(remaining) = compute_wake_delay(
            self.pending_compute,
            self.in_flight,
            self.last_submit.elapsed(),
        ) {
            ctx.request_repaint_after(remaining);
        }
        // Render notifications generated by recovery in this same update.
        let toast_now = Instant::now();
        self.toast.tick(toast_now);
        if let Some(toast) = self.toast.active() {
            let mut close = false;
            let error = toast.error;
            let text = toast.message.clone();
            let remaining = toast.remaining(toast_now);
            egui::Area::new(egui::Id::new("toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0., -45.])
                .order(egui::Order::Tooltip)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(if error {
                            theme::error_fill()
                        } else {
                            theme::success_fill()
                        })
                        .corner_radius(9)
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.set_max_width(650.);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(if error { "エラー" } else { "通知" })
                                        .strong()
                                        .size(12.)
                                        .color(if error {
                                            theme::error()
                                        } else {
                                            theme::on_success()
                                        }),
                                );
                                ui.label(RichText::new(&text).size(12.).color(if error {
                                    theme::error()
                                } else {
                                    theme::on_success()
                                }));
                                if ui.button("×").on_hover_text("通知を閉じる").clicked() {
                                    close = true;
                                }
                            });
                        });
                });
            if close {
                self.toast.dismiss(Instant::now());
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && (departure_modal_at_start || self.departure_modal_active())
        {
            // Even if the first modal completed this frame, do not reinterpret
            // a concurrent native close as permission to abandon the document.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            self.apply_departing_script_drafts(ctx);
            if self.has_oversized_drafts(ctx) {
                self.block_for_oversized_drafts(ctx, DraftIntent::Departure(PendingAction::Exit));
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else if self
                .block_for_changed_drafts(ctx, DraftIntent::Departure(PendingAction::Exit))
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.refresh_dirty();
                if self.dirty {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    // Let an existing file picker finish/cancel before presenting
                    // a different modal. A subsequent native close can ask again.
                    if self.file_picker.is_none() {
                        self.confirm_action = Some(PendingAction::Exit);
                    }
                }
            }
        }
        // Paint after modal windows so the outline follows egui's current focus
        // owner and never remains behind a closed or newly opened dialog.
        crate::control_focus::paint(ctx, theme::focus_ring());
        self.save_recovery();
        if let Some(remaining) = recovery_wake_delay(self.dirty, self.last_autosave.elapsed()) {
            ctx.request_repaint_after(remaining);
        }
        if let Some(path) = self.screenshot.clone() {
            for event in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                    match image::save_buffer(
                        &path,
                        &bytes,
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    ) {
                        Ok(()) => eprintln!("Screenshot saved: {}", path.display()),
                        Err(e) => eprintln!("Screenshot failed: {e}"),
                    }
                    self.screenshot = None;
                }
            }
            if !self.screenshot_requested
                && !self.stale()
                && self.started.elapsed() > Duration::from_secs(3)
            {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn collect_export_trees(
    graph: &Graph,
    evaluation: &Evaluation,
    selection: &std::collections::BTreeSet<u64>,
) -> Result<Vec<Tree>, String> {
    if evaluation.cancelled {
        return Err("計算が中断されています。更新が終わってから書き出してください。".into());
    }
    let outputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Output)
        .collect();
    let nodes: Vec<_> = if outputs.is_empty() {
        graph
            .nodes
            .iter()
            .filter(|n| selection.contains(&n.id))
            .collect()
    } else {
        outputs
    };
    if nodes.is_empty() {
        return Err("書き出す形状を選ぶか、「出力」ノードにつないでください。".into());
    }
    nodes
        .into_iter()
        .map(|node| match evaluation.outputs.get(&node.id) {
            Some(Ok(tree)) => Ok(tree.clone()),
            Some(Err(error)) => Err(format!(
                "「{}」を計算できません: {}。出力をすべて確認してから書き出してください。",
                node.name, error
            )),
            None => Err(format!("「{}」の計算結果がまだありません。", node.name)),
        })
        .collect()
}

/// Keep color-picker editing scoped to the explicit ARGB inputs. Separate RGB
/// and alpha controls preserve hidden RGB even when alpha is zero.
fn display_color_parameter(
    ui: &mut egui::Ui,
    node: &mut Node,
    input: &InputSpec,
    default: f64,
) -> bool {
    if !nodes::gh_display::is_argb_input(node.kind, input.key) {
        return false;
    }
    let before = node.params.get(input.key).copied().unwrap_or(default);
    let Ok([mut a, r, g, b]) = nodes::gh_display::decode_argb(before) else {
        // Retain the normal numeric editor for an invalid legacy/draft value.
        return false;
    };
    let mut rgb = [r, g, b];
    let color = ui
        .color_edit_button_srgb(&mut rgb)
        .on_hover_text("RGB 色を選択");
    let alpha = ui.add(egui::DragValue::new(&mut a).range(0..=255).prefix("A "));
    if ui.small_button("↺").on_hover_text("既定値に戻す").clicked() {
        node.params.remove(input.key);
    } else if color.changed() || alpha.changed() {
        let [r, g, b] = rgb;
        node.params.insert(
            input.key.into(),
            nodes::gh_display::encode_argb([a, r, g, b]),
        );
    }
    true
}

/// Display a bounded sample of explicit ARGB node output. Ordinary numbers are
/// never interpreted as colors. A neutral checkerboard reveals transparency.
fn show_display_colors(ui: &mut egui::Ui, tree: &Tree) {
    const LIMIT: usize = 16;
    ui.label(theme::small("色見本（ARGB・形状には未適用）"));
    ui.horizontal_wrapped(|ui| {
        for value in tree.branches.values().flatten().take(LIMIT) {
            let Ok([a, r, g, b]) = value.number().and_then(nodes::gh_display::decode_argb) else {
                continue;
            };
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(26., 20.), egui::Sense::hover());
            let mid = rect.center();
            for (min, max, gray) in [
                (rect.min, mid, 220),
                (
                    egui::pos2(mid.x, rect.min.y),
                    egui::pos2(rect.max.x, mid.y),
                    140,
                ),
                (
                    egui::pos2(rect.min.x, mid.y),
                    egui::pos2(mid.x, rect.max.y),
                    140,
                ),
                (mid, rect.max, 220),
            ] {
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(min, max),
                    0.,
                    egui::Color32::from_gray(gray),
                );
            }
            ui.painter()
                .rect_filled(rect, 0., egui::Color32::from_rgba_unmultiplied(r, g, b, a));
            let _ = response.on_hover_text(format!("#{a:02X}{r:02X}{g:02X}{b:02X}  A={a}"));
        }
    });
    if tree.item_count() > LIMIT {
        ui.label(theme::small("先頭16色のみ表示"));
    }
}

fn show_values_window_result(
    ui: &mut egui::Ui,
    stale: bool,
    result: Option<&Result<Tree, String>>,
) {
    if stale {
        ui.label(theme::small("更新を待っています…"));
        return;
    }
    match result {
        Some(Ok(tree)) => {
            let h = (ui.available_height() - 30.).max(160.);
            data_view::show_tree(ui, tree, "window", h);
        }
        Some(Err(e)) => {
            ui.colored_label(theme::error(), e);
        }
        None => {
            ui.label(theme::small("未計算"));
        }
    }
    ui.label(theme::small(format!(
        "数値は省略表示です。詳しい値はホバー・右クリックで確認できます。最大 {} 行。",
        data_view::MAX_ROWS
    )));
}

#[cfg(test)]
mod values_window_tests {
    use super::*;

    fn number_value(number: f64) -> Result<Tree, String> {
        Ok(Tree {
            branches: [(vec![0], vec![nodes::model::Value::Number(number)])].into(),
        })
    }

    fn values_frame(
        ctx: &egui::Context,
        stale: bool,
        result: &Result<Tree, String>,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 500.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_values_window_result(ui, stale, Some(result));
                });
            },
        )
    }

    fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    fn click_values(
        ctx: &egui::Context,
        stale: bool,
        value: &Result<Tree, String>,
        pos: egui::Pos2,
        button: egui::PointerButton,
    ) -> egui::FullOutput {
        values_frame(ctx, stale, value, vec![egui::Event::PointerMoved(pos)]);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button,
            modifiers: egui::Modifiers::NONE,
        };
        values_frame(ctx, stale, value, vec![press(true)]);
        values_frame(ctx, stale, value, vec![press(false)])
    }

    #[test]
    fn detached_values_wait_instead_of_showing_and_copying_old_revision() {
        let ctx = egui::Context::default();
        let old = number_value(123.456);
        let current = values_frame(&ctx, false, &old, vec![]);
        let number = find_text(&current, "123.4560").expect("current number must be rendered");
        click_values(&ctx, false, &old, number, egui::PointerButton::Secondary);
        let popup = values_frame(&ctx, false, &old, vec![]);
        let copy =
            find_text(&popup, "詳しい値をコピー").expect("value copy action must be present");
        let waiting = values_frame(&ctx, true, &old, vec![]);
        assert!(find_text(&waiting, "更新を待っています…").is_some());
        assert!(find_text(&waiting, "123.4560").is_none());
        assert!(find_text(&waiting, "詳しい値をコピー").is_none());
        let attempted = click_values(&ctx, true, &old, copy, egui::PointerButton::Primary);
        assert!(
            !attempted
                .platform_output
                .commands
                .iter()
                .any(|command| { matches!(command, egui::OutputCommand::CopyText(_)) })
        );

        let fresh = number_value(456.789);
        let fresh_frame = values_frame(&ctx, false, &fresh, vec![]);
        let number =
            find_text(&fresh_frame, "456.7890").expect("new revision must display normally");
        click_values(&ctx, false, &fresh, number, egui::PointerButton::Secondary);
        let popup = values_frame(&ctx, false, &fresh, vec![]);
        let copy = find_text(&popup, "詳しい値をコピー").unwrap();
        let copied = click_values(&ctx, false, &fresh, copy, egui::PointerButton::Primary);
        assert!(copied.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(value) if value.parse::<f64>().ok() == Some(456.789))
        }));
    }

    #[test]
    fn detached_values_never_present_an_old_error_as_the_current_result() {
        let ctx = egui::Context::default();
        let error = Err("前回の出力エラー".to_string());
        let waiting = values_frame(&ctx, true, &error, vec![]);
        assert!(find_text(&waiting, "更新を待っています…").is_some());
        assert!(find_text(&waiting, "前回の出力エラー").is_none());
        let current = values_frame(&ctx, false, &error, vec![]);
        assert!(find_text(&current, "前回の出力エラー").is_some());
        assert!(find_text(&current, "更新を待っています…").is_none());
    }
}

/// A drag gets one undo entry. Merely painting, panning or pressing a button
/// keeps the existing graph snapshot, including when a worker requests a repaint.
struct EditTracker {
    previous: Project,
    gesture: Option<EditGesture>,
}

struct EditGesture {
    pan: [f32; 2],
    zoom: f32,
    before: Option<Project>,
}

impl EditTracker {
    fn new(project: &Project) -> Self {
        Self {
            previous: project.clone(),
            gesture: None,
        }
    }

    fn begin(&mut self, project: &Project, pressed: bool) {
        self.previous.pan = project.pan;
        self.previous.zoom = project.zoom;
        if pressed && self.gesture.is_none() {
            self.gesture = Some(EditGesture {
                pan: project.pan,
                zoom: project.zoom,
                before: None,
            });
        }
    }

    fn finish(
        &mut self,
        project: &Project,
        pointer_down: bool,
        suppress: bool,
        history: &mut History,
    ) -> (bool, bool) {
        let changed = document_changed(&self.previous, project);
        let edited = changed && !suppress;
        let recalculate = edited && !same_calculation(&self.previous.graph, &project.graph);
        if suppress {
            // Open, recovery and undo/redo establish a fresh baseline.
            self.gesture = None;
        }
        if changed {
            let mut before = std::mem::replace(&mut self.previous, project.clone());
            if edited {
                if let Some(gesture) = &mut self.gesture {
                    if gesture.before.is_none() {
                        before.pan = gesture.pan;
                        before.zoom = gesture.zoom;
                        gesture.before = Some(before);
                    }
                } else {
                    history.checkpoint_owned(before);
                }
            }
        }
        if !pointer_down && let Some(before) = self.gesture.take().and_then(|g| g.before) {
            history.commit_edit(before, project);
        }
        (edited, recalculate)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ImportPathDisplay {
    name: String,
    missing: bool,
}

fn import_path_display(file: &str) -> ImportPathDisplay {
    if file.is_empty() {
        return ImportPathDisplay {
            name: "未選択".into(),
            missing: false,
        };
    }
    let path = Path::new(file);
    ImportPathDisplay {
        name: path.file_name().map_or_else(
            || file.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        // Only report missing files, not permissions or other metadata errors.
        missing: matches!(path.try_exists(), Ok(false)),
    }
}

fn import_picker_directory(file: &str, fallback: &Path) -> PathBuf {
    // Reopening a selected node should start beside that file. Never mutate
    // the persisted script on a cancelled picker, and never guess permissions.
    let path = Path::new(file);
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty() && parent.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| fallback.to_path_buf())
}

#[cfg(test)]
mod import_path_ui_tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            // The clock alone is too coarse on Windows: parallel tests can read the same tick.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nonce = format!(
                "{nonce}-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(format!(
                "nodes-import-path-{name}-{}-{nonce}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("fixture directory");
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn japanese_spaces_and_existing_file_reopen_in_its_parent() {
        let dir = Fixture::new("unicode");
        let folder = dir.0.join("CAD 作品");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("試作品 01.stl");
        std::fs::write(&path, b"solid demo\nendsolid demo\n").unwrap();
        let file = path.to_str().unwrap();
        assert_eq!(
            import_path_display(file),
            ImportPathDisplay {
                name: "試作品 01.stl".into(),
                missing: false,
            }
        );
        assert_eq!(import_picker_directory(file, &dir.0), folder);
    }

    #[test]
    fn missing_file_warns_and_missing_parent_uses_fallback() {
        let dir = Fixture::new("missing");
        let missing = dir.0.join("見つからない 01.step");
        let text = missing.to_str().unwrap();
        assert_eq!(import_path_display(text).name, "見つからない 01.step");
        assert!(import_path_display(text).missing);
        assert_eq!(import_picker_directory(text, &dir.0), dir.0);

        let gone = dir.0.join("not-present").join("shape.3dm");
        assert_eq!(
            import_picker_directory(gone.to_str().unwrap(), &dir.0),
            dir.0
        );
        assert_eq!(
            import_path_display(""),
            ImportPathDisplay {
                name: "未選択".into(),
                missing: false,
            }
        );
    }

    #[test]
    fn existing_windows_text_and_space_are_not_normalized() {
        let path = r"C:\CAD Projects\日本語 モデル.step";
        let display = import_path_display(path);
        #[cfg(windows)]
        assert_eq!(display.name, "日本語 モデル.step");
        #[cfg(not(windows))]
        assert_eq!(display.name, path);
        // The file path is not parsed as a shell command, resolved, or edited.
        assert!(path.contains(' '));
        assert!(path.contains('\\'));
    }

    #[test]
    fn picker_cancel_keeps_existing_import_node_unchanged() {
        let dir = Fixture::new("cancel");
        let old = dir.0.join("以前のファイル.stl");
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::ImportMesh, [0.0, 0.0]).unwrap();
        graph.node_mut(id).unwrap().script = old.to_str().unwrap().into();
        let before = graph.clone();
        let mut picker = FilePicker::new(FileTask::ImportMesh, dir.0.clone(), String::new());
        let ctx = egui::Context::default();
        let frame = |events: Vec<egui::Event>, picker: &mut FilePicker| {
            let mut answer = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| answer = picker.show(ctx),
            );
            answer
        };
        let _ = frame(vec![], &mut picker);
        let result = frame(
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut picker,
        );
        assert!(matches!(result, Some(PickerEvent::Cancelled)));
        assert_eq!(graph, before);
        assert_eq!(graph.node(id).unwrap().script, old.to_str().unwrap());
    }
}

/// Returns (row to open, skip, row to inspect). Inspection is read-only.
fn recovery_modal_choice(
    ctx: &egui::Context,
    recovery: &[PathBuf],
    inspection: Option<&(PathBuf, String)>,
) -> (Option<PathBuf>, bool, Option<PathBuf>) {
    let mut selected = None;
    let mut inspect = None;
    let mut skip = false;
    let modal = egui::Modal::new(egui::Id::new("recovery")).show(ctx, |ui| {
        ui.set_width(480.);
        ui.heading("前回の作業が残っています");
        ui.label("復旧ファイルを選んでください（新しい順）。");
        ui.label("選ぶまで、いま開いている作品はそのまま表示します。");
        ui.label("元のファイルは変更せず、別の作品として開きます。");
        ui.label("最初の保存は未使用のファイル名が必要です。古い候補も削除しません。");
        ui.add_space(12.);
        egui::ScrollArea::vertical()
            .max_height(260.)
            .show(ui, |ui| {
                for (index, path) in recovery.iter().enumerate() {
                    if ui
                        .button(format!("復旧ファイル {} を開く", index + 1))
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        selected = Some(path.clone());
                    }
                    ui.label(theme::small(path.display().to_string()));
                    ui.label(theme::small(persistence::recovery_time_label(
                        path,
                        std::time::SystemTime::now(),
                    )));
                    if path
                        .file_name()
                        .is_some_and(|name| name == "previous.morph")
                    {
                        ui.label(theme::small("前のチェックポイント"));
                    }
                    if ui.button("内容と世代差分を確認").clicked() {
                        inspect = Some(path.clone());
                    }
                    if let Some((inspected, summary)) = inspection
                        && inspected == path
                    {
                        ui.label(theme::small(summary.clone()));
                    }
                }
            });
        if ui.button("今回は開かない（復旧ファイルを保持）").clicked() {
            skip = true;
        }
    });
    let escape = modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if escape {
        // Match the explicit Skip action, without opening a queued row.
        (None, true, None)
    } else {
        (selected, skip, inspect)
    }
}

// The closed palette still receives its ordinary show() call to clear IME
// state, but does not need selection-dependent command availability. In
// particular Graph::node is a linear lookup when exactly one node is selected.
fn palette_context(open: bool, build: impl FnOnce() -> AppCommandContext) -> AppCommandContext {
    open.then(build).unwrap_or_default()
}

#[cfg(test)]
mod idle_palette_fixture {
    use super::*;

    #[test]
    fn closed_palette_skips_context_and_clears_ime() {
        let mut palette = CommandPalette {
            ime_composing: true,
            ..Default::default()
        };
        let context = palette_context(palette.open, || {
            panic!("closed palette must not inspect the graph")
        });
        assert!(palette.show(&egui::Context::default(), &context).is_none());
        assert!(!palette.ime_composing);
    }

    #[test]
    fn open_palette_builds_current_context_once() {
        let mut palette = CommandPalette::default();
        palette.request_open();
        let mut calls = 0;
        let context = palette_context(palette.open, || {
            calls += 1;
            AppCommandContext {
                can_undo: true,
                has_selection: true,
                step_export_ready: true,
                ..Default::default()
            }
        });
        assert_eq!(calls, 1);
        assert!(context.can_undo && context.has_selection && context.step_export_ready);
        assert!(!context.stale && !context.can_redo);
    }
}

fn document_changed(a: &Project, b: &Project) -> bool {
    !persistence::same_history_document(a, b)
}
/// Wire appearance can change the document and its history without
/// changing the evaluator's inputs. Ignore only valid root-node settings.
fn evaluation_parameter_bits(node: &Node) -> impl Iterator<Item = (&str, u64)> {
    node.params.iter().filter_map(|(key, &value)| {
        let display_only = key.starts_with(nodes::data_tree::WIRE_PREFIX)
            && matches!(
                nodes::data_tree_nodes::validate_parameter(node.kind, key, value),
                Ok(true)
            );
        (!display_only).then_some((key.as_str(), value.to_bits()))
    })
}
fn same_calculation(a: &Graph, b: &Graph) -> bool {
    a.nodes.len() == b.nodes.len()
        && a.clusters == b.clusters
        // Cluster definitions keep their prior strict comparison, including
        // every nested parameter's signed zero.
        && a.clusters
            .iter()
            .zip(&b.clusters)
            .all(|(x, y)| persistence::same_parameter_bits(&x.graph, &y.graph))
        && a.nodes.iter().zip(&b.nodes).all(|(x, y)| {
            x.id == y.id
                && x.kind == y.kind
                && evaluation_parameter_bits(x).eq(evaluation_parameter_bits(y))
                && x.inputs == y.inputs
                && x.script == y.script
                && x.cluster == y.cluster
                && x.off == y.off
                && x.baked == y.baked
        })
}
mod sidebar_width;

#[cfg(test)]
#[path = "project_dirty_state_tests.rs"]
mod project_dirty_state_tests;

#[cfg(test)]
#[path = "signed_zero_tests.rs"]
mod signed_zero_tests;

#[cfg(test)]
#[path = "node_duplicate_command_tests.rs"]
mod node_duplicate_command_tests;
#[cfg(test)]
#[path = "unsaved_departure_tests.rs"]
mod unsaved_departure_tests;

// Leave Shift+Tab and other modified Tab events to the normal focus/input route.
fn plain_palette_tab_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none()
            )
        })
    })
}

#[cfg(test)]
fn matches_search(kind: NodeKind, query: &str) -> bool {
    ui_polish::query_score(kind, query).is_some()
}
/// Node kinds in library order: by category, then by the order in `NodeKind::all`.
/// The built-in catalog never changes while the app runs, so it is sorted once
/// on first use instead of on every frame the palette or library is open.
fn ordered_kinds() -> &'static [NodeKind] {
    static ORDERED: std::sync::OnceLock<Vec<NodeKind>> = std::sync::OnceLock::new();
    ORDERED.get_or_init(|| {
        let mut ordered: Vec<_> = NodeKind::library();
        ordered.sort_by_key(|kind| category_rank(kind.spec().category));
        ordered
    })
}
#[cfg(test)]
mod ordered_kinds_tests {
    use super::*;

    #[test]
    fn library_order_is_sorted_once_and_unchanged() {
        let mut expected = NodeKind::library();
        expected.sort_by_key(|kind| category_rank(kind.spec().category));
        let first = ordered_kinds();
        assert_eq!(first, expected.as_slice());
        // Later frames reuse the same sorted list instead of sorting again.
        assert!(std::ptr::eq(first, ordered_kinds()));
    }
}
/// Explicitly connecting a new node must never pick an arbitrary member of a selection.
fn single_connection_source<'a>(graph: &'a Graph, selected: &BTreeSet<NodeId>) -> Option<&'a Node> {
    if selected.len() != 1 {
        return None;
    }
    selected
        .iter()
        .next()
        .and_then(|id| graph.node(*id))
        .filter(|node| !node.off)
}

/// Stable document-order navigation, independent of pointer and node coordinates.
fn adjacent_node(graph: &Graph, current: Option<NodeId>, forward: bool) -> Option<NodeId> {
    let len = graph.nodes.len();
    if len == 0 {
        return None;
    }
    let index = current.and_then(|id| graph.nodes.iter().position(|node| node.id == id));
    let next = match (index, forward) {
        (Some(i), true) => (i + 1) % len,
        (Some(i), false) => {
            if i == 0 {
                len - 1
            } else {
                i - 1
            }
        }
        (None, true) => 0,
        (None, false) => len - 1,
    };
    graph.nodes.get(next).map(|node| node.id)
}

/// Narrow displays temporarily hide the library, without rewriting preferences.
fn visible_panels(focus: bool, library: bool, workspace: bool, width: f32) -> (bool, bool) {
    if focus {
        (false, false)
    } else {
        (library && (!workspace || width >= 850.), workspace)
    }
}

fn parse_workspace_layout(value: &str) -> Option<(bool, bool, bool)> {
    let mut parts = value.split(',');
    let parse = |part| match part {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    let layout = (
        parse(parts.next())?,
        parse(parts.next())?,
        parse(parts.next())?,
    );
    if parts.next().is_some() {
        return None;
    }
    Some(layout)
}

fn category_rank(category: &str) -> usize {
    [
        "立体",
        "精密曲面",
        "曲線",
        "変形",
        "配列",
        "数値",
        "データ",
        "出力",
    ]
    .iter()
    .position(|s| *s == category)
    .unwrap_or(99)
}
fn export_3dm_file_name(name: &str) -> String {
    format!("{}.3dm", safe_name(name))
}
// Resolve existing paths (including Windows case/short-name aliases and
// directory symlinks); for a missing file, compare its resolved parent and
// filename when available. The writer atomically replaces the destination
// directory entry, so distinct hard-link names do not modify the source.
fn same_project_path(a: &Path, b: &Path) -> bool {
    fn resolved(path: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(path).ok().or_else(|| {
            let name = path.file_name()?;
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            Some(std::fs::canonicalize(parent).ok()?.join(name))
        })
    }
    fn equal(a: &Path, b: &Path) -> bool {
        if a == b {
            return true;
        }
        #[cfg(windows)]
        {
            // Conservative for a case-sensitive Windows directory as well.
            a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
        }
        #[cfg(not(windows))]
        false
    }
    equal(a, b) || matches!((resolved(a), resolved(b)), (Some(a), Some(b)) if equal(&a, &b))
}

fn safe_name(name: &str) -> String {
    let result: String = name
        .chars()
        .filter(|c| !"/\\:*?\"<>|".contains(*c) && !c.is_control())
        .take(70)
        .collect();
    if result.trim().is_empty() {
        "NODES".into()
    } else {
        result
    }
}
#[cfg(test)]
mod export_3dm_ui_tests {
    use super::*;

    #[test]
    fn default_3dm_file_name_ends_with_the_3dm_extension() {
        assert_eq!(export_3dm_file_name("作品"), "作品.3dm");
        assert!(export_3dm_file_name("a/b:c").ends_with(".3dm"));
        assert_eq!(export_3dm_file_name(""), "NODES.3dm");
    }

    #[test]
    fn partial_3dm_export_details_outlive_the_toast_without_changing_the_file() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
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
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-export-notice-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let partial = root.0.join("partial.3dm");
        let complete = root.0.join("complete.3dm");
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(root.0.join("unused.png")));
        let mesh = nodes::model::Value::Mesh(std::sync::Arc::new(nodes::model::Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        }));
        let source = nodes::export_3dm::SceneSelection::from_trees(&[
            Tree::single(mesh.clone()),
            Tree::single(nodes::model::Value::Point([0., 0., 1.])),
        ])
        .unwrap();
        app.notify("3DM を書き出しています…", false);
        app.pending_3dm_export = Some((partial.clone(), source));
        app.finish_pending_3dm_export();

        let (path, info) = app.partial_3dm_notices.last().unwrap();
        assert_eq!(path, &partial);
        assert!(info.contains("未対応の形状 1 件"), "{info}");
        assert!(app.partial_3dm_notice_open);
        assert!(app.toast.active().is_none());
        app.notify("別の操作", false);
        assert!(app.partial_3dm_notice_open);
        assert_eq!(app.partial_3dm_notices.len(), 1);

        // Closing details without acknowledgment leaves a usable status badge.
        app.partial_3dm_notice_open = false;
        let status = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.statusbar(ctx),
            )
        };
        fn badge(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == "3DM 一部省略" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(badge),
                _ => None,
            }
        }
        let target = status(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|shape| badge(&shape.shape))
            .expect("a partial export remains visible in the status bar");
        status(&mut app, vec![egui::Event::PointerMoved(target)]);
        for pressed in [true, false] {
            status(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(app.partial_3dm_notice_open);

        let next =
            nodes::export_3dm::SceneSelection::from_trees(&[Tree::single(mesh.clone())]).unwrap();
        app.pending_3dm_export = Some((complete.clone(), next));
        app.finish_pending_3dm_export();
        assert_eq!(app.partial_3dm_notices.len(), 1);
        assert_eq!(
            std::fs::read(&partial).unwrap(),
            std::fs::read(&complete).unwrap()
        );

        let second = nodes::export_3dm::SceneSelection::from_trees(&[
            Tree::single(mesh.clone()),
            Tree::single(nodes::model::Value::Point([0., 0., 1.])),
            Tree::single(nodes::model::Value::Point([0., 0., 2.])),
        ])
        .unwrap();
        app.pending_3dm_export = Some((complete.clone(), second));
        app.finish_pending_3dm_export();
        assert_eq!(app.partial_3dm_notices.len(), 2);
        let (path, details) = app.partial_3dm_notices.last().unwrap();
        assert_eq!(path, &complete);
        assert!(details.contains("未対応の形状 2 件"), "{details}");
        assert_eq!(
            std::fs::read(&partial).unwrap(),
            std::fs::read(&complete).unwrap()
        );

        let complete_scene =
            nodes::export_3dm::SceneSelection::from_trees(&[Tree::single(mesh.clone())]).unwrap();
        app.pending_3dm_export = Some((complete, complete_scene));
        app.finish_pending_3dm_export();
        assert!(app.partial_3dm_notice_open);
        assert_eq!(app.partial_3dm_notices.len(), 1);
        let (path, details) = app.partial_3dm_notices.last().unwrap();
        assert_eq!(path, &partial);
        assert!(details.contains("未対応の形状 1 件"), "{details}");

        let replacement =
            nodes::export_3dm::SceneSelection::from_trees(&[Tree::single(mesh)]).unwrap();
        app.pending_3dm_export = Some((partial, replacement));
        app.finish_pending_3dm_export();
        assert!(!app.partial_3dm_notice_open);
        assert!(app.partial_3dm_notices.is_empty());
    }
}

#[cfg(test)]
mod export_3dm_project_drop_tests {
    use super::*;

    #[test]
    fn project_drop_closes_old_3dm_destination_only_after_a_successful_open() {
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-3dm-drop-{}-{stamp}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let current = root.0.join("Current.morph");
        let other = root.0.join("Other.morph");
        let broken = root.0.join("Broken.morph");
        let target = root.0.join("Current.3dm");
        let sentinel = b"existing 3DM must not be overwritten";
        persistence::save(&current, &Project::new("Current", Graph::default())).unwrap();
        persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
        std::fs::write(&broken, b"not a project").unwrap();
        std::fs::write(&target, sentinel).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(current.clone()), Some(root.0.join("unused.png")));
        app.recovery.clear();
        let mut viewport = eframe::Frame::_new_kittest();
        let mut frame = |app: &mut NodesApp, dropped: Option<PathBuf>| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1800., 900.),
                    )),
                    dropped_files: dropped
                        .into_iter()
                        .map(|path| egui::DroppedFile {
                            path: Some(path),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut viewport),
            );
        };
        frame(&mut app, None);
        assert!(!app.dirty);
        app.file_picker = Some(FilePicker::new(
            FileTask::Export3dm,
            root.0.clone(),
            "Current.3dm".to_owned(),
        ));
        frame(&mut app, None);
        frame(&mut app, Some(broken));
        assert_eq!(app.file_path.as_ref(), Some(&current));
        assert!(app.file_picker.is_some());
        frame(&mut app, Some(other.clone()));
        assert_eq!(app.file_path.as_ref(), Some(&other));
        assert!(app.file_picker.is_none());
        frame(&mut app, None);
        assert!(app.pending_3dm_export.is_none());
        assert_eq!(std::fs::read(target).unwrap().as_slice(), sentinel);
    }

    #[test]
    fn accepting_3dm_destination_waits_for_same_frame_geometry_edits() {
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-3dm-edit-{}-{stamp}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let input = root.0.join("Current.morph");
        let target = root.0.join("Existing.3dm");
        let mut graph = Graph::default();
        let body = graph.add(NodeKind::Box, [0., 0.]).unwrap();
        let output = graph.add(NodeKind::Output, [210., 0.]).unwrap();
        graph.connect(body, output, "geometry").unwrap();
        persistence::save(&input, &Project::new("Current", graph)).unwrap();
        let ctx = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = NodesApp::new(&ctx, Some(input), Some(root.0.join("unused.png")));
        let settle = |app: &mut NodesApp| {
            app.edits = EditTracker::new(&app.project);
            app.evaluation = Some(Evaluator::default().evaluate(&app.project.graph, &|| false));
            app.in_flight = None;
            app.pending_compute = false;
            app.result_revision = app.revision;
        };

        settle(&mut app);
        app.project.graph.node_mut(body).unwrap().position = [95., 60.];
        app.stage_3dm_export(target.clone()).unwrap();
        app.finish_pending_3dm_export();
        let before = std::fs::read(&target).unwrap();
        assert!(before.starts_with(b"3D Geometry File Format "));

        app.project
            .graph
            .node_mut(body)
            .unwrap()
            .params
            .insert("width".into(), 80.);
        assert!(!app.stale(), "the tracked revision has not changed yet");
        let error = app.stage_3dm_export(target.clone()).unwrap_err();
        assert!(error.contains("更新中"), "{error}");
        assert!(app.pending_3dm_export.is_none());
        app.finish_pending_3dm_export();
        assert_eq!(std::fs::read(&target).unwrap(), before);

        settle(&mut app);
        app.stage_3dm_export(target.clone()).unwrap();
        let trees = app.result_trees().unwrap();
        let meshes = nodes::export_3dm::meshes_from_trees(&trees);
        let (lo, hi) = meshes[0]
            .vertices
            .iter()
            .map(|p| p[0])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            });
        assert!((hi - lo - 80.).abs() < 1e-9);
        app.finish_pending_3dm_export();
        assert_ne!(std::fs::read(target).unwrap(), before);
    }
}

#[cfg(test)]
mod import_relink_target_tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            // The clock alone is too coarse on Windows: parallel tests can read the same tick.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let stamp = format!(
                "{stamp}-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let name = format!("nodes-relink-{}-{stamp}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(root: &Path, ctx: &egui::Context) -> (NodesApp, NodeId) {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::ImportMesh, [12., 34.]).unwrap();
        graph.node_mut(id).unwrap().script = "失われた素材/旧.obj".into();
        let current = root.join("元作品.morph");
        persistence::save(&current, &Project::new("Original", graph)).unwrap();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(current), Some(root.join("unused.png")));
        app.recovery.clear();
        (app, id)
    }

    fn picker_frame(app: &mut NodesApp, ctx: &egui::Context, events: Vec<egui::Event>) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 720.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.file_dialog(ctx),
        );
    }

    fn key(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn relative_japanese_picker_input_updates_only_the_original_node() {
        let scratch = Scratch::new();
        let ctx = egui::Context::default();
        let (mut app, id) = fixture(&scratch.0, &ctx);
        let relative = Path::new("新しい素材").join("交換 01.obj");
        let replacement = scratch.0.join(&relative);
        std::fs::create_dir_all(replacement.parent().unwrap()).unwrap();
        std::fs::write(&replacement, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let mut expected = app.project.graph.clone();
        expected.node_mut(id).unwrap().script = replacement.to_str().unwrap().into();
        app.import_target = Some(id);
        app.file_picker = Some(FilePicker::new(
            FileTask::ImportMesh,
            scratch.0.clone(),
            relative.to_str().unwrap().into(),
        ));

        picker_frame(&mut app, &ctx, vec![]);
        picker_frame(&mut app, &ctx, vec![]);
        picker_frame(&mut app, &ctx, vec![key(egui::Key::Enter, true)]);
        assert!(app.file_picker.is_none());
        assert!(app.import_target.is_none());
        assert!(app.dirty);
        assert_eq!(app.project.graph, expected);
        let script = &expected.node(id).unwrap().script;
        let mesh = nodes::import::read_file(script, &|| false).unwrap();
        assert_eq!(mesh.triangles.len(), 1);

        let saved = scratch.0.join("再指定.morph");
        persistence::save(&saved, &app.project).unwrap();
        assert_eq!(persistence::load(&saved).unwrap().graph, expected);
    }

    #[test]
    fn actual_cancel_leaves_document_and_reference_unchanged() {
        let scratch = Scratch::new();
        let ctx = egui::Context::default();
        let (mut app, id) = fixture(&scratch.0, &ctx);
        let before = app.project.graph.clone();
        let before_dirty = app.dirty;
        let before_file = app.file_path.clone();
        app.import_target = Some(id);
        app.file_picker = Some(FilePicker::new(
            FileTask::ImportMesh,
            scratch.0.clone(),
            "交換.obj".into(),
        ));
        picker_frame(&mut app, &ctx, vec![]);
        picker_frame(&mut app, &ctx, vec![]);
        // A nonexistent replacement must not consume the target or edit the graph.
        picker_frame(&mut app, &ctx, vec![key(egui::Key::Enter, true)]);
        assert!(app.file_picker.is_some());
        assert_eq!(app.import_target, Some(id));
        assert_eq!(app.project.graph, before);
        assert_eq!(app.dirty, before_dirty);
        picker_frame(&mut app, &ctx, vec![key(egui::Key::Enter, false)]);
        picker_frame(&mut app, &ctx, vec![key(egui::Key::Escape, false)]);
        picker_frame(&mut app, &ctx, vec![key(egui::Key::Escape, true)]);
        assert!(app.file_picker.is_none());
        assert!(app.import_target.is_none());
        assert_eq!(app.project.graph, before);
        assert_eq!(app.dirty, before_dirty);
        assert_eq!(app.file_path, before_file);
    }

    #[test]
    fn successful_document_replacement_discards_picker_but_failed_open_does_not() {
        let scratch = Scratch::new();
        let ctx = egui::Context::default();
        let (mut app, id) = fixture(&scratch.0, &ctx);
        let mut other_graph = app.project.graph.clone();
        other_graph.node_mut(id).unwrap().script = "別作品の素材.obj".into();
        let other = scratch.0.join("別作品.morph");
        persistence::save(&other, &Project::new("Other", other_graph.clone())).unwrap();
        let before = app.project.graph.clone();
        app.import_target = Some(id);
        app.file_picker = Some(FilePicker::new(
            FileTask::ImportMesh,
            scratch.0.clone(),
            String::new(),
        ));
        let missing = scratch.0.join("存在しない.morph");
        app.perform(PendingAction::Open(missing), &ctx);
        assert!(app.file_picker.is_some());
        assert_eq!(app.import_target, Some(id));
        assert_eq!(app.project.graph, before);

        app.perform(PendingAction::Open(other.clone()), &ctx);
        assert!(app.file_picker.is_none());
        assert!(app.import_target.is_none());
        assert_eq!(app.file_path.as_ref(), Some(&other));
        assert_eq!(app.project.graph, other_graph);
        assert!(!app.dirty);
    }

    #[test]
    fn stale_explicit_target_does_not_create_or_modify_a_node() {
        let scratch = Scratch::new();
        let ctx = egui::Context::default();
        let (mut app, id) = fixture(&scratch.0, &ctx);
        let replacement = scratch.0.join("replacement.step");
        let before = app.project.graph.clone();
        let before_dirty = app.dirty;
        app.set_import_file(&replacement, NodeKind::ExactStepImport, Some(id), None);
        assert_eq!(app.project.graph, before);
        assert_eq!(app.dirty, before_dirty);
        app.project.graph = Graph::default();
        app.set_import_file(&replacement, NodeKind::ExactStepImport, Some(id), None);
        assert!(app.project.graph.nodes.is_empty());
        assert_eq!(app.dirty, before_dirty);
    }
}

#[cfg(test)]
mod history_navigation_tests {
    use super::*;

    fn fixture() -> (egui::Context, NodesApp, NodeId) {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")));
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [10., 20.]).unwrap();
        app.project = Project::new("history gesture", graph);
        app.edits = EditTracker::new(&app.project);
        (ctx, app, id)
    }

    fn finish_restore(app: &mut NodesApp) {
        assert!(app.suppress_history);
        assert_eq!(
            app.edits
                .finish(&app.project, false, true, &mut app.history),
            (false, false)
        );
        app.suppress_history = false;
    }

    #[test]
    fn undo_during_first_drag_restores_start_and_redo_restores_final_position() {
        let (ctx, mut app, id) = fixture();
        let before = app.project.clone();
        app.edits.begin(&app.project, true);
        app.project.graph.node_mut(id).unwrap().position = [30., 40.];
        assert_eq!(
            app.edits
                .finish(&app.project, true, false, &mut app.history),
            (true, false)
        );
        assert!(!app.history.can_undo());
        assert!(app.can_undo_edit());

        app.edits.begin(&app.project, false);
        app.project.graph.node_mut(id).unwrap().position = [50., 60.];
        let after = app.project.clone();
        app.undo(&ctx);
        assert_eq!(app.project, before);
        assert!(!app.history.can_undo());
        assert!(app.can_redo_edit());
        finish_restore(&mut app);

        app.redo(&ctx);
        assert_eq!(app.project, after);
        assert!(!app.history.can_redo());
        finish_restore(&mut app);
    }

    #[test]
    fn pending_edit_blocks_stale_redo_without_splitting_the_gesture() {
        let (ctx, mut app, id) = fixture();
        let initial = app.project.clone();
        app.history.checkpoint(&initial);
        app.project.graph.node_mut(id).unwrap().position = [80., 90.];
        app.edits = EditTracker::new(&app.project);
        app.undo(&ctx);
        finish_restore(&mut app);
        assert_eq!(app.project, initial);
        assert!(app.can_redo_edit());

        app.edits.begin(&app.project, true);
        app.project.graph.node_mut(id).unwrap().position = [21., 22.];
        assert_eq!(
            app.edits
                .finish(&app.project, true, false, &mut app.history),
            (true, false)
        );
        let intermediate = app.project.clone();
        assert!(!app.can_redo_edit());
        app.redo(&ctx);
        assert_eq!(app.project, intermediate);
        assert!(app.history.can_redo());

        app.edits.begin(&app.project, false);
        app.project.graph.node_mut(id).unwrap().position = [31., 32.];
        let final_edit = app.project.clone();
        app.edits
            .finish(&app.project, false, false, &mut app.history);
        assert!(!app.history.can_redo());
        app.undo(&ctx);
        assert_eq!(app.project, initial);
        assert!(!app.history.can_undo());
        finish_restore(&mut app);
        app.redo(&ctx);
        assert_eq!(app.project, final_edit);
    }
}

#[cfg(test)]
mod node_selection_tests {
    use super::*;

    #[test]
    fn node_selection_pointer_and_shortcut_do_not_queue_evaluation() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-selection-test.png")),
        );
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [70., 120.]).unwrap();
        let second = graph.add(NodeKind::Add, [400., 120.]).unwrap();
        let distant = graph.add(NodeKind::Number, [5000., 5000.]).unwrap();
        graph.connect(first, second, "a").unwrap();
        app.project = Project::new("selection fixture", graph);
        app.project.pan = [0., 0.];
        app.project.zoom = 1.;
        app.edits = EditTracker::new(&app.project);
        app.canvas = GraphCanvas::default();
        app.focus_mode = true;

        // Start from a completed result with no outstanding worker requests.
        // Do not suppress history, disable the worker or bypass App::update.
        app.evaluation = Some(Evaluator::default().evaluate(&app.project.graph, &|| false));
        app.result_revision = app.revision;
        app.pending_compute = false;
        assert!(!app.stale());
        let revision = app.revision;
        let serial = app.evaluation_serial;
        let worker_revision = app.worker.latest.load(Ordering::Relaxed);
        let original = app.project.clone();
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut NodesApp, modifiers, events| {
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 900.),
                    )),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut frame),
            );
            assert!(!document_changed(&original, &app.project));
            assert_eq!(app.revision, revision);
            assert_eq!(app.result_revision, revision);
            assert_eq!(app.evaluation_serial, serial);
            assert_eq!(app.worker.latest.load(Ordering::Relaxed), worker_revision);
            assert!(!app.pending_compute);
            assert!(app.in_flight.is_none());
            assert!(!app.worker_failed);
            assert!(!app.dirty);
            assert!(!app.history.can_undo());
            assert!(!app.history.can_redo());
        };
        run(&mut app, egui::Modifiers::NONE, vec![]);
        let rect = app.canvas.last_rect.unwrap();
        let first_header = rect.min + egui::vec2(105., 133.);
        let second_header = rect.min + egui::vec2(435., 133.);
        let empty = rect.min + egui::vec2(100., 440.);
        // A second location avoids exercising the unrelated double-click palette.
        let other_empty = rect.min + egui::vec2(160., 470.);
        assert!(rect.contains(first_header));
        assert!(rect.contains(second_header));
        assert!(rect.contains(empty));
        assert!(rect.contains(other_empty));
        assert!(!rect.contains(rect.min + egui::vec2(5000., 5000.)));

        for (pos, modifiers, expected) in [
            (first_header, egui::Modifiers::NONE, BTreeSet::from([first])),
            (
                second_header,
                egui::Modifiers::SHIFT,
                BTreeSet::from([first, second]),
            ),
            (
                first_header,
                egui::Modifiers::SHIFT,
                BTreeSet::from([second]),
            ),
            (empty, egui::Modifiers::SHIFT, BTreeSet::from([second])),
            (other_empty, egui::Modifiers::NONE, BTreeSet::new()),
        ] {
            run(&mut app, modifiers, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                run(
                    &mut app,
                    modifiers,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    }],
                );
            }
            assert_eq!(app.canvas.selected, expected);
        }
        let command = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
        for _ in 0..2 {
            for pressed in [true, false] {
                run(
                    &mut app,
                    command,
                    vec![egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: Some(egui::Key::A),
                        pressed,
                        repeat: false,
                        modifiers: command,
                    }],
                );
            }
            assert_eq!(
                app.canvas.selected,
                BTreeSet::from([first, second, distant])
            );
        }
    }
}

#[cfg(test)]
mod save_shortcut_ui_tests {
    use super::*;

    #[test]
    fn undo_and_save_in_one_frame_persists_restored_graph_and_backups() {
        use std::time::{SystemTime, UNIX_EPOCH};
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-undo-save-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("test.morph");
        let before = Project::new("Undo before save", Graph::default());
        persistence::save(&path, &before).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
        let mut viewport = eframe::Frame::_new_kittest();
        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        };
        let mut frame = |app: &mut NodesApp, events, dropped_files| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1800., 900.),
                    )),
                    events,
                    dropped_files,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut viewport),
            );
        };
        frame(&mut app, vec![], vec![]);
        app.history.checkpoint(&before);
        app.project.graph.add(NodeKind::Add, [90., 120.]).unwrap();
        app.dirty = true;
        frame(&mut app, vec![key(egui::Key::S)], vec![]);
        let after = std::fs::read(&path).unwrap();
        assert_eq!(persistence::load(&path).unwrap().graph, app.project.graph);
        assert!(!app.dirty);
        frame(&mut app, vec![], vec![]);
        assert!(!ctx.wants_keyboard_input());
        frame(&mut app, vec![key(egui::Key::Z), key(egui::Key::S)], vec![]);
        assert_eq!(app.project.graph, before.graph, "shortcut didn't undo");
        assert_eq!(
            persistence::load(&path).unwrap().graph,
            before.graph,
            "shortcut did not persist restored graph"
        );
        assert!(!app.dirty);
        let backup = root.0.join(".nodes-backups/test.morph/previous.morph");
        assert_eq!(std::fs::read(backup).unwrap(), after);
        assert!(
            app.history.can_redo(),
            "an isolated undo must preserve redo"
        );

        frame(
            &mut app,
            vec![],
            vec![egui::DroppedFile {
                path: Some(path.clone()),
                ..Default::default()
            }],
        );
        assert_eq!(app.project.graph, before.graph);
        assert!(!app.history.can_undo());

        // Reopening an externally saved revision at the same path wins
        // over the old document's Save shortcut, even without a modal.
        let mut external = before.clone();
        external.graph.add(NodeKind::Number, [5., 10.]).unwrap();
        persistence::save(&path, &external).unwrap();
        let unchanged = std::fs::read(&path).unwrap();
        let backup = root.0.join(".nodes-backups/test.morph/previous.morph");
        frame(
            &mut app,
            vec![key(egui::Key::S)],
            vec![egui::DroppedFile {
                path: Some(path.clone()),
                ..Default::default()
            }],
        );
        assert_eq!(app.project.graph, external.graph);
        assert_eq!(std::fs::read(&path).unwrap(), unchanged);
        assert_eq!(std::fs::read(backup).unwrap(), after);

        // Check history branching after the original save/reopen assertions.
        // Undo restores the last saved document, then the drop adds a new edit.
        app.history.checkpoint(&external);
        app.project.graph.add(NodeKind::Add, [90., 120.]).unwrap();
        app.dirty = true;
        let dropped_path = root.0.join("same-frame.stl");
        std::fs::write(
            &dropped_path,
            b"solid triangle\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid triangle\n",
        )
        .unwrap();
        frame(
            &mut app,
            vec![key(egui::Key::Z)],
            vec![egui::DroppedFile {
                path: Some(dropped_path),
                ..Default::default()
            }],
        );
        assert_eq!(app.project.graph.nodes.len(), 2);
        assert_eq!(app.project.graph.nodes[0].kind, NodeKind::Number);
        assert_eq!(app.project.graph.nodes[1].kind, NodeKind::ImportMesh);
        assert!(!app.history.can_redo());
        let with_import = app.project.graph.clone();
        frame(&mut app, vec![key(egui::Key::Z)], vec![]);
        assert_eq!(app.project.graph, external.graph);
        assert!(app.history.can_redo());
        frame(&mut app, vec![key(egui::Key::Y)], vec![]);
        assert_eq!(app.project.graph, with_import);
        assert_eq!(std::fs::read(&path).unwrap(), unchanged);
    }
    #[test]
    fn mixed_file_drop_keeps_import_in_current_document_until_open_is_confirmed() {
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let scratch = Scratch(
            std::env::temp_dir().join(format!("nodes-mixed-drop-{}-{stamp}", std::process::id())),
        );
        std::fs::create_dir(&scratch.0).unwrap();
        let current = scratch.0.join("編集中.morph");
        let other = scratch.0.join("別の作品.morph");
        let mesh = scratch.0.join("三角形.stl");
        persistence::save(&current, &Project::new("Visible", Graph::default())).unwrap();
        persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
        std::fs::write(
            &mesh,
            b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n",
        )
        .unwrap();
        let current_bytes = std::fs::read(&current).unwrap();
        let other_bytes = std::fs::read(&other).unwrap();
        let mesh_bytes = std::fs::read(&mesh).unwrap();
        for reverse in [false, true] {
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut app = NodesApp::new(
                &cc,
                Some(current.clone()),
                Some(scratch.0.join("unused.png")),
            );
            let mut app_frame = eframe::Frame::_new_kittest();
            let mut frame = |app: &mut NodesApp, paths: Vec<PathBuf>| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1800., 900.),
                        )),
                        dropped_files: paths
                            .into_iter()
                            .map(|path| egui::DroppedFile {
                                path: Some(path),
                                ..Default::default()
                            })
                            .collect(),
                        ..Default::default()
                    },
                    |ctx| eframe::App::update(app, ctx, &mut app_frame),
                );
            };
            frame(&mut app, vec![]);
            assert!(!app.dirty);
            frame(
                &mut app,
                if reverse {
                    vec![other.clone(), mesh.clone()]
                } else {
                    vec![mesh.clone(), other.clone()]
                },
            );
            assert_eq!(app.file_path.as_ref(), Some(&current));
            assert_eq!(app.project.name, "Visible");
            assert_eq!(app.project.graph.nodes.len(), 1);
            assert_eq!(app.project.graph.nodes[0].kind, NodeKind::ImportMesh);
            assert_eq!(app.project.graph.nodes[0].script, mesh.to_str().unwrap());
            assert!(app.dirty && app.history.can_undo());
            assert!(matches!(
                app.confirm_action.as_ref(),
                Some(PendingAction::Open(path)) if path == &other
            ));
            assert_eq!(std::fs::read(&current).unwrap(), current_bytes);
            assert_eq!(std::fs::read(&other).unwrap(), other_bytes);
            assert_eq!(std::fs::read(&mesh).unwrap(), mesh_bytes);
        }
    }

    #[test]
    fn pending_action_survives_failed_save_and_save_as() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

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
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-pending-save-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let blocker = root.0.join("not-a-directory");
        std::fs::write(&blocker, "untouched").unwrap();
        let impossible = blocker.join("document.morph");
        let valid = root.0.join("retry.morph");

        for save_as in [false, true] {
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut app = NodesApp::new(&cc, None, Some(root.0.join("unused.png")));
            app.project = Project::new("未保存", Graph::default());
            app.project.graph.add(NodeKind::Number, [21., 34.]).unwrap();
            app.file_path = (!save_as).then(|| impossible.clone());
            let original_path = app.file_path.clone();
            let original_graph = app.project.graph.clone();
            app.dirty = true;

            app.save_before_pending_action(PendingAction::Exit, &ctx);
            if save_as {
                assert!(app.file_picker.take().is_some());
                assert!(matches!(&app.after_save, Some(PendingAction::Exit)));
                app.finish_save_picker(impossible.clone(), &ctx);
            }
            assert!(matches!(&app.confirm_action, Some(PendingAction::Exit)));
            assert!(app.after_save.is_none());
            assert!(app.dirty);
            assert!(!app.allow_close);
            assert_eq!(app.file_path, original_path);
            assert_eq!(app.project.graph, original_graph);
            assert_eq!(std::fs::read_to_string(&blocker).unwrap(), "untouched");

            let action = app.confirm_action.take().unwrap();
            if save_as {
                app.save_before_pending_action(action, &ctx);
                assert!(app.file_picker.take().is_some());
                app.finish_save_picker(valid.clone(), &ctx);
            } else {
                app.file_path = Some(valid.clone());
                app.save_before_pending_action(action, &ctx);
            }
            assert!(app.confirm_action.is_none());
            assert!(app.after_save.is_none());
            assert!(!app.dirty);
            assert!(app.allow_close);
            assert_eq!(persistence::load(&valid).unwrap().graph, original_graph);
        }
    }

    #[test]
    fn restored_document_requires_unused_save_path_and_keeps_source() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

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
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-recovery-ui-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let original = root.0.join("original.morph");
        let snapshot = root.0.join("recovery.morph");
        let broken = root.0.join("broken.morph");
        let recovered = root.0.join("recovered.morph");
        let before = Project::new("Original", Graph::default());
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [21., 34.]).unwrap();
        let after = Project::new("Recovered", graph);
        persistence::save(&original, &before).unwrap();
        persistence::save(&snapshot, &after).unwrap();
        std::fs::write(&broken, b"{broken").unwrap();
        let original_bytes = std::fs::read(&original).unwrap();
        let snapshot_bytes = std::fs::read(&snapshot).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(original.clone()), Some(root.0.join("unused.png")));
        assert!(app.restore_recovery(&broken, &ctx).is_err());
        assert_eq!(app.project, before);
        assert_eq!(app.file_path.as_ref(), Some(&original));
        app.restore_recovery(&snapshot, &ctx).unwrap();
        assert_eq!(app.project, after);
        assert!(app.dirty && app.recovered_copy);
        assert!(app.file_path.is_none());
        assert!(!app.save_to(original.clone()));
        assert!(!app.save_to(snapshot.clone()));
        assert!(app.dirty && app.recovered_copy);
        assert!(app.save_to(recovered.clone()));
        assert!(!app.dirty && !app.recovered_copy);
        assert_eq!(persistence::load(&recovered).unwrap(), after);
        assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
        assert_eq!(std::fs::read(&snapshot).unwrap(), snapshot_bytes);
        assert_eq!(std::fs::read(&broken).unwrap(), b"{broken");
    }

    #[test]
    fn save_shortcut_writes_text_entered_in_the_same_frame() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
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
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-save-shortcut-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("test.morph");
        persistence::save(&path, &Project::new("保存前", Graph::default())).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // Screenshot mode skips layout persistence and first-run prompts; no
        // image is written because the test does not deliver a screenshot event.
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(2200., 850.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(&mut app, ctx, &mut frame),
            )
        };
        fn find_title(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == "保存前" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(find_title),
                _ => None,
            }
        }
        let title = run(vec![])
            .shapes
            .iter()
            .find_map(|shape| find_title(&shape.shape))
            .expect("the workspace title TextEdit must be visible");
        run(vec![egui::Event::PointerMoved(title)]);
        for pressed in [true, false] {
            run(vec![egui::Event::PointerButton {
                pos: title,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
                pressed,
            }]);
        }
        assert!(ctx.wants_keyboard_input());
        let command = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        };
        run(vec![
            command(egui::Key::A),
            egui::Event::Text("同じフレームの変更".into()),
            command(egui::Key::S),
        ]);
        assert_eq!(app.project.name, "同じフレームの変更");
        assert_eq!(persistence::load(&path).unwrap().name, app.project.name);
        assert!(!app.dirty, "the saved edit should not remain dirty");
    }

    #[test]
    fn save_shortcut_writes_the_still_focused_gcode_script() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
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
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-gcode-draft-save-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("draft.morph");
        const BEFORE: &str = "; before save";
        const AFTER: &str = "; save the focused edit";
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::GcodeStart, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = BEFORE.into();
        persistence::save(&path, &Project::new("Script draft", graph)).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
        app.show_workspace = true;
        app.show_inspector = true;
        app.canvas.select_only(id);
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(2200., 1400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut frame),
            )
        };
        run(&mut app, vec![]);
        let widget = crate::gcode_ui::rendered_script_widget_id(&ctx, id)
            .expect("the G-code script editor must be rendered");
        ctx.memory_mut(|memory| memory.request_focus(widget));
        run(&mut app, vec![]);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(widget));
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed: true,
            repeat: false,
        };
        run(
            &mut app,
            vec![
                key(
                    egui::Key::A,
                    egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
                ),
                egui::Event::Paste(AFTER.into()),
            ],
        );
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(widget));
        assert_eq!(app.project.graph.node(id).unwrap().script, BEFORE);
        run(&mut app, vec![key(egui::Key::S, egui::Modifiers::COMMAND)]);
        assert_eq!(app.project.graph.node(id).unwrap().script, AFTER);
        let saved = persistence::load(&path).unwrap();
        assert_eq!(saved.graph.node(id).unwrap().script, AFTER);
        assert!(app.history.can_undo());
        assert!(!app.dirty);
    }

    #[test]
    fn node_search_keeps_ctrl_k_and_command_palette_uses_ctrl_shift_p() {
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed: true,
            repeat: false,
        };
        let open_with = |events: Vec<egui::Event>| -> (bool, bool) {
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut app = NodesApp::new(
                &cc,
                None,
                Some(std::env::temp_dir().join("nodes-shortcut-test.png")),
            );
            let mut viewport = eframe::Frame::_new_kittest();
            let mut run = |events| {
                let _ = ctx.run(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1400., 800.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| eframe::App::update(&mut app, ctx, &mut viewport),
                );
            };
            run(vec![]);
            run(events);
            (app.palette_open, app.command_palette.open)
        };

        let (node_search, command_palette) =
            open_with(vec![key(egui::Key::K, egui::Modifiers::COMMAND)]);
        assert!(node_search, "Ctrl+K must keep opening the node search");
        assert!(!command_palette);

        let (node_search, command_palette) = open_with(vec![key(
            egui::Key::P,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        )]);
        assert!(
            command_palette,
            "Ctrl+Shift+P must open the command palette"
        );
        assert!(!node_search);
    }

    #[test]
    fn custom_binding_dispatch_and_settings_window_focus() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-custom-binding-test.png")),
        );
        app.keyboard_bindings = Bindings::default();
        app.keyboard_bindings
            .assign(
                KeyboardAction::SelectAll,
                Some(Some(Chord::new(egui::Key::J, Mods::Command))),
            )
            .unwrap();
        let mut viewport = eframe::Frame::_new_kittest();
        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        };
        let mut run = |app: &mut NodesApp, events| {
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut viewport),
            );
        };
        run(&mut app, vec![]);
        app.canvas.selected.clear();
        assert!(!app.project.graph.nodes.is_empty());
        run(&mut app, vec![key(egui::Key::A)]);
        assert!(
            app.canvas.selected.is_empty(),
            "old binding must be inactive"
        );
        run(&mut app, vec![key(egui::Key::J)]);
        assert_eq!(app.canvas.selected.len(), app.project.graph.nodes.len());
        app.canvas.selected.clear();
        app.shortcuts_open = true;
        run(&mut app, vec![key(egui::Key::J)]);
        assert!(
            app.canvas.selected.is_empty(),
            "settings owns keyboard input"
        );
    }

    #[test]
    fn native_close_confirmation_takes_keys_away_from_open_command_palette() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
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
        let root = (0..64)
            .find_map(|attempt| {
                let path = std::env::temp_dir().join(format!(
                    "nodes-command-palette-close-{}-{nonce}-{attempt}",
                    std::process::id()
                ));
                match std::fs::create_dir(&path) {
                    Ok(()) => Some(Scratch(path)),
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(err) => panic!("create test directory: {err}"),
                }
            })
            .expect("reserve an exclusive test directory");
        assert!(root.0.is_dir());
        let path = root.0.join("close.morph");
        persistence::save(&path, &Project::new("閉じる確認", Graph::default())).unwrap();
        let original = std::fs::read(&path).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut NodesApp, events, close| {
            let mut input = egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 800.),
                )),
                events,
                ..Default::default()
            };
            if close {
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .events
                    .push(egui::ViewportEvent::Close);
            }
            ctx.run(input, |ctx| eframe::App::update(app, ctx, &mut frame))
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        };
        let command = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        let plain = egui::Modifiers::NONE;
        let has_cancel_close = |output: &egui::FullOutput| {
            output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| {
                    viewport
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
                })
        };

        run(&mut app, vec![], false);
        run(&mut app, vec![key(egui::Key::P, true, command)], false);
        run(&mut app, vec![key(egui::Key::P, false, command)], false);
        assert!(app.command_palette.open);
        app.project.graph.add(NodeKind::Add, [100., 100.]).unwrap();
        app.dirty = true;
        app.last_autosave = Instant::now();
        let edited = app.project.graph.clone();

        let close = run(&mut app, vec![], true);
        assert!(has_cancel_close(&close));
        assert!(matches!(
            app.confirm_action.as_ref(),
            Some(PendingAction::Exit)
        ));
        run(&mut app, vec![], false); // Let egui register the confirmation as the top modal.
        run(&mut app, vec![key(egui::Key::Enter, true, plain)], false);
        assert!(
            matches!(app.confirm_action.as_ref(), Some(PendingAction::Exit)),
            "Enter must not execute the palette's default New command behind Exit"
        );
        assert!(!app.command_palette.open);
        run(&mut app, vec![key(egui::Key::Enter, false, plain)], false);
        run(&mut app, vec![key(egui::Key::Escape, true, plain)], false);
        assert!(
            app.confirm_action.is_none(),
            "Escape belongs to the confirmation"
        );
        run(&mut app, vec![key(egui::Key::Escape, false, plain)], false);

        let simultaneous = run(&mut app, vec![key(egui::Key::P, true, command)], true);
        assert!(has_cancel_close(&simultaneous));
        assert!(matches!(
            app.confirm_action.as_ref(),
            Some(PendingAction::Exit)
        ));
        assert!(!app.command_palette.open);
        assert_eq!(app.project.graph, edited);
        assert!(app.dirty);
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn text_editing_blocks_both_search_shortcuts() {
        use std::time::{SystemTime, UNIX_EPOCH};
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-shortcut-text-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("text.morph");
        persistence::save(&path, &Project::new("テキスト入力中", Graph::default())).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
        let mut viewport = eframe::Frame::_new_kittest();
        let mut run = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(2200., 850.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut viewport),
            )
        };
        fn find_title(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == "テキスト入力中" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(find_title),
                _ => None,
            }
        }
        let title = run(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|shape| find_title(&shape.shape))
            .expect("the workspace title TextEdit must be visible");
        run(&mut app, vec![egui::Event::PointerMoved(title)]);
        for pressed in [true, false] {
            run(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: title,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                    pressed,
                }],
            );
        }
        assert!(ctx.wants_keyboard_input());
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed: true,
            repeat: false,
        };
        run(
            &mut app,
            vec![key(
                egui::Key::P,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )],
        );
        assert!(
            !app.command_palette.open,
            "a text field must keep Ctrl+Shift+P for typing"
        );
        run(&mut app, vec![key(egui::Key::K, egui::Modifiers::COMMAND)]);
        assert!(
            !app.palette_open,
            "a text field must keep the old Ctrl+K behavior"
        );
    }
}

#[cfg(test)]
mod startup_recovery_tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(label: &str) -> Scratch {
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
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-{label}-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        root
    }

    #[test]
    fn opening_a_project_file_still_offers_recovery_without_replacing_it() {
        let root = scratch("startup-recovery");
        let project_path = root.0.join("開いた作品.morph");
        let opened = Project::new("開いた作品", Graph::default());
        persistence::save(&project_path, &opened).unwrap();
        let original = std::fs::read(&project_path).unwrap();

        let legacy = root.0.join("recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy).unwrap();
        let unsaved = Project::new("未保存の作業", Graph::default());
        slot.save(&unsaved).unwrap();
        let snapshot = slot.path().to_path_buf();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let app =
            NodesApp::new_with_recovery_path(&cc, Some(project_path.clone()), None, Some(legacy));

        // The requested file is the open document; recovery is only offered.
        assert_eq!(app.file_path.as_ref(), Some(&project_path));
        assert_eq!(app.project, opened);
        assert_eq!(app.recovery, vec![snapshot.clone()]);
        assert_eq!(std::fs::read(&project_path).unwrap(), original);
        assert_eq!(persistence::load(&snapshot).unwrap(), unsaved);
    }

    #[test]
    fn screenshot_launch_keeps_recovery_out_of_the_way() {
        let root = scratch("screenshot-recovery");
        let project_path = root.0.join("撮影.morph");
        persistence::save(&project_path, &Project::new("撮影", Graph::default())).unwrap();
        let legacy = root.0.join("recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy).unwrap();
        slot.save(&Project::new("未保存", Graph::default()))
            .unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let app = NodesApp::new_with_recovery_path(
            &cc,
            Some(project_path),
            Some(root.0.join("unused.png")),
            Some(legacy),
        );
        assert!(app.recovery.is_empty());
    }
}

#[cfg(test)]
mod project_name_limit_ui_tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn overlong_japanese_name_is_rejected_and_the_previous_name_can_still_save() {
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
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-project-name-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("name.morph");
        const ORIGINAL: &str = "保存できる名前";
        persistence::save(&path, &Project::new(ORIGINAL, Graph::default())).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
        app.last_autosave = std::time::Instant::now();
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(2200., 850.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut frame),
            )
        };
        fn find_title(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(label) if label.galley.text() == text => {
                    Some(label.pos + label.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find_title(s, text)),
                _ => None,
            }
        }
        let title = run(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|shape| find_title(&shape.shape, ORIGINAL))
            .expect("the workspace title TextEdit must be visible");
        run(&mut app, vec![egui::Event::PointerMoved(title)]);
        for pressed in [true, false] {
            run(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: title,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                    pressed,
                }],
            );
        }
        assert!(ctx.wants_keyboard_input());
        let select_all = egui::Event::Key {
            key: egui::Key::A,
            physical_key: Some(egui::Key::A),
            modifiers: egui::Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        };

        let overlong = "あ".repeat(400);
        assert!(overlong.len() > persistence::MAX_PROJECT_NAME_BYTES);
        run(
            &mut app,
            vec![select_all.clone(), egui::Event::Paste(overlong)],
        );
        assert_eq!(app.project.name, ORIGINAL);
        assert!(!app.dirty);
        let (message, error) = app
            .toast
            .active()
            .map(|t| (&t.message, &t.error))
            .expect("name rejection notification");
        assert!(*error);
        assert!(message.contains("1024"), "{message}");

        // 341 Japanese characters are 1023 bytes and must be accepted.
        let valid = "あ".repeat(persistence::MAX_PROJECT_NAME_BYTES / 3);
        run(
            &mut app,
            vec![select_all, egui::Event::Paste(valid.clone())],
        );
        assert_eq!(app.project.name, valid);
        assert!(app.dirty);

        run(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: Some(egui::Key::S),
                modifiers: egui::Modifiers::COMMAND,
                pressed: true,
                repeat: false,
            }],
        );
        assert!(!app.dirty);
        assert_eq!(persistence::load(&path).unwrap().name, valid);
    }
}

fn recovery_path() -> Option<PathBuf> {
    // Use exactly the same profile resolution as preferences and startup logs.
    ui_polish::settings_path().map(|path| path.with_file_name("recovery.morph"))
}

#[cfg(all(test, target_os = "windows"))]
#[path = "../tests/windows_standard_user_runtime/fixture.rs"]
mod windows_standard_user_runtime;
/// A Number's own value row inherits the agreed numeric contract of its
/// downstream inputs. Every other row keeps its declared metadata.
fn inspector_numeric_spec(graph: &Graph, node: &Node, input: &InputSpec) -> Option<InputSpec> {
    (node.kind == NodeKind::Number && input.key == "value")
        .then(|| graph.number_control_spec(node.id))
        .flatten()
}

// Reading a parameter must not quantize it or change a loaded document. The
// metadata step is interaction speed, not an origin-offset grid of valid values.
fn inspector_numeric_parameter(
    ui: &mut egui::Ui,
    node: &mut Node,
    input: &InputSpec,
    default: f64,
) -> egui::Response {
    let mut value = node.params.get(input.key).copied().unwrap_or(default);
    let before = value.to_bits();
    let response = inspector_parameter_editor(ui, &mut value, input)
        .on_hover_text("数式入力: pi/4, 20*3, sin(30deg) · Enter で確定");
    if ui.small_button("↺").on_hover_text("既定値に戻す").clicked() {
        // Inherit the metadata default again, including when the explicit
        // override already had the same numeric value.
        node.params.remove(input.key);
    } else if value.to_bits() != before {
        node.params.insert(input.key.into(), value);
    }
    response
}

/// Read-only contract: do not infer units from ambiguous parameter names.
fn inspector_unit(kind: NodeKind, input: &InputSpec) -> &'static str {
    match (kind, input.key) {
        (NodeKind::Rotate | NodeKind::Twist, "angle") => "°",
        (NodeKind::Scale, "factor") => "無次元（倍率）",
        _ => "未定義",
    }
}

fn inspector_parameter_label(kind: NodeKind, input: &InputSpec) -> String {
    match inspector_unit(kind, input) {
        "未定義" => input.label.into(),
        unit => format!("{} ({unit})", input.label),
    }
}

fn inspector_numeric_hint(kind: NodeKind, input: &InputSpec) -> String {
    format!(
        "編集可 · {} · {} ～ {} · 単位: {}",
        if input.integer { "整数" } else { "実数" },
        input.min,
        input.max,
        inspector_unit(kind, input)
    )
}

fn inspector_number_valid(value: f64, spec: &InputSpec) -> bool {
    value.is_finite()
        && value >= spec.min
        && value <= spec.max
        && (!spec.integer || value.fract() == 0.)
}

fn same_inspector_contract(a: &InputSpec, b: &InputSpec) -> bool {
    a.min == b.min && a.max == b.max && a.step == b.step && a.integer == b.integer
}

fn inspector_source_summary(tree: &Tree) -> String {
    let shape = data_view::shape_of(tree);
    if shape == data_view::DataShape::Item
        && let Some(value) = tree.branches.values().find_map(|items| items.first())
    {
        return format!("接続元: {}", data_view::value_text(value));
    }
    format!("接続元: {}", shape.describe())
}

/// The overview is read-only: reuse the adopted Tree and existing value
/// formatter; never run a geometry measurement or traverse mesh vertices.
fn inspector_output_overview(ui: &mut egui::Ui, tree: &Tree) {
    ui.label(RichText::new("出力概要（読み取り専用）").strong());
    ui.label(theme::small(format!(
        "{} 枝 · {} 要素",
        tree.branches.len(),
        tree.item_count()
    )));
    if let Some(value) = tree.branches.values().find_map(|items| items.first()) {
        ui.label(theme::small(format!(
            "先頭要素の型: {}",
            value.kind().label()
        )));
        // The representative value is not an aggregate of the whole tree.
        ui.label(theme::small(data_view::value_text(value)));
    } else {
        ui.label(theme::small("出力に値がありません。"));
    }
}

/// A bulk edit requires every selected node to expose the same real,
/// unconnected numeric input and effective bounds (including Number fanout).
fn batch_parameter_state(
    graph: &Graph,
    selected: &BTreeSet<NodeId>,
    kind: NodeKind,
    key: &str,
) -> Option<(InputSpec, f64, bool)> {
    if selected.len() < 2 || nodes::cluster::is_definition_node(kind) {
        return None;
    }
    let spec = kind.spec().inputs.iter().find(|input| input.key == key)?;
    let default = spec.default?;
    let mut first: Option<f64> = None;
    let mut common: Option<InputSpec> = None;
    let mut mixed = false;
    let mut count = 0;
    // Avoid a per-Number graph scan for large selections of unconnected Numbers.
    let consumers: BTreeSet<_> = if kind == NodeKind::Number && key == "value" {
        graph
            .nodes
            .iter()
            .flat_map(|node| node.inputs.values().copied())
            .filter(|id| selected.contains(id))
            .collect()
    } else {
        BTreeSet::new()
    };
    for node in graph.nodes.iter().filter(|n| selected.contains(&n.id)) {
        if node.kind != kind || node.inputs.contains_key(key) || node.baked.is_some() {
            return None;
        }
        let effective = if consumers.contains(&node.id) {
            // A connected Number with ambiguous downstream contracts is
            // individually editable, but cannot safely participate in bulk.
            graph.number_control_spec(node.id)?
        } else {
            *spec
        };
        if common.is_some_and(|other| !same_inspector_contract(&other, &effective)) {
            return None;
        }
        common = Some(effective);
        let value = node.params.get(key).copied().unwrap_or(default);
        if !value.is_finite() {
            return None;
        }
        if let Some(reference) = first {
            mixed |= reference.to_bits() != value.to_bits();
        } else {
            first = Some(value);
        }
        count += 1;
    }
    if count != selected.len() {
        return None;
    }
    Some((common?, first?, mixed))
}

/// Validate the entire selection before mutating anything, and retain existing
/// explicit/default parameter representations on no-op edits.
fn apply_batch_parameter(
    graph: &mut Graph,
    selected: &BTreeSet<NodeId>,
    kind: NodeKind,
    key: &str,
    value: f64,
) -> bool {
    let Some((spec, _, _)) = batch_parameter_state(graph, selected, kind, key) else {
        return false;
    };
    if !inspector_number_valid(value, &spec) {
        return false;
    }
    let Some(default) = spec.default else {
        return false;
    };
    let mut changed = false;
    for node in graph.nodes.iter_mut().filter(|n| selected.contains(&n.id)) {
        let previous = node.params.get(key).copied().unwrap_or(default);
        if previous.to_bits() != value.to_bits() {
            node.params.insert(key.into(), value);
            changed = true;
        }
    }
    changed
}

/// Only a deliberate choice changes the saved transform; rendering does not repair invalid codes.
fn inspector_input_transform(ui: &mut egui::Ui, node: &mut Node, input: &str) {
    use crate::canvas::{INPUT_TRANSFORM_OPTIONS, input_transform_label};
    use nodes::data_tree::PORT_PREFIX;

    let key = format!("{PORT_PREFIX}{input}");
    let current = node.params.get(&key).copied().unwrap_or(0.);
    let mut choice = None;
    egui::ComboBox::from_id_salt(("tree_port", node.id, input))
        .selected_text(input_transform_label(current))
        .show_ui(ui, |ui| {
            for (value, label) in INPUT_TRANSFORM_OPTIONS {
                if ui.selectable_label(value == current, label).clicked() {
                    choice = Some(value);
                }
            }
        });
    if let Some(value) = choice {
        if value == 0. {
            node.params.remove(&key);
        } else {
            node.params.insert(key, value);
        }
    }
}

/// A display name must fit the UTF-8 byte limit enforced by Graph::validate.
pub(crate) fn inspector_node_name(ui: &mut egui::Ui, id: NodeId, name: &mut String) {
    const MAX_NODE_NAME_BYTES: usize = 512;
    let (edit, committed) = ui
        .horizontal(|ui| {
            ui.label("名前");
            let field = ui.make_persistent_id(("inspector_node_name", id));
            ime_input::singleline(ui, field, name, |ui, text, id| {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        // Preserve the sentinel for an oversized ASCII paste.
                        .char_limit(MAX_NODE_NAME_BYTES + 1),
                )
            })
        })
        .inner;
    let rejected = edit.id.with("byte_limit");
    if let Some(draft) = committed {
        let too_long = draft.len() > MAX_NODE_NAME_BYTES;
        if !too_long {
            *name = draft;
        }
        ui.data_mut(|data| data.insert_temp(rejected, too_long));
    } else if !edit.has_focus() {
        ui.data_mut(|data| data.remove::<bool>(rejected));
    }
    if ui.data(|data| data.get_temp::<bool>(rejected).unwrap_or_default()) {
        ui.colored_label(
            theme::error(),
            "名前は512バイト以内です。変更前の名前を保持しました。",
        );
    }
}

fn parameter_binding<'a>(
    value: &'a mut f64,
    spec: InputSpec,
) -> impl FnMut(Option<f64>) -> f64 + 'a {
    let (min, max, integer) = (spec.min, spec.max, spec.integer);
    move |edited| {
        if let Some(edited) = edited.filter(|number| number.is_finite()) {
            let edited = if integer { edited.round() } else { edited };
            *value = edited.clamp(min, max);
        }
        *value
    }
}

fn parse_parameter_number(text: &str) -> Option<f64> {
    nodes::parameters::parse_numeric_input(text, nodes::parameters::Unit::Scalar).ok()
}

// The track has its own interaction grid, not a constraint on stored values.
// Anchor the interior ticks at zero, independent of the convenience range.
// Preserve both exact endpoints (even when an endpoint is off the grid).
fn track_pointer_value(edited: f64, spec: &InputSpec, (low, high): (f64, f64)) -> f64 {
    if !edited.is_finite() {
        return edited;
    }
    if edited <= low || edited >= high || !spec.step.is_finite() || spec.step <= 0. {
        return edited.clamp(low, high);
    }
    let ticks = (edited / spec.step).round();
    // Common decimal steps (0.1, 0.01, 0.5, ...) are reciprocals of
    // integers. Division avoids exposing multiplication noise in the
    // adjacent full-precision number field, e.g. 3 * 0.1.
    let reciprocal = spec.step.recip();
    let snapped = if reciprocal.is_finite() && reciprocal.fract() == 0. {
        ticks / reciprocal
    } else {
        ticks * spec.step
    };
    if snapped.is_finite() {
        snapped.clamp(low, high)
    } else {
        edited
    }
}

fn parameter_slider<'a>(
    value: &'a mut f64,
    spec: &InputSpec,
    (low, high): (f64, f64),
    pointer_edit: bool,
) -> egui::Slider<'a> {
    let spec = *spec;
    let mut binding = parameter_binding(value, spec);
    let get_set = move |edited: Option<f64>| {
        binding(if pointer_edit {
            edited.map(|number| track_pointer_value(number, &spec, (low, high)))
        } else {
            edited
        })
    };
    egui::Slider::from_get_set(low..=high, get_set)
        // Pointer movement maps linearly to the track, rather than egui's
        // heuristic choice of a nearby "nice" number. Keep keyboard behavior.
        .smart_aim(!pointer_edit)
        // The track uses a convenient range. Text entry uses the full metadata
        // range enforced by the setter, including values beyond the track ends.
        .clamping(egui::SliderClamping::Never)
        .drag_value_speed(spec.step)
        .max_decimals_opt(spec.integer.then_some(0))
        // DragValue parses its displayed text on focus loss; a shortened decimal
        // display would silently round a precise value even without an edit.
        .custom_formatter(|number, _| number.to_string())
        .custom_parser(parse_parameter_number)
}

/// The convenience range follows values between gestures, but changing it
/// while held would remap a stationary pointer on every repaint.
pub(crate) fn parameter_track<'a>(
    value: &'a mut f64,
    spec: &InputSpec,
    trailing_fill: bool,
) -> impl egui::Widget + 'a {
    let spec = *spec;
    move |ui: &mut egui::Ui| {
        let id = ui.next_auto_id().with("parameter_track_range");
        let (pressed, down, released) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.pointer.primary_released(),
            )
        });
        let previous = (!pressed && (down || released))
            .then(|| ui.data(|data| data.get_temp::<(f64, f64)>(id)))
            .flatten();
        let range =
            previous.unwrap_or_else(|| friendly_range(spec.key, spec.min, spec.max, *value));
        let before = value.to_bits();
        let mut response = ui.add(
            parameter_slider(value, &spec, range, pressed || down || released)
                .show_value(false)
                .trailing_fill(trailing_fill),
        );
        if value.to_bits() != before {
            response.mark_changed();
        }
        ui.data_mut(|data| {
            if down && response.is_pointer_button_down_on() {
                data.insert_temp(id, range);
            } else {
                data.remove::<(f64, f64)>(id);
            }
        });
        response.on_hover_ui(|ui| {
            ui.label(format!("スライダー範囲: {} ～ {}", range.0, range.1));
            ui.label(format!("刻み: {}", spec.step));
            ui.label(if spec.integer {
                "整数モード"
            } else {
                "小数モード"
            });
            ui.label(format!("入力の上下限: {} ～ {}", spec.min, spec.max));
            ui.label("表示範囲外の値は数値欄から直接入力できます。");
        })
    }
}

#[cfg(test)]
#[path = "slider_track_tests.rs"]
mod slider_track_tests;

pub(crate) fn parameter_drag_value<'a>(
    value: &'a mut f64,
    spec: &InputSpec,
) -> impl egui::Widget + 'a {
    let spec = *spec;
    move |ui: &mut egui::Ui| {
        let before = *value;
        let mut response = ui.add(
            parameter_drag_builder(value, &spec)
                .custom_parser(move |text| {
                    // egui also parses untouched text on focus loss. Do not
                    // clamp a loaded out-of-range value just by inspecting it.
                    if text == before.to_string() {
                        None
                    } else {
                        parse_parameter_number(text)
                    }
                })
                // Keep the draft (including incomplete signs/exponents) in
                // egui until Enter or focus loss. Escape discards the draft.
                .update_while_editing(false),
        );
        // egui 0.33.3 also reports TextEdit keystrokes as changed. Expose
        // committed value changes only, including a change of zero's sign.
        response.flags.set(
            egui::response::Flags::CHANGED,
            value.to_bits() != before.to_bits(),
        );
        response
    }
}

/// The shared numeric DragValue configuration, before commit policy is applied.
fn parameter_drag_builder<'a>(value: &'a mut f64, spec: &InputSpec) -> egui::DragValue<'a> {
    egui::DragValue::from_get_set(parameter_binding(value, *spec))
        .speed(spec.step)
        .range(spec.min..=spec.max)
        .clamp_existing_to_range(false)
        .max_decimals_opt(spec.integer.then_some(0))
        .custom_formatter(|number, _| number.to_string())
        .custom_parser(parse_parameter_number)
}

/// Inspector text commits on focus loss or Enter, not on every partial digit.
fn inspector_drag_value(ui: &mut egui::Ui, value: &mut f64, spec: &InputSpec) -> egui::Response {
    let invalid = std::cell::Cell::new(None);
    let original_text = value.to_string();
    let before = value.to_bits();
    let mut response = ui.add(
        parameter_drag_builder(value, spec)
            .update_while_editing(false)
            .custom_parser(|text| {
                // DragValue also parses on an unchanged focus loss. Do not
                // clamp loaded out-of-range values or stamp omitted defaults.
                if text == original_text {
                    invalid.set(Some(false));
                    return None;
                }
                let parsed = parse_parameter_number(text);
                invalid.set(Some(parsed.is_none()));
                parsed
            }),
    );
    // egui 0.33.3 also reports draft keystrokes as changed; expose commits only.
    response
        .flags
        .set(egui::response::Flags::CHANGED, value.to_bits() != before);
    let key = response.id.with("invalid_inspector_number");
    if let Some(invalid) = invalid.get() {
        ui.data_mut(|data| data.insert_temp(key, invalid));
    } else if response.changed() || response.gained_focus() {
        ui.data_mut(|data| data.remove::<bool>(key));
    }
    if ui.data(|data| data.get_temp::<bool>(key).unwrap_or_default()) {
        ui.colored_label(theme::error(), "入力エラー")
            .on_hover_text("有効な有限数または数式を入力してください。変更前の値を保持しました。");
    }
    response
}

fn inspector_parameter_editor(
    ui: &mut egui::Ui,
    value: &mut f64,
    spec: &InputSpec,
) -> egui::Response {
    let before = value.to_bits();
    let mut response = ui
        .horizontal(|ui| {
            let track = ui.add(parameter_track(value, spec, false));
            let number = inspector_drag_value(ui, value, spec);
            track.union(number)
        })
        .inner;
    if value.to_bits() != before {
        response.mark_changed();
    }
    response
}

/// Keep the text field bound directly to the parameter. Slider's built-in value
/// editor copies through ordinary f64 equality, which discards a +0 -> -0 edit.
pub(crate) fn parameter_editor(
    ui: &mut egui::Ui,
    value: &mut f64,
    spec: &InputSpec,
) -> egui::Response {
    let before = value.to_bits();
    let mut response = ui
        .horizontal(|ui| {
            let track = ui.add(parameter_track(value, spec, false));
            let number = ui.add(parameter_drag_value(value, spec));
            track.union(number)
        })
        .inner;
    if value.to_bits() != before {
        response.mark_changed();
    }
    response
}

pub(crate) fn friendly_range(key: &str, min: f64, max: f64, value: f64) -> (f64, f64) {
    let (lo, hi) = match key {
        "radius" | "inner_radius" | "major" | "minor" => (min, 120.),
        "height" => (min, 240.),
        "width" | "depth" => (min, 180.),
        "thickness" => (min, 12.),
        "angle" => (min.max(-360.), 360.),
        "value" | "a" | "b" | "base" | "amp" | "start" | "end" => (min.max(-100.), 100.),
        "exponent" | "frequency" => (min.max(-10.), 10.),
        "sx" | "sy" | "sz" => (min, 5.),
        "divisions" => (min, 32.),
        "x" | "y" | "z" => (min.max(-200.), 200.),
        "count" => (min, 32.),
        "segments" => (min, 128.),
        _ => (min, max),
    };
    let low = lo.min(value).clamp(min, max);
    let high = hi.max(value).clamp(min, max);
    // A Number may inherit a narrow downstream contract while retaining a
    // previously loaded out-of-range value. Its track must remain usable.
    if low < high { (low, high) } else { (min, max) }
}

#[cfg(test)]
mod inspector_name_tests {
    use super::*;

    struct NameEditor {
        ctx: egui::Context,
        project: Project,
        id: NodeId,
    }

    impl NameEditor {
        fn new() -> Self {
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().name = "元の名前".into();
            Self {
                ctx: egui::Context::default(),
                project: Project::new("入力確認", graph),
                id,
            }
        }

        fn name(&self) -> &str {
            &self.project.graph.node(self.id).unwrap().name
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let node = self.project.graph.node_mut(self.id).unwrap();
                        inspector_node_name(ui, self.id, &mut node.name);
                    });
                },
            )
        }

        fn focus(&mut self) {
            let output = self.frame(vec![]);
            let point = find_text(&output, "元の名前").expect("name editor must be drawn");
            self.frame(vec![egui::Event::PointerMoved(point)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            assert!(self.ctx.wants_keyboard_input());
        }

        fn replace_with(&mut self, text: String) {
            self.frame(vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Paste(text),
            ]);
        }
    }

    fn find_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    #[test]
    fn inspector_selects_and_reopens_reparameterize_without_relabeling_reverse() {
        use crate::canvas::input_transform_label;
        use nodes::data_tree::{PORT_PREFIX, PortTransform};

        let mut graph = Graph::default();
        let curve = graph.add(NodeKind::Circle, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::CurveLength, [300., 0.]).unwrap();
        let input = NodeKind::CurveLength.spec().inputs[0].key;
        graph.connect(curve, target, input).unwrap();
        let key = format!("{PORT_PREFIX}{input}");
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert(key.clone(), 4.);
        let mut project = Project::new("曲線のパラメータ", graph);
        let ctx = egui::Context::default();
        let frame = |project: &mut Project, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        inspector_input_transform(
                            ui,
                            project.graph.node_mut(target).unwrap(),
                            input,
                        );
                    });
                },
            )
        };
        let click = |project: &mut Project, pos| {
            frame(project, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    project,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let reverse = input_transform_label(4.);
        let reparameterize = input_transform_label(5.);
        let reversed = frame(&mut project, vec![]);
        assert!(find_text(&reversed, reparameterize).is_none());
        click(&mut project, find_text(&reversed, reverse).unwrap());
        let opened = frame(&mut project, vec![]);
        click(&mut project, find_text(&opened, reparameterize).unwrap());
        let selected = project.graph.node(target).unwrap().params[&key];
        assert_eq!(
            PortTransform::from_number(selected),
            Ok(PortTransform::Reparameterize)
        );

        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let mut reopened = persistence::decode_project(&bytes).unwrap();
        let visible = frame(&mut reopened, vec![]);
        assert!(find_text(&visible, reparameterize).is_some());
        assert!(find_text(&visible, reverse).is_none());
        assert_eq!(reopened.graph.node(target).unwrap().params[&key], 5.);

        let invalid = f64::NAN;
        reopened
            .graph
            .node_mut(target)
            .unwrap()
            .params
            .insert(key.clone(), invalid);
        let visible = frame(&mut reopened, vec![]);
        assert!(find_text(&visible, input_transform_label(invalid)).is_some());
        assert_eq!(
            reopened.graph.node(target).unwrap().params[&key].to_bits(),
            invalid.to_bits()
        );
    }

    #[test]
    fn inspector_oversized_japanese_name_keeps_project_saveable() {
        let mut editor = NameEditor::new();
        editor.focus();
        editor.replace_with("形".repeat(171)); // 513 UTF-8 bytes.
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
        let dir = std::env::temp_dir().join(format!(
            "nodes-inspector-name-{}-{nonce}",
            std::process::id(),
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("name.morph");
        let saved = persistence::save(&path, &editor.project);
        let loaded = saved.is_ok().then(|| persistence::load(&path));
        std::fs::remove_dir_all(dir).unwrap();
        saved.expect("a rejected rename must not block Save");
        assert_eq!(loaded.unwrap().unwrap(), editor.project);
        assert_eq!(editor.name(), "元の名前");
        assert!(
            find_text(
                &editor.frame(vec![]),
                "名前は512バイト以内です。変更前の名前を保持しました。",
            )
            .is_some()
        );
    }

    #[test]
    fn inspector_ascii_overflow_is_not_a_truncated_rename_and_boundary_still_saves() {
        let mut editor = NameEditor::new();
        editor.focus();
        let boundary = format!("{}ab", "形".repeat(170)); // Exactly 512 UTF-8 bytes.
        editor.replace_with(boundary.clone());
        assert_eq!(editor.name(), boundary);
        assert!(editor.project.validate().is_ok());
        editor.replace_with("x".repeat(4096));
        assert_eq!(
            editor.name(),
            boundary,
            "do not commit a truncated ASCII prefix"
        );
        assert!(editor.project.validate().is_ok());
        editor.replace_with("訂正後".into());
        assert_eq!(editor.name(), "訂正後");
        assert!(
            find_text(
                &editor.frame(vec![]),
                "名前は512バイト以内です。変更前の名前を保持しました。",
            )
            .is_none()
        );
    }
}

#[cfg(test)]
#[path = "document_lifecycle_tests.rs"]
mod document_lifecycle_tests;
#[cfg(test)]
#[path = "graph_find_tests.rs"]
mod graph_find_tests;
#[cfg(test)]
#[path = "template_gallery_ui_tests.rs"]
mod template_gallery_ui_tests;

#[cfg(test)]
#[path = "live_preview_tests.rs"]
mod live_preview_tests;

#[cfg(test)]
#[path = "numeric_editor_tests.rs"]
mod numeric_editor_tests;

#[cfg(test)]
#[path = "number_slider_contract_tests.rs"]
mod number_slider_contract_tests;

#[cfg(test)]
#[path = "recovery_lifecycle_tests.rs"]
mod recovery_lifecycle_tests;

#[cfg(test)]
#[path = "viewport_cache_tests.rs"]
mod viewport_cache_tests;

#[cfg(test)]
#[path = "app_first_launch_tests.rs"]
mod first_launch_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // The supervisor assigns this fresh test process to a Windows Job Object
    // before opening the gate. Never run this pressure probe in the normal suite.
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires scripts/windows_process_memory_fixture.py"]
    fn constrained_process_preserves_edited_project() {
        use std::fs;
        use std::time::{Duration, Instant};

        let gate = PathBuf::from(
            std::env::var_os("NODES_MEMORY_FIXTURE_GATE").expect("use the Job Object supervisor"),
        );
        let started = Instant::now();
        while !gate.is_file() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "no Job Object gate"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let root = gate.parent().unwrap();
        let mut reservation = Vec::<u8>::new();
        assert!(
            reservation.try_reserve_exact(768 * 1024 * 1024).is_err(),
            "allocation above the 512 MiB process commit limit unexpectedly succeeded"
        );
        println!("MEMORY_FIXTURE allocation_refused");
        // Hold a modest committed buffer for both real application boundary calls.
        let ballast = vec![0x5a_u8; 64 * 1024 * 1024];
        assert_eq!(std::hint::black_box(&ballast)[0], 0x5a);

        let current = root.join("current.morph");
        let oversized_project = root.join("oversized.morph");
        let oversized_mesh = root.join("oversized.obj");
        let small_mesh = root.join("small.obj");
        let edited = root.join("edited.morph");
        fs::File::create(&oversized_project)
            .unwrap()
            .set_len(persistence::MAX_PROJECT_BYTES as u64 + 1)
            .unwrap();
        fs::File::create(&oversized_mesh)
            .unwrap()
            .set_len(nodes::import::MAX_IMPORT_BYTES + 1)
            .unwrap();
        fs::write(&small_mesh, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();

        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let mesh = graph.add(NodeKind::ImportMesh, [200., 0.]).unwrap();
        persistence::save(&current, &Project::new("Memory fixture", graph)).unwrap();
        let saved_bytes = fs::read(&current).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(current.clone()), Some(root.join("unused.png")));
        app.project
            .graph
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        app.project.graph.node_mut(mesh).unwrap().script =
            oversized_mesh.to_str().unwrap().to_owned();
        app.dirty = true;
        app.canvas.select_only(mesh);
        app.queue_compute();
        let before = app.project.clone();
        let revision = app.revision;
        let selected = app.canvas.selected.clone();

        // Call the existing post-confirmation open boundary directly: the new
        // document must not replace the edited one unless loading succeeded.
        app.perform(PendingAction::Open(oversized_project), &ctx);
        assert_eq!(app.project, before);
        assert_eq!(app.revision, revision);
        assert_eq!(app.canvas.selected, selected);
        assert_eq!(app.file_path.as_ref(), Some(&current));
        assert!(app.dirty);
        let (message, is_error) = app.toast.active().map(|t| (&t.message, &t.error)).unwrap();
        assert!(*is_error);
        assert!(message.contains("上限は 8 MB"), "{message}");
        assert_eq!(fs::read(&current).unwrap(), saved_bytes);
        println!("MEMORY_FIXTURE oversized_project_rejected");

        let mut evaluator = nodes::engine::Evaluator::default();
        let result = evaluator.evaluate(&app.project.graph, &|| false);
        let error = result.outputs[&mesh].as_ref().unwrap_err();
        assert!(error.contains("上限 64 MiB"), "{error}");
        assert!(app.error_line(&result).unwrap().contains("上限 64 MiB"));
        let number_before = result.outputs[&number].as_ref().unwrap().clone();
        assert_eq!(app.project, before);
        assert!(app.dirty);
        println!("MEMORY_FIXTURE oversized_mesh_rejected");

        app.project.graph.node_mut(mesh).unwrap().script = small_mesh.to_str().unwrap().to_owned();
        let result = evaluator.evaluate(&app.project.graph, &|| false);
        assert!(result.outputs[&mesh].is_ok(), "{:?}", result.outputs[&mesh]);
        assert_eq!(result.outputs[&number].as_ref().unwrap(), &number_before);
        assert_eq!(app.project.graph.node(number).unwrap().params["value"], 42.);
        assert!(app.dirty);
        assert_eq!(fs::read(&current).unwrap(), saved_bytes);
        assert!(app.save_to(edited.clone()));
        assert_eq!(persistence::load(&edited).unwrap(), app.project);
        assert_eq!(fs::read(&current).unwrap(), saved_bytes);
        assert_eq!(std::hint::black_box(&ballast)[0], 0x5a);
        println!("MEMORY_FIXTURE retry_and_save_preserved");
    }

    #[test]
    fn viewport_display_controls_preserve_canvas_snap_and_project() {
        fn find_label(shape: &egui::Shape, caption: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == caption => {
                    Some(t.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find_label(s, caption)),
                _ => None,
            }
        }

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-grid-fixture.png")));
        let project = serde_json::to_vec(&app.project).unwrap();
        let selection = app.canvas.selected.clone();
        let revision = app.revision;
        let dirty = app.dirty;
        let undo = app.history.can_undo();
        let frame = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.viewport.controls(ui));
                },
            )
        };
        let click = |app: &mut NodesApp, caption| {
            let _ = frame(app, vec![]);
            let output = frame(app, vec![]);
            let point = output
                .shapes
                .iter()
                .find_map(|s| find_label(&s.shape, caption))
                .expect("viewport control must be visible");
            let _ = frame(app, vec![egui::Event::PointerMoved(point)]);
            for pressed in [true, false] {
                let _ = frame(
                    app,
                    vec![egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };

        for snap in [false, true] {
            app.canvas.snap = snap;
            app.canvas.hide_grid = !snap;
            assert!(app.viewport.show_grid);
            app.execute_command(CommandAction::ToggleViewportGrid, &ctx);
            assert!(!app.viewport.show_grid);
            assert_eq!(app.canvas.snap, snap);
            click(&mut app, "グリッド");
            assert!(app.viewport.show_grid);
            assert_eq!(app.canvas.snap, snap);
            click(&mut app, "床XY軸");
            assert_eq!(app.canvas.snap, snap);
            click(&mut app, "床XY軸");
            click(&mut app, "XYZ方向軸");
            click(&mut app, "XYZ方向軸");
            assert_eq!(app.canvas.snap, snap);
            assert_eq!(app.canvas.hide_grid, !snap);
            assert_eq!(app.canvas.selected, selection);
            assert_eq!(app.revision, revision);
            assert_eq!(app.dirty, dirty);
            assert_eq!(app.history.can_undo(), undo);
            assert_eq!(serde_json::to_vec(&app.project).unwrap(), project);
        }
    }

    #[test]
    fn graph_evaluation_statusbar_displays_only_current_state() {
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

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("status-fixture.png")));
        let mut report = Evaluation {
            elapsed_ms: 123.4,
            computed: 5,
            cached: 2,
            ..Default::default()
        };
        app.revision = 2;
        // No compute_tick: deliver deterministic UI snapshots without starting
        // a real evaluation or altering scheduler/cancellation behavior.
        let cases = [
            (false, false, false, 2, None, 0, "未評価"),
            (false, true, false, 1, None, 0, "評価待ち"),
            (false, false, true, 1, None, 0, "評価中…"),
            (false, false, false, 2, Some(false), 0, "評価完了"),
            (
                false,
                true,
                true,
                1,
                Some(false),
                0,
                "評価中…（再評価待ち）",
            ),
            (false, false, false, 1, Some(false), 0, "最新の評価結果待ち"),
            (false, false, false, 2, Some(false), 1, "評価エラーあり"),
            (false, false, false, 2, Some(true), 1, "評価取消"),
            (false, true, false, 1, Some(true), 1, "評価待ち"),
            (
                true,
                false,
                false,
                1,
                Some(false),
                1,
                "計算停止 · 保存して再起動してください",
            ),
        ];
        for (stopped, pending, running, result_revision, cancelled, errors, expected) in cases {
            app.worker_failed = stopped;
            app.pending_compute = pending;
            app.in_flight = running.then_some(2);
            app.result_revision = result_revision;
            report.outputs.clear();
            if errors != 0 {
                report.outputs.insert(1, Err("fixture".into()));
            }
            app.evaluation = cancelled.map(|cancelled| {
                report.cancelled = cancelled;
                report.clone()
            });
            app.status_errors = errors;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1600., 600.),
                    )),
                    ..Default::default()
                },
                |ctx| app.statusbar(ctx),
            );
            let mut labels = Vec::new();
            for shape in &output.shapes {
                collect(&shape.shape, &mut labels);
            }
            assert!(labels.iter().any(|label| label == expected), "{labels:?}");
            let final_report = matches!(expected, "評価完了" | "評価エラーあり");
            assert_eq!(
                labels.iter().any(|label| label.contains("123.4 ms")),
                final_report,
                "{labels:?}"
            );
            assert!(!labels.iter().any(|label| label.contains('%')));
            assert!(!labels.iter().any(|label| label.contains('％')));
            assert_eq!(
                labels.iter().any(|label| label.contains("個の入力を確認")),
                expected == "評価エラーあり"
            );
        }
    }

    #[test]
    fn panel_reset_restores_mode_visibility_without_editing_project_or_preferences() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-layout-reset-unused.png")),
        );
        app.file_path = Some(std::env::temp_dir().join("編集中.morph"));
        app.dirty = true;
        app.canvas.hide_grid = true;
        app.preview_mode = 2;
        app.search = "保持する検索".into();
        app.values_open = true;
        app.help_window.open = true;
        let project = app.project.clone();
        let path = app.file_path.clone();
        let theme = app.theme_mode;
        let scale = app.ui_scale;
        let selected = app.canvas.selected.clone();
        let favorites = app.shelf.favorites().to_vec();
        let revision = app.revision;
        let undo = app.history.can_undo();
        let redo = app.history.can_redo();

        for mode in WorkspaceMode::ALL {
            app.workspace_mode = mode;
            app.show_library = false;
            app.show_workspace = false;
            app.show_inspector = false;
            app.focus_mode = true;
            app.execute_command(CommandAction::ResetPanelLayout, &ctx);
            let (library, workspace) = mode.panels();
            assert_eq!(app.workspace_mode, mode);
            assert!(!app.focus_mode);
            assert_eq!(app.show_library, library);
            assert_eq!(app.show_workspace, workspace);
            assert_eq!(app.show_inspector, mode != WorkspaceMode::Presentation);
            // A small screen may temporarily hide the library, not change its choice.
            // (Modes without the 3D panel, such as CAD, keep the library.)
            assert_eq!(
                visible_panels(false, library, workspace, 640.),
                (library && !workspace, workspace)
            );
            assert_eq!(
                visible_panels(false, library, workspace, 1600.),
                (library, workspace)
            );
        }
        assert_eq!(app.project, project);
        assert_eq!(app.file_path, path);
        assert!(app.dirty && app.canvas.hide_grid);
        assert_eq!(app.theme_mode, theme);
        assert_eq!(app.ui_scale, scale);
        assert_eq!(app.preview_mode, 2);
        assert_eq!(app.search, "保持する検索");
        assert_eq!(app.canvas.selected, selected);
        assert_eq!(app.shelf.favorites(), favorites.as_slice());
        assert_eq!(app.revision, revision);
        assert_eq!(app.history.can_undo(), undo);
        assert_eq!(app.history.can_redo(), redo);
        assert!(app.values_open && app.help_window.open);
        assert!(!app.diagnostics_window.open && !app.control_panel.open);
    }

    #[test]
    fn focus_and_small_displays_do_not_overwrite_workspace_choices() {
        let saved = (true, true);
        assert_eq!(visible_panels(false, saved.0, saved.1, 1100.), saved);
        assert_eq!(
            visible_panels(true, saved.0, saved.1, 1100.),
            (false, false)
        );
        assert_eq!(visible_panels(false, saved.0, saved.1, 849.), (false, true));
        assert_eq!(visible_panels(false, saved.0, saved.1, 850.), saved);
        assert_eq!(visible_panels(false, saved.0, saved.1, 1100.), saved);
    }

    #[test]
    fn batch_parameters_only_edit_the_selection_and_preserve_signed_zero() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let c = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.node_mut(a).unwrap().params.insert("value".into(), 0.);
        graph
            .node_mut(b)
            .unwrap()
            .params
            .insert("value".into(), -0.);
        let selected = BTreeSet::from([a, b]);
        let state = batch_parameter_state(&graph, &selected, NodeKind::Number, "value");
        assert!(state.is_some_and(|(_, _, mixed)| mixed));
        assert!(apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Number,
            "value",
            -0.,
        ));
        for id in [a, b] {
            assert_eq!(
                graph.node(id).unwrap().params["value"].to_bits(),
                (-0.0_f64).to_bits(),
            );
        }
        assert_eq!(graph.node(c).unwrap().params["value"], 1.);
        assert!(!apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Number,
            "value",
            -0.,
        ));
    }

    #[test]
    fn batch_parameters_reject_links_invalid_values_and_mixed_kinds_atomically() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let a = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        graph.connect(source, b, "a").unwrap();
        let selected = BTreeSet::from([a, b]);
        let before = graph.clone();
        assert!(!apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Add,
            "a",
            10.,
        ));
        assert!(!apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Add,
            "b",
            f64::NAN,
        ));
        assert!(!apply_batch_parameter(
            &mut graph,
            &BTreeSet::from([a, source]),
            NodeKind::Add,
            "b",
            10.,
        ));
        assert_eq!(graph, before);
        assert!(apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Add,
            "b",
            42.,
        ));
        assert_eq!(graph.node(a).unwrap().params["b"], 42.);
        assert_eq!(graph.node(b).unwrap().params["b"], 42.);
        assert_eq!(graph.node(b).unwrap().inputs["a"], source);
    }

    #[test]
    fn inspector_bulk_number_contracts_are_applied_atomically() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let rotate_a = graph.add(NodeKind::Rotate, [0., 0.]).unwrap();
        let rotate_b = graph.add(NodeKind::Rotate, [0., 0.]).unwrap();
        graph.connect(a, rotate_a, "angle").unwrap();
        graph.connect(b, rotate_b, "angle").unwrap();
        let selected = BTreeSet::from([a, b]);
        let (spec, _, _) =
            batch_parameter_state(&graph, &selected, NodeKind::Number, "value").unwrap();
        assert_eq!((spec.min, spec.max), (-3600., 3600.));
        assert!(!apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Number,
            "value",
            3601.,
        ));
        assert!(apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Number,
            "value",
            45.,
        ));
        let scale = graph.add(NodeKind::Scale, [0., 0.]).unwrap();
        graph.connect(a, scale, "factor").unwrap();
        let before = graph.clone();
        assert!(batch_parameter_state(&graph, &selected, NodeKind::Number, "value").is_none());
        assert!(!apply_batch_parameter(
            &mut graph,
            &selected,
            NodeKind::Number,
            "value",
            2.,
        ));
        assert_eq!(graph, before);
    }

    #[test]
    fn inspector_source_summary_distinguishes_scalar_and_empty_tree() {
        use nodes::model::Value;
        assert_eq!(
            inspector_source_summary(&Tree::single(Value::Number(2.5))),
            "接続元: 2.5000"
        );
        assert!(inspector_source_summary(&Tree::default()).contains("空"));
        let mut tree = Tree::single(Value::Number(2.5));
        tree.branches.insert(vec![1], vec![]);
        assert!(inspector_source_summary(&tree).contains("2 本の枝"));
    }

    #[test]
    fn inspector_units_and_numeric_validity_are_conservative() {
        let angle = NodeKind::Rotate
            .spec()
            .inputs
            .iter()
            .find(|input| input.key == "angle")
            .unwrap();
        let axis = NodeKind::Rotate
            .spec()
            .inputs
            .iter()
            .find(|input| input.key == "axis")
            .unwrap();
        assert_eq!(inspector_unit(NodeKind::Rotate, angle), "°");
        assert_eq!(inspector_unit(NodeKind::Number, angle), "未定義");
        assert!(inspector_number_valid(45., angle));
        assert!(!inspector_number_valid(f64::NAN, angle));
        assert!(!inspector_number_valid(3601., angle));
        assert!(inspector_number_valid(1., axis));
        assert!(!inspector_number_valid(1.5, axis));
    }

    #[test]
    fn batch_parameter_drag_is_one_undo_entry_and_one_recalc_per_changed_frame() {
        let mut graph = Graph::default();
        let mut selected = BTreeSet::new();
        for i in 0..50 {
            let id = graph.add(NodeKind::Number, [i as f32 * 10.0, 0.]).unwrap();
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("value".into(), i as f64);
            selected.insert(id);
        }
        let mut project = Project::new("batch", graph.clone());
        let mut edits = EditTracker::new(&project);
        let mut history = History::default();
        let mut recalc_count = 0usize;

        // Press: begin gesture.
        edits.begin(&project, true);
        // First changed frame: apply batch edit to all 50 nodes at once.
        assert!(apply_batch_parameter(
            &mut project.graph,
            &selected,
            NodeKind::Number,
            "value",
            -0.0,
        ));
        let (edited, recalculate) = edits.finish(&project, true, false, &mut history);
        assert!(edited);
        assert!(recalculate, "batch param change must trigger recalculation");
        recalc_count += usize::from(recalculate);
        assert!(
            !history.can_undo(),
            "drag in progress must not commit undo yet"
        );

        // Second changed frame: drag moves to a different value.
        assert!(apply_batch_parameter(
            &mut project.graph,
            &selected,
            NodeKind::Number,
            "value",
            12.5,
        ));
        let (edited, recalculate) = edits.finish(&project, true, false, &mut history);
        assert!(edited);
        assert!(recalculate);
        recalc_count += usize::from(recalculate);
        assert!(!history.can_undo(), "still dragging: no undo commit yet");

        // Release frame: no value change, pointer up.
        let (edited, recalculate) = edits.finish(&project, false, false, &mut history);
        assert!(!edited);
        assert!(!recalculate);
        assert_eq!(
            recalc_count, 2,
            "one recalc per changed frame, not per node"
        );
        assert!(history.can_undo());
        assert!(!history.can_redo());

        // All 50 nodes got the final value.
        for id in &selected {
            assert_eq!(project.graph.node(*id).unwrap().params["value"], 12.5);
        }

        // Single undo restores the whole selection to original values.
        assert!(history.undo(&mut project));
        for (i, id) in selected.iter().enumerate() {
            assert_eq!(project.graph.node(*id).unwrap().params["value"], i as f64);
        }
        assert!(
            !history.can_undo(),
            "only one undo entry for the whole batch drag"
        );
    }

    #[test]
    fn workspace_modes_keep_the_preview_accessible() {
        assert_eq!(WorkspaceMode::Easy.panels(), (false, true));
        assert_eq!(WorkspaceMode::Advanced.panels(), (true, true));
        assert_eq!(WorkspaceMode::Expert.panels(), (true, true));
    }

    #[test]
    fn first_workspace_respects_preferences_and_launch_context() {
        assert_eq!(
            WorkspaceMode::initial(None, true, false),
            WorkspaceMode::Easy
        );
        assert_eq!(
            WorkspaceMode::initial(Some("cad"), true, false),
            WorkspaceMode::Cad
        );
        assert_eq!(
            WorkspaceMode::initial(Some("professional"), true, false),
            WorkspaceMode::Expert
        );
        assert_eq!(
            WorkspaceMode::initial(None, false, false),
            WorkspaceMode::Advanced
        );
        assert_eq!(
            WorkspaceMode::initial(Some("beginner"), false, true),
            WorkspaceMode::Advanced
        );
    }

    #[test]
    fn adjacent_node_handles_empty_deleted_and_wrapping_selection() {
        let mut graph = Graph::default();
        assert_eq!(adjacent_node(&graph, None, true), None);
        let a = graph.add(NodeKind::Box, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Move, [300., 0.]).unwrap();
        assert_eq!(adjacent_node(&graph, None, true), Some(a));
        assert_eq!(adjacent_node(&graph, Some(a), true), Some(b));
        assert_eq!(adjacent_node(&graph, Some(b), true), Some(a));
        assert_eq!(adjacent_node(&graph, Some(a), false), Some(b));
        graph.remove(a);
        assert_eq!(adjacent_node(&graph, Some(a), false), Some(b));
    }

    #[test]
    fn explicit_connection_needs_one_existing_enabled_node() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Box, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Move, [300., 0.]).unwrap();
        assert!(single_connection_source(&graph, &BTreeSet::new()).is_none());
        assert!(single_connection_source(&graph, &BTreeSet::from([a, b])).is_none());
        assert_eq!(
            single_connection_source(&graph, &BTreeSet::from([a])).map(|node| node.id),
            Some(a)
        );
        graph.node_mut(a).unwrap().off = true;
        assert!(single_connection_source(&graph, &BTreeSet::from([a])).is_none());
        graph.remove(b);
        assert!(single_connection_source(&graph, &BTreeSet::from([b])).is_none());
    }

    #[test]
    fn workspace_keys_roundtrip_and_are_unique() {
        let mut keys = BTreeSet::new();
        for mode in WorkspaceMode::ALL {
            assert!(keys.insert(mode.key()));
            assert_eq!(WorkspaceMode::from_key(mode.key()), Some(mode));
            assert_eq!(mode.panels().1, mode != WorkspaceMode::Nodes);
        }
        assert_eq!(WorkspaceMode::from_key("unknown"), None);
    }

    #[test]
    fn workspace_layout_rejects_corrupt_settings() {
        assert_eq!(parse_workspace_layout("0,1,0"), Some((false, true, false)));
        for invalid in ["", "1,1", "1,2,0", "1,0,1,0", "true,1,0"] {
            assert_eq!(parse_workspace_layout(invalid), None);
        }
    }

    #[test]
    fn japanese_and_english_search_find_real_nodes() {
        assert!(matches_search(NodeKind::Circle, "円"));
        assert!(matches_search(NodeKind::Twist, "twist"));
        assert!(matches_search(NodeKind::LinearArray, "並べる"));
        assert!(!matches_search(NodeKind::Circle, "box"));
    }
    #[test]
    fn materialized_xyz_paste_save_and_unbake_keep_axis_and_new_source_ids() {
        use nodes::multi_port::{PortProject, PortRef, X_PORT, Z_PORT};

        let mut graph = Graph::default();
        let vector = graph.add(NodeKind::ConstructVector, [0., 0.]).unwrap();
        let [x_receiver, z_receiver, frozen] = [0., 200., 400.].map(|y| {
            let node = graph.add(NodeKind::Add, [820., y]).unwrap();
            graph
                .node_mut(node)
                .unwrap()
                .params
                .insert("b".into(), 100.);
            node
        });
        for (key, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            graph
                .node_mut(vector)
                .unwrap()
                .params
                .insert(key.into(), value);
        }
        let mut tagged = PortProject::from_legacy(Project::new("XYZ コピー", graph)).unwrap();
        for (id, port) in [(x_receiver, X_PORT), (z_receiver, Z_PORT), (frozen, Z_PORT)] {
            tagged
                .connect(PortRef { node: vector, port }, id, "a")
                .unwrap();
        }
        let tagged_bytes = tagged.encode().unwrap();
        let reopened = PortProject::decode(&tagged_bytes).unwrap();
        let mut ordinary = reopened.materialize_point_ports_for_legacy_copy().unwrap();
        let graph = &mut ordinary.graph;
        let x = graph.node(x_receiver).unwrap().inputs["a"];
        let z = graph.node(z_receiver).unwrap().inputs["a"];
        assert_ne!(x, z);
        assert_eq!(graph.node(frozen).unwrap().inputs["a"], z);
        let value = |out: &Evaluation, id| {
            out.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
                .number()
                .unwrap()
        };
        let before = Evaluator::default().evaluate(graph, &|| false);
        assert_eq!(
            [value(&before, x_receiver), value(&before, z_receiver)],
            [102., 119.]
        );
        graph
            .bake_node(frozen, before.outputs[&frozen].as_ref().unwrap())
            .unwrap();

        let selected = BTreeSet::from([vector, x_receiver, z_receiver, frozen, x, z]);
        let new: Vec<_> = GraphClipboard::capture(graph, &selected)
            .unwrap()
            .paste(graph, [20., 800.])
            .unwrap()
            .into_iter()
            .collect();
        let [vector2, x_receiver2, z_receiver2, frozen2, x2, z2] =
            <[NodeId; 6]>::try_from(new).unwrap();
        let copied = graph.node_mut(vector2).unwrap();
        copied.params.insert("x".into(), 5.);
        copied.params.insert("z".into(), 31.);
        assert_eq!(graph.node(x2).unwrap().params["axis"], 0.);
        assert_eq!(graph.node(z2).unwrap().params["axis"], 2.);
        assert_eq!(graph.node(x2).unwrap().inputs["point"], vector2);
        assert_eq!(graph.node(z2).unwrap().inputs["point"], vector2);
        assert_eq!(
            graph.node(frozen2).unwrap().baked.as_ref().unwrap().inputs["a"],
            z2
        );

        let dir = std::env::temp_dir().join(format!(
            "nodes-xyz-clipboard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Cleanup(dir);
        let target = dir.0.join("pasted.morph");
        persistence::save(&target, &ordinary).unwrap();
        let mut reopened = persistence::load(&target).unwrap();
        let graph = &mut reopened.graph;
        let mixed = Evaluator::default().evaluate(graph, &|| false);
        assert_eq!(
            [
                value(&mixed, x_receiver2),
                value(&mixed, z_receiver2),
                value(&mixed, frozen2)
            ],
            [105., 131., 119.]
        );
        graph.unbake_node(frozen2).unwrap();
        assert_eq!(graph.node(frozen2).unwrap().inputs["a"], z2);
        let after = Evaluator::default().evaluate(graph, &|| false);
        assert_eq!(
            [
                value(&after, x_receiver),
                value(&after, z_receiver),
                value(&after, frozen),
                value(&after, frozen2)
            ],
            [102., 119., 119., 131.]
        );

        // Normal Paste drops an external edge, even when held by a frozen
        // receiver; Duplicate keeps it. Neither may bind to a same-axis node
        // from a different vector by accident.
        let partial = BTreeSet::from([z_receiver, frozen]);
        let detached: Vec<_> = GraphClipboard::capture(graph, &partial)
            .unwrap()
            .paste(graph, [20., 1200.])
            .unwrap()
            .into_iter()
            .collect();
        assert!(!graph.node(detached[0]).unwrap().inputs.contains_key("a"));
        graph.unbake_node(detached[1]).unwrap();
        assert!(!graph.node(detached[1]).unwrap().inputs.contains_key("a"));
        let duplicate: Vec<_> = duplicate_selection(graph, &partial, [20., 1600.])
            .unwrap()
            .into_iter()
            .collect();
        graph.unbake_node(duplicate[1]).unwrap();
        assert_eq!(graph.node(duplicate[0]).unwrap().inputs["a"], z);
        assert_eq!(graph.node(duplicate[1]).unwrap().inputs["a"], z);
        let checked = Evaluator::default().evaluate(graph, &|| false);
        assert_eq!(
            [value(&checked, duplicate[0]), value(&checked, duplicate[1])],
            [119., 119.]
        );
        assert_eq!(tagged.encode().unwrap(), tagged_bytes);
    }

    #[test]
    fn copy_paste_remaps_internal_edges_and_drops_external_links() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        let c = graph.add(NodeKind::Multiply, [600., 0.]).unwrap();
        graph.connect(a, b, "a").unwrap();
        graph.connect(b, c, "a").unwrap();
        let selected = BTreeSet::from([b, c]);
        let fragment = GraphClipboard::capture(&graph, &selected).unwrap();
        let ids = fragment.paste(&mut graph, [0., 300.]).unwrap();
        let pasted: Vec<_> = ids.iter().copied().collect();
        assert!(graph.node(pasted[0]).unwrap().inputs.is_empty());
        assert_eq!(graph.node(pasted[1]).unwrap().inputs["a"], pasted[0]);
        let duplicates: Vec<_> = duplicate_selection(&mut graph, &selected, [0., 600.])
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(graph.node(duplicates[0]).unwrap().inputs["a"], a);
        assert_eq!(
            graph.node(duplicates[1]).unwrap().inputs["a"],
            duplicates[0]
        );
        graph.validate().unwrap();
    }

    #[test]
    fn clipboard_survives_new_document_and_native_paste_event() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")));
        let mut source = Graph::default();
        let a = source.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = source.add(NodeKind::Add, [300., 0.]).unwrap();
        source.connect(a, b, "a").unwrap();
        annotations::add_group(&mut source, &[a, b], "source").unwrap();
        app.project = Project::new("source", source);
        app.canvas.selected = BTreeSet::from([a, b]);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.copy_selected(ctx);
            app.perform(PendingAction::New, ctx);
        });
        let marker = app.clipboard_marker.clone().unwrap();
        let sentinel = app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        assert_eq!(sentinel, a);
        let original = app.project.graph.node(sentinel).unwrap().clone();
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Paste(marker)],
                ..Default::default()
            },
            |ctx| {
                let _ = app.keyboard(ctx);
            },
        );
        let pasted: Vec<_> = app.canvas.selected.iter().copied().collect();
        assert_eq!(pasted.len(), 2);
        assert_eq!(app.project.graph.node(sentinel).unwrap(), &original);
        assert_eq!(
            app.project.graph.node(pasted[1]).unwrap().inputs["a"],
            pasted[0]
        );
        assert_eq!(app.project.graph.groups[0].nodes, pasted);
        assert_eq!(app.project.graph.groups[0].name, "source");
        assert_eq!(app.project.graph.nodes.len(), 3);
        app.project.graph.validate().unwrap();
    }

    #[test]
    fn failed_paste_is_atomic() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let mut source = graph.clone();
        source
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), f64::NAN);
        let fragment = GraphClipboard::capture(&source, &BTreeSet::from([id])).unwrap();
        let before = graph.clone();
        assert!(fragment.paste(&mut graph, [0., 0.]).is_err());
        assert_eq!(graph, before);
    }

    #[test]
    fn card_wire_splice_and_drag_share_one_native_history_edit() {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let to = graph.add(NodeKind::Add, [560., 40.]).unwrap();
        let middle = graph.add(NodeKind::Reroute, [300., 250.]).unwrap();
        graph.connect(from, to, "a").unwrap();
        let mut p = Project::new("native splice history", graph);
        p.zoom = 1.;
        p.pan = [0., 0.];
        let original = p.clone();
        let mut history = History::default();
        let mut tracker = EditTracker::new(&p);
        let frame = |canvas: &mut GraphCanvas,
                     p: &mut Project,
                     tracker: &mut EditTracker,
                     history: &mut History,
                     events: Vec<egui::Event>,
                     press: bool,
                     down: bool| {
            tracker.begin(p, press);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 550.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        canvas.show(ui, p, None, false);
                    });
                },
            );
            tracker.finish(p, down, false, history);
        };
        frame(
            &mut canvas,
            &mut p,
            &mut tracker,
            &mut history,
            vec![],
            false,
            false,
        );
        let origin = canvas.last_rect.unwrap().min;
        let start = origin + egui::vec2(317., 263.);
        let end = origin + egui::vec2(404., 111.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (events, press, down) in [
            (vec![egui::Event::PointerMoved(start)], false, false),
            (vec![button(start, true)], true, true),
            (vec![egui::Event::PointerMoved(end)], false, true),
            (vec![button(end, false)], false, false),
        ] {
            frame(
                &mut canvas,
                &mut p,
                &mut tracker,
                &mut history,
                events,
                press,
                down,
            );
        }
        assert_eq!(p.graph.node(to).unwrap().inputs["a"], middle);
        assert_eq!(p.graph.node(middle).unwrap().inputs["value"], from);
        let edited = p.clone();
        assert!(history.undo(&mut p));
        assert_eq!(p, original);
        assert!(!history.can_undo());
        assert!(history.redo(&mut p));
        assert_eq!(p, edited);
    }

    #[test]
    fn canvas_note_edits_are_document_changes_but_do_not_schedule_evaluation() {
        let mut project = Project::new("メモ編集", Graph::default());
        let id = project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let target = project.graph.add(NodeKind::Add, [300., 0.]).unwrap();
        project.graph.connect(id, target, "a").unwrap();
        let initial_nodes = project.graph.nodes.clone();
        let mut tracker = EditTracker::new(&project);
        let mut history = History::default();

        tracker.begin(&project, false);
        let index = annotations::add_note(&mut project.graph, "", [20., 40.]).unwrap();
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );

        for text in [
            "日本語の説明\n次の行".to_owned(),
            "長い説明\n".repeat(200),
            String::new(),
        ] {
            tracker.begin(&project, false);
            project.graph.notes[index].text = text;
            assert_eq!(
                tracker.finish(&project, false, false, &mut history),
                (true, false)
            );
        }
        tracker.begin(&project, true);
        project.graph.notes[index].position = [100., -30.];
        assert_eq!(
            tracker.finish(&project, true, false, &mut history),
            (true, false)
        );
        tracker.begin(&project, false);
        project.graph.notes[index].position = [110., -35.];
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );
        assert_eq!(project.graph.nodes, initial_nodes);
        assert!(project.graph.validate().is_ok());

        // An unchanged annotation is neither a document edit nor a calculation.
        tracker.begin(&project, false);
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (false, false)
        );
        // Positive control: a real input change still schedules evaluation.
        tracker.begin(&project, false);
        project
            .graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, true)
        );
    }

    #[test]
    fn group_membership_edits_undo_redo_without_recalculating() {
        use annotations::MembershipEdit::{Add, Remove};

        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [240., 0.]).unwrap();
        let c = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        graph.connect(a, b, "a").unwrap();
        annotations::add_group(&mut graph, &[a], "同名").unwrap();
        annotations::add_group(&mut graph, &[a, b], "同名").unwrap();
        graph.groups.push(annotations::Group {
            name: "旧空グループ".into(),
            color: annotations::GROUP_COLORS[5],
            nodes: vec![],
            description: String::new(),
            collapsed: false,
        });
        let mut project = Project::new("group edit fixture", graph);
        let mut states = vec![project.clone()];
        let mut tracker = EditTracker::new(&project);
        let mut history = History::default();

        tracker.begin(&project, false);
        project.graph.groups[0].name = "別の名前".into();
        project.graph.groups[0].color = annotations::GROUP_COLORS[3];
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );
        states.push(project.clone());

        tracker.begin(&project, false);
        assert!(annotations::edit_group_members(
            &mut project.graph,
            0,
            &BTreeSet::from([b]),
            Add,
        ));
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );
        states.push(project.clone());

        tracker.begin(&project, false);
        assert!(!annotations::edit_group_members(
            &mut project.graph,
            0,
            &BTreeSet::from([b]),
            Add,
        ));
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (false, false)
        );

        tracker.begin(&project, false);
        assert!(annotations::edit_group_members(
            &mut project.graph,
            0,
            &BTreeSet::from([a, b]),
            Remove,
        ));
        assert_eq!(project.graph.groups, states[0].graph.groups[1..]);
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );
        states.push(project.clone());

        tracker.begin(&project, false);
        assert!(annotations::edit_group_members(
            &mut project.graph,
            1,
            &BTreeSet::from([c]),
            Add,
        ));
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );
        states.push(project.clone());

        for state in &states {
            assert_eq!(state.graph.nodes, states[0].graph.nodes);
            assert_eq!(state.graph.next_id, states[0].graph.next_id);
            state.validate().unwrap();
        }
        for expected in states[..states.len() - 1].iter().rev() {
            assert!(history.undo(&mut project));
            assert_eq!(&project, expected);
            assert_eq!(
                tracker.finish(&project, false, true, &mut history),
                (false, false)
            );
        }
        assert!(!history.can_undo(), "no-op must not create a checkpoint");
        for expected in &states[1..] {
            assert!(history.redo(&mut project));
            assert_eq!(&project, expected);
            assert_eq!(
                tracker.finish(&project, false, true, &mut history),
                (false, false)
            );
        }
        assert!(!history.redo(&mut project));
    }

    #[test]
    fn repaint_and_view_gestures_reuse_the_snapshot_and_drag_keeps_one_undo() {
        let mut project = Project::new("追跡", Graph::default());
        let id = project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let initial = project.clone();
        let mut tracker = EditTracker::new(&project);
        let mut history = History::default();
        let nodes = tracker.previous.graph.nodes.as_ptr();

        tracker.begin(&project, true);
        project.pan = [45., 60.];
        for _ in 0..60 {
            tracker.begin(&project, false);
            assert_eq!(
                tracker.finish(&project, true, false, &mut history),
                (false, false)
            );
            assert_eq!(tracker.previous.graph.nodes.as_ptr(), nodes);
            assert!(tracker.gesture.as_ref().unwrap().before.is_none());
        }
        for n in 2..=4 {
            tracker.begin(&project, false);
            project
                .graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("value".into(), f64::from(n));
            assert_eq!(
                tracker.finish(&project, n != 4, false, &mut history),
                (true, true)
            );
        }
        let edited = project.clone();
        assert!(history.undo(&mut project));
        assert_eq!(project, initial);
        assert!(!history.can_undo());
        assert_eq!(
            tracker.finish(&project, false, true, &mut history),
            (false, false)
        );
        assert!(history.redo(&mut project));
        assert_eq!(project, edited);
        tracker.finish(&project, false, true, &mut history);
        tracker.begin(&project, false);
        project.name = "更新".into();
        assert_eq!(
            tracker.finish(&project, false, false, &mut history),
            (true, false)
        );
        assert!(history.undo(&mut project));
        assert_eq!(project, edited);
    }

    fn palette_tab_event(modifiers: egui::Modifiers, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: Some(egui::Key::Tab),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn palette_tab_requires_an_unmodified_press_in_the_event() {
        let none = egui::Modifiers::NONE;
        let shift = egui::Modifiers::SHIFT;
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        for (event, frame, pressed, should_open) in [
            (none, none, true, true),
            (none, shift, true, true),
            (none, none, false, false),
            (shift, shift, true, false),
            (shift, none, true, false),
            (ctrl, ctrl, true, false),
        ] {
            let context = egui::Context::default();
            let _ = context.run(
                egui::RawInput {
                    events: vec![palette_tab_event(event, pressed)],
                    modifiers: frame,
                    ..Default::default()
                },
                |ctx| assert_eq!(plain_palette_tab_pressed(ctx), should_open),
            );
        }
    }

    #[test]
    fn shift_tab_remains_available_for_egui_to_focus_the_previous_widget() {
        let context = egui::Context::default();
        let frame = |events, request_second| {
            let mut first_has_focus = false;
            let _ = context.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(!plain_palette_tab_pressed(ctx));
                    egui::CentralPanel::default().show(ctx, |ui| {
                        first_has_focus = ui.button("first").has_focus();
                        let second = ui.button("second");
                        if request_second {
                            second.request_focus();
                        }
                    });
                },
            );
            first_has_focus
        };
        assert!(!frame(vec![], true));
        frame(vec![palette_tab_event(egui::Modifiers::SHIFT, true)], false);
        assert!(frame(vec![], false));
    }

    #[test]
    fn layout_changes_do_not_trigger_geometry() {
        let a = templates::create(0);
        let mut b = a.clone();
        b.graph.nodes[0].position[0] += 20.;
        b.graph.nodes[0].name = "テスト".into();
        assert!(same_calculation(&a.graph, &b.graph));
        b.graph.nodes[0].params.insert("radius".into(), 40.);
        assert!(!same_calculation(&a.graph, &b.graph));
    }
    #[test]
    fn valid_wire_display_edits_keep_history_without_recalculation() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        graph.connect(source, target, "a").unwrap();
        let key = format!("{}a", nodes::data_tree::WIRE_PREFIX);
        let mut project = Project::new("配線の表示", graph);
        let reference = project.clone();
        let expected = Evaluator::default().evaluate(&reference.graph, &|| false);
        let mut edits = EditTracker::new(&project);
        let mut history = History::default();

        for setting in [Some(1.), Some(2.), Some(0.), Some(-0.), None] {
            let params = &mut project.graph.node_mut(target).unwrap().params;
            if let Some(value) = setting {
                params.insert(key.clone(), value);
            } else {
                params.remove(&key);
            }
            project.validate().unwrap();
            let (edited, recalculate) = edits.finish(&project, false, false, &mut history);
            assert!(edited, "wire visibility must remain a document edit");
            assert!(!recalculate, "wire visibility must not queue evaluation");
            assert_eq!(project.graph.node(target).unwrap().inputs["a"], source);

            let encoded = serde_json::to_vec(&project).unwrap();
            let reopened = persistence::decode_project(&encoded).unwrap();
            let saved_value = reopened.graph.node(target).unwrap().params.get(&key);
            assert_eq!(saved_value.map(|v| v.to_bits()), setting.map(f64::to_bits));
            assert!(same_calculation(&reference.graph, &reopened.graph));
            let actual = Evaluator::default().evaluate(&reopened.graph, &|| false);
            assert_eq!(actual.outputs[&target], expected.outputs[&target]);
        }
        assert!(history.undo(&mut project));
        assert_eq!(
            project.graph.node(target).unwrap().params[&key].to_bits(),
            (-0.0_f64).to_bits()
        );
        assert!(history.redo(&mut project));
        assert!(
            !project
                .graph
                .node(target)
                .unwrap()
                .params
                .contains_key(&key)
        );
    }

    #[test]
    fn invalid_wire_settings_and_value_changes_still_invalidate_evaluation() {
        let mut baseline = Graph::default();
        let target = baseline.add(NodeKind::Add, [0., 0.]).unwrap();
        let wire = nodes::data_tree::WIRE_PREFIX;
        let transform = nodes::data_tree::PORT_PREFIX;
        let mut changed = baseline.clone();
        changed
            .node_mut(target)
            .unwrap()
            .params
            .insert(format!("{wire}a"), 2.);
        assert!(same_calculation(&baseline, &changed));
        for (key, value) in [
            (format!("{wire}a"), 3.),
            (format!("{wire}a"), f64::NAN),
            (format!("{wire}missing"), 1.),
            (format!("{transform}a"), 5.),
        ] {
            let mut edited = changed.clone();
            edited.node_mut(target).unwrap().params.insert(key, value);
            assert!(!same_calculation(&changed, &edited));
            assert!(!same_calculation(&edited, &changed));
        }

        baseline
            .node_mut(target)
            .unwrap()
            .params
            .insert("a".into(), 0.);
        changed
            .node_mut(target)
            .unwrap()
            .params
            .insert("a".into(), -0.);
        assert!(!same_calculation(&baseline, &changed));
    }

    #[test]
    fn file_name_is_path_safe() {
        assert_eq!(safe_name("a/b:c*"), "abc");
        assert_eq!(safe_name(""), "NODES");
    }
    #[test]
    fn export_never_silently_drops_a_failed_output() {
        let mut p = templates::create(0);
        p.graph.add(NodeKind::Output, [0., 0.]).unwrap();
        let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
        let error = collect_export_trees(&p.graph, &evaluation, &Default::default()).unwrap_err();
        assert!(error.contains("出力をすべて確認"));
    }
    #[test]
    fn unrelated_errors_do_not_block_valid_export_outputs() {
        let mut p = templates::create(0);
        let id = p.graph.add(NodeKind::Divide, [0., 0.]).unwrap();
        p.graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
        assert!(evaluation.outputs[&id].is_err());
        let trees = collect_export_trees(&p.graph, &evaluation, &Default::default()).unwrap();
        assert_eq!(persistence::mesh_stats(&trees).unwrap().mesh_count, 1);
    }
}

#[cfg(test)]
mod cold_open_drop_tests {
    use super::*;

    #[test]
    fn cold_open_modal_does_not_drop_into_the_background_project() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-cold-open-os-drop-{}-{nonce}",
            std::process::id(),
        ));
        std::fs::create_dir(&path).unwrap();
        let root = Scratch(path);
        let model = root.0.join("部品.StL");
        std::fs::write(&model, b"solid triangle\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid triangle\n").unwrap();
        let source_bytes = std::fs::read(&model).unwrap();
        let valid = root.0.join("別の作品.morph");
        persistence::save(
            &valid,
            &Project::new("警告を閉じた後の作品", Graph::default()),
        )
        .unwrap();
        let project_bytes = std::fs::read(&valid).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new_with_recovery_path(
            &cc,
            Some(model.clone()),
            Some(root.0.join("unused.png")),
            None,
        );
        assert!(app.external_open_failure.is_some());
        let fallback_name = app.project.name.clone();
        let fallback_graph = app.project.graph.clone();
        assert!(app.file_path.is_none());
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut NodesApp, events, paths: Vec<PathBuf>| {
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 800.),
                    )),
                    events,
                    dropped_files: paths
                        .into_iter()
                        .map(|path| egui::DroppedFile {
                            path: Some(path),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut frame),
            );
        };
        run(&mut app, vec![], vec![]);
        run(&mut app, vec![], vec![model.clone(), valid.clone()]);
        assert!(app.external_open_failure.is_some());
        assert_eq!(app.project.name, fallback_name);
        assert!(same_calculation(&fallback_graph, &app.project.graph));
        assert!(app.file_path.is_none());
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        // A drop delivered in the dismissal frame still belongs to the modal.
        run(&mut app, vec![escape], vec![valid.clone()]);
        assert!(app.external_open_failure.is_none());
        assert_eq!(app.project.name, fallback_name);
        assert!(app.file_path.is_none());
        run(&mut app, vec![], vec![valid.clone()]);
        assert_eq!(app.project.name, "警告を閉じた後の作品");
        assert_eq!(app.file_path.as_deref(), Some(valid.as_path()));
        run(&mut app, vec![], vec![model.clone()]);
        assert_eq!(app.project.graph.nodes.len(), 1);
        let node = &app.project.graph.nodes[0];
        assert_eq!(node.kind, NodeKind::ImportMesh);
        assert_eq!(node.script, model.to_str().unwrap());
        let evaluation = Evaluator::default().evaluate(&app.project.graph, &|| false);
        let result = evaluation.outputs[&node.id].as_ref().unwrap();
        let [nodes::model::Value::Mesh(mesh)] = result.branches[&vec![0]].as_slice() else {
            panic!("dropped STL should evaluate to one mesh");
        };
        assert_eq!(mesh.triangles.len(), 1);

        assert_eq!(std::fs::read(&valid).unwrap(), project_bytes);
        assert_eq!(std::fs::read(&model).unwrap(), source_bytes);
    }
}

#[cfg(test)]
mod recovery_prompt_tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

    const OPEN: &str = "復旧ファイル 1 を開く";
    const SKIP: &str = "今回は開かない（復旧ファイルを保持）";

    struct RecoveryFixture {
        ctx: egui::Context,
        paths: Vec<PathBuf>,
    }

    impl RecoveryFixture {
        fn new() -> Self {
            Self {
                ctx: egui::Context::default(),
                paths: vec![PathBuf::from("synthetic-recovery.morph")],
            }
        }

        fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<PathBuf>, bool) {
            let mut chosen = (None, false);
            let output = self.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let (selected, skip, _) = recovery_modal_choice(ctx, &self.paths, None);
                    chosen = (selected, skip);
                },
            );
            (output, chosen.0, chosen.1)
        }

        fn button_pos(&self, label: &str) -> Pos2 {
            fn find(s: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
                match s {
                    Shape::Text(text) if text.galley.text() == label => {
                        let p = text.visual_bounding_rect().center();
                        clip.contains(p).then_some(p)
                    }
                    Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
                    _ => None,
                }
            }
            self.frame(vec![]);
            let frame = self.frame(vec![]).0;
            frame
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, s.clip_rect, label))
                .expect("actual recovery prompt button")
        }

        fn press(&self, label: &str) -> Pos2 {
            let pos = self.button_pos(label);
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![mouse(pos, true)]);
            pos
        }
    }

    fn mouse(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    fn escape() -> Event {
        Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn recovery_escape_matches_skip_without_selecting_a_file() {
        let fixture = RecoveryFixture::new();
        fixture.frame(vec![]);
        let (_, selected, skip) = fixture.frame(vec![escape()]);
        assert_eq!(selected, None);
        assert!(
            skip,
            "keyboard Escape should dismiss the prompt without deleting anything"
        );
        assert_eq!(fixture.paths, [PathBuf::from("synthetic-recovery.morph")]);
    }

    #[test]
    fn escape_takes_precedence_over_a_batched_recovery_row_release() {
        let fixture = RecoveryFixture::new();
        let pos = fixture.press(OPEN);
        let (_, selected, skip) = fixture.frame(vec![mouse(pos, false), escape()]);
        assert!(skip, "Escape must win over the clicked row {selected:?}");
        assert_eq!(selected, None, "safe cancel should not dispatch Open");
    }

    #[test]
    fn recovery_mouse_actions_still_select_or_skip() {
        let fixture = RecoveryFixture::new();
        let pos = fixture.press(OPEN);
        let (_, selected, skip) = fixture.frame(vec![mouse(pos, false)]);
        assert_eq!(selected.as_deref(), Some(fixture.paths[0].as_path()));
        assert!(!skip);
        let fixture = RecoveryFixture::new();
        let pos = fixture.press(SKIP);
        let (_, selected, skip) = fixture.frame(vec![mouse(pos, false)]);
        assert_eq!(selected, None);
        assert!(skip);
    }

    #[test]
    fn recovery_does_not_take_escape_from_an_open_popup() {
        let fixture = RecoveryFixture::new();
        fixture.frame(vec![]);
        egui::Popup::open_id(&fixture.ctx, egui::Id::new("higher-popup"));
        assert!(egui::Popup::is_any_open(&fixture.ctx));
        let (_, selected, skip) = fixture.frame(vec![escape()]);
        assert_eq!(selected, None);
        assert!(!skip);
    }

    struct RecoveryScratch(PathBuf);

    impl RecoveryScratch {
        fn new(label: &str) -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("nodes-{label}-{}-{nonce}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for RecoveryScratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct RecoveryDropSetup {
        ctx: egui::Context,
        app: NodesApp,
        current: PathBuf,
        dropped: PathBuf,
        snapshot: Project,
        current_bytes: Vec<u8>,
        dropped_bytes: Vec<u8>,
    }

    fn recovery_drop_setup(label: &str) -> (RecoveryScratch, RecoveryDropSetup) {
        let scratch = RecoveryScratch::new(label);
        let current = scratch.path("current.morph");
        let dropped = scratch.path("dropped.morph");
        persistence::save(&current, &Project::new("Current", Graph::default())).unwrap();
        persistence::save(&dropped, &Project::new("Dropped", Graph::default())).unwrap();
        let current_bytes = std::fs::read(&current).unwrap();
        let dropped_bytes = std::fs::read(&dropped).unwrap();

        let legacy = scratch.path("recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy).unwrap();
        let snapshot = Project::new("Snapshot", Graph::default());
        slot.save(&snapshot).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = NodesApp::new_with_recovery_path(&cc, Some(current.clone()), None, Some(legacy));
        assert_eq!(app.project.name, "Current");
        assert_eq!(app.recovery.len(), 1);
        (
            scratch,
            RecoveryDropSetup {
                ctx,
                app,
                current,
                dropped,
                snapshot,
                current_bytes,
                dropped_bytes,
            },
        )
    }

    fn run_app_frame(
        ctx: &egui::Context,
        app: &mut NodesApp,
        frame: &mut eframe::Frame,
        events: Vec<Event>,
        dropped: Vec<PathBuf>,
    ) -> FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1800., 900.))),
                events,
                dropped_files: dropped
                    .into_iter()
                    .map(|path| egui::DroppedFile {
                        path: Some(path),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, frame),
        )
    }

    fn text_center(output: &FullOutput, label: &str) -> Pos2 {
        fn find(shape: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    let p = text.visual_bounding_rect().center();
                    clip.contains(p).then_some(p)
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
            .unwrap_or_else(|| panic!("missing recovery prompt text: {label}"))
    }

    #[test]
    fn active_recovery_prompt_gates_os_dropped_project() {
        let (_scratch, mut setup) = recovery_drop_setup("nodes-recovery-drop-gate");
        let mut frame = eframe::Frame::_new_kittest();
        run_app_frame(&setup.ctx, &mut setup.app, &mut frame, vec![], vec![]);
        let dropped = setup.dropped.clone();
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![],
            vec![dropped],
        );

        assert_eq!(setup.app.recovery.len(), 1, "the prompt must stay open");
        assert_eq!(setup.app.project.name, "Current");
        assert_eq!(setup.app.file_path.as_ref(), Some(&setup.current));
        assert!(setup.app.confirm_action.is_none());
        assert!(
            setup.app.toast.active().is_some_and(|toast| toast.message
                == "確認画面を閉じてから、もう一度ファイルをドロップしてください。"
                && !toast.error),
            "a gated drop must tell the user to drop the file again"
        );
        assert_eq!(std::fs::read(&setup.current).unwrap(), setup.current_bytes);
        assert_eq!(std::fs::read(&setup.dropped).unwrap(), setup.dropped_bytes);
    }

    #[test]
    fn same_frame_recovery_skip_does_not_open_dropped_project() {
        let (_scratch, mut setup) = recovery_drop_setup("nodes-recovery-drop-skip");
        let mut frame = eframe::Frame::_new_kittest();
        run_app_frame(&setup.ctx, &mut setup.app, &mut frame, vec![], vec![]);
        let output = run_app_frame(&setup.ctx, &mut setup.app, &mut frame, vec![], vec![]);
        let skip = text_center(&output, SKIP);
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![Event::PointerMoved(skip)],
            vec![],
        );
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![mouse(skip, true)],
            vec![],
        );
        let dropped = setup.dropped.clone();
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![mouse(skip, false)],
            vec![dropped],
        );

        assert!(
            setup.app.recovery.is_empty(),
            "skip must dismiss the prompt"
        );
        assert_eq!(setup.app.project.name, "Current");
        assert_eq!(setup.app.file_path.as_ref(), Some(&setup.current));
        assert!(setup.app.confirm_action.is_none());
        assert!(
            setup.app.toast.active().is_some_and(|toast| toast.message
                == "確認画面を閉じてから、もう一度ファイルをドロップしてください。"
                && !toast.error),
            "a same-frame gated drop must tell the user to drop the file again"
        );
        assert_eq!(std::fs::read(&setup.dropped).unwrap(), setup.dropped_bytes);
    }

    #[test]
    fn same_frame_recovery_restore_does_not_open_dropped_project() {
        let (_scratch, mut setup) = recovery_drop_setup("nodes-recovery-drop-restore");
        let mut frame = eframe::Frame::_new_kittest();
        run_app_frame(&setup.ctx, &mut setup.app, &mut frame, vec![], vec![]);
        let output = run_app_frame(&setup.ctx, &mut setup.app, &mut frame, vec![], vec![]);
        let open = text_center(&output, OPEN);
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![Event::PointerMoved(open)],
            vec![],
        );
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![mouse(open, true)],
            vec![],
        );
        let dropped = setup.dropped.clone();
        run_app_frame(
            &setup.ctx,
            &mut setup.app,
            &mut frame,
            vec![mouse(open, false)],
            vec![dropped],
        );

        assert!(
            setup.app.recovery.is_empty(),
            "restore must dismiss the prompt"
        );
        assert_eq!(setup.app.project, setup.snapshot);
        assert!(setup.app.dirty && setup.app.recovered_copy);
        assert!(setup.app.file_path.is_none());
        assert!(
            setup.app.confirm_action.is_none(),
            "the same-frame drop must not queue a project open"
        );
        assert_eq!(std::fs::read(&setup.dropped).unwrap(), setup.dropped_bytes);
    }

    #[test]
    fn corrupt_latest_keeps_previous_selectable_and_preserves_files() {
        let scratch = RecoveryScratch::new("nodes-recovery-previous");
        let opened = scratch.path("opened.morph");
        persistence::save(&opened, &Project::new("Opened", Graph::default())).unwrap();
        let opened_bytes = std::fs::read(&opened).unwrap();

        let legacy = scratch.path("recovery.morph");
        let slot = persistence::RecoverySlot::new(&legacy).unwrap();
        let older = Project::new("Older", Graph::default());
        let newer = Project::new("Newer", Graph::default());
        slot.save(&older).unwrap();
        slot.save(&newer).unwrap();
        let latest = slot.path().to_path_buf();
        let previous = latest.with_file_name("previous.morph");
        let latest_checksum = latest.with_extension("morph.checksum");
        let previous_checksum = previous.with_extension("morph.checksum");

        // Corrupt only the latest payload; its checksum sidecar and the
        // previous generation stay intact.
        std::fs::write(&latest, b"{broken").unwrap();
        let latest_bytes = std::fs::read(&latest).unwrap();
        let previous_bytes = std::fs::read(&previous).unwrap();
        let latest_checksum_bytes = std::fs::read(&latest_checksum).unwrap();
        let previous_checksum_bytes = std::fs::read(&previous_checksum).unwrap();

        let candidates = persistence::list_recovery_paths(&legacy).unwrap();
        assert_eq!(candidates.len(), 2);
        assert!(candidates.contains(&latest));
        assert!(candidates.contains(&previous));

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app =
            NodesApp::new_with_recovery_path(&cc, Some(opened.clone()), None, Some(legacy));
        assert_eq!(app.recovery.len(), 2);
        assert!(app.recovery.contains(&latest));
        assert!(app.recovery.contains(&previous));

        let error = app.restore_recovery(&latest, &ctx).unwrap_err();
        assert!(error.contains("チェックサム"), "{error}");
        assert_eq!(app.project.name, "Opened");
        assert_eq!(app.file_path.as_ref(), Some(&opened));
        assert_eq!(
            app.recovery.len(),
            2,
            "a failed selection must keep both candidates"
        );

        app.restore_recovery(&previous, &ctx).unwrap();
        assert_eq!(app.project, older);
        assert!(app.dirty && app.recovered_copy);
        assert!(app.file_path.is_none());
        assert!(app.recovery.is_empty());

        assert_eq!(std::fs::read(&opened).unwrap(), opened_bytes);
        assert_eq!(std::fs::read(&latest).unwrap(), latest_bytes);
        assert_eq!(std::fs::read(&previous).unwrap(), previous_bytes);
        assert_eq!(
            std::fs::read(&latest_checksum).unwrap(),
            latest_checksum_bytes
        );
        assert_eq!(
            std::fs::read(&previous_checksum).unwrap(),
            previous_checksum_bytes
        );
        assert!(!app.save_to(opened));
        assert!(!app.save_to(previous));
    }
}

#[cfg(test)]
mod checked_canvas_delete_tests {
    use super::*;

    #[test]
    fn rejected_context_delete_keeps_prior_selection_and_connection() -> Result<(), String> {
        let mut graph = Graph::default();
        let sender = graph.add(NodeKind::RemoteSend, [0., 0.])?;
        let clicked = graph.add(NodeKind::RemoteSend, [200., 0.])?;
        let receiver = graph.add(NodeKind::RemoteReceive, [0., 100.])?;
        let add = graph.add(NodeKind::Add, [200., 100.])?;
        for id in [sender, clicked, receiver] {
            graph
                .node_mut(id)
                .ok_or("無線ノードが見つかりません。")?
                .script = "測定".into();
        }
        graph.connect(receiver, add, "a")?;
        graph.connect(add, sender, "value")?;
        let before = graph.clone();
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([receiver, add]);
        canvas.connecting = Some(add);
        let selection = canvas.selected.clone();

        let result = NodesApp::apply_canvas_delete(&mut graph, &mut canvas, Some(clicked));
        assert!(result.is_err_and(|error| error.contains("循環")));
        assert_eq!(graph, before);
        assert_eq!(canvas.selected, selection);
        assert_eq!(canvas.connecting, Some(add));

        NodesApp::apply_canvas_delete(&mut graph, &mut canvas, None)?;
        assert!(graph.node(clicked).is_some());
        assert!(graph.node(receiver).is_none());
        assert!(graph.node(add).is_none());
        assert!(canvas.selected.is_empty());
        assert!(canvas.connecting.is_none());
        Ok(())
    }

    #[test]
    fn repeated_delete_recreate_clears_edges_groups_selection_and_evaluation() -> Result<(), String>
    {
        let mut graph = Graph::default();
        let keep = graph.add(NodeKind::Number, [0., 0.])?;
        let sink = graph.add(NodeKind::Add, [300., 0.])?;
        graph.connect(keep, sink, "b")?;
        let mut canvas = GraphCanvas::default();
        let mut evaluator = Evaluator::default();
        for _ in 0..32 {
            let source = graph.add(NodeKind::Number, [0., 100.])?;
            graph.connect(source, sink, "a")?;
            annotations::add_group(&mut graph, &[source, keep], "mixed")?;
            annotations::add_group(&mut graph, &[source], "removed")?;
            canvas.select_only(source);
            canvas.connecting = Some(source);
            let old = evaluator.evaluate(&graph, &|| false);
            assert!(old.outputs[&source].is_ok());
            assert!(old.outputs[&sink].is_ok());
            assert!(NodesApp::apply_canvas_delete(
                &mut graph,
                &mut canvas,
                None
            )?);
            assert!(canvas.selected.is_empty());
            assert!(canvas.connecting.is_none());
            assert_eq!(graph.groups.len(), 1);
            assert_eq!(graph.groups[0].nodes, [keep]);
            assert_eq!(
                graph.node(sink).unwrap().inputs,
                std::collections::BTreeMap::from([("b".into(), keep)])
            );
            graph.validate()?;
            let after = evaluator.evaluate(&graph, &|| false);
            let reference = Evaluator::default().evaluate(&graph, &|| false);
            assert!(!after.outputs.contains_key(&source));
            assert!(!after.node_timings.contains_key(&source));
            assert_eq!(after.outputs, reference.outputs);
            assert!(after.node_timings[&keep].cached);
            assert!(!NodesApp::apply_canvas_delete(
                &mut graph,
                &mut canvas,
                Some(source)
            )?);
            graph.groups.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "canvas_file_picker_tests.rs"]
mod canvas_file_picker_tests;
#[cfg(test)]
#[path = "coordinates_product_ui_tests.rs"]
mod coordinates_product_ui_tests;

#[cfg(test)]
#[path = "evaluation_cancel_recovery_tests.rs"]
mod evaluation_cancel_recovery_tests;
#[cfg(test)]
#[path = "paste_size_preflight_tests.rs"]
mod paste_size_preflight_tests;
#[cfg(test)]
#[path = "rhai_script_draft_tests.rs"]
mod rhai_script_draft_tests;
#[cfg(test)]
mod save_copy_tests;
#[cfg(test)]
#[path = "shelf_file_picker_tests.rs"]
mod shelf_file_picker_tests;
#[cfg(test)]
#[path = "undo_operation_boundary_tests.rs"]
mod undo_operation_boundary_tests;
#[cfg(test)]
#[path = "wire_palette_ui_tests.rs"]
mod wire_palette_ui_tests;

#[cfg(test)]
mod bake_size_preflight_tests {
    use super::*;
    use nodes::model::{Curve, Value};

    fn baked_curve() -> (Tree, usize) {
        let points = (0..32_000).map(|index| [index as f64, 0.0, 0.0]).collect();
        let tree = Tree::single(Value::Curve(std::sync::Arc::new(Curve {
            points,
            ..Default::default()
        })));
        let mut probe = Graph::default();
        let id = probe.add(NodeKind::Number, [0., 0.]).unwrap();
        probe.bake_node(id, &tree).unwrap();
        let baked = probe.node(id).unwrap().baked.as_ref().unwrap();
        let bytes = serde_json::to_string(&*baked.data).unwrap().len();
        assert!(bytes < nodes::baked::MAX_BAKED_BYTES);
        (tree, bytes)
    }

    /// A valid document just below the file limit: the same realistic
    /// script-heavy shape used by the persistence size fixture.
    fn near_limit_project(baked_bytes: usize) -> (Project, NodeId) {
        let mut payload = "// linked worksheet revision\n".repeat(265);
        payload.push('1');
        let mut project = Project::new("near limit", Graph::default());
        let selected = project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        for _ in 0..900 {
            let id = project.graph.add(NodeKind::Script, [0., 0.]).unwrap();
            project.graph.node_mut(id).unwrap().script = payload.clone();
        }
        loop {
            let bytes = serde_json::to_vec_pretty(&project).unwrap().len() + 1;
            if bytes >= persistence::MAX_PROJECT_BYTES {
                panic!("fixture crossed the project limit before bake");
            }
            if bytes.saturating_add(baked_bytes) > persistence::MAX_PROJECT_BYTES {
                break;
            }
            for _ in 0..20 {
                let id = project.graph.add(NodeKind::Script, [0., 0.]).unwrap();
                project.graph.node_mut(id).unwrap().script = payload.clone();
            }
        }
        project.validate().unwrap();
        (project, selected)
    }

    #[test]
    fn gui_bake_rejects_oversized_candidate_and_still_bakes_when_it_fits() {
        let (tree, baked_bytes) = baked_curve();
        let (project, selected) = near_limit_project(baked_bytes);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-bake-size-preflight.png")),
        );
        app.project = project;
        app.edits = EditTracker::new(&app.project);
        app.canvas.select_only(selected);
        app.evaluation = Some(Evaluation {
            outputs: [(selected, Ok(tree.clone()))].into(),
            ..Default::default()
        });
        app.result_revision = app.revision;
        app.pending_compute = false;
        app.worker_failed = false;
        app.in_flight = None;
        app.dirty = true;
        app.history = History::default();
        app.history.checkpoint(&app.project);
        app.toast = Default::default();
        assert!(!app.stale());
        assert!(persistence::check_encoded_size(&app.project).is_ok());

        // The fixture is only useful if the baked candidate validates and the
        // rejection comes from the file-size cap, not from graph validation.
        let mut candidate_project = app.project.clone();
        candidate_project.graph.bake_node(selected, &tree).unwrap();
        assert!(candidate_project.validate().is_ok());
        assert!(persistence::check_encoded_size(&candidate_project).is_err());

        let before = app.project.clone();
        let before_selection = app.canvas.selected.clone();
        let before_dirty = app.dirty;
        let before_undo = app.history.can_undo();
        let before_redo = app.history.can_redo();

        app.bake_selected(false);

        assert_eq!(app.project, before);
        assert_eq!(app.canvas.selected, before_selection);
        assert_eq!(app.dirty, before_dirty);
        assert_eq!(app.history.can_undo(), before_undo);
        assert_eq!(app.history.can_redo(), before_redo);
        assert!(app.project.graph.node(selected).unwrap().baked.is_none());
        let (message, is_error) = app
            .toast
            .active()
            .map(|toast| (&toast.message, &toast.error))
            .expect("bake rejection notification");
        assert!(*is_error, "bake rejection reported as success: {message}");
        assert!(message.contains("固定できません"), "{message}");
        assert!(message.contains("8 MB"), "{message}");
        assert!(
            message.contains("固定するノードを減らすか、大きな値を削除してから再試行してください"),
            "{message}"
        );

        // The same document bakes normally once the padding is removed.
        app.project.graph.nodes.retain(|node| node.id == selected);
        app.project.graph.groups.clear();
        app.project.graph.clusters.clear();
        app.project.graph.notes.clear();
        app.project.graph.next_id = selected + 1;
        app.project.validate().unwrap();
        app.edits = EditTracker::new(&app.project);
        app.canvas.select_only(selected);
        app.evaluation = Some(Evaluation {
            outputs: [(selected, Ok(tree))].into(),
            ..Default::default()
        });
        app.result_revision = app.revision;
        app.pending_compute = false;
        app.in_flight = None;
        app.toast = Default::default();

        app.bake_selected(false);

        assert!(app.project.graph.node(selected).unwrap().baked.is_some());
        let (message, is_error) = app
            .toast
            .active()
            .map(|toast| (&toast.message, &toast.error))
            .expect("bake success notification");
        assert!(!*is_error, "successful bake reported as error: {message}");
        assert!(message.contains("固定しました"), "{message}");
    }
}

#[cfg(test)]
mod make_size_preflight_tests {
    use super::*;

    fn app_with(project: Project) -> NodesApp {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(
            &cc,
            None,
            Some(std::env::temp_dir().join("nodes-make-size-preflight.png")),
        );
        app.project = project;
        app.edits = EditTracker::new(&app.project);
        app.toast = Default::default();
        app
    }

    fn part_project() -> (Project, u64, NodeId) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let add = graph.add(NodeKind::Add, [200., 0.]).unwrap();
        graph.connect(source, add, "a").unwrap();
        let instance = cluster::group_nodes(&mut graph, &[add], "部品A").unwrap();
        let def_id = graph.node(instance).unwrap().cluster.unwrap();
        (Project::new("part size", graph), def_id, instance)
    }

    fn pad_near_limit(project: &mut Project, reserve: usize) {
        let max_script = nodes::script::MAX_SCRIPT_BYTES;
        let target = persistence::MAX_PROJECT_BYTES.saturating_sub(reserve);
        let encoded = |project: &Project| serde_json::to_vec_pretty(project).unwrap().len() + 1;
        let before = encoded(project);
        assert!(before < target);
        let count = (target - before).div_ceil(max_script - 1);
        let mut padding = Vec::with_capacity(count);
        for _ in 0..count {
            let id = project.graph.add(NodeKind::Script, [0., -100.]).unwrap();
            project.graph.node_mut(id).unwrap().script = "x".into();
            padding.push(id);
        }
        let mut needed = target.saturating_sub(encoded(project));
        for id in padding {
            if needed == 0 {
                break;
            }
            let take = needed.min(max_script - 1);
            project.graph.node_mut(id).unwrap().script = "x".repeat(take + 1);
            needed -= take;
        }
        assert_eq!(needed, 0);
        assert_eq!(encoded(project), target);
        project.validate().unwrap();
    }

    fn active_toast(app: &NodesApp) -> (&str, bool) {
        app.toast
            .active()
            .map(|toast| (toast.message.as_str(), toast.error))
            .expect("notification")
    }

    #[test]
    fn group_creation_near_limit_is_rejected_without_mutation_and_normal_add_notifies() {
        let (mut project, _, instance) = part_project();
        pad_near_limit(&mut project, 8);
        assert!(persistence::check_encoded_size(&project).is_ok());
        let mut app = app_with(project);
        app.canvas.select_only(instance);
        let before = app.project.clone();
        let selected_before = app.canvas.selected.clone();

        app.make_group();

        assert_eq!(app.project, before);
        assert_eq!(app.canvas.selected, selected_before);
        let (message, is_error) = active_toast(&app);
        assert!(is_error, "group rejection reported as success: {message}");
        assert!(message.contains("グループを作成できません"), "{message}");
        assert!(message.contains("8 MB"), "{message}");
        assert!(
            message.contains(
                "グループにするノードを減らすか、大きな値を削除してから再試行してください"
            ),
            "{message}"
        );

        let (project, _, instance) = part_project();
        let mut app = app_with(project);
        app.canvas.select_only(instance);
        app.make_group();

        assert_eq!(app.project.graph.groups.len(), 1);
        assert_eq!(app.project.graph.groups[0].nodes, [instance]);
        app.project.validate().unwrap();
        assert!(persistence::check_encoded_size(&app.project).is_ok());
        let (message, is_error) = active_toast(&app);
        assert!(
            !is_error,
            "successful group add reported as error: {message}"
        );
        assert!(message.contains("グループを作りました"), "{message}");
    }

    #[test]
    fn part_add_and_loop_near_limit_are_rejected_without_mutation_and_normal_add_selects() {
        let (mut project, def_id, instance) = part_project();
        pad_near_limit(&mut project, 8);
        let mut app = app_with(project);
        app.canvas.select_only(instance);
        let before = app.project.clone();
        let selected_before = app.canvas.selected.clone();

        app.add_part_instance(def_id, false);
        assert_eq!(app.project, before);
        assert_eq!(app.canvas.selected, selected_before);
        let (message, is_error) = active_toast(&app);
        assert!(
            is_error,
            "part add rejection reported as success: {message}"
        );
        assert!(message.contains("部品を追加できません"), "{message}");
        assert!(message.contains("8 MB"), "{message}");
        assert!(
            message.contains("追加する部品を減らすか、大きな値を削除してから再試行してください"),
            "{message}"
        );

        // An active error toast is kept, so clear it to read the next one.
        app.toast = Default::default();
        app.add_part_instance(def_id, true);
        assert_eq!(app.project, before);
        assert_eq!(app.canvas.selected, selected_before);
        let (message, is_error) = active_toast(&app);
        assert!(
            is_error,
            "part loop rejection reported as success: {message}"
        );
        assert!(message.contains("部品を反復追加できません"), "{message}");
        assert!(message.contains("8 MB"), "{message}");
        assert!(
            message.contains("追加する部品を減らすか、大きな値を削除してから再試行してください"),
            "{message}"
        );

        let (project, def_id, _) = part_project();
        let mut app = app_with(project);
        app.add_part_instance(def_id, false);
        assert_eq!(app.project.graph.nodes.len(), 3);
        assert_eq!(app.canvas.selected.len(), 1);
        let added = *app.canvas.selected.iter().next().unwrap();
        assert_eq!(
            app.project.graph.node(added).unwrap().kind,
            NodeKind::Cluster
        );
        app.project.validate().unwrap();
        assert!(persistence::check_encoded_size(&app.project).is_ok());

        app.add_part_instance(def_id, true);
        assert_eq!(app.project.graph.nodes.len(), 4);
        assert_eq!(app.canvas.selected.len(), 1);
        let looped = *app.canvas.selected.iter().next().unwrap();
        assert_eq!(
            app.project.graph.node(looped).unwrap().kind,
            NodeKind::ClusterLoop
        );
        app.project.validate().unwrap();
        assert!(persistence::check_encoded_size(&app.project).is_ok());
    }

    #[test]
    fn load_part_near_limit_is_rejected_without_partial_import_and_normal_load_notifies() {
        let (project, def_id, _) = part_project();
        let text = cluster::export_part(&project.graph, def_id).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nodes-part-size-preflight-{}.morphpart",
            std::process::id()
        ));
        std::fs::write(&path, text).unwrap();

        let (mut near_limit, _, selected) = part_project();
        pad_near_limit(&mut near_limit, 8);
        let mut app = app_with(near_limit);
        app.canvas.select_only(selected);
        let before = app.project.clone();
        let selected_before = app.canvas.selected.clone();

        app.load_part_from(&path);

        assert_eq!(app.project, before);
        assert_eq!(app.project.graph.clusters.len(), 1);
        assert_eq!(app.canvas.selected, selected_before);
        let (message, is_error) = active_toast(&app);
        assert!(
            is_error,
            "part load rejection reported as success: {message}"
        );
        assert!(message.contains("部品を読み込めません"), "{message}");
        assert!(message.contains("8 MB"), "{message}");
        assert!(
            message
                .contains("読み込む部品を小さくするか、大きな値を削除してから再試行してください"),
            "{message}"
        );

        let (project, _, _) = part_project();
        let mut app = app_with(project);
        app.load_part_from(&path);

        assert_eq!(app.project.graph.clusters.len(), 2);
        assert_eq!(app.project.graph.nodes.len(), 3);
        assert_eq!(app.canvas.selected.len(), 1);
        let loaded = *app.canvas.selected.iter().next().unwrap();
        assert_eq!(
            app.project.graph.node(loaded).unwrap().kind,
            NodeKind::Cluster
        );
        app.project.validate().unwrap();
        assert!(persistence::check_encoded_size(&app.project).is_ok());
        let (message, is_error) = active_toast(&app);
        assert!(
            !is_error,
            "successful part load reported as error: {message}"
        );
        assert!(message.contains("部品を読み込みました"), "{message}");
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod unsaved_confirmation_key_tests {
    use super::*;

    #[test]
    fn held_enter_does_not_discard_dirty_document_when_confirmation_gets_focus() {
        use std::time::{SystemTime, UNIX_EPOCH};

        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = Temp(std::env::temp_dir().join(format!(
            "nodes-held-enter-discard-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&dir.0).unwrap();
        let source = dir.0.join("編集中.morph");
        let next = dir.0.join("開く作品.morph");
        persistence::save(&source, &Project::new("編集中", Graph::default())).unwrap();
        persistence::save(&next, &Project::new("開く作品", Graph::default())).unwrap();
        let source_bytes = std::fs::read(&source).unwrap();
        let next_bytes = std::fs::read(&next).unwrap();

        fn discard_button(output: &egui::FullOutput) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, clip: egui::Rect) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == "保存せず進む" => {
                        let center = text.visual_bounding_rect().center();
                        clip.contains(center).then_some(center)
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, shape.clip_rect))
        }

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(dir.0.join("unused.png")));
        let mut window = eframe::Frame::_new_kittest();
        let mut frame = |app: &mut NodesApp, events, drop_path: Option<&PathBuf>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 960.),
                    )),
                    events,
                    dropped_files: drop_path
                        .map(|path| egui::DroppedFile {
                            path: Some(path.clone()),
                            ..Default::default()
                        })
                        .into_iter()
                        .collect(),
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut window),
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = |pressed| key(egui::Key::Enter, pressed);

        frame(&mut app, vec![], None);
        app.project.graph.add(NodeKind::Number, [10., 20.]).unwrap();
        let edited = app.project.graph.clone();
        let generation = app.document_generation;

        // The key is already down when a real external drop requests departure.
        // While it is held, navigate the real confirmation with Tab.
        frame(&mut app, vec![enter(true)], Some(&next));
        frame(&mut app, vec![], None);
        let focused_discard = |output: &egui::FullOutput| {
            let center = discard_button(output).expect("actual unsaved-changes discard button");
            ctx.memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|response| response.rect.contains(center))
        };
        let mut output = frame(&mut app, vec![], None);
        for _ in 0..6 {
            if focused_discard(&output) {
                break;
            }
            frame(&mut app, vec![key(egui::Key::Tab, true)], None);
            output = frame(&mut app, vec![key(egui::Key::Tab, false)], None);
        }
        assert!(focused_discard(&output), "Tab on the actual Discard button");

        let assert_pending = |app: &NodesApp| {
            assert!(
                matches!(&app.confirm_action, Some(PendingAction::Open(path)) if path == &next),
                "the original departure must stay pending until a fresh activation"
            );
            assert!(app.dirty);
            assert_eq!(app.file_path.as_ref(), Some(&source));
            assert_eq!(app.document_generation, generation);
            assert_eq!(app.project.graph, edited);
            assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
            assert_eq!(std::fs::read(&next).unwrap(), next_bytes);
        };
        assert_pending(&app);
        // egui normalizes another press without keyup as a repetition.
        frame(&mut app, vec![enter(true)], None);
        assert_pending(&app);
        frame(&mut app, vec![enter(false)], None);
        assert_pending(&app);

        frame(&mut app, vec![enter(true)], None);
        assert!(app.confirm_action.is_none() && !app.dirty);
        assert_eq!(app.file_path.as_ref(), Some(&next));
        assert_eq!(app.document_generation, generation.wrapping_add(1));
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
        assert_eq!(std::fs::read(&next).unwrap(), next_bytes);
    }
}
