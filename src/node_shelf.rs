//! Node shelf: a strip above the canvas with category tabs and icon buttons, a ★ tab for
//! favourites, a recent-nodes tab, "おすすめ次のノード" for the selected node, and drag-to-place.
//!
//! Everything is driven by `NodeKind::all()` and `spec().category`, so node kinds and
//! categories added elsewhere appear here without edits. The rules (grouping, the
//! DataType filter for suggestions, the favourites file format) are plain functions with
//! unit tests. The drawing code is at the bottom of the file.

use crate::{node_icons, theme, ui_polish};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, RichText, Sense};
use nodes::model::{DataType, Graph, NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub(crate) mod palette_metadata;

/// Most suggestions shown for the selected node.
pub const SUGGESTION_LIMIT: usize = 6;
/// Settings-file keys for the saved lists.
const FAVORITES_KEY: &str = "favorites";
const RECENT_KEY: &str = "recent";
const USAGE_KEY: &str = "adaptive_nodes";
const MAX_USAGE_TEXT: usize = 64 * 1024;
/// Width kept free on the right of the strip for the suggestions column.
const SUGGESTION_WIDTH: f32 = 380.;
const BUTTON_W: f32 = 74.;
const BUTTON_H: f32 = 66.;
const ICON: f32 = 26.;

// Keep at least one complete tile in each horizontal strip when there is room.
// Dimensions are egui logical points, not physical pixels.
fn shelf_widths(available: f32) -> (f32, f32) {
    const GAP: f32 = 24.;
    let preferred = (available * 0.34).min(SUGGESTION_WIDTH);
    let reserved = if available >= BUTTON_W * 2. + GAP {
        preferred.clamp(BUTTON_W, available - GAP - BUTTON_W)
    } else {
        preferred
    };
    ((available - reserved - GAP).max(0.), reserved)
}

/// Broad browsing filters for the library. The shelf and saved graphs keep the
/// original node categories and identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryPurpose {
    Shape,
    Transform,
    Pattern,
    Data,
    Measure,
    Files,
}

impl LibraryPurpose {
    pub const ALL: [Self; 6] = [
        Self::Shape,
        Self::Transform,
        Self::Pattern,
        Self::Data,
        Self::Measure,
        Self::Files,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shape => "形を作る",
            Self::Transform => "変形",
            Self::Pattern => "配列・模様",
            Self::Data => "数値・データ",
            Self::Measure => "計測・検査",
            Self::Files => "入出力",
        }
    }

    pub fn of(kind: NodeKind) -> Self {
        use NodeKind::*;
        match kind {
            ImportMesh | Output | ExactStepImport | ExactStepExport | Exact3dmImport => Self::Files,
            ParamMesh | ParamCurve | ParamPoint => Self::Data,
            ExactVolume
            | ExactArea
            | ExactCentroid
            | ExactContinuity
            | ExactDiagnose
            | ExactDraftAnalysis
            | ExactZebra
            | DisplayLinearDimension
            | DisplayAngleArc
            | DisplayMeshNormals
            | CloudPlaneDeviation
            | CloudDirectedDeviation
            | CloudDeviationRms
            | SolarDaylightHours
            | SolarAzimuth
            | SolarAltitude => Self::Measure,
            ExactMove
            | ExactMirror
            | ExactFillet
            | ExactChamfer
            | ExactShell
            | ExactOffsetSolid
            | MeshRemesh
            | MeshFillHoles
            | CloudVoxelCentroids
            | CloudStatisticalFilter
            | CloudEstimateNormals => Self::Transform,
            ExactLinearArray | ExactPolarArray | MeshGeodesicContours | MeshGeodesicRipple
            | MeshDiffuseRelief => Self::Pattern,
            Distance
            | ClosestPoint
            | VectorLength
            | VectorAngle
            | CurveLength
            | CurveClosestPoint
            | CurveClosestParameter
            | CurveCurvature
            | CurveClosed
            | SurfaceArea
            | SurfaceCurvatureDirections
            | SurfacePrincipalTrace
            | SurfaceClosestPoint
            | SurfaceGaussianCurvature
            | SurfaceMeanCurvature
            | SurfaceGeodesic
            | SurfacePrincipalCurvatures
            | ExactSeamEdges
            | ExactSeamMarkers
            | BrepVolume
            | BrepArea
            | MeshArea
            | MeshVolume
            | MeshCenter
            | MeshDimensions
            | MeshMass
            | MeshAudit
            | MeshClosest
            | MeshSelfContact
            | MeshThicknessSample
            | MeshMinThickness
            | MeshBedFit
            | PrintPreflight
            | PrintRiskFaces
            | MeshNonManifold
            | OverhangCheck
            | CurveSegmentLengths
            | CurvePlanarCheck
            | CurveKinks
            | PointInCurve
            | CurveDistance
            | CurveNearestPoints
            | CurveSelfIntersection
            | CurveCircleCenter
            | CurveCircleRadius
            | SurfaceClosestUv
            | SurfacePlanarCheck
            | CurveShortestSegment
            | CurveLongestSegment
            | CurveOrientationXy
            | CurvePlaneNormal
            | MeshFaceAspectRatio => Self::Measure,
            CurveSoftMove | SurfaceSoftMove => Self::Transform,
            Merge | Shell | MeshFlip | MeshWeldExact | MeshUnweld | MeshUnify | MeshSmooth
            | MeshSubdivide | MeshCatmullClark | MeshOnBed | MeshDeleteFace | MeshCompact
            | CurveSubcurve | CurveShatter | CurveReverse | CurveOffsetPreview
            | CurveInsertKnot | CurveReduceKnots | SurfaceInsertKnot | BrepMove | BrepUnion
            | BrepIntersection | BrepDifference | BrepOffset => Self::Transform,
            FractalTree | RectGrid | TriangularGrid | HexGrid | RadialGrid | Voronoi2d
            | HexPanels | TriPanels | Delaunay2d | PopulateMesh | CurveArray | NoiseField
            | LifeGrid => Self::Pattern,
            _ => match kind.spec().category {
                "数値" | "データ" | "時間" => Self::Data,
                "日照" | "視点" => Self::Measure,
                "配列" | "生成デザイン" | "物理" | "折り紙" | "生物造形" => {
                    Self::Pattern
                }
                "出力" | "Gコード" => Self::Files,
                "変形" => Self::Transform,
                _ => Self::Shape,
            },
        }
    }
}

/// Nodes grouped by `spec().category`. Categories come in the order they first appear in
/// `kinds`, and nodes keep the order of `kinds` inside each group.
pub fn group_by_category(kinds: &[NodeKind]) -> Vec<(&'static str, Vec<NodeKind>)> {
    let mut groups: Vec<(&'static str, Vec<NodeKind>)> = Vec::new();
    for &kind in kinds {
        let category = kind.spec().category;
        if let Some(group) = groups.iter_mut().find(|(name, _)| *name == category) {
            group.1.push(kind);
        } else {
            groups.push((category, vec![kind]));
        }
    }
    groups
}

// The built-in node catalog is immutable for the lifetime of the process.
// Do not regroup and inspect every registered kind on every pointer frame.
fn library_kinds() -> &'static [NodeKind] {
    static LIBRARY: OnceLock<Vec<NodeKind>> = OnceLock::new();
    LIBRARY.get_or_init(NodeKind::library)
}

fn library_groups() -> &'static [(&'static str, Vec<NodeKind>)] {
    type CategoryGroup = (&'static str, Vec<NodeKind>);
    static GROUPS: OnceLock<Vec<CategoryGroup>> = OnceLock::new();
    GROUPS.get_or_init(|| group_by_category(library_kinds()))
}

/// Category names in library order (first appearance in `NodeKind::all()`).
pub fn categories() -> Vec<&'static str> {
    library_groups().iter().map(|(name, _)| *name).collect()
}

/// Every node of one category, in library order.
pub fn kinds_in(category: &str) -> Vec<NodeKind> {
    library_groups()
        .iter()
        .find(|(name, _)| *name == category)
        .map(|(_, kinds)| kinds.clone())
        .unwrap_or_default()
}

/// True when the first input of `kind` can take a value of type `source`.
pub fn first_input_accepts(kind: NodeKind, source: DataType) -> bool {
    kind.spec()
        .inputs
        .first()
        .is_some_and(|input| input.kind.accepts(source))
}

/// Recommendations never alter the category or favourite tabs. With a selected
/// output, offer nodes with any compatible input, just like wire-drop search.
/// Without one, do not fill
/// empty history with unrelated nodes unless the user chose a task workspace.
fn suggestions(
    output: Option<DataType>,
    favorites: &[NodeKind],
    frequent: &[NodeKind],
    recent: &[NodeKind],
    purpose: Option<LibraryPurpose>,
    limit: usize,
) -> Vec<NodeKind> {
    let in_task = |kind: &&NodeKind| purpose.is_some_and(|p| LibraryPurpose::of(**kind) == p);
    let library = library_kinds();
    let task = library.iter().filter(in_task);
    let fallback = library.iter().filter(|_| output.is_some());
    let mut picks = Vec::new();
    for &kind in favorites
        .iter()
        .chain(frequent.iter().filter(in_task))
        .chain(recent.iter().filter(in_task))
        .chain(task)
        .chain(frequent)
        .chain(recent)
        .chain(fallback)
    {
        if picks.len() >= limit {
            break;
        }
        if kind.is_library_alias() {
            continue;
        }
        if !picks.contains(&kind)
            && output.is_none_or(|source| ui_polish::accepts_from(kind, source))
        {
            picks.push(kind);
        }
    }
    picks
}

/// Bounded, local-only learning. Counts represent successful explicit node
/// additions, not project contents, selection events or geometry calculations.
struct Usage {
    enabled: bool,
    counts: BTreeMap<NodeKind, u32>,
    ranked: Vec<NodeKind>,
    // Keep the bounded saved history opaque until recommendations are used.
    pending: Option<String>,
    dirty: bool,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            enabled: true,
            counts: BTreeMap::new(),
            ranked: Vec::new(),
            pending: None,
            dirty: false,
        }
    }
}

impl Usage {
    fn deferred(value: String) -> Self {
        if value.len() > MAX_USAGE_TEXT {
            return Self::default();
        }
        let Some((mode, entries)) = value.split_once(';') else {
            return Self::default();
        };
        let enabled = match mode {
            "on" => true,
            "off" => false,
            _ => return Self::default(),
        };
        let has_entries = !entries.is_empty();
        Self {
            enabled,
            pending: has_entries.then_some(value),
            ..Self::default()
        }
    }

    #[cfg(test)]
    fn parse(value: &str) -> Self {
        let mut usage = Self::deferred(value.to_owned());
        usage.ensure_loaded();
        usage
    }

    fn ensure_loaded(&mut self) {
        let Some(value) = self.pending.take() else {
            return;
        };
        let entries = value.split_once(';').map_or("", |(_, entries)| entries);
        let keys: BTreeMap<_, _> = NodeKind::library()
            .into_iter()
            .map(|kind| (kind_key(kind), kind))
            .collect();
        for entry in entries.split(',').take(keys.len() * 2) {
            let Some((key, value)) = entry.split_once(':') else {
                continue;
            };
            if let (Some(&kind), Ok(count)) = (keys.get(key), value.parse::<u32>())
                && count > 0
            {
                self.counts.entry(kind).or_insert(count);
            }
        }
        self.rebuild_ranked();
    }

    fn encode(&self) -> String {
        let entries = self
            .counts
            .iter()
            .map(|(&kind, count)| format!("{}:{count}", kind_key(kind)))
            .collect::<Vec<_>>()
            .join(",");
        let mode = if self.enabled { "on" } else { "off" };
        format!("{mode};{entries}")
    }

    fn rebuild_ranked(&mut self) {
        self.ranked = self.counts.keys().copied().collect();
        let counts = &self.counts;
        self.ranked
            .sort_by_key(|kind| (std::cmp::Reverse(counts[kind]), *kind));
    }

    fn record(&mut self, kind: NodeKind) {
        if !self.enabled {
            return;
        }
        // An explicit add can precede opening the shelf (e.g. in Easy mode).
        self.ensure_loaded();
        let count = self.counts.entry(kind).or_default();
        if *count != u32::MAX {
            *count += 1;
            self.rebuild_ranked();
            self.dirty = true;
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            // Retain the previous counts when changing the persisted preference.
            self.ensure_loaded();
            self.enabled = enabled;
            self.dirty = true;
        }
    }

    fn clear(&mut self) {
        self.pending = None;
        self.counts.clear();
        self.ranked.clear();
        self.dirty = true;
    }

    fn flush(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        // A future dirty path must not serialize an unresolved history as empty.
        self.ensure_loaded();
        // Avoid a disk write and error toast every repaint on a read-only disk.
        self.dirty = false;
        ui_polish::save_setting_line(&format!("{USAGE_KEY}={}", self.encode()))
    }
}

/// Input and output in words, for the hover text: `入力: A・B → 出力: 数値`.
pub fn describe_io(kind: NodeKind) -> String {
    let spec = kind.spec();
    let inputs: Vec<&str> = spec.inputs.iter().map(|input| input.label).collect();
    let inputs = if inputs.is_empty() {
        "なし".to_owned()
    } else {
        inputs.join("・")
    };
    format!("入力: {inputs} → 出力: {}", spec.output.label())
}

/// Adds `kind` to the favourites, or removes it when it is already there.
pub fn toggle_favorite(favorites: &mut Vec<NodeKind>, kind: NodeKind) {
    if favorites.contains(&kind) {
        favorites.retain(|k| *k != kind);
    } else {
        favorites.push(kind);
    }
}

/// Stable file name of a kind: `LinearArray` becomes `linear_array`.
pub fn kind_key(kind: NodeKind) -> String {
    let mut key = String::new();
    for (index, c) in format!("{kind:?}").chars().enumerate() {
        if c.is_ascii_uppercase() {
            if index > 0 {
                key.push('_');
            }
            key.push(c.to_ascii_lowercase());
        } else {
            key.push(c);
        }
    }
    key
}

/// Comma-separated file names, e.g. `box,linear_array`.
pub fn format_kinds(kinds: &[NodeKind]) -> String {
    kinds
        .iter()
        .map(|kind| kind_key(*kind))
        .collect::<Vec<_>>()
        .join(",")
}

/// Reads a list written by `format_kinds`. Unknown names are skipped and repeats dropped,
/// so a file saved by another version still loads.
pub fn parse_kinds(text: &str) -> Vec<NodeKind> {
    let mut kinds: Vec<NodeKind> = Vec::new();
    for name in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(&kind) = NodeKind::all().iter().find(|kind| kind_key(**kind) == name)
            && !kinds.contains(&kind)
        {
            kinds.push(kind);
        }
    }
    kinds
}

/// Restore the settings lists. An explicit empty favourites key is authoritative:
/// the legacy JSON file is consulted only when that key is missing.
pub fn restore_lists(
    settings: &ui_polish::SettingsSnapshot,
    legacy: impl FnOnce() -> BTreeSet<NodeKind>,
) -> (Vec<NodeKind>, ui_polish::Recent, ListPersistence) {
    let saved_favorites = settings.get(FAVORITES_KEY).map(|text| parse_kinds(&text));
    let saved_recent = settings
        .get(RECENT_KEY)
        .map(|text| parse_kinds(&text))
        .unwrap_or_default();
    let mut recent = recent_from_saved(&saved_recent);
    recent.load_frequency(settings);
    let legacy_only = saved_favorites.is_none();
    let favorites = saved_favorites.unwrap_or_else(|| legacy().into_iter().collect());
    let mut persistence = ListPersistence::new(favorites.clone(), saved_recent);
    // Persist an explicit key even if the user removes every legacy favourite
    // before the first successful write. Never revive the old JSON on restart.
    persistence.migration_pending = legacy_only && !favorites.is_empty();
    (favorites, recent, persistence)
}

pub(crate) fn list_setting_lines(favorites: &[NodeKind], recent: &[NodeKind]) -> [String; 2] {
    [
        format!("{FAVORITES_KEY}={}", format_kinds(favorites)),
        format!("{RECENT_KEY}={}", format_kinds(recent)),
    ]
}

/// Saves both lists into the settings file, keeping the other settings lines.
pub fn save_lists(favorites: &[NodeKind], recent: &[NodeKind]) -> Result<(), String> {
    let [favorites, recent] = list_setting_lines(favorites, recent);
    ui_polish::save_setting_lines(&[&favorites, &recent])
}

const LIST_RETRY_DELAY: Duration = Duration::from_secs(2);

/// Tracks the last successful settings write, not just the last attempted one.
pub struct ListPersistence {
    saved: (Vec<NodeKind>, Vec<NodeKind>),
    migration_pending: bool,
    retry_at: Option<Instant>,
}

impl ListPersistence {
    fn new(favorites: Vec<NodeKind>, recent: Vec<NodeKind>) -> Self {
        Self {
            saved: (favorites, recent),
            migration_pending: false,
            retry_at: None,
        }
    }

    /// Returns an error for the first failure (or a forced close attempt).
    /// Subsequent retries are throttled to avoid per-frame disk writes/toasts.
    pub fn flush(
        &mut self,
        favorites: &[NodeKind],
        recent: &[NodeKind],
        now: Instant,
        force: bool,
        write: impl FnOnce(&[NodeKind], &[NodeKind]) -> Result<(), String>,
    ) -> Option<String> {
        if !self.migration_pending
            && favorites == self.saved.0.as_slice()
            && recent == self.saved.1.as_slice()
        {
            self.retry_at = None;
            return None;
        }
        if !force && self.retry_at.is_some_and(|retry| now < retry) {
            return None;
        }
        match write(favorites, recent) {
            Ok(()) => {
                self.saved = (favorites.to_vec(), recent.to_vec());
                self.migration_pending = false;
                self.retry_at = None;
                None
            }
            Err(error) => {
                let report = force || self.retry_at.is_none();
                self.retry_at = Some(now + LIST_RETRY_DELAY);
                report.then_some(error)
            }
        }
    }

    pub fn retry_delay(&self, now: Instant) -> Option<Duration> {
        self.retry_at
            .map(|retry| retry.saturating_duration_since(now))
    }
}

/// Rebuilds the recent list from a saved newest-first list.
pub fn recent_from_saved(saved: &[NodeKind]) -> ui_polish::Recent {
    let mut recent = ui_polish::Recent::default();
    // `push` puts an entry at the front, so push the oldest first.
    for kind in saved.iter().rev() {
        recent.push(*kind);
    }
    recent
}

/// Adds `kind` just right of `source` and connects to its first compatible input.
/// The ordinary category-button auto-connect policy still checks the first input
/// in the app; explicit recommendations can target later compatible sockets.
pub fn add_suggested(graph: &mut Graph, source: NodeId, kind: NodeKind) -> Result<NodeId, String> {
    let source_node = graph.node(source).ok_or("接続元が見つかりません。")?;
    let at = [
        source_node.position[0] + 280.,
        source_node.position[1] + 40.,
    ];
    let output = source_node.kind.spec().output;
    let input = ui_polish::first_compatible_input(kind, output)
        .ok_or("接続できる入力が見つかりません。")?;
    let next_id = graph.next_id;
    let original_len = graph.nodes.len();
    let id = graph.add(kind, at)?;
    if let Err(error) = graph.connect(source, id, input) {
        // Graph::add appends one node; Graph::connect rolls back a failed edge.
        // Restore the allocator as well so a rejected suggestion is not an edit.
        graph.nodes.truncate(original_len);
        graph.next_id = next_id;
        return Err(error);
    }
    Ok(id)
}

/// The pointer position when it is inside `rect`.
pub fn pointer_in(ctx: &egui::Context, rect: Option<Rect>) -> Option<Pos2> {
    let pos = ctx.input(|i| i.pointer.hover_pos())?;
    rect.filter(|r| r.contains(pos)).map(|_| pos)
}

/// Tab open on the shelf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Favorites,
    Recent,
    Category(&'static str),
}

/// What the shelf asks the app to do this frame.
pub enum ShelfAction {
    /// Click on a button. The app connects it to the selected node when the types match.
    Add(NodeKind),
    /// Click on a suggestion: added after the source node and connected to it.
    Suggest(NodeId, NodeKind),
}

/// Shelf state: the open tab, favourites, a button being dragged, and Space-tap state.
pub struct Shelf {
    tab: Tab,
    favorites: Vec<NodeKind>,
    usage: Usage,
    // Kind and last frame in which the shelf actually observed the gesture.
    drag: Option<(NodeKind, u64)>,
    // Released in the shelf pass; consumed after the current canvas layout is known.
    pending_drop: Option<(NodeKind, Pos2, u64)>,
    file_picker_covers_shelf_once: bool,
    /// Space went down over the canvas and no pointer press has happened since.
    space_armed_frame: Option<u64>,
    #[cfg(test)]
    tool_rects: Vec<(NodeKind, egui::Id, Rect, Rect)>,
}

impl Shelf {
    pub fn new(favorites: Vec<NodeKind>, settings: &ui_polish::SettingsSnapshot) -> Self {
        let tab = if favorites.is_empty() {
            // The first tab only needs the first visible kind, not all category groups.
            NodeKind::all()
                .iter()
                .find(|kind| !kind.is_library_alias())
                .map_or(Tab::Favorites, |kind| Tab::Category(kind.spec().category))
        } else {
            Tab::Favorites
        };
        Self {
            tab,
            favorites,
            usage: settings
                .get(USAGE_KEY)
                .map(Usage::deferred)
                .unwrap_or_default(),
            drag: None,
            pending_drop: None,
            file_picker_covers_shelf_once: false,
            space_armed_frame: None,
            #[cfg(test)]
            tool_rects: Vec::new(),
        }
    }

    /// A foreground file picker owns the old press, even if it closes before release.
    pub(crate) fn cover_with_file_picker_once(&mut self) {
        self.file_picker_covers_shelf_once = true;
        self.drag = None;
        self.pending_drop = None;
        self.space_armed_frame = None;
    }

    pub fn recommendations_enabled(&self) -> bool {
        self.usage.enabled
    }

    pub fn set_recommendations(&mut self, enabled: bool) {
        self.usage.set_enabled(enabled);
    }

    pub fn clear_usage(&mut self) {
        self.usage.clear();
    }

    pub fn record_usage(&mut self, kind: NodeKind) {
        self.usage.record(kind);
    }

    pub fn persist_usage(&mut self) -> Result<(), String> {
        self.usage.flush()
    }

    pub fn favorites(&self) -> &[NodeKind] {
        &self.favorites
    }

    pub fn is_favorite(&self, kind: NodeKind) -> bool {
        self.favorites.contains(&kind)
    }

    pub fn toggle(&mut self, kind: NodeKind) {
        toggle_favorite(&mut self.favorites, kind);
    }

    /// True on the frame Space is released when it was pressed over the canvas and the
    /// pointer did not press in between. Blur or an unobserved frame cancels the tap.
    /// Space + drag still pans the canvas.
    /// Consume a shelf release after the center panel has measured this frame's canvas.
    /// egui pointer positions are logical points, irrespective of OS pixel density.
    pub fn take_drop(&mut self, ctx: &egui::Context) -> Option<(NodeKind, Pos2)> {
        let (kind, pos, frame) = self.pending_drop.take()?;
        let cancelled = ctx.input(|i| {
            !i.focused
                || i.key_pressed(egui::Key::Escape)
                || i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::PointerGone | egui::Event::WindowFocused(false)
                    )
                })
        });
        (frame == ctx.cumulative_frame_nr() && !cancelled && pos.is_finite()).then_some((kind, pos))
    }

    pub fn space_opens_search(&mut self, ctx: &egui::Context, canvas: Option<Rect>) -> bool {
        let frame = ctx.cumulative_frame_nr();
        let over_canvas = pointer_in(ctx, canvas).is_some();
        let (focus_interrupted, fresh_press, released, pointer_pressed) = ctx.input(|i| {
            (
                !i.focused
                    || i.events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(_))),
                // Holding Space after a pan must not rearm the canceled tap.
                i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Space,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                }),
                i.key_released(egui::Key::Space),
                i.pointer.any_pressed(),
            )
        });
        // Some native backends send a synthetic release during blur. The app
        // can also skip polling while keyboard input is captured by a widget.
        if focus_interrupted || ctx.wants_keyboard_input() {
            self.space_armed_frame = None;
            return false;
        }
        if self
            .space_armed_frame
            .is_some_and(|last| frame.saturating_sub(last) > 1)
        {
            self.space_armed_frame = None;
        }
        if fresh_press && over_canvas {
            self.space_armed_frame = Some(frame);
        }
        if pointer_pressed {
            self.space_armed_frame = None;
        }
        if released {
            return self.space_armed_frame.take().is_some();
        }
        if self.space_armed_frame.is_some() {
            self.space_armed_frame = Some(frame);
        }
        false
    }

    /// Draws the strip and returns what the user asked for this frame.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        recent: &[NodeKind],
        selected: Option<(NodeId, DataType)>,
        purpose: Option<LibraryPurpose>,
        canvas: Option<Rect>,
    ) -> Option<ShelfAction> {
        let file_picker_open = std::mem::take(&mut self.file_picker_covers_shelf_once);
        let mut action: Option<ShelfAction> = None;
        #[cfg(test)]
        self.tool_rects.clear();
        let mut toggled: Option<NodeKind> = None;
        let tabs: Vec<Tab> = [Tab::Favorites, Tab::Recent]
            .into_iter()
            .chain(categories().into_iter().map(Tab::Category))
            .collect();
        egui::TopBottomPanel::top("shelf")
            .frame(
                egui::Frame::new()
                    .fill(theme::toolbar_bg())
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                if file_picker_open {
                    ui.disable();
                }
                egui::ScrollArea::horizontal()
                    .id_salt("shelf_tabs")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for tab in tabs {
                                let text = match tab {
                                    Tab::Favorites => "★ お気に入り".to_owned(),
                                    Tab::Recent => "最近使ったノード".to_owned(),
                                    Tab::Category(name) => name.to_owned(),
                                };
                                let label = RichText::new(text).size(12.);
                                if ui.selectable_label(self.tab == tab, label).clicked() {
                                    self.tab = tab;
                                }
                            }
                        });
                    });
                ui.add_space(6.);
                let kinds = match self.tab {
                    Tab::Favorites => self.favorites.clone(),
                    Tab::Recent => recent.to_vec(),
                    Tab::Category(name) => kinds_in(name),
                };
                ui.horizontal(|ui| {
                    // Reserve a separate region even when recommendations are
                    // disabled, so ordinary shelf buttons do not jump.
                    let available = ui.available_width();
                    let (width, reserved) = shelf_widths(available);
                    egui::ScrollArea::horizontal()
                        .id_salt(("shelf_tools", self.tab))
                        .max_width(width)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_min_height(BUTTON_H);
                            if kinds.is_empty() {
                                let message = match self.tab {
                                    Tab::Recent => "ノードを追加すると、ここに新しい順に並びます",
                                    _ => "右クリックで★を付けると、ここに並びます",
                                };
                                ui.label(theme::small(message));
                            }
                            self.button_row(ui, &kinds, None, &mut action, &mut toggled);
                        });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_max_width(reserved);
                        ui.set_min_width(reserved);
                        ui.set_min_height(BUTTON_H + 36.);
                        ui.label(RichText::new("おすすめ").size(11.5).strong());
                        if !self.usage.enabled {
                            ui.label(theme::small("無効（表示メニューで設定）"));
                            return;
                        }
                        let caption = match selected {
                            Some((_, output)) => format!("接続候補 · {}", output.label()),
                            None => "よく使うノード・作業候補".to_owned(),
                        };
                        ui.label(theme::small(caption));
                        self.usage.ensure_loaded();
                        let picks = suggestions(
                            selected.map(|(_, output)| output),
                            &self.favorites,
                            &self.usage.ranked,
                            recent,
                            purpose,
                            SUGGESTION_LIMIT,
                        );
                        if picks.is_empty() {
                            ui.label(theme::small("ノードの追加・選択で候補を表示"));
                        } else {
                            egui::ScrollArea::horizontal()
                                .id_salt("shelf_recommendations")
                                .max_width(reserved)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    self.button_row(
                                        ui,
                                        &picks,
                                        selected,
                                        &mut action,
                                        &mut toggled,
                                    );
                                });
                        }
                    });
                });
            });

        let frame = ctx.cumulative_frame_nr();
        if let Some((kind, last_seen)) = self.drag.take()
            && !file_picker_open
            && frame.saturating_sub(last_seen) <= 1
        {
            let (interrupted, released_at, dragging, pointer) = ctx.input(|input| {
                let interrupted = !input.focused
                    || input.key_pressed(egui::Key::Escape)
                    || input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::WindowFocused(false) | egui::Event::PointerGone
                        )
                    });
                let released_at = input.events.iter().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => Some(*pos),
                    _ => None,
                });
                (
                    interrupted,
                    released_at,
                    input.pointer.primary_down(),
                    input.pointer.latest_pos(),
                )
            });
            // A lost press is not a drop. Use the actual release coordinates, not a
            // later motion or the release from a second click in the same frame.
            if !interrupted {
                if let Some(pos) = released_at {
                    if action.is_none() && canvas.is_some_and(|rect| rect.contains(pos)) {
                        self.pending_drop = Some((kind, pos, frame));
                    }
                } else if dragging && let Some(pos) = pointer {
                    self.drag = Some((kind, frame));
                    let painter = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new("shelf_ghost"),
                    ));
                    let category = kind.spec().category;
                    node_icons::paint(
                        &painter,
                        Rect::from_center_size(pos, egui::vec2(40., 40.)),
                        kind,
                        category,
                        theme::category_color(category),
                    );
                }
            }
        }
        if let Some(kind) = toggled {
            self.toggle(kind);
        }
        action
    }

    /// One row of icon buttons. `from` is the source node for suggestions.
    fn button_row(
        &mut self,
        ui: &mut egui::Ui,
        kinds: &[NodeKind],
        from: Option<(NodeId, DataType)>,
        action: &mut Option<ShelfAction>,
        toggled: &mut Option<NodeKind>,
    ) {
        // Egui can synthesize clicks for Enter/Space repeats, including
        // after keyboard focus scrolls an initially clipped card into view.
        let repeated_keys_only = ui.input(|input| {
            let (mut repeated, mut fresh) = (false, false);
            for event in &input.events {
                if let egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Space,
                    pressed: true,
                    repeat,
                    ..
                } = event
                {
                    repeated |= *repeat;
                    fresh |= !*repeat;
                }
            }
            repeated && !fresh
        });
        ui.horizontal(|ui| {
            for &kind in kinds {
                let response = ui
                    .push_id((from.map(|(id, _)| id), kind as usize), |ui| {
                        icon_button(
                            ui,
                            kind,
                            self.is_favorite(kind),
                            from.map(|(_, output)| output),
                            toggled,
                        )
                    })
                    .inner;
                #[cfg(test)]
                self.tool_rects
                    .push((kind, response.id, response.rect, ui.clip_rect()));
                if response.drag_started_by(egui::PointerButton::Primary) {
                    self.drag = Some((kind, ui.ctx().cumulative_frame_nr()));
                }
                // Keyboard or accessibility activation cannot add an
                // unseen tool while focus-induced scrolling is in progress.
                if response.clicked()
                    && action.is_none()
                    && (response.clicked_by(egui::PointerButton::Primary)
                        || (!repeated_keys_only && tool_revealed(ui.clip_rect(), response.rect)))
                {
                    *action = Some(match from {
                        Some((source, _)) => ShelfAction::Suggest(source, kind),
                        None => ShelfAction::Add(kind),
                    });
                }
            }
        });
    }
}

fn shelf_label_job(label: &str, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(
        label.to_owned(),
        FontId::proportional(10.5),
        theme::ink(),
        width,
    );
    // Long Japanese names and unbroken English names must not spill into
    // adjacent cards. Preserve the complete name in the hover details.
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job
}

fn tool_revealed(clip: Rect, rect: Rect) -> bool {
    let overlap = clip.intersect(rect);
    if overlap.width() <= 0. || overlap.height() <= 0. {
        return false;
    }
    if clip.width() + 0.5 < rect.width() {
        // First/last tiles can be clamped at the scroll boundary.
        // Require a visible horizontal portion without demanding their center.
        overlap.width() >= clip.width().min(8.) - 0.5
    } else {
        rect.left() >= clip.left() - 0.5 && rect.right() <= clip.right() + 0.5
    }
}

/// One icon button: the icon, the Japanese name under it, a ★ mark when it is a favourite.
/// Hover shows the description and the inputs → output. The right-click menu toggles ★.
fn icon_button(
    ui: &mut egui::Ui,
    kind: NodeKind,
    favorite: bool,
    source_type: Option<DataType>,
    toggled: &mut Option<NodeKind>,
) -> egui::Response {
    let spec = kind.spec();
    let color = theme::category_color(spec.category);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(BUTTON_W, BUTTON_H), Sense::click_and_drag());
    if response.gained_focus()
        && !tool_revealed(ui.clip_rect(), rect)
        && !ui.input(|input| input.pointer.any_down())
    {
        let animation = if theme::reduce_motion(ui.ctx()) {
            egui::style::ScrollAnimation::none()
        } else {
            ui.style().scroll_animation
        };
        response.scroll_to_me_animation(Some(egui::Align::Center), animation);
    }
    // Keep widget allocation/interaction for stable scrolling and drag IDs,
    // but do not construct icons and text for fully clipped shelf cards.
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() || response.has_focus() {
            theme::teal().gamma_multiply(0.2)
        } else {
            theme::card_bg()
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 8, fill);
        let icon = Rect::from_center_size(
            rect.center_top() + egui::vec2(0., 17.),
            egui::vec2(ICON, ICON),
        );
        node_icons::paint(painter, icon, kind, spec.category, color);
        let label_rect = Rect::from_min_max(
            rect.left_top() + egui::vec2(3., 32.),
            rect.right_bottom() - egui::vec2(3., 2.),
        );
        let name = painter.layout_job(shelf_label_job(spec.label, label_rect.width()));
        painter
            .with_clip_rect(label_rect)
            .galley(label_rect.min, name, theme::ink());
        if favorite {
            painter.text(
                rect.right_top() + egui::vec2(-9., 9.),
                Align2::CENTER_CENTER,
                "★",
                FontId::proportional(10.),
                theme::teal(),
            );
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.),
                8,
                egui::Stroke::new(1.5_f32, theme::teal()),
                egui::StrokeKind::Inside,
            );
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), spec.label)
    });
    let response = response.on_hover_ui(|ui| {
        ui.strong(spec.label);
        ui.label(spec.description);
        ui.label(describe_io(kind));
        if let Some(source) = source_type
            && let Some(key) = ui_polish::first_compatible_input(kind, source)
            && let Some(port) = spec.inputs.iter().find(|input| input.key == key)
        {
            ui.label(format!("接続先: {} ({})", port.label, port.kind.label()));
        }
    });
    response.context_menu(|ui| {
        let text = if favorite {
            "★ お気に入りから外す"
        } else {
            "★ お気に入りに追加"
        };
        if ui.button(text).clicked() {
            *toggled = Some(kind);
            ui.close();
        }
    });
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn shelf_for_space_test() -> Shelf {
        Shelf {
            tab: Tab::Favorites,
            favorites: Vec::new(),
            usage: Usage::default(),
            drag: None,
            pending_drop: None,
            file_picker_covers_shelf_once: false,
            space_armed_frame: None,
            #[cfg(test)]
            tool_rects: Vec::new(),
        }
    }

    struct ShelfBrowse {
        ctx: egui::Context,
        shelf: Shelf,
        recent: Vec<NodeKind>,
    }
    impl ShelfBrowse {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut shelf = shelf_for_space_test();
            shelf.favorites = NodeKind::all().iter().copied().take(38).collect();
            shelf.tab = Tab::Favorites;
            shelf.usage.enabled = false;
            Self {
                ctx,
                shelf,
                recent: Vec::new(),
            }
        }
        fn frame(&mut self, events: Vec<egui::Event>) -> (egui::FullOutput, Option<ShelfAction>) {
            let mut action = None;
            let frame = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 700.))),
                    events,
                    ..Default::default()
                },
                |ctx| action = self.shelf.show(ctx, &self.recent, None, None, None),
            );
            (frame, action)
        }
        fn steady(&mut self) -> egui::FullOutput {
            for _ in 0..25 {
                self.frame(vec![]);
            }
            self.frame(vec![]).0
        }
        fn click(&mut self, at: Pos2) -> Option<ShelfAction> {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![primary_button(at, true)]);
            self.frame(vec![primary_button(at, false)]).1
        }
        fn wheel(&mut self, at: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-1200., 0.),
                modifiers: egui::Modifiers::NONE,
            }]);
            self.steady();
        }
    }

    fn shelf_label(frame: &egui::FullOutput, label: &str, size: f32) -> Option<Pos2> {
        fn locate(s: &egui::Shape, clip: Rect, label: &str, size: f32) -> Option<Pos2> {
            match s {
                egui::Shape::Text(t)
                    if t.galley.text() == label
                        && t.galley
                            .job
                            .sections
                            .first()
                            .is_some_and(|s| s.format.font_id.size == size) =>
                {
                    let pos = t.visual_bounding_rect().center();
                    clip.contains(pos).then_some(pos)
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| locate(s, clip, label, size)),
                _ => None,
            }
        }
        frame
            .shapes
            .iter()
            .find_map(|s| locate(&s.shape, s.clip_rect, label, size))
    }

    #[test]
    fn new_shelf_category_starts_at_first_node_and_revisiting_retains_own_scroll() {
        let mut b = ShelfBrowse::new();
        let first_favorite = b.shelf.favorites[0].spec().label;
        let frame = b.steady();
        let pos = shelf_label(&frame, first_favorite, 10.5).expect("first favorite icon");
        b.wheel(pos);
        assert!(shelf_label(&b.steady(), first_favorite, 10.5).is_none());
        let category = "数値";
        let first_kind = kinds_in(category)[0];
        let tab = shelf_label(&b.steady(), category, 12.).expect("Number category tab visible");
        assert!(b.click(tab).is_none());
        assert_eq!(b.shelf.tab, Tab::Category(category));
        let first = shelf_label(&b.steady(), first_kind.spec().label, 10.5)
            .expect("unvisited category cannot inherit another tab's scrollbar offset");
        assert!(matches!(b.click(first), Some(ShelfAction::Add(kind)) if kind == first_kind));
        let favorites = shelf_label(&b.steady(), "★ お気に入り", 12.).expect("favorites tab");
        assert!(b.click(favorites).is_none());
        assert!(
            shelf_label(&b.steady(), first_favorite, 10.5).is_none(),
            "revisiting Favorites should preserve its own scroll"
        );
    }

    #[test]
    fn scrolling_a_category_does_not_move_the_favorites_tab() {
        let mut b = ShelfBrowse::new();
        let first_favorite = b.shelf.favorites[0].spec().label;
        let first_number = kinds_in("数値")[0].spec().label;
        let tab = shelf_label(&b.steady(), "数値", 12.).unwrap();
        assert!(b.click(tab).is_none());
        let first = shelf_label(&b.steady(), first_number, 10.5).unwrap();
        b.wheel(first);
        assert!(shelf_label(&b.steady(), first_number, 10.5).is_none());
        let favorites = shelf_label(&b.steady(), "★ お気に入り", 12.).unwrap();
        assert!(b.click(favorites).is_none());
        assert!(
            shelf_label(&b.steady(), first_favorite, 10.5).is_some(),
            "Favorites must not inherit the Number category offset"
        );
    }

    fn space_key(pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Space,
            physical_key: Some(egui::Key::Space),
            pressed,
            repeat: false, // egui derives repeats from a second press without a release.
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn primary_button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn prior_drag_uses_first_primary_release_in_a_batched_frame() {
        let canvas = Rect::from_min_max(egui::pos2(0., 250.), egui::pos2(1000., 720.));
        let inside = egui::pos2(400., 360.);
        let outside = egui::pos2(400., 225.);
        for (first, second, expected) in [(outside, inside, None), (inside, outside, Some(inside))]
        {
            let ctx = egui::Context::default();
            let mut shelf = shelf_for_space_test();
            shelf.drag = Some((NodeKind::Number, ctx.cumulative_frame_nr()));
            let mut placed = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 720.))),
                    focused: true,
                    events: vec![
                        primary_button(first, false),
                        egui::Event::PointerMoved(second),
                        primary_button(second, true),
                        primary_button(second, false),
                    ],
                    ..Default::default()
                },
                |ctx| {
                    assert!(shelf.show(ctx, &[], None, None, Some(canvas)).is_none());
                    placed = shelf.take_drop(ctx).map(|(kind, pos)| {
                        assert_eq!(kind, NodeKind::Number);
                        pos
                    });
                },
            );
            assert_eq!(placed, expected);
        }
    }

    #[test]
    fn shelf_drop_cancellation_and_invalid_release_fixture() {
        let canvas = Rect::from_min_max(egui::pos2(0., 250.), egui::pos2(1000., 720.));
        let target = egui::pos2(400., 360.);
        for (events, focused, accepted) in [
            (vec![primary_button(target, false)], true, true),
            (
                vec![primary_button(egui::pos2(400., 220.), false)],
                true,
                false,
            ),
            (
                vec![
                    primary_button(target, false),
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: Some(egui::Key::Escape),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                true,
                false,
            ),
            (
                vec![primary_button(target, false), egui::Event::PointerGone],
                true,
                false,
            ),
            (vec![primary_button(target, false)], false, false),
        ] {
            let ctx = egui::Context::default();
            let mut shelf = shelf_for_space_test();
            shelf.drag = Some((NodeKind::Number, ctx.cumulative_frame_nr()));
            let mut drop = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 720.))),
                    focused,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    shelf.show(ctx, &[], None, None, Some(canvas));
                    drop = shelf.take_drop(ctx);
                },
            );
            assert_eq!(drop.is_some(), accepted);
        }
    }

    #[test]
    fn shelf_drop_is_one_shot_even_after_second_click() {
        let ctx = egui::Context::default();
        let mut shelf = shelf_for_space_test();
        let canvas = Rect::from_min_max(egui::pos2(0., 250.), egui::pos2(1000., 720.));
        let target = egui::pos2(400., 360.);
        shelf.drag = Some((NodeKind::Number, ctx.cumulative_frame_nr()));
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                events: vec![primary_button(target, false)],
                ..Default::default()
            },
            |ctx| {
                shelf.show(ctx, &[], None, None, Some(canvas));
                assert_eq!(shelf.take_drop(ctx), Some((NodeKind::Number, target)));
                assert_eq!(shelf.take_drop(ctx), None);
            },
        );
    }

    fn shelf_frame(ctx: &egui::Context, shelf: &mut Shelf, events: Vec<egui::Event>) -> bool {
        shelf_focus_frame(ctx, shelf, events, true, true)
    }

    fn shelf_focus_frame(
        ctx: &egui::Context,
        shelf: &mut Shelf,
        events: Vec<egui::Event>,
        focused: bool,
        poll_shortcut: bool,
    ) -> bool {
        let canvas = Rect::from_min_max(egui::pos2(100., 100.), egui::pos2(300., 300.));
        let mut opened = false;
        let _ = ctx.run(
            egui::RawInput {
                events,
                focused,
                ..Default::default()
            },
            |ctx| {
                if poll_shortcut {
                    opened = shelf.space_opens_search(ctx, Some(canvas));
                }
            },
        );
        opened
    }

    #[test]
    fn space_synthetic_release_on_blur_does_not_open_search() {
        for blur in [
            vec![space_key(false), egui::Event::WindowFocused(false)],
            vec![egui::Event::WindowFocused(false), space_key(false)],
        ] {
            let ctx = egui::Context::default();
            let mut shelf = shelf_for_space_test();
            let point = egui::pos2(150., 150.);
            assert!(!shelf_frame(
                &ctx,
                &mut shelf,
                vec![egui::Event::PointerMoved(point), space_key(true)],
            ));
            assert!(!shelf_focus_frame(&ctx, &mut shelf, blur, false, true));
            assert!(!shelf_frame(
                &ctx,
                &mut shelf,
                vec![egui::Event::WindowFocused(true)]
            ));
            assert!(!shelf_frame(&ctx, &mut shelf, vec![space_key(true)]));
            assert!(shelf_frame(&ctx, &mut shelf, vec![space_key(false)]));
        }
    }

    #[test]
    fn space_blur_and_regain_in_the_same_frame_cancel_tap() {
        let ctx = egui::Context::default();
        let mut shelf = shelf_for_space_test();
        assert!(!shelf_frame(
            &ctx,
            &mut shelf,
            vec![
                egui::Event::PointerMoved(egui::pos2(150., 150.)),
                space_key(true)
            ],
        ));
        assert!(!shelf_frame(
            &ctx,
            &mut shelf,
            vec![
                egui::Event::WindowFocused(false),
                space_key(false),
                egui::Event::WindowFocused(true)
            ],
        ));
    }

    #[test]
    fn space_does_not_carry_arming_across_an_unobserved_blur_frame() {
        let ctx = egui::Context::default();
        let mut shelf = shelf_for_space_test();
        assert!(!shelf_frame(
            &ctx,
            &mut shelf,
            vec![
                egui::Event::PointerMoved(egui::pos2(150., 150.)),
                space_key(true)
            ],
        ));
        // The application may skip polling shortcuts while a text widget owns focus.
        assert!(!shelf_focus_frame(
            &ctx,
            &mut shelf,
            vec![egui::Event::WindowFocused(false)],
            false,
            false,
        ));
        assert!(!shelf_frame(&ctx, &mut shelf, vec![space_key(false)]));
    }

    #[test]
    fn space_repeat_after_panning_does_not_rearm_search() {
        let ctx = egui::Context::default();
        let mut shelf = shelf_for_space_test();
        let start = egui::pos2(150., 150.);
        let end = egui::pos2(200., 200.);
        for events in [
            vec![egui::Event::PointerMoved(start), space_key(true)],
            vec![primary_button(start, true)],
            vec![egui::Event::PointerMoved(end)],
            vec![primary_button(end, false)],
            vec![space_key(true)],
        ] {
            assert!(!shelf_frame(&ctx, &mut shelf, events));
        }
        assert!(!shelf_frame(&ctx, &mut shelf, vec![space_key(false)]));

        // The next genuine tap is still recognized.
        assert!(!shelf_frame(&ctx, &mut shelf, vec![space_key(true)]));
        assert!(shelf_frame(&ctx, &mut shelf, vec![space_key(false)]));
    }

    #[test]
    fn space_repeat_cannot_start_search_after_entering_canvas() {
        let ctx = egui::Context::default();
        let mut shelf = shelf_for_space_test();
        for events in [
            vec![
                egui::Event::PointerMoved(egui::pos2(50., 50.)),
                space_key(true),
            ],
            vec![egui::Event::PointerMoved(egui::pos2(150., 150.))],
            vec![space_key(true)],
            vec![space_key(false)],
        ] {
            assert!(!shelf_frame(&ctx, &mut shelf, events));
        }
    }

    #[test]
    fn repeated_space_without_panning_still_opens_search_once() {
        let ctx = egui::Context::default();
        let mut shelf = shelf_for_space_test();
        for events in [
            vec![
                egui::Event::PointerMoved(egui::pos2(150., 150.)),
                space_key(true),
            ],
            vec![space_key(true)],
            vec![space_key(true)],
        ] {
            assert!(!shelf_frame(&ctx, &mut shelf, events));
        }
        assert!(shelf_frame(&ctx, &mut shelf, vec![space_key(false)]));
        assert!(!shelf_frame(&ctx, &mut shelf, vec![]));
    }

    #[test]
    fn library_filters_group_common_tasks_across_node_categories() {
        use LibraryPurpose as P;
        use NodeKind as K;
        for (kind, expected) in [
            (K::Sphere, P::Shape),
            (K::NurbsPanel, P::Shape),
            (K::Move, P::Transform),
            (K::MeshWeldExact, P::Transform),
            (K::Voronoi2d, P::Pattern),
            (K::LinearArray, P::Pattern),
            (K::Add, P::Data),
            (K::Graft, P::Data),
            (K::CurveLength, P::Measure),
            (K::MeshAudit, P::Measure),
            (K::ImportMesh, P::Files),
            (K::ExactStepExport, P::Files),
        ] {
            assert_eq!(P::of(kind), expected, "{kind:?}");
        }
        for purpose in P::ALL {
            assert!(NodeKind::all().iter().any(|kind| P::of(*kind) == purpose));
        }
    }

    #[test]
    fn grouping_covers_every_kind_once_under_its_own_category() {
        let groups = group_by_category(NodeKind::all());
        let total: usize = groups.iter().map(|(_, list)| list.len()).sum();
        assert_eq!(total, NodeKind::all().len());
        for kind in NodeKind::all() {
            let homes: Vec<&str> = groups
                .iter()
                .filter(|(_, list)| list.contains(kind))
                .map(|(name, _)| *name)
                .collect();
            assert_eq!(homes, vec![kind.spec().category]);
        }
    }

    #[test]
    fn grouping_is_stable_and_follows_first_appearance() {
        let first = group_by_category(NodeKind::all());
        assert_eq!(first, group_by_category(NodeKind::all()));
        assert_eq!(
            first.first().map(|(name, _)| *name),
            NodeKind::all().first().map(|k| k.spec().category)
        );
        let names = categories();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn suggestions_only_offer_nodes_with_a_compatible_input() {
        let numbers = suggestions(Some(DataType::Number), &[], &[], &[], None, usize::MAX);
        assert!(!numbers.is_empty());
        assert!(
            numbers
                .iter()
                .all(|k| ui_polish::accepts_from(*k, DataType::Number))
        );
        assert!(!numbers.contains(&NodeKind::Output));

        let shapes = suggestions(Some(DataType::Geometry), &[], &[], &[], None, usize::MAX);
        assert!(shapes.contains(&NodeKind::Output));
        assert!(!shapes.contains(&NodeKind::Add));
    }

    #[test]
    fn suggestions_put_favourites_first_then_recent_and_respect_the_limit() {
        let favorites = [NodeKind::Subtract];
        let recent = [NodeKind::Multiply, NodeKind::Subtract];
        let picks = suggestions(
            Some(DataType::Number),
            &favorites,
            &[],
            &recent,
            None,
            SUGGESTION_LIMIT,
        );
        assert_eq!(picks.len(), SUGGESTION_LIMIT);
        assert_eq!(picks[0], NodeKind::Subtract);
        assert_eq!(picks[1], NodeKind::Multiply);
        let unique: BTreeSet<&NodeKind> = picks.iter().collect();
        assert_eq!(unique.len(), picks.len());
    }

    #[test]
    fn deferred_usage_is_not_decoded_until_needed() {
        let mut usage = Usage::deferred("on;add:3,multiply:4,add:1,unknown:9".to_owned());
        assert!(usage.enabled);
        assert!(usage.pending.is_some());
        assert!(usage.counts.is_empty());
        assert!(usage.ranked.is_empty());
        // The normal frame flush must not cause decoding or write unchanged settings.
        assert!(usage.flush().is_ok());
        assert!(usage.pending.is_some());
        usage.ensure_loaded();
        assert!(usage.pending.is_none());
        assert_eq!(usage.ranked, [NodeKind::Multiply, NodeKind::Add]);
        assert_eq!(usage.counts.get(&NodeKind::Add), Some(&3));
        assert_eq!(usage.counts.len(), 2);
        assert!(!usage.dirty);
        usage.ensure_loaded();
        assert_eq!(usage.counts.get(&NodeKind::Multiply), Some(&4));
    }

    #[test]
    fn first_add_before_opening_shelf_preserves_saved_counts() {
        let mut usage = Usage::deferred("on;add:3,multiply:2".to_owned());
        usage.record(NodeKind::Multiply);
        assert!(usage.pending.is_none());
        assert_eq!(usage.counts.get(&NodeKind::Multiply), Some(&3));
        assert_eq!(usage.counts.get(&NodeKind::Add), Some(&3));
        assert!(usage.dirty);
        assert_eq!(Usage::parse(&usage.encode()).counts, usage.counts);
    }

    #[test]
    fn disabled_and_cleared_deferred_history_is_not_loaded_early() {
        let mut usage = Usage::deferred("off;add:3".to_owned());
        assert!(!usage.enabled);
        usage.record(NodeKind::Add);
        assert!(usage.pending.is_some());
        assert!(!usage.dirty);
        usage.set_enabled(true);
        assert!(usage.pending.is_none());
        assert_eq!(usage.counts.get(&NodeKind::Add), Some(&3));
        assert!(usage.dirty);

        let mut cleared = Usage::deferred("off;add:3".to_owned());
        cleared.clear();
        assert!(cleared.pending.is_none());
        assert_eq!(cleared.encode(), "off;");
        cleared.set_enabled(true);
        assert!(cleared.counts.is_empty());
        assert_eq!(cleared.encode(), "on;");

        let mut disabled = Usage::deferred("on;add:3".to_owned());
        disabled.set_enabled(false);
        assert_eq!(disabled.encode(), "off;add:3");
    }

    #[test]
    fn empty_or_invalid_deferred_settings_keep_the_old_defaults() {
        for text in ["on;", "bad;add:3", ""] {
            let usage = Usage::deferred(text.to_owned());
            assert!(usage.enabled);
            assert!(usage.pending.is_none());
            assert!(usage.counts.is_empty());
        }
        let disabled = Usage::deferred("off;".to_owned());
        assert!(!disabled.enabled);
        assert!(disabled.pending.is_none());
        assert!(disabled.counts.is_empty());
        let usage = Usage::deferred("x".repeat(MAX_USAGE_TEXT + 1));
        assert!(usage.pending.is_none());
        assert!(usage.enabled);
    }

    #[test]
    fn first_visible_shelf_frame_loads_enabled_history_only() {
        let mut browse = ShelfBrowse::new();
        browse.shelf.usage = Usage::deferred("off;add:3".to_owned());
        browse.frame(vec![]);
        assert!(browse.shelf.usage.pending.is_some());
        browse.shelf.usage = Usage::deferred("on;add:3,multiply:2".to_owned());
        browse.frame(vec![]);
        assert!(browse.shelf.usage.pending.is_none());
        let ranked = &browse.shelf.usage.ranked;
        assert_eq!(ranked, &[NodeKind::Add, NodeKind::Multiply]);
        assert!(!browse.shelf.usage.dirty);
    }

    #[test]
    fn frequency_is_local_deterministic_and_roundtrips() {
        let mut usage = Usage::default();
        usage.record(NodeKind::Multiply);
        usage.record(NodeKind::Add);
        usage.record(NodeKind::Multiply);
        assert_eq!(usage.ranked, [NodeKind::Multiply, NodeKind::Add]);
        let restored = Usage::parse(&usage.encode());
        assert!(restored.enabled);
        assert_eq!(restored.counts, usage.counts);
        assert_eq!(restored.ranked, usage.ranked);
        assert!(!restored.dirty);
    }

    #[test]
    fn disabled_learning_and_clear_are_persistent_preferences() {
        let mut usage = Usage::parse("off;add:3");
        usage.record(NodeKind::Add);
        usage.record(NodeKind::Multiply);
        assert_eq!(usage.counts.get(&NodeKind::Add), Some(&3));
        assert!(!usage.dirty);
        usage.set_enabled(true);
        usage.record(NodeKind::Multiply);
        assert!(usage.dirty);
        assert_eq!(usage.counts.get(&NodeKind::Multiply), Some(&1));
        usage.set_enabled(false);
        usage.clear();
        let restored = Usage::parse(&usage.encode());
        assert!(!restored.enabled);
        assert!(restored.counts.is_empty());
        assert!(restored.ranked.is_empty());
    }

    #[test]
    fn malformed_usage_is_bounded_and_saturating() {
        let mut usage = Usage::parse("on;add:4294967295,add:1,unknown:5,subtract:0,multiply:-1");
        assert_eq!(usage.counts.len(), 1);
        usage.record(NodeKind::Add);
        assert_eq!(usage.counts.get(&NodeKind::Add), Some(&u32::MAX));
        assert!(!usage.dirty);
        assert!(
            Usage::parse(&"x".repeat(MAX_USAGE_TEXT + 1))
                .counts
                .is_empty()
        );
    }

    #[test]
    fn recommendations_filter_incompatible_frequent_nodes() {
        let picks = suggestions(
            Some(DataType::Number),
            &[NodeKind::Subtract],
            &[NodeKind::Output, NodeKind::Multiply, NodeKind::Subtract],
            &[NodeKind::Add],
            None,
            3,
        );
        assert_eq!(
            picks,
            [NodeKind::Subtract, NodeKind::Multiply, NodeKind::Add]
        );
    }

    #[test]
    fn empty_history_uses_only_explicit_workspace_context() {
        assert!(suggestions(None, &[], &[], &[], None, 6).is_empty());
        let picks = suggestions(None, &[], &[], &[], Some(LibraryPurpose::Measure), 6);
        assert_eq!(picks.len(), 6);
        assert!(
            picks
                .iter()
                .all(|&kind| LibraryPurpose::of(kind) == LibraryPurpose::Measure)
        );
    }

    #[test]
    fn task_workspace_prioritizes_relevant_history() {
        let picks = suggestions(
            None,
            &[NodeKind::Add],
            &[NodeKind::Multiply, NodeKind::Distance],
            &[NodeKind::Subtract],
            Some(LibraryPurpose::Measure),
            2,
        );
        assert_eq!(picks, [NodeKind::Add, NodeKind::Distance]);
    }

    #[test]
    fn rejected_suggestion_leaves_the_entire_graph_unchanged() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let before = graph.clone();

        // Number cannot connect to the geometry input of Output.
        assert!(add_suggested(&mut graph, source, NodeKind::Output).is_err());
        assert_eq!(graph, before);

        // A stale suggestion may refer to a source that has been deleted.
        let missing = graph.next_id;
        assert!(add_suggested(&mut graph, missing, NodeKind::Add).is_err());
        assert_eq!(graph, before);
    }

    #[test]
    fn successful_suggestion_connects_and_advances_the_allocator_once() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let expected_id = graph.next_id;
        let id = add_suggested(&mut graph, source, NodeKind::Add).unwrap();
        assert_eq!(id, expected_id);
        assert_eq!(graph.next_id, expected_id + 1);
        assert_eq!(graph.nodes.len(), 2);
        let node = graph.node(id).unwrap();
        assert_eq!(node.kind, NodeKind::Add);
        assert_eq!(node.inputs.get("a"), Some(&source));
        graph.validate().unwrap();
    }

    #[test]
    fn explicit_suggestion_connects_the_first_compatible_later_socket() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        // A normal category click still does not implicitly connect Number to Move.
        assert!(!first_input_accepts(NodeKind::Move, DataType::Number));
        let picks = suggestions(Some(DataType::Number), &[NodeKind::Move], &[], &[], None, 1);
        assert_eq!(picks, [NodeKind::Move]);
        let target = add_suggested(&mut graph, source, picks[0]).unwrap();
        let inputs = &graph.node(target).unwrap().inputs;
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs.get("x"), Some(&source));
        assert!(!inputs.contains_key("geometry"));
        graph.validate().unwrap();
    }

    #[test]
    fn shelf_widths_keep_complete_tiles_when_space_permits() {
        for available in [172., 180., 200., 320., 1000., 2000.] {
            let (tools, suggestions) = shelf_widths(available);
            assert!(tools >= BUTTON_W && suggestions >= BUTTON_W);
            assert!(suggestions <= SUGGESTION_WIDTH);
            assert!((tools + suggestions + 24. - available).abs() < 0.01);
        }
        let (tools, suggestions) = shelf_widths(50.);
        assert!(tools >= 0. && suggestions >= 0.);
    }

    #[test]
    fn cached_shelf_catalog_preserves_public_order_and_membership() {
        let expected = group_by_category(&NodeKind::library());
        assert_eq!(
            categories(),
            expected.iter().map(|(name, _)| *name).collect::<Vec<_>>()
        );
        for (name, kinds) in expected {
            assert_eq!(kinds_in(name), kinds);
        }
        assert!(kinds_in("存在しないカテゴリ").is_empty());
    }

    #[test]
    fn tab_reveals_clipped_shelf_tool_before_enter_activates_it() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        theme::set_reduce_motion(&ctx, true);
        let mut shelf = shelf_for_space_test();
        shelf.tab = Tab::Recent;
        shelf.set_recommendations(false);
        let recent = [NodeKind::Box, NodeKind::Circle, NodeKind::Move];
        let mut frame = |events| {
            let mut action = None;
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(230., 380.))),
                    events,
                    ..Default::default()
                },
                |ctx| action = shelf.show(ctx, &recent, None, None, None),
            );
            (action, shelf.tool_rects.clone())
        };
        frame(vec![]);
        frame(vec![]);
        let (_, buttons) = frame(vec![]);
        assert_eq!(buttons.len(), 3);
        assert_eq!(
            (buttons[0].0, buttons[1].0),
            (NodeKind::Box, NodeKind::Circle)
        );
        let fully_visible_x = |rect: Rect, clip: Rect| {
            rect.top().max(clip.top()) < rect.bottom().min(clip.bottom())
                && rect.left() >= clip.left() - 0.5
                && rect.right() <= clip.right() + 0.5
        };
        assert!(
            buttons[0].3.contains(buttons[0].2.center()),
            "first shelf tool center must be visible: {:?}",
            buttons[0]
        );
        assert!(
            !fully_visible_x(buttons[1].2, buttons[1].3),
            "precondition: second tool initially clipped on x: {:?}",
            buttons[1]
        );
        let (before, next) = (buttons[0].1, buttons[1].1);
        ctx.memory_mut(|m| m.request_focus(before));
        frame(vec![]);
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(frame(vec![key(egui::Key::Tab, true)]).0.is_none());
        frame(vec![key(egui::Key::Tab, false)]);
        let (_, after) = frame(vec![]);
        assert!(
            ctx.memory(|m| m.has_focus(next)),
            "actual Tab must focus Circle"
        );
        assert!(
            fully_visible_x(after[1].2, after[1].3),
            "focused shelf tool stayed clipped: {:?}",
            after[1]
        );
        assert!(matches!(
            frame(vec![key(egui::Key::Enter, true)]).0,
            Some(ShelfAction::Add(NodeKind::Circle))
        ));
        assert!(frame(vec![key(egui::Key::Enter, false)]).0.is_none());
    }

    #[test]
    fn shelf_held_enter_and_space_do_not_add_a_second_copy() {
        for activation in [egui::Key::Enter, egui::Key::Space] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut shelf = shelf_for_space_test();
            shelf.tab = Tab::Recent;
            shelf.set_recommendations(false);
            let mut frame = |events| {
                let mut action = None;
                let mut repeat = None;
                let _ = ctx.run(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 380.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        repeat = ctx.input(|input| {
                            input.events.iter().find_map(|event| match event {
                                egui::Event::Key {
                                    key,
                                    pressed: true,
                                    repeat,
                                    ..
                                } if *key == activation => Some(*repeat),
                                _ => None,
                            })
                        });
                        action = shelf.show(ctx, &[NodeKind::Circle], None, None, None);
                    },
                );
                (action, shelf.tool_rects.clone(), repeat)
            };
            frame(vec![]);
            let (_, cards, _) = frame(vec![]);
            let (_, id, rect, clip) = cards[0];
            assert!(tool_revealed(clip, rect));
            ctx.memory_mut(|m| m.request_focus(id));
            frame(vec![]);
            let key = |pressed| egui::Event::Key {
                key: activation,
                physical_key: Some(activation),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let (action, _, repeat) = frame(vec![key(true)]);
            assert_eq!(repeat, Some(false));
            assert!(matches!(action, Some(ShelfAction::Add(NodeKind::Circle))));
            let (action, _, repeat) = frame(vec![key(true)]);
            assert_eq!(
                repeat,
                Some(true),
                "egui must decode a key already down as repeated"
            );
            assert!(
                action.is_none(),
                "held shelf activation added another node: {activation:?}"
            );
            assert!(frame(vec![key(false)]).0.is_none());
            let (action, _, repeat) = frame(vec![key(true)]);
            assert_eq!(repeat, Some(false));
            assert!(matches!(action, Some(ShelfAction::Add(NodeKind::Circle))));
        }
    }

    #[test]
    fn ultra_narrow_shelf_channels_keep_first_and_last_visible_tools_usable() {
        let rect = |left, right| Rect::from_min_max(Pos2::new(left, 0.), Pos2::new(right, 66.));
        let tool = rect(0., 74.);
        assert!(tool_revealed(rect(0., 20.), tool));
        assert!(tool_revealed(rect(54., 74.), tool));
        assert!(!tool_revealed(rect(73., 93.), tool));
        assert!(!tool_revealed(rect(75., 95.), tool));
        assert!(!tool_revealed(rect(0., 0.), tool));
    }

    #[test]
    fn shelf_icon_accepts_keyboard_activation_after_focus() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let frame = |events: Vec<egui::Event>, request_focus: bool| {
            let mut state = (false, false);
            let mut toggled = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(500., 300.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let response = icon_button(ui, NodeKind::Move, false, None, &mut toggled);
                        if request_focus {
                            response.request_focus();
                        }
                        state = (response.has_focus(), response.clicked());
                    });
                },
            );
            state
        };
        frame(vec![], true);
        assert_eq!(frame(vec![], false), (true, false));
        assert_eq!(
            frame(
                vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: Some(egui::Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                false,
            ),
            (true, true)
        );
    }

    #[test]
    fn long_japanese_and_english_shelf_labels_are_bounded_at_high_dpi() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        for dpr in [1., 1.5, 2., 3.] {
            let mut raw = egui::RawInput::default();
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpr);
            let _ = ctx.run(raw, |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                for label in [
                    "非常に長い日本語ノードの名前を省略して表示するための回帰テスト",
                    "ExtremelyLongUnbrokenGrasshopperComponentNameForTheShelf",
                ] {
                    let galley = painter.layout_job(shelf_label_job(label, BUTTON_W - 6.));
                    assert!(!galley.rows.is_empty());
                    assert!(galley.rows.len() <= 2, "{label}: dpr={dpr}");
                    assert!(galley.size().x <= BUTTON_W - 5., "{label}: dpr={dpr}");
                }
            });
        }
    }

    #[test]
    fn favourites_toggle_on_and_off() {
        let mut list = Vec::new();
        toggle_favorite(&mut list, NodeKind::Box);
        assert_eq!(list, vec![NodeKind::Box]);
        toggle_favorite(&mut list, NodeKind::Box);
        assert!(list.is_empty());
    }

    #[test]
    fn favourites_remove_all_duplicates_and_keep_registration_order() {
        let mut list = vec![NodeKind::Box, NodeKind::Circle, NodeKind::Box];
        toggle_favorite(&mut list, NodeKind::Box);
        assert_eq!(list, vec![NodeKind::Circle]);
        toggle_favorite(&mut list, NodeKind::Box);
        assert_eq!(list, vec![NodeKind::Circle, NodeKind::Box]);
    }

    #[test]
    fn recent_tab_uses_newest_first_and_adds_the_clicked_kind() {
        let mut browse = ShelfBrowse::new();
        browse.recent = vec![NodeKind::Box, NodeKind::Circle];
        let frame = browse.steady();
        let tab = shelf_label(&frame, "最近使ったノード", 12.).unwrap();
        assert!(browse.click(tab).is_none());
        assert_eq!(browse.shelf.tab, Tab::Recent);
        let frame = browse.steady();
        let first = shelf_label(&frame, NodeKind::Box.spec().label, 10.5).unwrap();
        let second = shelf_label(&frame, NodeKind::Circle.spec().label, 10.5).unwrap();
        assert!(first.x < second.x);
        assert!(matches!(
            browse.click(second),
            Some(ShelfAction::Add(NodeKind::Circle))
        ));
    }

    #[test]
    fn failed_list_save_retries_latest_state_and_only_commits_success() {
        let mut persistence = ListPersistence::new(vec![], vec![]);
        let now = Instant::now();
        let favorites = [NodeKind::Box];
        let recent = [NodeKind::Circle];
        assert_eq!(
            persistence.flush(&favorites, &recent, now, false, |_, _| Err("disk".into())),
            Some("disk".into())
        );
        assert_eq!(persistence.retry_delay(now), Some(LIST_RETRY_DELAY));
        assert_eq!(
            persistence.flush(&favorites, &recent, now, false, |_, _| panic!("too early")),
            None
        );
        let newer = [NodeKind::Circle, NodeKind::Box];
        let retry = now + LIST_RETRY_DELAY;
        assert_eq!(
            persistence.flush(&newer, &recent, retry, false, |f, r| {
                assert_eq!(f, &newer);
                assert_eq!(r, &recent);
                Ok(())
            }),
            None
        );
        assert_eq!(persistence.retry_delay(retry), None);
        assert_eq!(
            persistence.flush(&newer, &recent, retry, false, |_, _| panic!(
                "already saved"
            )),
            None
        );
    }

    #[test]
    fn forced_flush_ignores_backoff_and_reverting_cancels_pending_retry() {
        let mut persistence = ListPersistence::new(vec![NodeKind::Box], vec![]);
        let now = Instant::now();
        let changed = [NodeKind::Circle];
        assert!(
            persistence
                .flush(&changed, &[], now, false, |_, _| Err("disk".into()))
                .is_some()
        );
        assert!(
            persistence
                .flush(&changed, &[], now, true, |_, _| Err("close".into()))
                .is_some()
        );
        assert_eq!(
            persistence.flush(&[NodeKind::Box], &[], now, false, |_, _| {
                panic!("back to the saved state")
            }),
            None
        );
        assert_eq!(persistence.retry_delay(now), None);
    }

    #[test]
    fn favourites_and_recent_survive_a_text_round_trip() {
        let all = NodeKind::all().to_vec();
        assert_eq!(parse_kinds(&format_kinds(&all)), all);
        assert_eq!(
            parse_kinds("box, nope,box,,scale_xyz"),
            vec![NodeKind::Box, NodeKind::ScaleXyz]
        );
        assert_eq!(
            format_kinds(&[NodeKind::LinearArray, NodeKind::Box]),
            "linear_array,box"
        );
    }

    #[test]
    fn recent_list_restores_newest_first() {
        let recent = recent_from_saved(&[NodeKind::Box, NodeKind::Twist]);
        assert_eq!(
            recent.kinds().to_vec(),
            vec![NodeKind::Box, NodeKind::Twist]
        );
    }

    #[test]
    fn hover_text_lists_inputs_then_output() {
        assert_eq!(describe_io(NodeKind::Add), "入力: A・B → 出力: 数値");
    }
}
