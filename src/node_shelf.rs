//! Node shelf: a strip above the canvas with category tabs and icon buttons, a ★ tab for
//! favourites, "おすすめ次のノード" for the selected node, and drag-to-place.
//!
//! Everything is driven by `NodeKind::all()` and `spec().category`, so node kinds and
//! categories added elsewhere appear here without edits. The rules (grouping, the
//! DataType filter for suggestions, the favourites file format) are plain functions with
//! unit tests. The drawing code is at the bottom of the file.

use crate::{node_icons, theme, ui_polish};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, RichText, Sense};
use nodes::model::{DataType, Graph, NodeId, NodeKind};
use std::collections::BTreeMap;
use std::sync::OnceLock;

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

// Use one pitch for both scrolling groups. Share spare pixels across the
// complete tiles instead of exposing a fragment of the next name at rest.
fn shelf_grid(available: f32, gap: f32) -> (f32, f32, f32) {
    let (tools, reserved) = shelf_widths(available);
    let span = tools + reserved + 2. * gap;
    let slots = (span / (BUTTON_W + gap)).floor();
    if slots < 2. {
        return (tools, reserved, BUTTON_W);
    }
    let pitch = span / slots;
    let suggested = ((reserved + gap) / (BUTTON_W + gap))
        .floor()
        .clamp(1., slots - 1.);
    (
        (slots - suggested) * pitch - gap,
        suggested * pitch - gap,
        pitch - gap,
    )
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
            | SurfaceClosestPoint
            | SurfaceGaussianCurvature
            | SurfaceMeanCurvature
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
            | CurveInsertKnot | SurfaceInsertKnot | BrepMove | BrepUnion | BrepIntersection
            | BrepDifference | BrepOffset => Self::Transform,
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
    match favorites.iter().position(|k| *k == kind) {
        Some(index) => {
            favorites.remove(index);
        }
        None => favorites.push(kind),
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

/// Favourites and recent nodes from the settings file (both empty when nothing is saved).
pub fn load_lists_from(settings: &ui_polish::SettingsSnapshot) -> (Vec<NodeKind>, Vec<NodeKind>) {
    let read = |key: &str| {
        settings
            .get(key)
            .map(|text| parse_kinds(&text))
            .unwrap_or_default()
    };
    (read(FAVORITES_KEY), read(RECENT_KEY))
}

/// Saves both lists into the settings file, keeping the other settings lines.
pub fn save_lists(favorites: &[NodeKind], recent: &[NodeKind]) -> Result<(), String> {
    ui_polish::save_setting_lines(&[
        &format!("{FAVORITES_KEY}={}", format_kinds(favorites)),
        &format!("{RECENT_KEY}={}", format_kinds(recent)),
    ])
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
    Category(&'static str),
}

/// What the shelf asks the app to do this frame.
pub enum ShelfAction {
    /// Click on a button. The app connects it to the selected node when the types match.
    Add(NodeKind),
    /// Click on a suggestion: added after the source node and connected to it.
    Suggest(NodeId, NodeKind),
    /// Released over the canvas at this screen position.
    Place(NodeKind, Pos2),
}

/// Shelf state: the open tab, favourites, a button being dragged, and Space-tap state.
pub struct Shelf {
    tab: Tab,
    favorites: Vec<NodeKind>,
    usage: Usage,
    // Kind and last frame in which the shelf actually observed the gesture.
    drag: Option<(NodeKind, u64)>,
    /// Space went down over the canvas and no pointer press has happened since.
    space_armed_frame: Option<u64>,
}

// Keep the two groups on a single baseline whenever a heading fits beside the tabs.
fn inline_shelf(ctx: &egui::Context) -> bool {
    ctx.available_rect().width() >= 520.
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
            space_armed_frame: None,
        }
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
        let mut action: Option<ShelfAction> = None;
        let mut toggled: Option<NodeKind> = None;
        let tabs: Vec<Tab> = std::iter::once(Tab::Favorites)
            .chain(categories().into_iter().map(Tab::Category))
            .collect();
        let inline = inline_shelf(ctx);
        let compact = inline && ctx.content_rect().height() <= 640.;
        egui::TopBottomPanel::top("shelf")
            .frame(
                egui::Frame::new()
                    .fill(theme::toolbar_bg())
                    .inner_margin(egui::Margin::symmetric(14, if compact { 4 } else { 8 })),
            )
            .show(ctx, |ui| {
                let available = ui.available_width();
                let (width, reserved, tile_width) = if inline {
                    shelf_grid(available, ui.spacing().item_spacing.x)
                } else {
                    let (width, reserved) = shelf_widths(available);
                    (width, reserved, BUTTON_W)
                };
                let caption = match selected {
                    Some((_, output)) => format!("接続候補 · {}", output.label()),
                    None => "よく使うノード・作業候補".to_owned(),
                };
                let tab_strip = |ui: &mut egui::Ui, width: f32| {
                    egui::ScrollArea::horizontal()
                        .animated(false)
                        .id_salt("shelf_tabs")
                        .max_width(width)
                        .auto_shrink([!inline, true])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if compact {
                                    ui.spacing_mut().button_padding.x = 5.;
                                    ui.spacing_mut().item_spacing.x = 4.;
                                }
                                ui.visuals_mut().selection.bg_fill =
                                    theme::teal().gamma_multiply(0.10);
                                for tab in tabs {
                                    let text = match tab {
                                        Tab::Favorites => "★ お気に入り".to_owned(),
                                        Tab::Category(name) => name.to_owned(),
                                    };
                                    let current = self.tab == tab;
                                    let label = RichText::new(text).size(12.).color(if current {
                                        theme::ink()
                                    } else {
                                        theme::muted()
                                    });
                                    let r = ui.selectable_label(current, label);
                                    if current {
                                        let bottom = r.rect.bottom() - 2.;
                                        ui.painter().hline(
                                            r.rect.shrink(5.).x_range(),
                                            bottom,
                                            egui::Stroke::new(2_f32, theme::teal()),
                                        );
                                    }
                                    if r.has_focus() {
                                        ui.painter().rect_stroke(
                                            r.rect.shrink(0.5),
                                            5,
                                            (1.5, theme::teal()),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if shelf_activated(ui, &r) {
                                        self.tab = tab;
                                    }
                                }
                            });
                        });
                };
                if inline {
                    // Keep compact category reach while aligning the recommendation
                    // heading with its own row on wider screens.
                    ui.horizontal(|ui| {
                        if available >= 980. {
                            tab_strip(ui, width);
                            ui.separator();
                        } else {
                            tab_strip(ui, available - 166.);
                            ui.add_space(6.);
                        }
                        let title =
                            if self.usage.enabled && (selected.is_some() || available >= 980.) {
                                caption.as_str()
                            } else {
                                "おすすめ"
                            };
                        ui.label(theme::small(title).strong());
                    });
                } else {
                    tab_strip(ui, ui.available_width());
                    ui.add_space(6.);
                }
                let kinds = match self.tab {
                    Tab::Favorites => self.favorites.clone(),
                    Tab::Category(name) => kinds_in(name),
                };
                ui.horizontal(|ui| {
                    // Reserve a separate region even when recommendations are
                    // disabled, so ordinary shelf buttons do not jump.
                    egui::ScrollArea::horizontal()
                        .animated(false)
                        .id_salt(("shelf_tools", self.tab))
                        .max_width(width)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            // A nested horizontal row is centred inside its parent's
                            // minimum: setting it twice inserts a phantom half-row.
                            if !inline || kinds.is_empty() {
                                ui.set_min_height(BUTTON_H);
                            }
                            if kinds.is_empty() {
                                ui.label(theme::small("右クリックで★を付けると、ここに並びます"));
                            }
                            self.button_row(
                                ui,
                                &kinds,
                                tile_width,
                                None,
                                &mut action,
                                &mut toggled,
                            );
                        });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_max_width(reserved);
                        ui.set_min_width(reserved);
                        ui.set_min_height(if inline { BUTTON_H } else { BUTTON_H + 36. });
                        if !inline {
                            ui.label(RichText::new("おすすめ").size(11.5).strong());
                        }
                        if !self.usage.enabled {
                            ui.label(theme::small("無効（表示メニューで設定）"));
                            return;
                        }
                        if !inline {
                            ui.label(theme::small(caption));
                        }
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
                                .animated(false)
                                .id_salt("shelf_recommendations")
                                .max_width(reserved)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    self.button_row(
                                        ui,
                                        &picks,
                                        tile_width,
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
            && frame.saturating_sub(last_seen) <= 1
        {
            let (interrupted, released_at, dragging, pointer) = ctx.input(|input| {
                let interrupted = !input.focused
                    || input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(false)));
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
                        action = Some(ShelfAction::Place(kind, pos));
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
        tile_width: f32,
        from: Option<(NodeId, DataType)>,
        action: &mut Option<ShelfAction>,
        toggled: &mut Option<NodeKind>,
    ) {
        ui.horizontal(|ui| {
            for &kind in kinds {
                let response = ui
                    .push_id((from.map(|(id, _)| id), kind as usize), |ui| {
                        icon_button(
                            ui,
                            kind,
                            tile_width,
                            self.is_favorite(kind),
                            from.map(|(_, output)| output),
                            toggled,
                        )
                    })
                    .inner;
                if response.drag_started_by(egui::PointerButton::Primary) {
                    self.drag = Some((kind, ui.ctx().cumulative_frame_nr()));
                }
                if shelf_activated(ui, &response) && action.is_none() {
                    *action = Some(match from {
                        Some((source, _)) => ShelfAction::Suggest(source, kind),
                        None => ShelfAction::Add(kind),
                    });
                }
            }
        });
    }
}

// Horizontally clipped widgets are still in egui's Tab order. Reveal on focus
// changes, not every frame: the pointer must be free to scroll away. The
// first key press on a hidden item only reveals it, even if the key is held.
fn shelf_activated(ui: &egui::Ui, response: &egui::Response) -> bool {
    if response.clicked_by(egui::PointerButton::Primary) {
        return true;
    }
    let activate = response.clicked()
        && !ui.input(|i| {
            i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::Enter | egui::Key::Space,
                        pressed: true,
                        repeat: true,
                        ..
                    }
                )
            })
        });
    if (activate || response.gained_focus()) && !ui.clip_rect().contains_rect(response.rect) {
        if !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            response.scroll_to_me(None);
        }
        return false;
    }
    activate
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
    job.halign = egui::Align::Center;
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job
}

fn shelf_label_galley(
    painter: &egui::Painter,
    label: &str,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let layout = |width| painter.layout_job(shelf_label_job(label, width));
    let name = layout(width);
    let suffix_start = || {
        if label.ends_with('）') {
            label.rfind('（')
        } else {
            // Keep operation names intact even after a katakana stem (ソリッド).
            ["オフセット", "フィレット", "面取り"]
                .into_iter()
                .find_map(|suffix| label.strip_suffix(suffix))
                .map(str::len)
        }
    };
    if !name.elided
        && let [first, _] = name.rows.as_slice()
        && let Some(at) = suffix_start()
        && at > 0
        && label[..at].chars().count() < first.glyphs.len()
    {
        // A full row of leading space wraps the suffix as a section.
        // egui drops that space at the break, leaving the original text intact.
        let mut job = shelf_label_job(&label[..at], width);
        job.append(&label[at..], width, job.sections[0].format.clone());
        let paired = painter.layout_job(job);
        if !paired.elided {
            return paired;
        }
    }
    // Keep a final two-kanji word together (任意平面へ / 投影).
    // Rewrap at the measured boundary without inserting a newline into the name.
    let kanji = |c: char| ('一'..='\u{9fff}').contains(&c);
    if !name.elided
        && let [top, bottom] = name.rows.as_slice()
        && let [last] = bottom.glyphs.as_slice()
        && let [.., prefix, first] = top.glyphs.as_slice()
        && kanji(last.chr)
        && kanji(first.chr)
        && !kanji(prefix.chr)
    {
        let paired = layout(prefix.max_x());
        if !paired.elided {
            return paired;
        }
    }
    name
}

/// One icon button: the icon, the Japanese name under it, a ★ mark when it is a favourite.
/// Hover shows the description and the inputs → output. The right-click menu toggles ★.
fn icon_button(
    ui: &mut egui::Ui,
    kind: NodeKind,
    tile_width: f32,
    favorite: bool,
    source_type: Option<DataType>,
    toggled: &mut Option<NodeKind>,
) -> egui::Response {
    let spec = kind.spec();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(tile_width, BUTTON_H), Sense::click_and_drag());
    // Keep widget allocation/interaction for stable scrolling and drag IDs,
    // but do not construct icons and text for fully clipped shelf cards.
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || response.has_focus();
        let color = if hot || source_type.is_some() {
            theme::teal()
        } else {
            theme::ink()
        };
        let fill = if hot {
            theme::teal().gamma_multiply(0.12)
        } else {
            theme::card_bg()
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 6, fill);
        let icon = Rect::from_center_size(
            rect.center_top() + egui::vec2(0., 19.),
            egui::vec2(ICON, ICON),
        );
        node_icons::paint(painter, icon, kind, spec.category, color);
        let label_rect = Rect::from_min_max(
            rect.left_top() + egui::vec2(3., 32.),
            rect.right_bottom() - egui::vec2(3., 2.),
        );
        let name = shelf_label_galley(painter, spec.label, label_rect.width());
        painter.with_clip_rect(label_rect).galley(
            label_rect.center() - name.rect.center().to_vec2(),
            name,
            theme::ink(),
        );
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
                6,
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
            space_armed_frame: None,
        }
    }

    struct ShelfBrowse {
        ctx: egui::Context,
        shelf: Shelf,
    }
    impl ShelfBrowse {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut shelf = shelf_for_space_test();
            shelf.favorites = NodeKind::all().iter().copied().take(38).collect();
            shelf.tab = Tab::Favorites;
            shelf.usage.enabled = false;
            Self { ctx, shelf }
        }
        fn frame(&mut self, events: Vec<egui::Event>) -> (egui::FullOutput, Option<ShelfAction>) {
            let mut action = None;
            let frame = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 700.))),
                    events,
                    ..Default::default()
                },
                |ctx| action = self.shelf.show(ctx, &[], None, None, None),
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
    fn shelf_reveals_keyboard_focus_without_pinning_scroll_or_adding_hidden_nodes() {
        for (width, dpi) in [(480., 1.5), (480., 2.), (800., 1.5), (800., 2.)] {
            let mut b = ShelfBrowse::new();
            let kind = b.shelf.favorites[12];
            let name = kind.spec().label;
            let frame = |b: &mut ShelfBrowse, events| {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 540.))),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(dpi);
                let mut action = None;
                let output = b.ctx.run(input, |ctx| {
                    action = b.shelf.show(ctx, &[], None, None, None)
                });
                (output, action)
            };
            let key = |key, pressed| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let tab = egui::Key::Tab;
            for _ in 0..4 {
                frame(&mut b, vec![]);
            }
            assert!(shelf_label(&frame(&mut b, vec![]).0, name, 10.5).is_none());
            for _ in 0..categories().len() + 20 {
                let (o, action) = frame(&mut b, vec![key(tab, true), key(tab, false)]);
                assert!(action.is_none());
                if o.platform_output
                    .events
                    .iter()
                    .any(|e| e.widget_info().label.as_deref() == Some(name))
                {
                    break;
                }
            }
            let pos = shelf_label(&frame(&mut b, vec![]).0, name, 10.5).expect("Tab reveals tile");
            assert_eq!(b.ctx.pixels_per_point(), dpi);
            frame(&mut b, vec![egui::Event::PointerMoved(pos)]);
            frame(
                &mut b,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(1200., 0.),
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            for _ in 0..25 {
                frame(&mut b, vec![]);
            }
            assert!(shelf_label(&frame(&mut b, vec![]).0, name, 10.5).is_none());
            let enter = egui::Key::Enter;
            assert!(frame(&mut b, vec![key(enter, true)]).1.is_none());
            let (revealed, repeat) = frame(&mut b, vec![key(enter, true)]);
            assert!(shelf_label(&revealed, name, 10.5).is_some());
            assert!(repeat.is_none());
            assert!(frame(&mut b, vec![key(enter, false)]).1.is_none());
            assert!(
                matches!(frame(&mut b, vec![key(enter, true)]).1, Some(ShelfAction::Add(k)) if k == kind)
            );
        }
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
                    placed = match shelf.show(ctx, &[], None, None, Some(canvas)) {
                        Some(ShelfAction::Place(NodeKind::Number, pos)) => Some(pos),
                        None => None,
                        _ => panic!("unexpected shelf action"),
                    };
                },
            );
            assert_eq!(placed, expected);
        }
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
                        let response =
                            icon_button(ui, NodeKind::Move, BUTTON_W, false, None, &mut toggled);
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
        for dpr in [1., 1.25, 1.5, 2., 3.] {
            let mut raw = egui::RawInput::default();
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpr);
            let _ = ctx.run(raw, |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                for (kind, suffix) in [
                    (NodeKind::ProjectPlane, "投影"),
                    (NodeKind::ExactCurveBrep, "交点"),
                    (NodeKind::ExactShell, "（中空化）"),
                    (NodeKind::ExactOffsetSelectedSurface, "オフセット"),
                    (NodeKind::ExactOffsetSolid, "オフセット"),
                    (NodeKind::ExactFilletChord, "フィレット"),
                    (NodeKind::ExactFilletEach, "フィレット"),
                    (NodeKind::ExactChamferAngle, "面取り"),
                ] {
                    let label = kind.spec().label;
                    let name = shelf_label_galley(&painter, label, BUTTON_W - 6.);
                    assert_eq!(name.text(), label);
                    assert!(!name.elided);
                    let tail: String = name.rows[1].glyphs.iter().map(|g| g.chr).collect();
                    assert_eq!(tail, suffix, "{label}: dpr={dpr}");
                }
                for label in [
                    "非常に長い日本語ノードの名前を省略して表示するための回帰テスト",
                    "ExtremelyLongUnbrokenGrasshopperComponentNameForTheShelf",
                ] {
                    let galley = shelf_label_galley(&painter, label, BUTTON_W - 6.);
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

    #[test]
    fn compact_shelf_keeps_the_header_and_both_rows_accessible_without_canvas_jumps() {
        for dpi in [1.5, 2.] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut shelf = shelf_for_space_test();
            shelf.tab = Tab::Category("数値");
            let mesh = Some((42, DataType::Mesh));
            let frame = |s: &mut Shelf, selected, events| {
                let mut raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 540.))),
                    focused: true,
                    events,
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(dpi);
                let mut action = None;
                let mut height = 0.;
                let output = ctx.run(raw, |ctx| {
                    let start = ctx.available_rect().top();
                    action = s.show(ctx, &[], selected, None, None);
                    height = ctx.available_rect().top() - start;
                });
                (output, action, height)
            };
            for _ in 0..4 {
                frame(&mut shelf, mesh, vec![]);
            }
            let (out, _, height) = frame(&mut shelf, mesh, vec![]);
            assert_eq!(ctx.pixels_per_point(), dpi);
            assert!(height <= 110., "shelf {height} pt at {dpi}×");
            for name in [
                "★ お気に入り",
                "精密曲面",
                "生成デザイン",
                "物理",
                "接続候補 · メッシュ",
            ] {
                let visible = out.shapes.iter().any(|s| {
                    let egui::Shape::Text(t) = &s.shape else {
                        return false;
                    };
                    t.galley.text() == name
                        && s.clip_rect
                            .contains_rect(Rect::from_min_size(t.pos, t.galley.size()))
                });
                assert!(visible, "clipped {name} at {dpi}×");
            }
            let tile = shelf_label(&out, "数値", 10.5).unwrap();
            let target = shelf_label(&out, "移動", 10.5).unwrap();
            assert!((tile.y - target.y).abs() < 1.);
            for enabled in [false, true] {
                shelf.usage.enabled = enabled;
                let (other, _, h) = frame(&mut shelf, None, vec![]);
                assert_eq!(height, h);
                assert_eq!(shelf_label(&other, "数値", 10.5), Some(tile));
            }
            frame(&mut shelf, mesh, vec![egui::Event::PointerMoved(target)]);
            frame(&mut shelf, mesh, vec![primary_button(target, true)]);
            assert!(matches!(
                frame(&mut shelf, mesh, vec![primary_button(target, false)]).1,
                Some(ShelfAction::Suggest(42, NodeKind::Move))
            ));

            // Focusing a category beyond the clip must reveal it before Enter.
            let key = |key| {
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec()
            };
            let last = *categories().last().unwrap();
            assert!(shelf_label(&out, last, 12.).is_none());
            for _ in 0..categories().len() + 4 {
                let (o, act, _) = frame(&mut shelf, mesh, key(egui::Key::Tab));
                assert!(act.is_none());
                if o.platform_output
                    .events
                    .iter()
                    .any(|event| event.widget_info().label.as_deref() == Some(last))
                {
                    break;
                }
            }
            for _ in 0..20 {
                frame(&mut shelf, mesh, vec![]);
            }
            let (focused, _, _) = frame(&mut shelf, mesh, vec![]);
            assert!(shelf_label(&focused, last, 12.).is_some());
            assert!(frame(&mut shelf, mesh, key(egui::Key::Enter)).1.is_none());
            assert_eq!(shelf.tab, Tab::Category(last));
        }
    }

    #[test]
    fn shelf_centres_complete_tiles_and_marks_the_active_category_at_high_dpi() {
        for mode in [theme::Mode::Melt, theme::Mode::HighContrast] {
            for dpi in [1.5, 2.] {
                for (w, h, limit) in [(800., 540., 110.), (1280., 800., 118.)] {
                    let ctx = egui::Context::default();
                    theme::configure(&ctx, mode);
                    let mut shelf = shelf_for_space_test();
                    shelf.tab = Tab::Category("精密曲面");
                    let mut raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))),
                        ..Default::default()
                    };
                    raw.viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(dpi);
                    let mut frame = || {
                        ctx.run(raw.clone(), |ctx| {
                            assert!(
                                shelf
                                    .show(ctx, &[], Some((42, DataType::Mesh)), None, None)
                                    .is_none()
                            );
                            assert!(ctx.available_rect().top() <= limit);
                        })
                    };
                    frame();
                    let out = frame();
                    let tab = shelf_label(&out, "精密曲面", 12.).unwrap();
                    assert!(out.shapes.iter().any(|s| matches!(&s.shape,
                        egui::Shape::LineSegment {points: [a,b], stroke}
                            if a.x < tab.x && b.x > tab.x && a.y > tab.y && a.y < tab.y + 18.
                            && stroke.color == theme::teal() && stroke.width >= 2.
                    )));
                    let mut centres = vec![];
                    for s in &out.shapes {
                        if let egui::Shape::Text(t) = &s.shape
                            && t.galley
                                .job
                                .sections
                                .first()
                                .is_some_and(|a| a.format.font_id.size == 10.5)
                        {
                            let bounds = t.galley.rect.translate(t.pos.to_vec2());
                            assert!(
                                s.clip_rect.expand(0.5).contains_rect(bounds),
                                "{}",
                                t.galley.text()
                            );
                            assert!(bounds.center().distance(s.clip_rect.center()) < 1.);
                            centres.push(bounds.center().y);
                        }
                    }
                    assert!(centres.len() >= 9);
                    assert!(centres.iter().all(|y| (*y - centres[0]).abs() < 1.));
                }
            }
        }
    }
}
