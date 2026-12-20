#[path = "canvas_midpoint_insert.rs"]
mod midpoint_insert;

use crate::canvas_menu_placement;
use crate::canvas_touch::TouchGate;
use crate::data_view;
use crate::lock_visual;
use crate::melt;
use crate::theme;
use crate::ui_polish;
use eframe::egui::epaint::{RectShape, TessellationOptions, Tessellator};
use eframe::egui::{self, Align2, Color32, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use nodes::{
    annotations::{
        self, GROUP_COLORS, MAX_GROUP_DESCRIPTION_BYTES, MAX_GROUP_NAME_BYTES, MAX_NOTE_BYTES,
        MAX_NOTE_TITLE_BYTES,
    },
    cad_parameter_reference::{assign, supports},
    cad_scene::ObjectId,
    engine::Evaluation,
    model::{DataType, Graph, InputSpec, Node, NodeId, NodeKind},
    persistence::{MIN_CANVAS_ZOOM, Project},
};
use std::collections::{BTreeSet, HashMap};

#[path = "canvas_card_layout.rs"]
mod card_layout;
use card_layout::CardLayout;
#[path = "canvas_annotation_order.rs"]
mod annotation_order;
#[path = "canvas_evaluation_status.rs"]
mod evaluation_status;
#[path = "canvas_smart_edit.rs"]
mod smart_edit;
use evaluation_status::{EvaluationActivity, NodeEvaluationStatus};
#[path = "canvas_diagnostic_badge.rs"]
mod diagnostic_badge;

const WIDTH: f32 = 218.0;
const HEADER: f32 = 43.0;
const ROW: f32 = 28.0;
/// Size of a reroute dot, which is drawn small instead of as a full card.
const DOT_W: f32 = 34.0;
const DOT_H: f32 = 26.0;
/// Pointer rest before a port tooltip adds its declared output metadata.
const PORT_METADATA_REST_SECONDS: f32 = 0.1;
/// Snap grid in world units (the display lattice may show a coarser subset).
pub const GRID: f32 = 24.0;
/// How many numeric inputs of a card are drawn as sliders.
const CARD_SLIDERS: usize = 3;

#[path = "canvas_grid.rs"]
mod background_grid;
#[path = "canvas_grid_layout.rs"]
mod grid_layout;

const EXTRACT_POINT_COORDINATES: &str = "X・Y・Z 座標を取り出す";
const POINT_COORDINATE_NAMES: [&str; 3] = ["X 座標", "Y 座標", "Z 座標"];

#[derive(Clone, Copy)]
pub(crate) struct CoordinateIntent {
    pub(crate) source: NodeId,
    epoch: u64,
    requires_selection: bool,
    pub(crate) keyboard: bool,
}

#[derive(Clone, Copy)]
struct CadInputIntent {
    target: NodeId,
    key: &'static str,
    object: ObjectId,
    epoch: u64,
}

#[derive(Default)]
pub struct GraphCanvas {
    pub selected: BTreeSet<NodeId>,
    /// How wires that do not touch the selection are displayed (display only).
    pub wire_focus: WireFocus,
    pub connecting: Option<NodeId>,
    pub fit_requested: bool,
    pub fit_selection_requested: bool,
    /// The rect and camera of the last automatic fit. If the canvas rect
    /// changes on a later frame before anyone moves the camera (a window
    /// still settling its size or DPI right after opening), fit again so
    /// the whole graph stays in view instead of keeping a camera computed
    /// for a size the canvas never kept.
    fitted_view: Option<(Rect, [f32; 2], f32, bool)>,
    pub last_rect: Option<Rect>,
    preview_layer: Option<egui::LayerId>,
    /// 格子に吸着: nodes snap to the grid when a drag ends.
    pub snap: bool,
    /// Session-local grid spacing; None preserves the legacy 24-unit default.
    grid_step: Option<u16>,
    /// Hide the navigation overlay when editing dense graphs.
    pub hide_minimap: bool,
    /// Hide the faint dot grid.
    pub hide_grid: bool,
    dragging: Option<NodeId>,
    /// The card whose drag ended on this frame's release event, kept only
    /// until the smart wire-splice check at the end of the same frame.
    released_drag: Option<NodeId>,
    /// Last consumed screen position of the captured primary node drag.
    drag_pointer: Option<Pos2>,
    /// Middle-button navigation has its own pointer capture.
    middle_pan_pointer: Option<Pos2>,
    /// A wire was pulled out of an output port and the mouse button is still held.
    wire_drag: bool,
    rewire: Option<InputWireMove>,
    /// A cancelled primary press cannot start or finish another wire on release.
    wire_cancelled_until_release: bool,
    box_start: Option<Pos2>,
    box_base: BTreeSet<NodeId>,
    /// Note being edited in place, and whether its text box still needs focus.
    editing_note: Option<usize>,
    note_focus: bool,
    #[cfg(test)]
    note_title_widget: Option<(usize, Id, Rect, egui::LayerId)>,
    /// World position of the last right-click on the empty canvas.
    menu_at: [f32; 2],
    node_indices: NodeIndices,
    card_layout: CardLayout,
    wire_samples: WireSampleCache,
    hit_index: hit_index::HitIndex,
    minimap: Option<MinimapDrawing>,
    /// World-space grab offset during a primary minimap drag.
    minimap_drag_offset: Option<Vec2>,
    /// Transient live probe, cleared on project/history replacement.
    probe_source: Option<NodeId>,
    /// The one wire menu being shown, independent of current pointer hover.
    wire_menu: Option<Id>,
    /// A replacement project may reuse node IDs and port names.
    wire_menu_epoch: u64,
    keyboard_output_popup: Option<(NodeId, u64, Id)>,
    keyboard_zoom_start_focus_free: bool,
    space_pan_blocked_until_release: bool,
    touch_gate: TouchGate,
    keyboard_coordinate_focus: Option<Id>,
    // One-frame view of the existing application evaluation lifecycle.
    evaluation_activity: EvaluationActivity,
    /// Reused frame-local scratch; indexed by graph order, not serialized IDs.
    output_fanout: Vec<usize>,
}

#[derive(Default)]
struct NodeIndices {
    order: Vec<NodeId>,
    by_id: HashMap<NodeId, usize>,
}

impl NodeIndices {
    fn update(&mut self, nodes: &[Node]) {
        // The project can be replaced or reordered by undo/import outside the canvas.
        // Only IDs and their order matter for this index; numeric edits and pans reuse it.
        if self.order.len() == nodes.len()
            && self.order.iter().copied().eq(nodes.iter().map(|n| n.id))
        {
            return;
        }
        self.order.clear();
        self.by_id.clear();
        self.order.extend(nodes.iter().map(|node| node.id));
        self.by_id.extend(
            self.order
                .iter()
                .copied()
                .enumerate()
                .map(|(i, id)| (id, i)),
        );
    }

    fn get(&self, id: NodeId) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    fn count_source(&self, counts: &mut [usize], source: NodeId) -> Option<usize> {
        let index = self.get(source)?;
        counts[index] += 1;
        Some(index)
    }
}

#[path = "canvas_hit_index.rs"]
mod hit_index;

#[derive(Clone, Copy, PartialEq)]
struct MinimapNode {
    id: NodeId,
    position: [f32; 2],
    kind: NodeKind,
}

impl From<&Node> for MinimapNode {
    fn from(node: &Node) -> Self {
        Self {
            id: node.id,
            position: node.position,
            kind: node.kind,
        }
    }
}

struct MinimapDrawing {
    inner: Rect,
    dark: bool,
    pixels_per_point: f32,
    options: TessellationOptions,
    nodes: Vec<MinimapNode>,
    selected: BTreeSet<NodeId>,
    bounds: Rect,
    scale: f32,
    shape: Shape,
}

impl MinimapDrawing {
    /// Validate both the existing ID index and the drawing snapshot in one
    /// walk. Graph::nodes is public, so a revision or pointer alone cannot
    /// prove that a same-length edit (including undo/import) is unchanged.
    fn matches_indexed_nodes(&self, nodes: &[Node], order: &[NodeId]) -> bool {
        nodes.len() == self.nodes.len()
            && nodes.len() == order.len()
            && nodes
                .iter()
                .zip(&self.nodes)
                .zip(order)
                .all(|((node, expected), id)| {
                    expected.id == *id && MinimapNode::from(node) == *expected
                })
    }

    fn project(&self, point: Pos2) -> Pos2 {
        self.inner.center() + (point - self.bounds.center()) * self.scale
    }

    fn unproject(&self, point: Pos2) -> Pos2 {
        self.bounds.center() + (point - self.inner.center()) / self.scale
    }

    fn viewport(&self, canvas: Rect, pan: [f32; 2], zoom: f32) -> Rect {
        let a = to_world(canvas.min, canvas, pan, zoom);
        let b = to_world(canvas.max, canvas, pan, zoom);
        Rect::from_two_pos(self.project(a.into()), self.project(b.into()))
    }

    fn clamp_to_inner(&self, point: Pos2) -> Pos2 {
        egui::pos2(
            point.x.clamp(self.inner.min.x, self.inner.max.x),
            point.y.clamp(self.inner.min.y, self.inner.max.y),
        )
    }

    fn position_marker(&self, center: Pos2) -> (Pos2, bool) {
        if self.inner.contains(center) {
            (center, true)
        } else {
            let edge = self.inner.shrink(4.);
            (
                egui::pos2(
                    center.x.clamp(edge.min.x, edge.max.x),
                    center.y.clamp(edge.min.y, edge.max.y),
                ),
                false,
            )
        }
    }

    fn drag_offset(&self, origin: Pos2, canvas: Rect, pan: [f32; 2], zoom: f32) -> Vec2 {
        let view = self.viewport(canvas, pan, zoom);
        if view.contains(origin) && self.inner.contains(origin) {
            (view.center() - origin) / self.scale
        } else {
            Vec2::ZERO
        }
    }

    fn pan_for(&self, point: Pos2, offset: Vec2, canvas: Rect, zoom: f32) -> [f32; 2] {
        let world = self.unproject(self.clamp_to_inner(point)) + offset;
        let pan = canvas.size() / 2. - world.to_vec2() * zoom;
        [pan.x.clamp(-1e7, 1e7), pan.y.clamp(-1e7, 1e7)]
    }

    fn new(
        nodes: &[Node],
        selected: &BTreeSet<NodeId>,
        inner: Rect,
        dark: bool,
        pixels_per_point: f32,
        options: TessellationOptions,
    ) -> Option<Self> {
        let bounds = nodes.iter().fold(Rect::NOTHING, |bounds, node| {
            bounds.union(Rect::from_min_size(node.position.into(), node_size(node)))
        });
        if !bounds.is_positive() || inner.width() <= 4. || inner.height() <= 4. {
            return None;
        }
        // Leave room for the minimum-sized marker at either graph edge.
        let fit = inner.shrink(2.);
        let scale = (fit.width() / bounds.width()).min(fit.height() / bounds.height());
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        let mut drawing = Self {
            inner,
            dark,
            pixels_per_point,
            options,
            nodes: nodes.iter().map(MinimapNode::from).collect(),
            selected: selected.clone(),
            bounds,
            scale,
            shape: Shape::Noop,
        };
        // Cache the same rounded rectangles egui would tessellate on every pan.
        // These shapes only use the solid white texel, with no text or circle atlas.
        let mut tessellator = Tessellator::new(pixels_per_point, options, [1, 1], Vec::new());
        tessellator.set_clip_rect(inner);
        let mut mesh = egui::Mesh::default();
        for node in nodes {
            let full = node_size(node);
            let center = drawing.project(Pos2::from(node.position) + full / 2.);
            let size = egui::vec2((full.x * scale).max(1.), (full.y * scale).max(1.));
            let color = if selected.contains(&node.id) {
                theme::teal()
            } else {
                theme::category_color(node.kind.spec().category).gamma_multiply(0.65)
            };
            tessellator.tessellate_rect(
                &RectShape::filled(Rect::from_center_size(center, size), 1, color),
                &mut mesh,
            );
        }
        drawing.shape = Shape::mesh(mesh);
        Some(drawing)
    }
}

#[derive(Default)]
pub struct CanvasOutcome {
    pub add_at: Option<[f32; 2]>,
    pub error: Option<String>,
    pub duplicate: bool,
    pub delete: Option<NodeId>,
    /// Open the node dictionary on this kind.
    pub help: Option<NodeKind>,
    /// Open the node dictionary index.
    pub help_index: bool,
    /// Toggle 無効 (bypass) on the selection.
    pub toggle_off: bool,
    /// 「値として固定」 on the selection (uses the last finished output).
    pub bake: bool,
    /// 「固定を解除」 on the selection.
    pub unbake: bool,
    /// Make a group from the selection.
    pub group: bool,
    /// Open the 値を見る window for the selection.
    pub view_values: bool,
    /// Add an empty note at this world position.
    pub add_note_at: Option<[f32; 2]>,
    /// A wire was dropped on empty canvas: the source node and the world position.
    pub drop_wire: Option<(NodeId, [f32; 2])>,
    /// 「作品例を開く」 on the empty canvas.
    pub open_templates: bool,
    pub(crate) coordinates: Option<CoordinateIntent>,
}

/// Membership is edited from the empty-canvas menu, not by clicking a group
/// header (which would replace the selection). This also reaches groups that
/// have no live members and therefore no drawable rectangle.
fn group_membership_menu(ui: &mut egui::Ui, graph: &mut Graph, selected: &BTreeSet<NodeId>) {
    if graph.groups.is_empty() {
        return;
    }
    ui.menu_button("グループの所属ノードを編集", |ui| {
        ui.label("先にノードを選択してから追加・除外できます。");
        let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
        let selected: BTreeSet<_> = selected.intersection(&live).copied().collect();
        let mut action = None;
        egui::ScrollArea::vertical()
            .max_height(300.)
            .show(ui, |ui| {
                for (index, group) in graph.groups.iter().enumerate() {
                    let members: BTreeSet<_> = group
                        .nodes
                        .iter()
                        .copied()
                        .filter(|id| live.contains(id))
                        .collect();
                    let name = if group.name.is_empty() {
                        "グループ"
                    } else {
                        group.name.as_str()
                    };
                    ui.push_id(index, |ui| {
                        let short_name: String = name.chars().take(28).collect();
                        ui.label(format!(
                            "{}: {}（{} ノード）",
                            index + 1,
                            short_name,
                            members.len()
                        ))
                        .on_hover_text(name);
                        if ui
                            .add_enabled(
                                !selected.is_subset(&members),
                                egui::Button::new("選択ノードを追加"),
                            )
                            .clicked()
                        {
                            action = Some((index, Some(annotations::MembershipEdit::Add)));
                        }
                        if ui
                            .add_enabled(
                                !selected.is_disjoint(&members),
                                egui::Button::new("選択ノードを除外"),
                            )
                            .on_hover_text("最後のノードを除外するとグループだけ解除されます。")
                            .clicked()
                        {
                            action = Some((index, Some(annotations::MembershipEdit::Remove)));
                        }
                        if members.is_empty() && ui.button("空グループを削除").clicked() {
                            action = Some((index, None));
                        }
                        ui.separator();
                    });
                }
            });
        if let Some((index, edit)) = action {
            match edit {
                Some(edit) => {
                    annotations::edit_group_members(graph, index, &selected, edit);
                }
                None => {
                    annotations::delete_empty_group(graph, index);
                }
            }
            ui.close();
        }
    });
}

/// Screen rectangle of a group: the union of its live members plus a label band.
fn group_rect(p: &Project, indices: &NodeIndices, members: &[NodeId], rect: Rect) -> Option<Rect> {
    let mut bounds = Rect::NOTHING;
    for id in members {
        if let Some(index) = indices.get(*id) {
            let n = &p.graph.nodes[index];
            bounds = bounds.union(Rect::from_min_size(
                to_screen(n.position, rect, p.pan, p.zoom),
                node_size(n) * p.zoom,
            ));
        }
    }
    if !bounds.is_positive() {
        return None;
    }
    Some(pad_group_rect(bounds, p.zoom))
}

fn pad_group_rect(bounds: Rect, zoom: f32) -> Rect {
    let pad = 14. * zoom;
    Rect::from_min_max(
        bounds.min - egui::vec2(pad, pad + 24. * zoom),
        bounds.max + egui::vec2(pad, pad),
    )
}

struct GroupLayout {
    index: usize,
    members: Vec<NodeId>,
    mask: Vec<u64>,
    bounds: Rect,
}

/// A strict subset of live node IDs is a nested group. Equal or partially
/// overlapping sets are peers, not parent/child. Use dense masks indexed by
/// the current graph, never by the potentially sparse serialized NodeId.
/// The existing annotation membership is the only persisted source of truth.
fn group_layouts(p: &Project, indices: &NodeIndices, rect: Rect) -> Vec<GroupLayout> {
    let mut layouts = Vec::new();
    for (index, group) in p.graph.groups.iter().enumerate() {
        let mut mask = vec![0u64; p.graph.nodes.len().div_ceil(64)];
        let mut members = Vec::new();
        for &id in &group.nodes {
            if let Some(node_index) = indices.get(id) {
                let word = &mut mask[node_index / 64];
                let bit = 1u64 << (node_index % 64);
                if *word & bit == 0 {
                    *word |= bit;
                    members.push(id);
                }
            }
        }
        if let Some(bounds) = group_rect(p, indices, &members, rect) {
            layouts.push(GroupLayout {
                index,
                members,
                mask,
                bounds,
            });
        }
    }
    // Every child has fewer live members than its parent. Expand from the
    // inside out so a parent contains the child's entire label and border,
    // even when their underlying card bounds coincide on one edge.
    layouts.sort_by_key(|g| (g.members.len(), g.index));
    for outer in 0..layouts.len() {
        let (children, rest) = layouts.split_at_mut(outer);
        let parent = &mut rest[0];
        for child in children {
            if child.members.len() < parent.members.len()
                && child
                    .mask
                    .iter()
                    .zip(&parent.mask)
                    .all(|(&a, &b)| a & !b == 0)
            {
                parent.bounds = parent.bounds.union(pad_group_rect(child.bounds, p.zoom));
            }
        }
    }
    // Draw outer groups first; inner group bands remain independently
    // clickable. Peer groups with equal cardinality keep their saved order.
    layouts.sort_by_key(|g| (std::cmp::Reverse(g.members.len()), g.index));
    layouts
}

// Keep the folded label at the expanded group's header origin; no node moves.
fn annotation_group_rect(mut bounds: Rect, group: &annotations::Group, zoom: f32) -> Rect {
    if !group.description.is_empty() {
        bounds.min.y -= 22. * zoom;
    }
    if group.collapsed {
        return Rect::from_min_size(bounds.min, egui::vec2(260. * zoom, 24. * zoom));
    }
    bounds
}

const NOTE_WIDTH: f32 = 210.0;
fn note_fill() -> Color32 {
    theme::note_fill()
}

/// The existing card eye and node menu toggle exactly the same preview flag.
fn toggle_node_preview(node: &mut Node) {
    node.preview = !node.preview;
}

/// Keep the existing inline note editor inside the visible canvas. TextEdit
/// grows to fit multiline text; a bounded scroll area keeps the caret reachable
/// even when a Japanese paragraph is taller than the window.
fn note_text_editor(
    ui: &mut egui::Ui,
    text: &mut String,
    text_id: Id,
    viewport: Rect,
    zoom: f32,
    reset_scroll: bool,
) -> egui::scroll_area::ScrollAreaOutput<egui::Response> {
    ui.scope_builder(
        egui::UiBuilder::new()
            .id(("note_editor", text_id))
            .max_rect(viewport)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(viewport));
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("note_body")
                .max_height(viewport.height())
                .min_scrolled_height(0.)
                .auto_shrink([false, false])
                .scroll_source(egui::scroll_area::ScrollSource {
                    drag: false,
                    ..Default::default()
                });
            if reset_scroll {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show(ui, |ui| {
                let (response, committed) =
                    crate::app::ime_input::composition_text(ui, text_id, text, |ui, draft, id| {
                        ui.add(
                            egui::TextEdit::multiline(draft)
                                .id(id)
                                .font(FontId::proportional(12. * zoom))
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(3),
                        )
                    });
                if let Some(committed) = committed {
                    *text = committed;
                }
                response
            })
        },
    )
    .inner
}

fn height(node: &Node) -> f32 {
    if node.kind == NodeKind::Reroute {
        return DOT_H;
    }
    HEADER + ROW * node.kind.spec().inputs.len() as f32 + 27.0
}

fn node_size(node: &Node) -> Vec2 {
    if node.kind == NodeKind::Reroute {
        egui::vec2(DOT_W, DOT_H)
    } else {
        egui::vec2(WIDTH, height(node))
    }
}

/// A clipped text label cannot contribute pixels outside its existing clip.
/// Leave widget registration and the card overscan unchanged.
fn clipped_card_painter(painter: &egui::Painter, bounds: Rect) -> Option<egui::Painter> {
    painter
        .clip_rect()
        .intersects(bounds)
        .then(|| painter.with_clip_rect(bounds))
}

/// Selection is in logical screen points. Only a card with a nonzero visible
/// area can be hit; a zero-area drag is empty. Preserve inclusive card-edge
/// contact and partial overlap in either drag direction.
fn marquee_hits_card(selection: Rect, card: Rect, canvas: Rect) -> bool {
    let visible = card.intersect(canvas);
    selection.is_positive() && visible.is_positive() && selection.intersects(visible)
}

/// Title-only bounds in screen points. Keep the category dot on the left and
/// reserve the selected help button and preview button even when unselected,
/// so selecting a node does not change its visible title.
fn node_title_rect(pos: Pos2, zoom: f32) -> Rect {
    Rect::from_min_size(
        pos + egui::vec2(31., 2.) * zoom,
        egui::vec2(WIDTH - 31. - 49., 34.) * zoom,
    )
}

fn paint_node_title(
    painter: &egui::Painter,
    pos: Pos2,
    zoom: f32,
    name: &str,
    locked: bool,
    color: Color32,
) {
    let mut title = node_title_rect(pos, zoom);
    if locked {
        // Leave room for the value-lock glyph (lock_visual, centred at x=161).
        title.max.x = title.max.x.min(pos.x + 154. * zoom);
    }
    let mut job = egui::text::LayoutJob::simple(
        name.replace(['\r', '\n'], " "),
        FontId::proportional(13.5 * zoom),
        color,
        title.width(),
    );
    // Measure the actual proportional/CJK glyphs, not Unicode character count.
    // Allow long words to break and let egui reserve room for the ellipsis.
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = painter.layout_job(job);
    let origin = egui::pos2(title.left(), title.center().y - galley.size().y / 2.);
    painter.with_clip_rect(title).galley(origin, galley, color);
}

#[cfg(test)]
#[path = "canvas_title_tests.rs"]
mod title_tests;

fn parameter_number(
    ui: &mut egui::Ui,
    rect: Rect,
    node: NodeId,
    spec: &InputSpec,
    value: &mut f64,
    zoom: f32,
) -> egui::Response {
    let full_value = value.to_string();
    let is_default = spec
        .default
        .is_some_and(|default| default.to_bits() == value.to_bits());
    ui.scope_builder(
        egui::UiBuilder::new()
            // Auto IDs based on drawing order lose focus when cards are culled,
            // reordered, or a connection changes which inputs have sliders.
            .id(("canvas_parameter", node, spec.key))
            .max_rect(rect)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::TopDown,
            )),
        |ui| {
            // DragValue deliberately grows to fit its full precision string.
            // Clip painting AND hit testing so it cannot cover a card's ports.
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            ui.spacing_mut().interact_size = rect.size();
            ui.spacing_mut().button_padding = egui::vec2(2., 1.) * zoom;
            ui.style_mut().override_font_id = Some(FontId::proportional(10. * zoom));
            ui.style_mut().explanation_tooltips = false;
            // This helper is used only for unconnected inputs. Keep normal ink
            // while the value is hovered or receives keyboard input.
            let id = ui.next_auto_id();
            if is_default && !ui.rect_contains_pointer(rect) && !ui.memory(|mem| mem.has_focus(id))
            {
                ui.visuals_mut().override_text_color = Some(theme::muted());
            }
            ui.add(crate::app::parameter_drag_value(value, spec))
        },
    )
    .inner
    .on_hover_text(format!(
        "{}{full_value}\nクリックで直接入力 · ドラッグで調整",
        if is_default { "既定値: " } else { "" }
    ))
}

fn to_screen(world: [f32; 2], rect: Rect, pan: [f32; 2], zoom: f32) -> Pos2 {
    rect.min + egui::vec2(world[0] * zoom + pan[0], world[1] * zoom + pan[1])
}
fn to_world(screen: Pos2, rect: Rect, pan: [f32; 2], zoom: f32) -> [f32; 2] {
    let p = (screen - rect.min - egui::vec2(pan[0], pan[1])) / zoom;
    [p.x, p.y]
}
/// The last painted card wins when cards overlap; no graph state is changed.
fn hovered_preview_card(p: &Project, rect: Rect, point: Pos2) -> Option<NodeId> {
    if !rect.contains(point) {
        return None;
    }
    p.graph
        .nodes
        .iter()
        .rev()
        .find(|node| {
            Rect::from_min_size(
                to_screen(node.position, rect, p.pan, p.zoom),
                node_size(node) * p.zoom,
            )
            .contains(point)
        })
        .filter(|node| !node.off)
        .map(|node| node.id)
}

/// Check whether a sampled gesture point lies over a node card.
fn point_over_card(p: &Project, rect: Rect, point: Pos2) -> bool {
    card_contains(p, rect, point, 12., p.graph.nodes.iter())
}

fn card_contains<'a>(
    p: &Project,
    rect: Rect,
    point: Pos2,
    padding: f32,
    mut nodes: impl Iterator<Item = &'a Node>,
) -> bool {
    // Members of a collapsed group are not drawn and cannot be hit.
    let hidden = annotations::collapsed_members(&p.graph);
    nodes.any(|n| {
        !hidden.contains(&n.id)
            && Rect::from_min_size(
                to_screen(n.position, rect, p.pan, p.zoom),
                node_size(n) * p.zoom,
            )
            .expand(padding)
            .contains(point)
    })
}

// Measure from the actual painted card, not a separately transformed world
// endpoint. In particular, cancellation against a large pan must not shift the
// anchor off the card edge. Additional output rows need a correspondingly
// taller card; the ordinary canvas currently displays only the bottom row.
fn output_row_anchor(card: Rect, zoom: f32, row_from_bottom: usize) -> Pos2 {
    egui::pos2(
        card.right(),
        card.bottom() - (13. + ROW * row_from_bottom as f32) * zoom,
    )
}

// Reserve the bottom row for the output so the port cannot overlap an input
// slider or direct-entry field. Use the same anchor for wires and hit testing.
fn output_pos(n: &Node, rect: Rect, pan: [f32; 2], zoom: f32) -> Pos2 {
    let card = Rect::from_min_size(to_screen(n.position, rect, pan, zoom), node_size(n) * zoom);
    if n.kind == NodeKind::Reroute {
        return egui::pos2(card.right(), card.center().y);
    }
    output_row_anchor(card, zoom, 0)
}
fn input_pos(n: &Node, index: usize, rect: Rect, pan: [f32; 2], zoom: f32) -> Pos2 {
    if n.kind == NodeKind::Reroute {
        return to_screen([n.position[0], n.position[1] + DOT_H / 2.], rect, pan, zoom);
    }
    to_screen(
        [
            n.position[0],
            n.position[1] + HEADER + 14. + index as f32 * ROW,
        ],
        rect,
        pan,
        zoom,
    )
}

/// Remove every outgoing connection from one legacy primary output. Incoming
/// connections, other sources, and the node itself are left intact.
fn disconnect_output(graph: &mut Graph, source: NodeId) {
    for node in &mut graph.nodes {
        node.inputs.retain(|_, from| *from != source);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InputWireMove {
    from: NodeId,
    old_to: NodeId,
    old_key: &'static str,
}

impl InputWireMove {
    fn is_origin(self, to: NodeId, key: &str) -> bool {
        self.old_to == to && self.old_key == key
    }

    /// Never detach the old edge until the existing graph API has validated
    /// the new one. An occupied destination is not silently overwritten.
    fn commit(self, graph: &mut Graph, to: NodeId, key: &str) -> Result<(), String> {
        if graph
            .node(self.old_to)
            .and_then(|node| node.inputs.get(self.old_key))
            .copied()
            != Some(self.from)
        {
            return Err("元の配線が変更されました。".into());
        }
        if self.is_origin(to, key) {
            return Ok(());
        }
        if graph
            .node(to)
            .is_some_and(|node| node.inputs.contains_key(key))
        {
            return Err("接続済みの入力へは移動できません。".into());
        }
        graph.connect(self.from, to, key)?;
        graph.disconnect(self.old_to, self.old_key);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WireStatus {
    Compatible,
    TypeMismatch,
    Cycle,
    Fixed,
}

impl WireStatus {
    fn message(self) -> &'static str {
        match self {
            Self::Compatible => "接続できます",
            Self::TypeMismatch => "入力と出力の型が合いません。",
            Self::Cycle => "循環する接続はできません。",
            Self::Fixed => "固定中のノードには接続できません。先に「固定を解除」してください。",
        }
    }
}

/// All ancestors of the output, including itself, and live remote senders whose
/// publication would feed back into these ancestors after a new connection.
/// Walk once per active frame, not once per port.
fn wire_ancestors(graph: &Graph, indices: &NodeIndices, source: NodeId) -> BTreeSet<NodeId> {
    let mut blocked = BTreeSet::new();
    let mut pending = vec![source];
    let mut publication_targets = Vec::new();
    while let Some(id) = pending.pop() {
        if blocked.insert(id)
            && let Some(index) = indices.get(id)
        {
            let node = &graph.nodes[index];
            pending.extend(node.inputs.values().copied());
            // Match the model's hidden dependency semantics. A live receiver
            // reads the unique sender's input (or the sender itself if fixed).
            // Ambiguous or missing senders and fixed receivers have no edge.
            if node.kind == NodeKind::RemoteReceive
                && node.baked.is_none()
                && let Ok(sender) = nodes::remote_nodes::sender_of(graph, node)
            {
                if sender.baked.is_some() {
                    pending.push(sender.id);
                } else {
                    // Connecting to the sender's value port creates a new hidden
                    // edge to this receiver, even if the sender has no input yet.
                    publication_targets.push(sender.id);
                    if let Some(&source) = sender.inputs.get(nodes::remote_nodes::VALUE_KEY) {
                        pending.push(source);
                    }
                }
            }
        }
    }
    // Hypothetical targets must not act as the traversal's visited set.
    blocked.extend(publication_targets);
    blocked
}

fn wire_status(
    source: DataType,
    blocked: &BTreeSet<NodeId>,
    node: NodeId,
    spec: &InputSpec,
) -> WireStatus {
    if !spec.kind.accepts(source) {
        WireStatus::TypeMismatch
    } else if blocked.contains(&node) {
        WireStatus::Cycle
    } else {
        WireStatus::Compatible
    }
}

/// Match the existing fixed-node guard before advertising a live input as
/// connectable. Keep the established effective reroute type preflight.
fn wire_target_status(
    source: DataType,
    blocked: &BTreeSet<NodeId>,
    node: &Node,
    spec: &InputSpec,
) -> WireStatus {
    if node.baked.is_some() {
        WireStatus::Fixed
    } else {
        wire_status(source, blocked, node.id, spec)
    }
}

/// The final authority is the existing graph operation, including a target
/// that became invalid after the input was identified.
fn commit_wire(
    graph: &mut Graph,
    out: &mut CanvasOutcome,
    from: NodeId,
    to: NodeId,
    key: &str,
) -> bool {
    match graph.connect(from, to, key) {
        Ok(()) => true,
        Err(error) => {
            out.error = Some(error);
            false
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct WireTarget {
    node: NodeId,
    key: &'static str,
    position: Pos2,
    status: WireStatus,
    linked: bool,
}

/// The nearest visible input wins, even if invalid. Never jump past an invalid
/// socket to replace a different, compatible connection. Ties use stable IDs.
fn nearest_wire_target(
    p: &Project,
    rect: Rect,
    pointer: Pos2,
    source: DataType,
    blocked: &BTreeSet<NodeId>,
) -> Option<WireTarget> {
    nearest_wire_target_in(p, rect, pointer, source, blocked, p.graph.nodes.iter())
}

fn nearest_wire_target_in<'a>(
    p: &Project,
    rect: Rect,
    pointer: Pos2,
    source: DataType,
    blocked: &BTreeSet<NodeId>,
    nodes: impl Iterator<Item = &'a Node>,
) -> Option<WireTarget> {
    if !rect.contains(pointer) {
        return None;
    }
    let radius = (12. * p.zoom).max(16.);
    let mut nearest: Option<(f32, WireTarget)> = None;
    let hidden = annotations::collapsed_members(&p.graph);
    for node in nodes {
        if hidden.contains(&node.id) {
            continue;
        }
        let bounds = Rect::from_min_size(
            to_screen(node.position, rect, p.pan, p.zoom),
            node_size(node) * p.zoom,
        );
        if !bounds.expand(radius).contains(pointer) {
            continue;
        }
        for (index, spec) in node.kind.spec().inputs.iter().enumerate() {
            let position = input_pos(node, index, rect, p.pan, p.zoom);
            if !rect.contains(position) {
                continue;
            }
            let distance = (position - pointer).length_sq();
            if distance > radius * radius {
                continue;
            }
            let target = WireTarget {
                node: node.id,
                key: spec.key,
                position,
                status: wire_target_status(source, blocked, node, spec),
                linked: node.inputs.contains_key(spec.key),
            };
            if nearest.is_none_or(|(best, previous)| {
                distance < best
                    || (distance == best
                        && (target.node, target.key) < (previous.node, previous.key))
            }) {
                nearest = Some((distance, target));
            }
        }
    }
    nearest.map(|(_, target)| target)
}

/// Insert a relay only on the exact live edge; a failed edit preserves both
/// its previous connection and the next ID (so it creates no undo entry).
fn insert_reroute(
    graph: &mut Graph,
    from: NodeId,
    to: NodeId,
    key: &str,
    position: [f32; 2],
) -> Result<NodeId, String> {
    if graph.node(to).and_then(|n| n.inputs.get(key)) != Some(&from) {
        return Err("配線が変更されたため、中継点を追加できません。".into());
    }
    let next_id = graph.next_id;
    let id = graph.add(NodeKind::Reroute, position)?;
    if let Err(error) = graph
        .connect(from, id, "value")
        .and_then(|()| graph.connect(id, to, key))
    {
        graph.remove(id);
        graph.next_id = next_id;
        return Err(error);
    }
    Ok(id)
}

/// Add three ordinary PointComponent cards as one graph edit. This deliberately
/// keeps v1 wire/source IDs intact instead of creating virtual secondary ports.
fn insert_point_coordinates(graph: &mut Graph, from: NodeId) -> Result<[NodeId; 3], String> {
    let source = graph
        .node(from)
        .filter(|node| !node.off && node.kind.spec().output == DataType::Point)
        .ok_or("点を出力するノードが見つかりません。")?;
    let spec = NodeKind::PointComponent.spec();
    let size = egui::vec2(WIDTH, HEADER + ROW * spec.inputs.len() as f32 + 27.);
    let gap = GRID;
    let step = size.y + gap;
    let source_pos: Pos2 = source.position.into();
    let source_width = node_size(source).x;
    let card_bounds: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| Rect::from_min_size(node.position.into(), node_size(node)))
        .collect();
    // Prefer the normal left-to-right data flow. In a crowded graph or near
    // the coordinate limit, try nearby columns on either side without moving
    // or hiding the existing cards.
    let positions: [[f32; 2]; 3] = (0..6)
        .flat_map(|column| {
            let advance = column as f32 * (size.x + gap);
            [
                source_pos.x + source_width + gap + advance,
                source_pos.x - size.x - gap - advance,
            ]
        })
        .flat_map(|x| {
            [0., 1., -1., 2., -2., 3., -3.].map(move |offset| {
                std::array::from_fn(|i| [x, source_pos.y + (i as f32 + offset - 1.) * step])
            })
        })
        .find(|positions| {
            positions.iter().all(|pos| {
                pos.iter().all(|value| value.abs() <= 1e6)
                    && !card_bounds.iter().any(|bounds| {
                        bounds.intersects(Rect::from_min_size((*pos).into(), size).expand(8.))
                    })
            })
        })
        .ok_or("周囲に座標ノードを置く場所がありません。")?;

    let original_len = graph.nodes.len();
    let original_next_id = graph.next_id;
    let result = (|| {
        let mut ids = [0; 3];
        for (axis, position) in positions.into_iter().enumerate() {
            let id = graph.add(NodeKind::PointComponent, position)?;
            if let Some(node) = graph.nodes.last_mut() {
                node.name = POINT_COORDINATE_NAMES[axis].into();
                node.params.insert("axis".into(), axis as f64);
            }
            graph.connect(from, id, "point")?;
            ids[axis] = id;
        }
        Ok(ids)
    })();
    if result.is_err() {
        // Only the newly appended cards were connected. Do not consume IDs or
        // leave a partial set behind if a limit or graph invariant is hit.
        graph.nodes.truncate(original_len);
        graph.next_id = original_next_id;
    }
    result
}

impl GraphCanvas {
    /// Discard gestures that refer to a previous graph snapshot.
    pub fn restore_graph(&mut self, graph: &nodes::model::Graph) {
        self.node_indices.update(&graph.nodes);
        self.selected
            .retain(|id| self.node_indices.get(*id).is_some());
        self.connecting = None;
        self.clear_node_drag();
        self.middle_pan_pointer = None;
        self.wire_cancelled_until_release |= self.wire_drag;
        self.wire_drag = false;
        self.rewire = None;
        self.box_start = None;
        self.box_base.clear();
        self.touch_gate = TouchGate::default();
        self.editing_note = None;
        self.note_focus = false;
        self.fit_selection_requested = false;
        self.probe_source = None;
        self.preview_layer = None;
        self.wire_menu = None;
        self.wire_samples.entries.clear();
        self.wire_menu_epoch = self.wire_menu_epoch.wrapping_add(1);
        self.minimap = None;
    }

    /// Share the existing ID-order validation with the minimap's exact
    /// snapshot check. On a miss, keep the normal ID-index update path; on a
    /// hit the index and drawing are both already current. No spatial index,
    /// graph revision, or rendering policy is changed.
    fn update_minimap_and_node_indices(&mut self, nodes: &[Node], visible: bool) {
        if visible && let Some(drawing) = &self.minimap {
            if drawing.matches_indexed_nodes(nodes, &self.node_indices.order) {
                return;
            }
            self.minimap = None;
        }
        self.node_indices.update(nodes);
    }

    /// Drop gestures and indices only after a successful node deletion.
    pub(crate) fn nodes_deleted(&mut self, graph: &nodes::model::Graph) {
        self.selected.clear();
        self.restore_graph(graph);
        self.node_indices.update(&graph.nodes);
        self.minimap = None;
    }

    fn begin_input_rewire(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        node: &Node,
        key: &'static str,
    ) {
        if self.connecting.is_none()
            && !self.wire_drag
            && response.drag_started_by(egui::PointerButton::Primary)
            && ui.input(|i| i.raw.focused && i.modifiers.ctrl && !i.modifiers.shift)
            && let Some(&from) = node.inputs.get(key)
        {
            self.rewire = Some(InputWireMove {
                from,
                old_to: node.id,
                old_key: key,
            });
            self.connecting = Some(from);
            self.wire_drag = true;
        }
    }

    /// Retire document-owned caches even if the canvas/minimap is hidden.
    /// Display preferences and the wire-menu epoch remain session-owned.
    pub(crate) fn project_changed(&mut self, graph: &nodes::model::Graph, ctx: &egui::Context) {
        self.close_coordinate_keyboard_popup(ctx);
        if let Some(id) = self.wire_menu.take() {
            egui::Popup::close_id(ctx, id);
        }
        self.selected.clear();
        self.restore_graph(graph);
        self.node_indices = NodeIndices::default();
        self.minimap = None;
    }

    #[cfg(test)]
    pub(crate) fn document_cache_entries(&self) -> (usize, usize) {
        (
            self.node_indices.order.len(),
            self.minimap
                .as_ref()
                .map_or(0, |drawing| drawing.nodes.len()),
        )
    }

    pub fn center_for_add(&self, p: &Project) -> [f32; 2] {
        self.last_rect
            .map(|r| to_world(r.center(), r, p.pan, p.zoom))
            .unwrap_or([50., 50.])
    }
    /// Graph position under a screen point (used to place a dropped file's node).
    pub fn world_at(&self, p: &Project, screen: Pos2) -> Option<[f32; 2]> {
        self.last_rect
            .filter(|r| r.is_positive() && r.contains(screen))
            .map(|r| to_world(screen, r, p.pan, p.zoom))
    }
    /// Only empty, drawable canvas space accepts a palette node drop.
    /// Use the current frame's view and the same card/minimap hit geometry as canvas interaction.
    pub fn empty_drop_world_at(&self, p: &Project, screen: Pos2) -> Option<[f32; 2]> {
        let rect = self.last_rect?;
        if !screen.is_finite()
            || !rect.is_positive()
            || !rect.contains(screen)
            || !p.zoom.is_finite()
            || p.zoom <= 0.
            || !p.pan.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let minimap = !self.hide_minimap
            && p.graph.nodes.len() >= 10
            && rect.width() >= 340.
            && rect.height() >= 220.
            && self.connecting.is_none()
            && self.dragging.is_none()
            && self.box_start.is_none();
        if minimap
            && Rect::from_min_size(
                rect.right_bottom() - egui::vec2(166., 138.),
                egui::vec2(154., 96.),
            )
            .contains(screen)
        {
            return None;
        }
        if point_over_card(p, rect, screen) {
            return None;
        }
        let at = to_world(screen, rect, p.pan, p.zoom);
        at.iter().all(|v| v.is_finite()).then_some(at)
    }

    /// Resolve the card under a plain held P key using the last canvas area.
    /// The canvas is laid out after the right panel, so the last rectangle is
    /// also used by the existing screen-to-world drop routing.
    pub(crate) fn temporary_preview_target(
        &self,
        ctx: &egui::Context,
        p: &Project,
    ) -> Option<NodeId> {
        if self.connecting.is_some()
            || self.dragging.is_some()
            || self.box_start.is_some()
            || ctx.wants_keyboard_input()
            || egui::Popup::is_any_open(ctx)
        {
            return None;
        }
        let point = ctx.input(|input| {
            (input.raw.focused
                && input.modifiers.is_none()
                && input.key_down(egui::Key::P)
                && !input.pointer.any_down())
            .then(|| input.pointer.hover_pos())
            .flatten()
        })?;
        let rect = self.last_rect?;
        let layer = self.preview_layer?;
        if !rect.contains(point) || ctx.layer_id_at(point) != Some(layer) {
            return None;
        }
        if !self.hide_minimap
            && p.graph.nodes.len() >= 10
            && rect.width() >= 340.
            && rect.height() >= 220.
            && Rect::from_min_size(
                rect.right_bottom() - egui::vec2(166., 138.),
                egui::vec2(154., 96.),
            )
            .contains(point)
        {
            return None;
        }
        hovered_preview_card(p, rect, point)
    }

    pub fn select_only(&mut self, id: NodeId) {
        self.clear_selection();
        self.selected.insert(id);
    }
    pub(crate) fn grid_step(&self) -> u16 {
        self.grid_step.unwrap_or(GRID as u16)
    }

    pub(crate) fn set_grid_step(&mut self, step: u16) {
        self.grid_step = Some(step.clamp(1, 1024));
    }

    pub(crate) fn snap_status(&self, ctrl: bool) -> String {
        let state = if !self.snap {
            "OFF"
        } else if ctrl && self.dragging.is_some() {
            "一時OFF"
        } else {
            "ON"
        };
        format!("吸着 {state} · {}", self.grid_step())
    }

    /// Use the actual release event rather than the frame's final modifiers.
    /// Focus loss or cancellation must not cause an implicit grid edit.
    fn snap_at_release(&self, ui: &egui::Ui) -> bool {
        self.snap
            && ui.input(|i| {
                i.focused
                    && !i
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(false)))
                    && i.events.iter().find_map(|event| match event {
                        egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers,
                            ..
                        } => Some(!modifiers.ctrl),
                        _ => None,
                    }) == Some(true)
            })
    }

    /// Context actions on an already selected node keep the whole selection.
    fn select_for_action(&mut self, id: NodeId) {
        if !self.selected.contains(&id) {
            self.select_only(id);
        }
    }

    fn clear_node_drag(&mut self) {
        self.dragging = None;
        self.drag_pointer = None;
    }

    fn start_node_drag(&mut self, ui: &egui::Ui, p: &mut Project, id: NodeId) {
        if self.dragging.is_some() {
            return;
        }
        let Some(origin) = ui.input(|i| i.pointer.press_origin()) else {
            return;
        };
        self.select_for_action(id);
        self.dragging = Some(id);
        self.drag_pointer = Some(origin);
        // Include movement before egui crossed its drag threshold.
        self.advance_node_drag(ui, p);
    }

    fn advance_node_drag(&mut self, ui: &egui::Ui, p: &mut Project) {
        if !self
            .dragging
            .is_some_and(|id| self.node_indices.get(id).is_some())
        {
            self.clear_node_drag();
            return;
        }
        let Some((at, released)) = pointer_drag_sample(ui, egui::PointerButton::Primary) else {
            self.clear_node_drag();
            return;
        };
        let Some(previous) = self.drag_pointer.replace(at) else {
            self.clear_node_drag();
            return;
        };
        let delta = (at - previous) / p.zoom;
        if delta.x.is_finite() && delta.y.is_finite() && delta != Vec2::ZERO {
            for id in &self.selected {
                if let Some(index) = self.node_indices.get(*id) {
                    let node = &mut p.graph.nodes[index];
                    let before = node.position;
                    node.position[0] = (node.position[0] + delta.x).clamp(-1e6, 1e6);
                    node.position[1] = (node.position[1] + delta.y).clamp(-1e6, 1e6);
                    if node.position != before {
                        self.minimap = None;
                    }
                }
            }
        }
        if released {
            // Ctrl held at the release event skips the snap for this drop only.
            if self.snap_at_release(ui) {
                self.snap_selected(p);
            }
            self.released_drag = self.dragging;
            self.clear_node_drag();
        }
    }

    /// Selection is transient canvas state, not an edit to the project graph.
    pub(crate) fn clear_selection(&mut self) {
        self.selected.clear();
    }

    pub(crate) fn select_all(&mut self, graph: &Graph) {
        // Include off-screen nodes and discard any stale IDs.
        self.selected = graph.nodes.iter().map(|node| node.id).collect();
    }

    /// Plain clicks replace the selection; Shift toggles membership.
    /// Shift on empty space preserves the selection. This policy applies
    /// only to discrete node/empty-canvas clicks, not drag or wire gestures.
    fn apply_node_click(&mut self, target: Option<NodeId>, shift: bool) {
        match (target, shift) {
            (Some(id), true) => {
                if !self.selected.remove(&id) {
                    self.selected.insert(id);
                }
            }
            (Some(id), false) => self.select_only(id),
            (None, false) => self.clear_selection(),
            (None, true) => {}
        }
    }
    /// Moves every selected node onto the nearest grid point (used when 吸着 is on).
    fn snap_selected(&mut self, p: &mut Project) {
        let grid = f32::from(self.grid_step());
        // The nearest grid point can lie outside the persisted coordinate
        // range (1,000,000 rounds to 1,000,008 on the 24-unit grid).
        let limit = (1_000_000.0_f32 / grid).floor() * grid;
        for id in &self.selected {
            if let Some(index) = self.node_indices.get(*id) {
                let m = &mut p.graph.nodes[index];
                let before = m.position;
                m.position = [
                    ui_polish::snap(m.position[0], grid).clamp(-limit, limit),
                    ui_polish::snap(m.position[1], grid).clamp(-limit, limit),
                ];
                if m.position != before {
                    self.minimap = None;
                }
            }
        }
    }

    pub fn fit(&self, project: &mut Project, rect: Rect) {
        self.fit_nodes(project, rect, false);
    }
    fn fit_nodes(&self, project: &mut Project, rect: Rect, selected_only: bool) -> bool {
        if !frame_rect_usable(rect) {
            return false;
        }
        if project.graph.nodes.is_empty() && !selected_only {
            project.pan = [40., 60.];
            project.zoom = 1.;
            return true;
        }
        let mut bounds = Rect::NOTHING;
        for n in &project.graph.nodes {
            if selected_only && !self.selected.contains(&n.id) {
                continue;
            }
            bounds = bounds.union(Rect::from_min_size(
                egui::pos2(n.position[0], n.position[1]),
                node_size(n),
            ));
        }
        if !bounds.is_positive() {
            return false;
        }
        // Preserve the normal margins, but do not spend most of a narrow panel on padding.
        let margin = egui::vec2(
            48_f32.min(rect.width() / 2.),
            64_f32.min(rect.height() / 2.),
        );
        (project.pan, project.zoom) = fit_transform(bounds, rect, margin, MIN_CANVAS_ZOOM);
        true
    }
    /// Move the canvas only when an inserted coordinate card would be clipped.
    /// Prefer preserving scale and changing each pan axis by the minimum needed.
    pub(crate) fn reveal_coordinates(
        &self,
        project: &mut Project,
        source: NodeId,
        ids: [NodeId; 3],
    ) {
        let Some(rect) = self.last_rect else { return };
        let visible = rect.shrink2(egui::vec2(24., 32.));
        if !visible.is_positive() {
            return;
        }
        let mut bounds = Rect::NOTHING;
        for id in [source, ids[0], ids[1], ids[2]] {
            let Some(node) = project.graph.node(id) else {
                return;
            };
            bounds = bounds.union(Rect::from_min_size(node.position.into(), node_size(node)));
        }
        let at = to_screen(
            [bounds.min.x, bounds.min.y],
            rect,
            project.pan,
            project.zoom,
        );
        let scaled = bounds.size() * project.zoom;
        // A comfortable framing margin is only for corrections. Leave an
        // already visible group exactly where the person placed it.
        if rect
            .shrink(8.)
            .contains_rect(Rect::from_min_size(at, scaled))
        {
            return;
        }
        if scaled.x <= visible.width() && scaled.y <= visible.height() {
            let mut min = visible.min - rect.min - bounds.min.to_vec2() * project.zoom;
            let mut max = visible.max - rect.min - bounds.max.to_vec2() * project.zoom;
            // Algebraically min <= max; guard cancellation on distant coordinates.
            (min.x, max.x) = (min.x.min(max.x), min.x.max(max.x));
            (min.y, max.y) = (min.y.min(max.y), min.y.max(max.y));
            project.pan = [
                project.pan[0].clamp(min.x, max.x).clamp(-1.0e7, 1.0e7),
                project.pan[1].clamp(min.y, max.y).clamp(-1.0e7, 1.0e7),
            ];
        } else {
            (project.pan, project.zoom) = fit_transform(bounds, rect, egui::vec2(48., 64.), 0.1);
        }
    }

    #[cfg(test)]
    pub(crate) fn assert_coordinates_in_view(&self, project: &Project, ids: [NodeId; 4]) {
        let rect = self.last_rect.unwrap();
        for id in ids {
            let node = project.graph.node(id).unwrap();
            let card = Rect::from_min_size(
                to_screen(node.position, rect, project.pan, project.zoom),
                node_size(node) * project.zoom,
            );
            assert!(
                rect.shrink(6.).contains_rect(card),
                "{card:?} outside {rect:?}"
            );
        }
    }

    pub fn auto_arrange(&mut self, p: &mut Project) {
        let _ = self.auto_arrange_impl(p, false);
    }

    /// Arrange only the selected induced subgraph, without editing any wires.
    pub fn auto_arrange_selected(&mut self, p: &mut Project) -> Result<(), &'static str> {
        self.auto_arrange_impl(p, true)
    }

    fn auto_arrange_impl(
        &mut self,
        p: &mut Project,
        selected_only: bool,
    ) -> Result<(), &'static str> {
        let order = p
            .graph
            .topological_order()
            .map_err(|_| "グラフを整列できません。")?;
        self.node_indices.update(&p.graph.nodes);
        let included = |id: NodeId| !selected_only || self.selected.contains(&id);
        let mut depth = vec![0usize; p.graph.nodes.len()];
        let mut layers: Vec<Vec<usize>> = Vec::new();
        for id in order {
            if !included(id) {
                continue;
            }
            let Some(index) = self.node_indices.get(id) else {
                return Err("ノードが見つかりません。");
            };
            let d = p.graph.nodes[index]
                .inputs
                .values()
                .filter(|source| included(**source))
                .filter_map(|source| self.node_indices.get(*source))
                .map(|parent| depth[parent] + 1)
                .max()
                .unwrap_or(0);
            depth[index] = d;
            if layers.len() <= d {
                layers.resize_with(d + 1, Vec::new);
            }
            layers[d].push(index);
        }

        // Target the mean top coordinate that aligns actual input sockets
        // with already placed predecessor outputs; preserve stable ordering.
        let mut positions = vec![[0.; 2]; p.graph.nodes.len()];
        let mut fits = true;
        for (d, layer) in layers.iter().enumerate() {
            let mut ranked: Vec<_> = layer
                .iter()
                .map(|&index| {
                    let node = &p.graph.nodes[index];
                    let mut sum = 0.;
                    let mut count = 0;
                    for (input_index, input) in node.kind.spec().inputs.iter().enumerate() {
                        let Some(parent) = node
                            .inputs
                            .get(input.key)
                            .filter(|id| included(**id))
                            .and_then(|id| self.node_indices.get(*id))
                        else {
                            continue;
                        };
                        sum += positions[parent][1]
                            + smart_edit::port_alignment_offset(
                                &p.graph.nodes[parent],
                                node,
                                input_index,
                            );
                        count += 1;
                    }
                    let score = if count == 0 {
                        node.position[1]
                    } else {
                        sum / count as f32
                    };
                    (score, node.id, index)
                })
                .collect();
            ranked.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut y = 30_f32;
            for (score, _, index) in ranked {
                let x = 30. + d as f32 * 285.;
                if d > 0 {
                    y = y.max(score);
                }
                positions[index] = [x, y];
                fits &= x <= 1e6 && y <= 1e6;
                y += height(&p.graph.nodes[index]) + 45.;
            }
        }
        // Extremely deep or wide graphs can exceed the persisted coordinate
        // limit. Use a bounded grid in topological layer order instead of
        // clamping many cards to the same location.
        if !fits {
            let columns = 128;
            let row_height = layers
                .iter()
                .flatten()
                .map(|&index| height(&p.graph.nodes[index]))
                .fold(0., f32::max)
                + 45.;
            for (i, index) in layers.iter().flatten().copied().enumerate() {
                positions[index] = [
                    30. + (i % columns) as f32 * 285.,
                    30. + (i / columns) as f32 * row_height,
                ];
            }
        }
        if selected_only {
            let selected_indices: Vec<_> = layers.iter().flatten().copied().collect();
            if selected_indices.len() < 2 {
                return Err("2つ以上のノードを選択してください。");
            }
            smart_edit::anchor_selected_layout(
                &p.graph,
                &self.selected,
                &selected_indices,
                &mut positions,
            )?;
        }
        if positions
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
        {
            return Err("整列結果が座標の上限を超えています。");
        }
        for (node, position) in p.graph.nodes.iter_mut().zip(positions) {
            if included(node.id) {
                node.position = position;
            }
        }
        if selected_only {
            self.fit_selection_requested = true;
        } else {
            self.fit_requested = true;
        }
        Ok(())
    }
    /// Align the selected cards along their left/top edge, without changing edges.
    pub fn align_selected(&self, p: &mut Project, axis: usize) {
        self.align_selected_edge(p, axis, 0);
    }

    /// Align the selected cards by `edge` (0 = left/top, 1 = centre, 2 = right/bottom) on `axis`
    /// (0 = horizontal, 1 = vertical), using each card's real size.
    pub fn align_selected_edge(&self, p: &mut Project, axis: usize, edge: u8) {
        if axis > 1 || edge > 2 || self.selected.len() < 2 {
            return;
        }
        // Scan the actual nodes, not repeated linear Graph::node lookups.
        // A stale selected ID has no influence on the target.
        let shift = |n: &Node| {
            let size = node_size(n);
            let extent = if axis == 0 { size.x } else { size.y };
            f64::from(extent) * f64::from(edge) / 2.
        };
        let mut count = 0;
        let mut min_anchor = f64::INFINITY;
        let mut max_anchor = f64::NEG_INFINITY;
        let mut sum = 0.;
        let mut min_shift = f64::INFINITY;
        let mut max_shift = f64::NEG_INFINITY;
        for node in &p.graph.nodes {
            if !self.selected.contains(&node.id) {
                continue;
            }
            let offset = shift(node);
            let anchor = f64::from(node.position[axis]) + offset;
            if !anchor.is_finite() {
                return;
            }
            count += 1;
            min_anchor = min_anchor.min(anchor);
            max_anchor = max_anchor.max(anchor);
            sum += anchor;
            min_shift = min_shift.min(offset);
            max_shift = max_shift.max(offset);
        }
        if count < 2 {
            return;
        }
        let target = match edge {
            0 => min_anchor,
            2 => max_anchor,
            _ => sum / f64::from(count),
        };
        // Clamp the shared anchor once. Clamping each card independently can
        // break alignment for different-sized cards near the coordinate limit.
        let target = target.clamp(-1e6 + max_shift, 1e6 + min_shift);
        for node in &mut p.graph.nodes {
            if self.selected.contains(&node.id) {
                node.position[axis] = (target - shift(node)) as f32;
            }
        }
    }

    /// Equalize the gaps between selected card bounds, rather than their centers.
    pub fn distribute_selected(&self, p: &mut Project, axis: usize) {
        if axis > 1 || self.selected.len() < 3 {
            return;
        }
        // Indices remain valid throughout this position-only edit. Keep IDs
        // for stable tie-breaking independent of the graph's storage order.
        let mut cards: Vec<_> = p
            .graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| self.selected.contains(&n.id))
            .map(|(index, n)| {
                let size = node_size(n);
                (
                    index,
                    n.id,
                    f64::from(n.position[axis]),
                    f64::from(if axis == 0 { size.x } else { size.y }),
                )
            })
            .collect();
        if cards.len() < 3 || cards.iter().any(|c| !c.2.is_finite()) {
            return;
        }
        cards.sort_unstable_by(|a, b| a.2.total_cmp(&b.2).then(a.1.cmp(&b.1)));
        let start = cards[0].2;
        // The last card by leading edge need not have the furthest trailing edge.
        let end = cards
            .iter()
            .map(|c| c.2 + c.3)
            .fold(f64::NEG_INFINITY, f64::max);
        let extent: f64 = cards.iter().map(|c| c.3).sum();
        let last_size = cards[cards.len() - 1].3;
        let min_span = extent - last_size;
        // An impossible non-overlapping layout must not collapse cards onto
        // the storage limit. Leave the entire selection untouched instead.
        if min_span > 2e6 {
            return;
        }
        let intervals = (cards.len() - 1) as f64;
        let max_gap = (2e6 - min_span) / intervals;
        let gap = ((end - start - extent) / intervals).clamp(0., max_gap);
        // Shift the layout as a whole into the valid origin range, preserving
        // its gaps. Use f64 for the cumulative arithmetic on large selections.
        let span = min_span + gap * intervals;
        let mut at = start.clamp(-1e6, (1e6 - span).max(-1e6));
        for (index, _, _, size) in cards {
            p.graph.nodes[index].position[axis] = at.clamp(-1e6, 1e6) as f32;
            at += size + gap;
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        p: &mut Project,
        evaluation: Option<&Evaluation>,
        stale: bool,
    ) -> CanvasOutcome {
        self.show_with_coordinate_keys(ui, p, evaluation, stale, false)
    }

    pub(crate) fn set_evaluation_activity(
        &mut self,
        pending: bool,
        in_flight: bool,
        worker_failed: bool,
    ) {
        self.evaluation_activity =
            EvaluationActivity::from_flags(pending, in_flight, worker_failed);
    }

    pub(crate) fn allow_keyboard_zoom_once(&mut self, focus_free: bool) {
        self.keyboard_zoom_start_focus_free = focus_free;
    }

    pub(crate) fn close_coordinate_keyboard_popup(&mut self, ctx: &egui::Context) {
        if let Some((_, _, popup)) = self.keyboard_output_popup.take() {
            egui::Popup::close_id(ctx, popup);
        }
        if let Some(focus) = self.keyboard_coordinate_focus.take() {
            ctx.memory_mut(|m| m.surrender_focus(focus));
        }
    }

    pub(crate) fn commit_coordinates(
        &mut self,
        graph: &mut Graph,
        action: CoordinateIntent,
    ) -> Result<Option<[NodeId; 3]>, String> {
        if action.epoch != self.wire_menu_epoch
            || graph
                .node(action.source)
                .is_none_or(|n| n.off || n.kind.spec().output != DataType::Point)
            || (action.requires_selection
                && (self.selected.len() != 1 || !self.selected.contains(&action.source)))
        {
            return Ok(None);
        }
        insert_point_coordinates(graph, action.source).map(Some)
    }

    fn commit_cad_input(
        &self,
        project: &mut Project,
        action: CadInputIntent,
    ) -> Result<Option<NodeId>, String> {
        if action.epoch != self.wire_menu_epoch {
            return Ok(None);
        }
        if project
            .graph
            .node(action.target)
            .is_some_and(|node| node.off)
        {
            return Err("無効なノードには CAD 参照を設定できません。".into());
        }
        assign(
            project,
            action.target,
            action.key,
            Some(action.object),
            &|| false,
        )
    }

    pub(crate) fn show_with_coordinate_keys(
        &mut self,
        ui: &mut egui::Ui,
        p: &mut Project,
        evaluation: Option<&Evaluation>,
        stale: bool,
        keyboard_allowed: bool,
    ) -> CanvasOutcome {
        self.show_with_diagnostics(ui, p, evaluation, stale, keyboard_allowed, None)
    }

    /// The report is the worker's existing snapshot, paired with the evaluation.
    pub(crate) fn show_with_diagnostics(
        &mut self,
        ui: &mut egui::Ui,
        p: &mut Project,
        evaluation: Option<&Evaluation>,
        stale: bool,
        keyboard_allowed: bool,
        report: Option<&nodes::diagnostics::DiagnosticReport>,
    ) -> CanvasOutcome {
        let activity = std::mem::take(&mut self.evaluation_activity);
        let status_report = evaluation;
        // A cancelled report can contain partial outputs, never a completed value.
        let evaluation = evaluation.filter(|report| !report.cancelled);
        let mut out = CanvasOutcome::default();
        let mut seen_keyboard_popup = false;
        let keyboard_zoom_focus_free = std::mem::take(&mut self.keyboard_zoom_start_focus_free);
        let keep_keyboard_menu = keyboard_allowed
            && self.connecting.is_none()
            && self.dragging.is_none()
            && self.box_start.is_none()
            && ui.input(|i| {
                i.raw.focused
                    && !i.key_pressed(egui::Key::Escape)
                    && !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))
            });
        let keyboard_idle =
            keep_keyboard_menu && ui.input(|i| !i.pointer.any_down() && !i.pointer.any_pressed());
        if let Some((source, epoch, _)) = self.keyboard_output_popup
            && (!keep_keyboard_menu
                || epoch != self.wire_menu_epoch
                || self.selected.len() != 1
                || !self.selected.contains(&source)
                || p.graph.node(source).is_none_or(|n| n.off))
        {
            self.close_coordinate_keyboard_popup(ui.ctx());
        }
        // A cancelled or multi-contact touch must not leak a synthetic click.
        // Single-contact pen/touch remains handled by existing egui widgets.
        let touch_blocked = ui.input(|input| {
            self.touch_gate.observe(
                &input.raw.events,
                input.raw.focused,
                input.pointer.any_down(),
            )
        });
        if touch_blocked {
            self.connecting = None;
            self.dragging = None;
            self.wire_drag = false;
            self.box_start = None;
            self.box_base.clear();
            // Disable before allocating the canvas response and its children.
            ui.disable();
        }
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.hit_index.invalidate_validation();
        self.last_rect = Some(rect);
        if let Some((fitted_rect, pan, zoom, selected_only)) = self.fitted_view.take()
            && !self.fit_requested
            && !self.fit_selection_requested
            && p.pan == pan
            && p.zoom == zoom
            && (fitted_rect.size() - rect.size()).abs().max_elem() > 0.5
        {
            if selected_only {
                self.fit_selection_requested = true;
            } else {
                self.fit_requested = true;
            }
        }
        self.preview_layer = Some(ui.layer_id());
        if self.fit_selection_requested || self.fit_requested {
            // Wait for a real canvas after a temporarily collapsed/resized panel.
            if frame_rect_usable(rect) {
                let selection = std::mem::take(&mut self.fit_selection_requested);
                let all = std::mem::take(&mut self.fit_requested);
                if selection && self.fit_nodes(p, rect, true) {
                    self.fitted_view = Some((rect, p.pan, p.zoom, true));
                } else if all {
                    self.fit(p, rect);
                    self.fitted_view = Some((rect, p.pan, p.zoom, false));
                }
            }
        } else if keyboard_idle
            && keyboard_zoom_focus_free
            && self.keyboard_output_popup.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && !ui.ctx().wants_keyboard_input()
            && rect.width() > 1.
            && rect.height() > 1.
        {
            let delta = ui.input(keyboard_zoom_delta);
            if delta != 0. {
                zoom_about(p, rect, rect.center(), delta);
            }
        }
        let pointer = ui.input(|i| i.pointer.hover_pos());
        self.released_drag = None;
        let node_gesture_active = self.dragging.is_some() || self.box_start.is_some();
        let middle_pan_active = self.middle_pan_pointer.is_some();
        // A wire owns its primary press even on the frame it is cancelled.
        // Losing the pointer before release is different from leaving the
        // window after a valid, already queued release.
        let wire_primary_owned = self.wire_drag || self.wire_cancelled_until_release;
        // Cancel before processing any release in the same frame.
        let cancel_wire = ui.input(|i| {
            let mut released = false;
            let mut lost_before_release = false;
            for event in &i.raw.events {
                match event {
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => released = true,
                    egui::Event::PointerGone if !released => lost_before_release = true,
                    _ => {}
                }
            }
            i.key_pressed(egui::Key::Escape)
                || !i.raw.focused
                || i.raw
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)))
                || (self.wire_drag && lost_before_release)
                || (self.connecting.is_some()
                    && i.raw.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::PointerButton {
                                button: egui::PointerButton::Secondary,
                                pressed: true,
                                ..
                            }
                        )
                    }))
                || (self.wire_drag && self.connecting.is_none())
                || self
                    .connecting
                    .is_some_and(|id| self.node_indices.get(id).is_none())
        });
        let primary_down = ui.input(|i| i.pointer.primary_down());
        if cancel_wire {
            self.connecting = None;
            self.wire_drag = false;
            self.rewire = None;
            self.wire_cancelled_until_release |= primary_down;
        }
        let cancel_node_gesture = cancel_wire
            || ui.input(|i| {
                !i.raw.focused
                    || i.raw
                        .events
                        .iter()
                        .any(|e| matches!(e, egui::Event::WindowFocused(false)))
            });
        if cancel_node_gesture {
            self.clear_node_drag();
            self.middle_pan_pointer = None;
            self.box_start = None;
            self.box_base.clear();
        }
        let mut block_wire = cancel_wire || self.wire_cancelled_until_release;
        if !primary_down {
            self.wire_cancelled_until_release = false;
        }
        let map_rect = (!self.hide_minimap
            && p.graph.nodes.len() >= 10
            && rect.width() >= 340.
            && rect.height() >= 220.
            && self.connecting.is_none()
            && self.dragging.is_none()
            && self.box_start.is_none())
        .then(|| {
            Rect::from_min_size(
                rect.right_bottom() - egui::vec2(166., 138.),
                egui::vec2(154., 96.),
            )
        });
        self.update_minimap_and_node_indices(&p.graph.nodes, map_rect.is_some());
        if map_rect.is_none() {
            self.minimap_drag_offset = None;
            if p.graph.nodes.is_empty() {
                self.minimap = None;
            }
        }
        // Retain ownership of a minimap drag until its release, even outside
        // the overlay. Underlying canvas cards must not receive that gesture.
        let map_press = ui.input(|i| {
            i.pointer.primary_down()
                && i.pointer
                    .press_origin()
                    .is_some_and(|pos| map_rect.is_some_and(|r| r.contains(pos)))
        });
        let over_map = self.minimap_drag_offset.is_some()
            || map_press
            || pointer.is_some_and(|pos| map_rect.is_some_and(|r| r.contains(pos)));
        // Keep the underlying tooltip and its diagnostics intact. Only the
        // optional type prefix is suppressed while moving or making a wire.
        let type_hints = ui_polish::hover_labels_enabled()
            && !over_map
            && self.connecting.is_none()
            && ui.input(|input| {
                input.pointer.delta() == Vec2::ZERO
                    && !input.pointer.any_down()
                    && !input.pointer.any_pressed()
            });
        // Declared output metadata makes a port tooltip much taller. Show it
        // only once the pointer has actually rested: the first pointer event
        // also reports a zero delta, and a tall tooltip painted on that frame
        // would cover the port and swallow the following press.
        let resting_for = ui.input(|input| input.pointer.time_since_last_movement());
        let metadata_hints = type_hints && resting_for >= PORT_METADATA_REST_SECONDS;
        if type_hints && !metadata_hints {
            ui.ctx()
                .request_repaint_after_secs((PORT_METADATA_REST_SECONDS - resting_for).max(0.));
        }
        if !over_map
            && !node_gesture_active
            && !middle_pan_active
            && response.hovered()
            && !ui.ctx().wants_keyboard_input()
        {
            let preset = ui_polish::nav_preset();
            let (scroll, command, pinch) =
                ui.input(|i| (i.smooth_scroll_delta, i.modifiers.command, i.zoom_delta()));
            if ui_polish::scroll_action(preset, command) == ui_polish::NavAction::Pan
                && scroll.length() > 0.1
            {
                pan_by(p, scroll);
            }
            zoom_pointer(p, rect, pointer, preset, scroll.y, pinch);
        }
        let (space_down, space_frame_allowed) = ui.input(|i| {
            (
                i.key_down(egui::Key::Space),
                i.raw.focused
                    && !i.raw.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Ime(_) | egui::Event::WindowFocused(false)
                        )
                    }),
            )
        });
        // A Space used by an editor or its IME cannot become a pan midway
        // through the same held key, even if the editor closes this frame.
        let mut mixed_repress_motion = false;
        if !space_down {
            self.space_pan_blocked_until_release = false;
        } else if !keyboard_zoom_focus_free
            || !space_frame_allowed
            || ui.ctx().wants_keyboard_input()
        {
            self.space_pan_blocked_until_release = true;
        } else if self.space_pan_blocked_until_release {
            ui.input(|i| {
                let events = &i.raw.events;
                let release = events.iter().rposition(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Space,
                            pressed: false,
                            ..
                        }
                    )
                });
                if let Some(release) = release
                    && let Some(press) = (release + 1..events.len()).find(|&index| {
                        matches!(
                            events[index],
                            egui::Event::Key {
                                key: egui::Key::Space,
                                pressed: true,
                                ..
                            }
                        )
                    })
                    && matches!(events[press], egui::Event::Key { repeat: false, .. })
                {
                    // Pointer delta aggregates the entire frame. A prefix
                    // motion cannot be attributed to the newly armed chord.
                    mixed_repress_motion = events[..press].iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::PointerMoved(_)
                                | egui::Event::MouseMoved(_)
                                | egui::Event::PointerButton { .. }
                                | egui::Event::PointerGone
                                | egui::Event::Touch { .. }
                        )
                    });
                    self.space_pan_blocked_until_release = false;
                }
            });
        }
        let keyboard_pan =
            space_down && !self.space_pan_blocked_until_release && !mixed_repress_motion;
        let middle_down = ui.input(|i| i.pointer.middle_down());
        let pan_active = !node_gesture_active
            && (middle_down
                || middle_pan_active
                || (keyboard_pan && ui.input(|i| i.pointer.primary_down())));
        if pan_active && self.wire_drag {
            self.connecting = None;
            self.wire_drag = false;
            self.wire_cancelled_until_release = primary_down;
            block_wire = true;
        }
        if !cancel_node_gesture && !node_gesture_active && (middle_down || middle_pan_active) {
            if self.middle_pan_pointer.is_none()
                && middle_down
                && self.minimap_drag_offset.is_none()
                && !map_press
            {
                // Start only on a fresh middle press in this canvas, even
                // above a node card; never recapture a canceled held button.
                let origin = ui.input(|i| {
                    i.raw.events.iter().rev().find_map(|event| match event {
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Middle,
                            pressed: true,
                            ..
                        } => Some(*pos),
                        _ => None,
                    })
                });
                if let Some(origin) = origin
                    && rect.contains(origin)
                    && !map_rect.is_some_and(|map| map.contains(origin))
                    && (response.hovered()
                        || ui.ctx().layer_id_at(origin) == Some(response.layer_id))
                {
                    self.middle_pan_pointer = Some(origin);
                }
            }
            if let Some(previous) = self.middle_pan_pointer
                && let Some((at, released)) = pointer_drag_sample(ui, egui::PointerButton::Middle)
            {
                pan_by(p, at - previous);
                self.middle_pan_pointer = (!released).then_some(at);
                if !released {
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
                }
            } else {
                self.middle_pan_pointer = None;
            }
        } else if !cancel_node_gesture
            && pan_active
            && keyboard_pan
            && self.minimap_drag_offset.is_none()
            && !map_press
            && (response.dragged_by(egui::PointerButton::Primary)
                || (!over_map && response.hovered()))
        {
            // Retain the existing IME-aware Space chord and its event ordering.
            pan_by(p, ui.input(|i| i.pointer.delta()));
            ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
        }
        // Advance captured node drags even when the source card is offscreen.
        // Updating before drawing keeps every selected card at the same frame's position.
        if self.dragging.is_some() {
            self.advance_node_drag(ui, p);
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, theme::canvas_bg());
        let zoom = p.zoom;
        if !self.hide_grid {
            // The lattice scales with the user's grid step (GRID by default).
            let grid_zoom = zoom * f32::from(self.grid_step()) / GRID;
            background_grid::paint(
                &painter,
                rect,
                p.pan,
                grid_zoom,
                ui.ctx().pixels_per_point(),
            );
        }
        // A queued pointer move after mouse-up is not part of the wire drag.
        let wire_release = if self.wire_drag {
            ui.input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    } => Some((*pos, modifiers.shift)),
                    _ => None,
                })
            })
        } else {
            None
        };
        let wire_pointer = wire_release.map(|(pos, _)| pos).or(pointer);
        // Hit-test the whole graph only when a canvas gesture needs the result.
        // Plain pointer motion, zoom, pan and worker repaints do not use it.
        let needs_card_hit = response.double_clicked()
            || response.clicked()
            || response.drag_started_by(egui::PointerButton::Primary)
            || wire_release.is_some()
            || ui.input(|i| i.pointer.primary_released());
        let mut card_under = over_map;
        if !over_map
            && needs_card_hit
            && let Some(pos) = wire_pointer
        {
            card_under = self.hit_index.over_card(p, rect, pos, 12.);
        }
        if response.double_clicked()
            && !wire_primary_owned
            && !block_wire
            && self.connecting.is_none()
            && !card_under
            && let Some(pos) = pointer
        {
            out.add_at = Some(to_world(pos, rect, p.pan, p.zoom));
        }
        if response.secondary_clicked()
            && let Some(pos) = pointer
        {
            self.menu_at = to_world(pos, rect, p.pan, p.zoom);
        }
        let menu_at = self.menu_at;
        let has_selection = !self.selected.is_empty();
        let mut annotation_action = None;
        response.context_menu(|ui| {
            canvas_menu_placement::constrain_menu(ui);
            if ui.button("ここにノードを追加").clicked() {
                out.add_at = Some(menu_at);
                ui.close();
            }
            if ui.button("ここにメモを追加").clicked() {
                out.add_note_at = Some(menu_at);
                ui.close();
            }
            if has_selection && ui.button("選択をグループにする  Ctrl+G").clicked() {
                out.group = true;
                ui.close();
            }
            group_membership_menu(ui, &mut p.graph, &self.selected);
            if ui.button("ノード辞典  F1").clicked() {
                out.help_index = true;
                ui.close();
            }
            annotation_action = annotation_order::show(ui, &mut p.graph);
        });
        if let Some(action) = annotation_action
            && action.apply(&mut p.graph, &mut self.selected)
        {
            // Note widgets use vector indices for their egui IDs. Never carry an
            // active editor/focus across a reorder to a different note.
            if let Some(index) = self.editing_note.take() {
                let text_id = ui.make_persistent_id(("note_text", index));
                crate::app::ime_input::discard(ui, text_id);
                ui.memory_mut(|memory| memory.surrender_focus(text_id));
            }
            self.note_focus = false;
        }
        let group_dragged = self.draw_groups(ui, &painter, p, rect, pan_active);
        self.draw_notes(ui, &painter, p, rect, pan_active);
        let hidden = annotations::collapsed_members(&p.graph);
        // Hidden ports must never become a connection target or remain an active drag.
        if self.connecting.is_some_and(|id| hidden.contains(&id)) {
            self.connecting = None;
            self.wire_drag = false;
        }
        if self.dragging.is_some_and(|id| hidden.contains(&id)) {
            self.dragging = None;
        }
        if response.clicked() && !card_under && !wire_primary_owned && !block_wire {
            // Clicking empty space to cancel a click-to-connect gesture is
            // not a second, unrelated selection-clearing operation.
            if self.connecting.take().is_none() {
                self.apply_node_click(None, primary_click_has_shift(ui, &response));
                self.box_start = None;
            }
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && !pan_active
            && self.connecting.is_none()
            && !cancel_node_gesture
            && !node_gesture_active
            && !space_down
            && !wire_primary_owned
            && !block_wire
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && rect.contains(origin)
            && !map_rect.is_some_and(|map| map.contains(origin))
            && !self.hit_index.over_card(p, rect, origin, 12.)
        {
            self.box_start = Some(origin);
            self.box_base = if ui.input(|i| i.modifiers.shift) {
                self.selected.clone()
            } else {
                BTreeSet::new()
            };
        }
        if let Some(a) = self.box_start {
            let sample = pointer_drag_sample(ui, egui::PointerButton::Primary);
            // Use the actual release event, not any pointer move after mouse-up.
            // Never select hidden cards outside the canvas.
            if let Some((b, released)) = sample {
                let box_rect = Rect::from_two_pos(a, b).intersect(rect);
                if !released && box_rect.is_positive() {
                    painter.rect_filled(
                        box_rect,
                        2,
                        Color32::from_rgba_unmultiplied(30, 130, 105, 20),
                    );
                    painter.rect_stroke(
                        box_rect,
                        2,
                        Stroke::new(1_f32, theme::teal()),
                        egui::StrokeKind::Inside,
                    );
                }
                self.selected.clone_from(&self.box_base);
                for n in &p.graph.nodes {
                    if hidden.contains(&n.id) {
                        continue;
                    }
                    let pos = to_screen(n.position, rect, p.pan, zoom);
                    // Reject far-away columns before resolving the card's height.
                    if pos.x > box_rect.right()
                        || pos.x + WIDTH * zoom < box_rect.left()
                        || pos.y > box_rect.bottom()
                    {
                        continue;
                    }
                    let nr = Rect::from_min_size(pos, node_size(n) * zoom);
                    if marquee_hits_card(box_rect, nr, rect) {
                        self.selected.insert(n.id);
                    }
                }
            }
            if sample.is_none_or(|(_, released)| released) {
                self.box_start = None;
                self.box_base.clear();
            }
        }
        let mut to_connect = None;
        let mut keep_wire_source = false;
        let mut to_disconnect = None;
        let mut to_disconnect_wire: Option<(NodeId, NodeId, String)> = None;
        let mut to_disconnect_all = None;
        let mut to_reference: Option<CadInputIntent> = None;
        // Count all connections, including hidden/off-screen wires, in graph order.
        // A dense index avoids a second hash lookup and allocation per source.
        let mut output_fanout = std::mem::take(&mut self.output_fanout);
        output_fanout.clear();
        output_fanout.resize(p.graph.nodes.len(), 0);
        let mut to_insert: Option<(NodeId, NodeId, String, Pos2)> = None;
        let mut to_insert_node = None;
        // Reuse one buffer for visible wire parameter lookups.
        let mut display_key = String::new();
        let any_selected = !self.selected.is_empty();
        let mut kept_wire_menu = false;
        let probe_pointer = pointer.filter(|&pos| {
            rect.contains(pos) && !over_map && !pan_active && self.connecting.is_none()
        });
        let mut wire_probe: Option<(WireProbe<'_>, Pos2, Pos2)> = None;
        for n in &p.graph.nodes {
            for (key, from) in &n.inputs {
                let source_index = self.node_indices.count_source(&mut output_fanout, *from);
                if hidden.contains(&n.id) || hidden.contains(from) {
                    continue;
                }
                if let (Some(source_index), Some(index)) = (
                    source_index,
                    n.kind.spec().inputs.iter().position(|s| s.key == key),
                ) {
                    let src = &p.graph.nodes[source_index];
                    let a = output_pos(src, rect, p.pan, p.zoom);
                    let b = input_pos(n, index, rect, p.pan, p.zoom);
                    let controls = wire_control_points(a, b);
                    let bounds = wire_control_bounds(controls);
                    if !bounds.intersects(rect) {
                        continue;
                    }
                    let selected = self.selected.contains(&n.id) || self.selected.contains(from);
                    // Per-input wire display (Grasshopper: Default / Faint / Hidden).
                    display_key.clear();
                    display_key.push_str(nodes::data_tree::WIRE_PREFIX);
                    display_key.push_str(key);
                    let display = n.params.get(display_key.as_str()).copied().unwrap_or(0.);
                    // Visibility also gates the existing hover/midpoint targets.
                    // Fanout was already counted above; hidden wires remain connected.
                    if !self.wire_focus.shows_wire(display, any_selected, selected) {
                        continue;
                    }
                    let color = if theme::is_melt() {
                        melt::wire_color(src.kind.spec().output, selected)
                    } else if selected {
                        theme::teal()
                    } else {
                        theme::wire_idle()
                    };
                    let shape = evaluation
                        .and_then(|e| e.outputs.get(from))
                        .and_then(|r| r.as_ref().ok())
                        .map(WireStyle::of);
                    let color = if display == 1. && !selected {
                        color.gamma_multiply(0.35)
                    } else {
                        color
                    };
                    let color = focus_wire_color(color, self.wire_focus, any_selected, selected);
                    let probe_at =
                        probe_pointer.filter(|&pos| bounds.expand(WIRE_PROBE_RADIUS).contains(pos));
                    let mut scratch = None;
                    let points = if matches!(shape, Some(WireStyle::Tree | WireStyle::Empty))
                        || probe_at.is_some()
                    {
                        Some(self.wire_samples.get(controls, &mut scratch))
                    } else {
                        None
                    };
                    wire(&painter, controls, points, shape, color, selected, p.zoom);
                    let mid = a.lerp(b, 0.5);
                    if let (Some(pos), Some(points)) = (probe_at, points)
                        && let Some(distance) = wire_sample_distance(points, pos)
                    {
                        let candidate = WireProbe {
                            from: *from,
                            to: n.id,
                            key,
                            distance,
                            at_midpoint: Rect::from_center_size(mid, egui::vec2(18., 18.))
                                .contains(pos),
                        };
                        if wire_probe
                            .is_none_or(|(previous, _, _)| candidate.is_closer_than(previous))
                        {
                            wire_probe = Some((candidate, a, b));
                        }
                    }
                    // Clicks, reroutes and the context menu still belong to
                    // the original midpoint. The menu also survives leaving it.
                    let near = self.connecting.is_none()
                        && !over_map
                        && pointer.is_some_and(|pos| pos.distance(mid) < WIRE_INSERT_RADIUS);
                    if near || self.wire_menu.is_some() {
                        let id =
                            Id::new(("wire_dot", self.wire_menu_epoch, *from, n.id, key.as_str()));
                        if near || self.wire_menu == Some(id) {
                            if near {
                                painter.circle_stroke(mid, 6., Stroke::new(1.4_f32, theme::teal()));
                                painter.circle_filled(mid, 2., theme::teal());
                            }
                            let hit = ui.interact(
                                Rect::from_center_size(mid, egui::vec2(18., 18.)),
                                id,
                                Sense::click(),
                            );
                            hit.context_menu(|ui| {
                                canvas_menu_placement::constrain_menu(ui);
                                if ui.button("値のプローブを固定").clicked() {
                                    self.probe_source = Some(*from);
                                    ui.close();
                                }
                                if ui.button("このワイヤを切断").clicked() {
                                    to_disconnect_wire = Some((*from, n.id, key.clone()));
                                    ui.close();
                                }
                                ui.menu_button("ノードを途中に挿入", |ui| {
                                    let edge = midpoint_insert::Edge {
                                        from: *from,
                                        to: n.id,
                                        input: key.clone(),
                                    };
                                    let candidates = midpoint_insert::candidates(&p.graph, &edge);
                                    if candidates.is_empty() {
                                        ui.label("型に対応する候補がありません。");
                                    }
                                    for candidate in candidates {
                                        let label = format!(
                                            "{} / 入力 {}",
                                            candidate.kind.spec().label,
                                            candidate.label
                                        );
                                        if ui.button(label).clicked() {
                                            to_insert_node = Some((edge.clone(), candidate, mid));
                                            ui.close();
                                        }
                                    }
                                    ui.label("型候補です。演算結果は挿入後に確認してください。");
                                });
                            });
                            if hit.context_menu_opened() {
                                self.wire_menu = Some(id);
                                kept_wire_menu = true;
                            }
                            if near && hit.clicked() && !wire_primary_owned && !block_wire {
                                if primary_click_has_shift(ui, &hit) {
                                    self.probe_source = Some(*from);
                                } else {
                                    to_insert = Some((*from, n.id, key.clone(), mid));
                                }
                            }
                        }
                    }
                }
            }
        }
        self.wire_samples.finish_frame();
        if !kept_wire_menu && let Some(id) = self.wire_menu.take() {
            egui::Popup::close_id(ui.ctx(), id.with("popup"));
        }
        if let (Some((probe, a, b)), Some(pos)) = (wire_probe, probe_pointer)
            && !kept_wire_menu
            && !self.hit_index.over_card(p, rect, pos, 0.)
        {
            // A translucent halo marks just the nearest edge without replacing
            // the underlying single/list/tree/empty stroke or its click targets.
            bezier(
                &painter,
                a,
                b,
                Stroke::new(7_f32, theme::teal().gamma_multiply(0.25)),
            );
            // One hover-only response for the nearest visible wire. It never
            // acts as a click or drag target and cannot insert a reroute.
            ui.interact(
                Rect::from_center_size(pos, egui::vec2(2., 2.)),
                Id::new((
                    "wire_probe_hover",
                    self.wire_menu_epoch,
                    probe.from,
                    probe.to,
                    probe.key,
                )),
                Sense::hover(),
            )
            .on_hover_ui(|ui| {
                ui.label("配線の値");
                if let Some(source) = p.graph.node(probe.from) {
                    ui.label(format!(
                        "出力ポートの型: {}",
                        source.kind.spec().output.label()
                    ));
                }
                if probe.at_midpoint {
                    ui.label(theme::small("クリックで中継点 · Shift＋クリックで値を見る"));
                    ui.label(theme::small("右クリックで切断／プローブ"));
                } else {
                    ui.label(theme::small("値の固定は配線の中央で操作できます"));
                }
                show_probe_result(ui, evaluation, stale, probe.from);
            });
        }
        // The source snapshot belongs to the gesture already in progress, not
        // an output that might be clicked later during this frame's card loop.
        let active_source = self.connecting.and_then(|id| {
            ui_polish::wire_output_type_with(id, |node| {
                self.node_indices
                    .get(node)
                    .map(|index| &p.graph.nodes[index])
            })
            .map(|kind| (id, kind))
        });
        let blocked = active_source.map_or_else(BTreeSet::new, |(id, _)| {
            wire_ancestors(&p.graph, &self.node_indices, id)
        });
        let wire_target = if !over_map && !pan_active {
            active_source.and_then(|(_, source)| {
                wire_pointer
                    .and_then(|pos| self.hit_index.wire_target(p, rect, pos, source, &blocked))
            })
        } else {
            None
        };
        // Query cached world-space layout before cloning any visible card.
        // Keep the graph's original order and pre-interaction snapshots.
        let cards: Vec<_> = self
            .card_layout
            .visible(&p.graph.nodes, rect, p.pan, p.zoom)
            .iter()
            // Folded groups hide only their cards and wires in the canvas.
            .filter(|&&(index, _)| !hidden.contains(&p.graph.nodes[index].id))
            .map(|&(index, bounds)| (index, p.graph.nodes[index].clone(), bounds))
            .collect();
        // One lazy diagnostic index for all failed cards; successful and
        // stale frames never inspect remote channels.
        let failed_remote = std::cell::OnceCell::new();
        for (node_index, n, nr) in &cards {
            let pos = nr.min;
            let nr = *nr;
            let selected = self.selected.contains(&n.id);
            let col = theme::category_color(n.kind.spec().category);
            let lod = melt::lod(p.zoom, self.connecting.is_some());
            let overview = lod == melt::Lod::Shape;
            // A structural graph failure is not a diagnostic on every node.
            let graph_error = !stale && report.is_some_and(|r| r.graph_error.is_some());
            let error = evaluation
                .filter(|e| !stale && !n.off && !e.cancelled && !graph_error)
                .and_then(|e| e.outputs.get(&n.id))
                .and_then(|r| r.as_ref().err());
            let failure = error
                .and(report)
                .and_then(|r| diagnostic_badge::failure(r, n.id));
            let is_failed = |id| {
                evaluation
                    .and_then(|e| e.outputs.get(&id))
                    .is_some_and(Result::is_err)
            };
            let remote_inputs = error.filter(|_| failure.is_none()).map(|_| {
                failed_remote
                    .get_or_init(|| nodes::remote_nodes::failed_live_inputs(&p.graph, &is_failed))
            });
            let blocked_by_failure = failure.map_or_else(
                || {
                    remote_inputs.is_some_and(|remote| {
                        melt::failed_input(&p.graph, n, &is_failed, remote).is_some()
                    })
                },
                |entry| entry.upstream_root_count > 0,
            );
            let root_error = error.is_some() && !blocked_by_failure;
            let status = activity.node_status(status_report, stale, n.id, n.off);
            let root_count = failure.map_or(0, |entry| entry.upstream_root_count);
            // Pass the graph at hover time rather than borrowing it across drag edits.
            let show_failure = |ui: &mut egui::Ui, graph: &Graph| {
                if let (Some(report), Some(entry)) = (report, failure) {
                    diagnostic_badge::show_details(ui, graph, report, entry);
                } else if let (Some(message), Some(remote)) = (error, remote_inputs) {
                    let root = melt::root_cause(graph, &is_failed, remote, n.id);
                    let root_message = evaluation
                        .and_then(|e| e.outputs.get(&root))
                        .and_then(|r| r.as_ref().err())
                        .map_or(message.as_str(), String::as_str);
                    let name = graph.node(root).map_or("?", |m| m.name.as_str());
                    diagnostic_badge::show_fallback(ui, blocked_by_failure, name, root_message);
                }
            };
            if n.kind == NodeKind::Reroute {
                // A reroute dot: a small pill with an input on the left and an output on the right.
                let centre = nr.center();
                let ring = if selected {
                    theme::teal()
                } else if root_error {
                    theme::error()
                } else {
                    theme::card_border()
                };
                painter.rect_filled(nr, 13, theme::card_bg());
                painter.rect_stroke(
                    nr,
                    13,
                    Stroke::new(if selected { 2. } else { 1_f32 }, ring),
                    egui::StrokeKind::Inside,
                );
                let signal = if blocked_by_failure {
                    theme::muted()
                } else if root_error {
                    theme::error()
                } else {
                    col
                };
                painter.circle_filled(centre, 4.4 * p.zoom, signal);
                let body = ui.interact(
                    Rect::from_center_size(centre, egui::vec2(DOT_W - 14., DOT_H) * p.zoom),
                    Id::new(("node_header", n.id)),
                    Sense::click_and_drag(),
                );
                if type_hints && error.is_none() {
                    body.clone().on_hover_text("ノード · 中継点");
                }
                if body.clicked() && !over_map && !wire_primary_owned && !block_wire {
                    self.apply_node_click(Some(n.id), primary_click_has_shift(ui, &body));
                }
                if body.drag_started_by(egui::PointerButton::Primary)
                    && !wire_primary_owned
                    && !block_wire
                    && !pan_active
                    && !over_map
                    && !cancel_node_gesture
                    && !node_gesture_active
                {
                    self.start_node_drag(ui, p, n.id);
                }
                if error.is_some() {
                    body.on_hover_ui(|ui| {
                        show_failure(ui, &p.graph);
                        ui.label(theme::small("リルート点 · ドラッグで移動 · Delete で削除"));
                        ui.label(theme::small(status.tooltip(status_report, n.id)));
                    });
                } else {
                    body.on_hover_ui(|ui| {
                        ui.label("リルート点 · ドラッグで移動 · Delete で削除");
                        ui.label(theme::small(status.tooltip(status_report, n.id)));
                    });
                }
                let linked = n.inputs.contains_key("value");
                let ip = input_pos(n, 0, rect, p.pan, p.zoom);
                let status = active_source.map(|(_, source)| {
                    wire_target_status(source, &blocked, n, &n.kind.spec().inputs[0])
                });
                let can = status.map(|status| status == WireStatus::Compatible);
                let port_col = match can {
                    Some(true) => theme::teal(),
                    Some(false) => theme::muted(),
                    None => theme::port_color(DataType::Any),
                };
                melt::port_marker(
                    &painter,
                    ip,
                    4. * p.zoom,
                    nodes::model::DataType::Any,
                    if linked { port_col } else { theme::card_bg() },
                    port_col,
                    1.4,
                );
                let pr = ui.interact(
                    Rect::from_center_size(ip, egui::vec2(16., 24.) * p.zoom.max(0.6)),
                    Id::new(("in", n.id, "value")),
                    Sense::click_and_drag(),
                );
                if type_hints || status.is_some() {
                    let hint = status.map_or_else(
                        || "入力ポート · 中継点".to_string(),
                        |status| format!("入力ポート · 中継点\n{}", status.message()),
                    );
                    pr.clone().on_hover_text(hint);
                }
                if can == Some(true) {
                    painter.circle_stroke(ip, 8. * p.zoom, Stroke::new(1.4_f32, theme::teal()));
                }
                if !over_map && !pan_active && active_source.is_none() && pr.hovered() {
                    highlight_wire_port(&painter, ip, p.zoom);
                }
                if !over_map
                    && !pan_active
                    && !wire_primary_owned
                    && !block_wire
                    && !self.wire_drag
                    && pr.clicked()
                    && let Some(status) = status
                {
                    if status == WireStatus::Compatible {
                        keep_wire_source = primary_click_has_shift(ui, &pr);
                        to_connect = self.connecting.take().map(|from| (from, n.id, "value"));
                    } else {
                        self.connecting = None;
                        out.error = Some(status.message().into());
                    }
                }
                if !over_map && !pan_active && !block_wire {
                    self.begin_input_rewire(ui, &pr, n, "value");
                }
                if pr.secondary_clicked() && linked && !over_map {
                    to_disconnect = Some((n.id, "value"));
                }
                let op = output_pos(n, rect, p.pan, p.zoom);
                melt::port_marker(
                    &painter,
                    op,
                    4. * p.zoom,
                    nodes::model::DataType::Any,
                    port_col,
                    port_col,
                    1.0,
                );
                let or = ui.interact(
                    Rect::from_center_size(op, egui::vec2(16., 24.) * p.zoom.max(0.6)),
                    Id::new(("out", n.id)),
                    Sense::click_and_drag(),
                );
                if type_hints {
                    or.clone().on_hover_ui(|ui| {
                        ui.label("出力ポート · 中継点");
                        if metadata_hints {
                            ui.label(crate::output_port_metadata::tooltip(
                                n.kind,
                                nodes::multi_port::PRIMARY_PORT,
                            ));
                        }
                    });
                }
                if !over_map && !pan_active && active_source.is_none() && or.hovered() {
                    highlight_wire_port(&painter, op, p.zoom);
                }
                if !over_map
                    && !pan_active
                    && !block_wire
                    && !wire_primary_owned
                    && (or.clicked() || or.drag_started_by(egui::PointerButton::Primary))
                {
                    self.connecting = Some(n.id);
                }
                if !over_map
                    && !pan_active
                    && !block_wire
                    && !wire_primary_owned
                    && or.drag_started_by(egui::PointerButton::Primary)
                {
                    self.wire_drag = true;
                }
                continue;
            }
            if !overview {
                painter.rect_filled(
                    nr.translate(egui::vec2(0., 3.)),
                    9,
                    Color32::from_rgba_unmultiplied(39, 60, 48, 15),
                );
            }
            painter.rect_filled(
                nr,
                9,
                if n.off {
                    theme::card_off_bg()
                } else {
                    theme::card_bg()
                },
            );
            painter.rect_stroke(
                nr,
                9,
                Stroke::new(
                    if selected { 2. } else { 1_f32 },
                    if selected {
                        theme::teal()
                    } else if root_error {
                        theme::error()
                    } else {
                        theme::card_border()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            if !overview {
                // Header tinted with the category colour, so categories are visible at a glance.
                let header_band = Rect::from_min_size(pos, egui::vec2(WIDTH, HEADER) * p.zoom);
                painter.rect_filled(
                    header_band,
                    egui::CornerRadius {
                        nw: 9,
                        ne: 9,
                        sw: 0,
                        se: 0,
                    },
                    col.gamma_multiply(if n.off { 0.06 } else { 0.18 }),
                );
                painter.line_segment(
                    [
                        pos + egui::vec2(12., HEADER - 2.) * p.zoom,
                        pos + egui::vec2(WIDTH - 12., HEADER - 2.) * p.zoom,
                    ],
                    Stroke::new(1_f32, theme::line()),
                );
            }
            let col = if n.off { Color32::from_gray(170) } else { col };
            if n.baked.is_some() {
                lock_visual::paint_value_lock(&painter, pos, p.zoom, theme::ink());
            }
            painter.circle_filled(pos + egui::vec2(19., 21.) * p.zoom, 4.4 * p.zoom, col);
            if !overview && let Some(text_painter) = clipped_card_painter(&painter, nr) {
                paint_node_title(
                    &text_painter,
                    pos,
                    p.zoom,
                    &n.name,
                    n.baked.is_some(),
                    if n.off { theme::muted() } else { theme::ink() },
                );
            }
            let header = if overview {
                nr
            } else {
                Rect::from_min_size(pos, egui::vec2(WIDTH - 26., HEADER) * p.zoom)
            };
            let hr = ui.interact(
                header,
                Id::new(("node_header", n.id)),
                Sense::click_and_drag(),
            );
            if hr.clicked() && !over_map && !wire_primary_owned && !block_wire {
                self.apply_node_click(Some(n.id), primary_click_has_shift(ui, &hr));
            }
            if hr.drag_started_by(egui::PointerButton::Primary)
                && !wire_primary_owned
                && !block_wire
                && !pan_active
                && !over_map
                && !cancel_node_gesture
                && !node_gesture_active
            {
                self.start_node_drag(ui, p, n.id);
            }
            let fixed_note = lock_visual::value_lock_label(n.baked.is_some());
            hr.clone().on_hover_ui(|ui| {
                if type_hints {
                    ui.label("ノード");
                }
                // The stored full name is independent of the painted ellipsis.
                ui.add(egui::Label::new(n.name.as_str()).wrap());
                ui.label(format!("{}\n{fixed_note}", n.kind.spec().description));
                ui.label(theme::small(status.tooltip(status_report, n.id)));
            });
            // A text editor must stay open when clicked; action buttons still close
            // explicitly. Keep the existing header hit target and popup placement.
            egui::Popup::context_menu(&hr)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    canvas_menu_placement::constrain_menu(ui);
                    ui.label(theme::small("このノード"));
                    let name = &mut p.graph.nodes[*node_index].name;
                    crate::app::inspector_node_name(ui, n.id, name);
                    if ui.button("このノードを選択").clicked() {
                        self.select_only(n.id);
                        ui.close();
                    }
                    if ui.button("このノードを複製").clicked() {
                        self.select_for_action(n.id);
                        out.duplicate = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(if n.preview {
                            "3D プレビューを隠す"
                        } else {
                            "3D プレビューを表示"
                        })
                        .on_hover_text(
                            "このノードだけ · 「表示中」モードの表示対象 · 計算は続きます",
                        )
                        .clicked()
                    {
                        toggle_node_preview(&mut p.graph.nodes[*node_index]);
                        ui.close();
                    }
                    if ui.button("値を見る").clicked() {
                        self.select_only(n.id);
                        out.view_values = true;
                        ui.close();
                    }
                    if n.baked.is_some() {
                        if ui.button("固定を解除").clicked() {
                            self.select_only(n.id);
                            out.unbake = true;
                            ui.close();
                        }
                    } else if ui.button("値として固定").clicked() {
                        self.select_only(n.id);
                        out.bake = true;
                        ui.close();
                    }
                    if ui.button("このノードのヘルプ").clicked() {
                        out.help = Some(n.kind);
                        ui.close();
                    }
                    ui.separator();
                    // These two existing commands operate on the selection if
                    // the clicked node is already included, otherwise just it.
                    let multiple = self.selected.contains(&n.id) && self.selected.len() > 1;
                    ui.label(theme::small(if multiple {
                        "選択ノードの操作"
                    } else {
                        "ノードの操作"
                    }));
                    if ui
                        .button(if multiple {
                            "選択ノードの有効／無効を切り替え"
                        } else if n.off {
                            "有効にする"
                        } else {
                            "無効にする（出力なし）"
                        })
                        .on_hover_text("Ctrl+E は現在の選択に適用します")
                        .clicked()
                    {
                        if !self.selected.contains(&n.id) {
                            self.select_only(n.id);
                        }
                        out.toggle_off = true;
                        ui.close();
                    }
                    if ui
                        .button(if multiple {
                            "選択ノードをグループにする"
                        } else {
                            "グループにする"
                        })
                        .on_hover_text("Ctrl+G は現在の選択に適用します")
                        .clicked()
                    {
                        if !self.selected.contains(&n.id) {
                            self.select_only(n.id);
                        }
                        out.group = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("このノードを削除").clicked() {
                        out.delete = Some(n.id);
                        ui.close();
                    }
                });
            if error.is_some() {
                let badge = melt::error_badge(&painter, nr, p.zoom, blocked_by_failure, root_count);
                if !over_map {
                    ui.interact(badge, Id::new(("error_badge", n.id)), Sense::hover())
                        .on_hover_ui(|ui| show_failure(ui, &p.graph));
                }
            }
            if overview {
                // At overview zoom, keep card silhouettes, selection and wires, not
                // illegible labels/sliders. Zoom in or Shift+F to edit.
                continue;
            }
            if selected {
                let q = Rect::from_center_size(
                    pos + egui::vec2(WIDTH - 38., 20.) * p.zoom,
                    egui::vec2(18., 18.) * p.zoom,
                );
                painter.circle_stroke(q.center(), 7. * p.zoom, Stroke::new(1_f32, theme::muted()));
                painter.text(
                    q.center(),
                    Align2::CENTER_CENTER,
                    "?",
                    FontId::proportional(10.5 * p.zoom),
                    theme::muted(),
                );
                if ui
                    .interact(q, Id::new(("node_help", n.id)), Sense::click())
                    .on_hover_text("このノードのヘルプ · F1")
                    .clicked()
                {
                    out.help = Some(n.kind);
                }
            }
            let eye = Rect::from_center_size(
                pos + egui::vec2(WIDTH - 15., 20.) * p.zoom,
                egui::vec2(20., 22.) * p.zoom,
            );
            melt::eye(
                &painter,
                Rect::from_center_size(eye.center(), egui::vec2(16., 16.) * p.zoom),
                n.preview,
                if n.preview { col } else { theme::muted() },
            );
            if ui
                .interact(eye, Id::new(("node_preview", n.id)), Sense::click())
                .on_hover_text("表示対象を切替（「表示中」モード）")
                .clicked()
            {
                toggle_node_preview(&mut p.graph.nodes[*node_index]);
            }
            if lod == melt::Lod::Header {
                // Header only while zoomed out: no ports, rows or footer.
                continue;
            }
            let slider_keys: Vec<&str> = n
                .kind
                .spec()
                .inputs
                .iter()
                .filter(|s| s.default.is_some() && !n.inputs.contains_key(s.key))
                .take(CARD_SLIDERS)
                .map(|s| s.key)
                .collect();
            for (index, spec) in n.kind.spec().inputs.iter().enumerate() {
                let ip = input_pos(n, index, rect, p.pan, p.zoom);
                let linked = n.inputs.contains_key(spec.key);
                let status =
                    active_source.map(|(_, source)| wire_target_status(source, &blocked, n, spec));
                let can = status.map(|status| status == WireStatus::Compatible);
                let port_col = if can == Some(false) {
                    theme::muted()
                } else if can == Some(true) {
                    theme::teal()
                } else {
                    theme::port_color(spec.kind)
                };
                melt::port_marker(
                    &painter,
                    ip,
                    5. * p.zoom,
                    spec.kind,
                    if linked { port_col } else { theme::card_bg() },
                    port_col,
                    1.6,
                );
                if can == Some(true) {
                    painter.circle_stroke(ip, 8. * p.zoom, Stroke::new(1.4_f32, theme::teal()));
                }
                let pr = ui.interact(
                    Rect::from_center_size(
                        ip,
                        egui::vec2((22. * p.zoom).max(12.), (24. * p.zoom).max(12.)),
                    ),
                    if supports(spec.kind) {
                        Id::new(("in", n.id, spec.key, self.wire_menu_epoch))
                    } else {
                        Id::new(("in", n.id, spec.key))
                    },
                    Sense::click_and_drag(),
                );
                if !over_map && !pan_active && active_source.is_none() && pr.hovered() {
                    highlight_wire_port(&painter, ip, p.zoom);
                }
                if !over_map
                    && !pan_active
                    && !wire_primary_owned
                    && !block_wire
                    && !self.wire_drag
                    && pr.clicked()
                    && let Some(status) = status
                {
                    if status == WireStatus::Compatible {
                        keep_wire_source = primary_click_has_shift(ui, &pr);
                        to_connect = self.connecting.take().map(|from| (from, n.id, spec.key));
                    } else {
                        self.connecting = None;
                        out.error = Some(status.message().into());
                    }
                }
                if !over_map && !pan_active && !block_wire {
                    self.begin_input_rewire(ui, &pr, n, spec.key);
                }
                if !over_map {
                    // Right-click menu, like Grasshopper's parameter menu.
                    let mut cut = false;
                    pr.context_menu(|ui| {
                        canvas_menu_placement::constrain_menu(ui);
                        if supports(spec.kind) && !linked && n.baked.is_none() && !n.off {
                            ui.menu_button("CAD オブジェクトを参照…", |ui| {
                                ui.label(format!("要求型: {}", spec.kind.label()));
                                ui.label("形状は明示更新の参照スナップショットです。");
                                if p.cad_scene.objects().is_empty() {
                                    ui.label("作品に CAD オブジェクトがありません。");
                                }
                                let height = ui.spacing().interact_size.y;
                                egui::ScrollArea::vertical().max_height(260.).show_rows(
                                    ui,
                                    height,
                                    p.cad_scene.objects().len(),
                                    |ui, rows| {
                                        for object in &p.cad_scene.objects()[rows] {
                                            let id = object.id();
                                            let name = &object.metadata().name;
                                            let name = if name.is_empty() {
                                                "無名"
                                            } else {
                                                name.as_str()
                                            };
                                            let label = format!(
                                                "#{} · {}",
                                                id.0,
                                                ui_polish::one_line(name, 32)
                                            );
                                            if ui.button(label).clicked() {
                                                to_reference = Some(CadInputIntent {
                                                    target: n.id,
                                                    key: spec.key,
                                                    object: id,
                                                    epoch: self.wire_menu_epoch,
                                                });
                                                ui.close();
                                            }
                                        }
                                    },
                                );
                                if ui.button("選択を取り消す").clicked() {
                                    ui.close();
                                }
                            });
                            ui.separator();
                        }
                        cut = port_menu(ui, &mut p.graph.nodes[*node_index], spec.key, linked);
                    });
                    if cut {
                        to_disconnect = Some((n.id, spec.key));
                    }
                }
                pr.on_hover_ui(|ui| {
                    ui.label(format!(
                        "{}{} · {}{}{}",
                        if type_hints {
                            "入力ポート · "
                        } else {
                            ""
                        },
                        spec.label,
                        spec.kind.label(),
                        match status {
                            Some(WireStatus::Compatible) => "\n接続できます",
                            Some(WireStatus::Cycle) => "\n循環する接続はできません。",
                            Some(WireStatus::TypeMismatch) => "\n入力と出力の型が合いません。",
                            Some(WireStatus::Fixed) => "\n固定中のノードには接続できません。先に「固定を解除」してください。",
                            None => "",
                        },
                        if linked {
                            "\n右クリックで切断"
                        } else {
                            "\n出力からドラッグ、または出力→入力の順にクリック"
                        }
                    ));
                    if let Some(source) = n.inputs.get(spec.key) {
                        ui.separator();
                        ui.label(theme::small("接続元の出力（入力変換前）"));
                        show_probe_result(ui, evaluation, stale, *source);
                    }
                });
                painter.text(
                    ip + egui::vec2(13., 0.) * p.zoom,
                    Align2::LEFT_CENTER,
                    ui_polish::one_line(spec.label, 6),
                    FontId::proportional(11. * p.zoom),
                    if linked {
                        theme::teal()
                    } else {
                        theme::muted()
                    },
                );
                if p.zoom > 0.62
                    && let Some(default) = spec.default
                    && slider_keys.contains(&spec.key)
                    && !linked
                {
                    // The first numeric inputs have a track and a direct-entry field.
                    // A Number's value field follows the contract shared by its
                    // downstream inputs; its own spec still draws the port/label.
                    let control = (n.kind == NodeKind::Number && spec.key == "value")
                        .then(|| p.graph.number_control_spec(n.id))
                        .flatten();
                    let edit_spec = control.as_ref().unwrap_or(spec);
                    let m = &mut p.graph.nodes[*node_index];
                    let mut value = m.params.get(spec.key).copied().unwrap_or(default);
                    let before = value.to_bits();
                    let track = Rect::from_min_size(
                        ip + egui::vec2(88., -9.) * p.zoom,
                        egui::vec2(60., 18.) * p.zoom,
                    );
                    let width = 60. * p.zoom;
                    ui.scope_builder(
                        egui::UiBuilder::new().id(("canvas_parameter_track", n.id, spec.key)),
                        |ui| {
                            ui.spacing_mut().slider_width = width;
                            ui.put(
                                track,
                                crate::app::parameter_track(&mut value, edit_spec, true),
                            )
                        },
                    );
                    let number = Rect::from_min_size(
                        ip + egui::vec2(153., -10.) * p.zoom,
                        egui::vec2(48., 22.) * p.zoom,
                    );
                    parameter_number(ui, number, n.id, edit_spec, &mut value, p.zoom);
                    if value.to_bits() != before {
                        m.params.insert(spec.key.into(), value);
                    }
                } else if p.zoom > 0.62
                    && let Some(default) = spec.default
                {
                    let vr = Rect::from_min_size(
                        ip + egui::vec2(122., -10.) * p.zoom,
                        egui::vec2(77., 22.) * p.zoom,
                    );
                    if linked {
                        let value = n
                            .inputs
                            .get(spec.key)
                            .and_then(|id| evaluation.and_then(|e| e.outputs.get(id)))
                            .and_then(|r| r.as_ref().ok())
                            .map(|t| {
                                if t.item_count() == 1 {
                                    t.branches
                                        .values()
                                        .flatten()
                                        .next()
                                        .map(|v| match v {
                                            nodes::model::Value::Number(n) => {
                                                format!("{n:.2}")
                                            }
                                            _ => "接続済み".into(),
                                        })
                                        .unwrap_or_default()
                                } else {
                                    format!("{} 個", t.item_count())
                                }
                            })
                            .unwrap_or_else(|| "接続済み".into());
                        painter.text(
                            vr.center(),
                            Align2::CENTER_CENTER,
                            value,
                            FontId::proportional(10. * p.zoom),
                            theme::teal(),
                        );
                    } else {
                        let m = &mut p.graph.nodes[*node_index];
                        let mut value = m.params.get(spec.key).copied().unwrap_or(default);
                        let before = value.to_bits();
                        parameter_number(ui, vr, n.id, spec, &mut value, p.zoom);
                        if value.to_bits() != before {
                            m.params.insert(spec.key.into(), value);
                        }
                    }
                }
            }
            let op = output_pos(n, rect, p.pan, p.zoom);
            let fanout = output_fanout[*node_index];
            let out_col = if error.is_some() {
                theme::error()
            } else {
                theme::port_color(n.kind.spec().output)
            };
            let active = self.connecting == Some(n.id);
            melt::port_marker(
                &painter,
                op,
                6. * p.zoom,
                n.kind.spec().output,
                if fanout > 0 || active {
                    out_col
                } else {
                    theme::card_bg()
                },
                out_col,
                1.6,
            );
            // Shape + fill indicate the state independently of hue.
            if fanout > 0 || active {
                painter.circle_filled(op, 2. * p.zoom, Color32::WHITE);
            }
            if error.is_some() || active {
                painter.circle_stroke(op, 9. * p.zoom, Stroke::new(1.4_f32, out_col));
            }
            let or = ui.interact(
                Rect::from_center_size(op, egui::vec2(24., 24.) * p.zoom),
                Id::new(("out", self.wire_menu_epoch, n.id)),
                Sense::click_and_drag(),
            );
            if !over_map && !pan_active && active_source.is_none() && or.hovered() {
                highlight_wire_port(&painter, op, p.zoom);
            }
            if !over_map
                && !pan_active
                && !block_wire
                && !wire_primary_owned
                && (or.clicked() || or.drag_started_by(egui::PointerButton::Primary))
            {
                self.connecting = Some(n.id);
            }
            if !over_map
                && !pan_active
                && !block_wire
                && !wire_primary_owned
                && or.drag_started_by(egui::PointerButton::Primary)
            {
                self.wire_drag = true;
            }
            // A menu may extend over the map. Keep its popup responsive,
            // but let the minimap retain precedence when opening a new menu.
            let point_output = !n.off && n.kind.spec().output == DataType::Point;
            let socket_visible = or.interact_rect.intersect(rect).is_positive()
                && !map_rect.is_some_and(|r| r.intersects(or.interact_rect));
            let popup_id = egui::Popup::default_response_id(&or);
            let popup_key = (n.id, self.wire_menu_epoch, popup_id);
            let key_open = keyboard_idle
                && point_output
                && socket_visible
                && !pan_active
                && self.selected.len() == 1
                && self.selected.contains(&n.id)
                && ui.memory(|m| m.focused().is_none_or(|f| f == or.id))
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input_mut(|input| {
                    let at = input.events.iter().position(|e| {
                        matches!(e, egui::Event::Key {
                        key: egui::Key::F10, pressed: true, repeat: false, modifiers, ..
                    } if *modifiers == egui::Modifiers::SHIFT)
                    });
                    at.is_some_and(|at| {
                        input.events.remove(at);
                        true
                    })
                });
            if or.secondary_clicked() && self.keyboard_output_popup == Some(popup_key) {
                self.close_coordinate_keyboard_popup(ui.ctx());
            }
            if key_open {
                self.keyboard_output_popup = Some(popup_key);
            }
            let mut from_keyboard = self.keyboard_output_popup == Some(popup_key);
            if from_keyboard && (!socket_visible || !point_output) {
                self.close_coordinate_keyboard_popup(ui.ctx());
                from_keyboard = false;
            }
            if from_keyboard {
                seen_keyboard_popup = true;
            }
            if key_open || !over_map || or.context_menu_opened() {
                let mut popup = egui::Popup::context_menu(&or);
                if from_keyboard {
                    popup = popup.anchor(&or).open_memory(if key_open {
                        Some(egui::SetOpenCommand::Bool(true))
                    } else {
                        None
                    });
                }
                popup.show(|ui| {
                    canvas_menu_placement::constrain_menu(ui);
                    if ui.button("値のプローブを固定").clicked() {
                        self.probe_source = Some(n.id);
                        ui.close();
                    }
                    if point_output {
                        let button = ui.button(EXTRACT_POINT_COORDINATES);
                        if key_open {
                            self.keyboard_coordinate_focus = Some(button.id);
                            button.request_focus();
                        }
                        if button.clicked() {
                            out.coordinates = Some(CoordinateIntent {
                                source: n.id,
                                epoch: self.wire_menu_epoch,
                                requires_selection: from_keyboard,
                                keyboard: from_keyboard
                                    && !button.clicked_by(egui::PointerButton::Primary),
                            });
                            ui.close();
                        }
                    }
                    if fanout > 0
                        && ui
                            .button(format!("すべての出力ワイヤを切断（{fanout} 本）"))
                            .clicked()
                    {
                        to_disconnect_all = Some(n.id);
                        ui.close();
                    }
                });
                if from_keyboard && !or.context_menu_opened() {
                    self.close_coordinate_keyboard_popup(ui.ctx());
                }
            }
            or.on_hover_ui(|ui| {
                ui.label(format!(
                    "{}{}の出力 · {}",
                    if type_hints {
                        "出力ポート · "
                    } else {
                        ""
                    },
                    n.name,
                    n.kind.spec().output.label()
                ));
                // Declared output metadata is a type hint: show it only once
                // the pointer rests, like the prefix above. While the pointer
                // moves or presses, the taller sticky tooltip would cover the
                // port in compact viewports and swallow the right-click.
                if metadata_hints {
                    ui.label(crate::output_port_metadata::tooltip(
                        n.kind,
                        nodes::multi_port::PRIMARY_PORT,
                    ));
                }
                ui.label(format!("接続先: {fanout} 本"));
                show_probe_result(ui, evaluation, stale, n.id);
                if point_output {
                    ui.label(theme::small("右クリックで座標メニュー"));
                    if self.selected.len() == 1 && self.selected.contains(&n.id) {
                        ui.label(theme::small("Shift+F10 でも開けます"));
                    }
                } else {
                    ui.label(theme::small("右クリックでプローブを固定"));
                }
            });
            let footer_split = nr.left() + 112. * p.zoom;
            let status_rect =
                Rect::from_min_max(nr.left_top(), egui::pos2(footer_split, nr.bottom()));
            if let Some(text_painter) = clipped_card_painter(&painter, status_rect) {
                // The footer can traverse all branches. Do not format a status
                // that is guaranteed to be clipped, even for large evaluated trees.
                let text = if graph_error {
                    "グラフエラー".into()
                } else if blocked_by_failure {
                    "上流のエラー".into()
                } else if let Some(message) = error {
                    format!("! {}", short(message, 15))
                } else {
                    status.footer(status_report, n.id)
                };
                text_painter.text(
                    nr.left_bottom() + egui::vec2(13., -13.) * p.zoom,
                    Align2::LEFT_CENTER,
                    text,
                    FontId::proportional(10. * p.zoom),
                    if root_error {
                        theme::error()
                    } else if matches!(
                        status,
                        NodeEvaluationStatus::Complete | NodeEvaluationStatus::Cached
                    ) {
                        theme::teal()
                    } else {
                        theme::muted()
                    },
                );
            }
            let output_rect = Rect::from_min_max(
                egui::pos2(footer_split, nr.bottom() - 26. * p.zoom),
                nr.right_bottom(),
            );
            if let Some(text_painter) = clipped_card_painter(&painter, output_rect) {
                text_painter.text(
                    op - egui::vec2(14., 0.) * p.zoom,
                    Align2::RIGHT_CENTER,
                    n.kind.spec().output.label(),
                    FontId::proportional(10. * p.zoom),
                    out_col,
                );
            }
            if error.is_some() {
                ui.interact(
                    Rect::from_min_max(
                        nr.left_bottom() - egui::vec2(0., 25. * p.zoom),
                        egui::pos2(footer_split, nr.bottom()),
                    ),
                    Id::new(("error", n.id)),
                    Sense::hover(),
                )
                .on_hover_ui(|ui| show_failure(ui, &p.graph));
            }
        }
        // Smart guides are visual only, and use the final moved positions rather
        // than the pre-drag card snapshot. Alt temporarily hides them.
        let primary_down = ui.input(|i| i.pointer.primary_down());
        let focused = ui.input(|i| i.raw.focused);
        if cancel_wire || !focused {
            // Do not splice on a release following Escape or focus loss.
            self.dragging = None;
            self.released_drag = None;
        }
        let smart_gesture =
            !pan_active && !over_map && !cancel_wire && self.connecting.is_none() && focused;
        if smart_gesture
            && primary_down
            && (self.dragging.is_some() || group_dragged)
            && !ui.input(|i| i.modifiers.alt)
        {
            smart_edit::draw_guides(
                &painter,
                p,
                rect,
                &self.node_indices,
                &self.selected,
                &cards,
            );
        }
        // A lost pointer or focus is not a drop. Only the actual primary
        // release event inside the canvas can commit a splice.
        let released_inside = ui.input(|i| {
            i.pointer.primary_released()
                && i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            ..
                        } if rect.contains(*pos)
                    )
                })
        });
        if smart_gesture
            && !group_dragged
            && (released_inside || (primary_down && pointer.is_some_and(|pos| rect.contains(pos))))
            && self.selected.len() == 1
            && let Some(id) = self
                .dragging
                .or(self.released_drag.take())
                .filter(|id| self.selected.contains(id))
            && let Some(hit) = smart_edit::nearest_insertion(p, &self.node_indices, rect, id)
        {
            let plan = smart_edit::insertion_plan(&p.graph, &self.node_indices, id, hit);
            let (color, hint) = match &plan {
                Ok(_) => (theme::teal(), "ここに挿入します"),
                Err(reason) => (theme::error(), *reason),
            };
            bezier(&painter, hit.a, hit.b, Stroke::new(4.5_f32, color));
            painter.text(
                hit.a.lerp(hit.b, 0.5) + egui::vec2(0., -10.),
                Align2::CENTER_BOTTOM,
                hint,
                FontId::proportional(12.),
                color,
            );
            if released_inside && !primary_down {
                match plan {
                    Ok(plan) => {
                        if let Err(error) = smart_edit::commit_insertion(&mut p.graph, plan) {
                            out.error = Some(error);
                        }
                    }
                    Err(reason) => out.error = Some(reason.into()),
                }
            }
        }
        // egui captures the pointer for the output widget during a drag, so
        // Response::hovered on the target is not a reliable release test.
        if self.wire_drag && (wire_release.is_some() || !primary_down) {
            self.wire_drag = false;
            if let Some(from) = self.connecting.take()
                && let Some((at, shift)) = wire_release
                && !pan_active
                && !over_map
            {
                if let Some(target) = wire_target {
                    if target.status == WireStatus::Compatible {
                        if let Some(rewire) = self.rewire {
                            if from == rewire.from
                                && let Err(e) = rewire.commit(&mut p.graph, target.node, target.key)
                            {
                                out.error = Some(e);
                            }
                        } else {
                            keep_wire_source = shift;
                            to_connect = Some((from, target.node, target.key));
                        }
                    } else {
                        out.error = Some(target.status.message().into());
                    }
                } else if self.rewire.is_none() && !card_under && rect.contains(at) {
                    out.drop_wire = Some((from, to_world(at, rect, p.pan, p.zoom)));
                }
            }
            self.rewire = None;
        }
        if let Some((from, to, key)) = to_connect
            && commit_wire(&mut p.graph, &mut out, from, to, key)
            && keep_wire_source
        {
            // Shift keeps the source armed for the next input.
            self.connecting = Some(from);
        }
        if let Some((to, key)) = to_disconnect {
            p.graph.disconnect(to, key);
        }
        // The midpoint menu represents a specific edge, not whatever
        // may now be connected to the same input.
        if let Some((from, to, key)) = to_disconnect_wire
            && p.graph.node(to).and_then(|node| node.inputs.get(&key)) == Some(&from)
        {
            p.graph.disconnect(to, &key);
        }
        if let Some(source) = to_disconnect_all {
            disconnect_output(&mut p.graph, source);
        }
        if let Some((from, to, key, at)) = to_insert {
            let world = to_world(at, rect, p.pan, p.zoom);
            let position = [world[0] - DOT_W / 2., world[1] - DOT_H / 2.];
            match insert_reroute(&mut p.graph, from, to, &key, position) {
                Ok(id) => self.select_only(id),
                Err(e) => out.error = Some(e),
            }
        }
        if let Some((edge, candidate, at)) = to_insert_node {
            let world = to_world(at, rect, p.pan, p.zoom);
            let position = [world[0] - WIDTH / 2., world[1] - HEADER / 2.];
            match midpoint_insert::commit(&mut p.graph, &edge, candidate, position) {
                Ok(id) => self.select_only(id),
                Err(e) => out.error = Some(e),
            }
        }
        if let (Some(id), Some(pointer)) = (self.connecting, pointer)
            && let Some(index) = self.node_indices.get(id)
        {
            // Cards and committed wires were painted from the pre-drag frame.
            // A header drag or snap can already have updated the live graph.
            // Prefer the same snapshot as the visible marker for this preview.
            // An off-screen source has no painted marker; use its live node.
            let n = cards
                .iter()
                .find(|(_, node, _)| node.id == id)
                .map_or(&p.graph.nodes[index], |(_, node, _)| node);
            let target = wire_target.filter(|_| active_source.is_some_and(|(from, _)| from == id));
            let end = target.map_or(pointer, |target| target.position);
            let occupied = target.is_some_and(|target| {
                target.linked
                    && self
                        .rewire
                        .is_some_and(|rewire| !rewire.is_origin(target.node, target.key))
            });
            let color = target.map_or_else(theme::teal, |target| {
                if target.status == WireStatus::Compatible && !occupied {
                    theme::teal()
                } else {
                    theme::error()
                }
            });
            bezier(
                &painter,
                output_pos(n, rect, p.pan, p.zoom),
                end,
                Stroke::new(2_f32, color),
            );
            if let Some(target) = target {
                painter.circle_stroke(end, 10., Stroke::new(2_f32, color));
                if target.status != WireStatus::Compatible || occupied {
                    draw_invalid_wire_target(&painter, end, color);
                }
                let hint = if occupied {
                    "接続済みの入力へは移動できません"
                } else if target.status == WireStatus::Compatible {
                    if let Some(rewire) = self.rewire {
                        if rewire.is_origin(target.node, target.key) {
                            "元の配線を保持します"
                        } else {
                            "配線を移動します"
                        }
                    } else if target.linked {
                        "接続を置き換えます"
                    } else {
                        target.status.message()
                    }
                } else {
                    target.status.message()
                };
                painter.text(
                    end + egui::vec2(12., 12.),
                    Align2::LEFT_TOP,
                    hint,
                    FontId::proportional(12.),
                    color,
                );
                if target.status == WireStatus::Compatible {
                    painter.text(
                        end + egui::vec2(12., 28.),
                        Align2::LEFT_TOP,
                        "Shift で連続接続",
                        FontId::proportional(11.),
                        theme::muted(),
                    );
                }
            }
            painter.text(
                pointer + egui::vec2(12., -10.),
                Align2::LEFT_BOTTOM,
                n.kind.spec().output.label(),
                FontId::proportional(12.),
                theme::port_color(n.kind.spec().output),
            );
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.clear_node_drag();
        }
        if p.graph.nodes.is_empty() {
            painter.text(
                rect.center() - egui::vec2(0., 62.),
                Align2::CENTER_CENTER,
                "ここから、形をつくろう。",
                FontId::proportional(24.),
                theme::ink(),
            );
            let area = Rect::from_center_size(rect.center(), egui::vec2(360., 40.));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.add_space(((area.width() - 304.) / 2.).max(0.));
                    if melt::tool_button(
                        ui,
                        melt::Tool::Plus,
                        "ノードを追加",
                        "検索してノードを置く  Tab / Ctrl+K",
                        true,
                        true,
                    )
                    .clicked()
                    {
                        out.add_at = Some(to_world(rect.center(), rect, p.pan, p.zoom));
                    }
                    if melt::tool_button(
                        ui,
                        melt::Tool::Open,
                        "作品例を開く",
                        "できあがった作品例から始める",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        out.open_templates = true;
                    }
                },
            );
            for (i, line) in [
                "1  Tab を押してノードを探して置く（例: 円）",
                "2  右の丸から次の左の丸へドラッグしてつなぐ",
                "3  Ctrl+S で保存。形ができたら「書き出し」",
            ]
            .into_iter()
            .enumerate()
            {
                painter.text(
                    rect.center() + egui::vec2(0., 48. + 20. * i as f32),
                    Align2::CENTER_CENTER,
                    line,
                    FontId::proportional(12.5),
                    theme::muted(),
                );
            }
        }
        let selection_lock = lock_visual::selection_summary(&p.graph, &self.selected);
        let hint = if self.rewire.is_some() {
            "未接続の入力へドラッグして配線を移動 · Esc または空白で中止"
        } else if self.connecting.is_some() {
            "入力へドラッグして接続  ·  Esc で中止  ·  空いた所で離すと検索して追加"
        } else {
            "ドラッグで移動  ·  ホイールで拡大  ·  中ボタンでパン  ·  線: 細=1個  二重=リスト  点線=ツリー  ·  ? でノード検索"
        };
        painter.rect_filled(
            Rect::from_min_max(
                rect.left_bottom() - egui::vec2(0., 29.),
                rect.right_bottom(),
            ),
            0,
            theme::canvas_bg().gamma_multiply(0.98),
        );
        painter.text(
            rect.left_bottom() + egui::vec2(16., -15.),
            Align2::LEFT_CENTER,
            if rect.width() < 520. {
                if self.connecting.is_some() {
                    "入力へ接続 · Esc で中止"
                } else {
                    "Tab: 追加 · ?: 操作一覧"
                }
            } else if self.connecting.is_some() || self.rewire.is_some() {
                hint
            } else {
                selection_lock.unwrap_or(hint)
            },
            FontId::proportional(10.5),
            theme::muted(),
        );
        if let Some(map) = map_rect {
            self.draw_minimap(ui, &painter, p, rect, map);
        }
        if let Some(id) = self.probe_source {
            if let Some(node) = p.graph.node(id) {
                let mut open = true;
                let mut close_compact = false;
                egui::Window::new("ワイヤの値")
                    .id(Id::new("canvas_data_probe"))
                    .open(&mut open)
                    .default_width(340.)
                    .show(ui.ctx(), |ui| {
                        // At a short viewport the title-bar X stays useful
                        // for a pointer, but make dismissal discoverable in
                        // the regular tab order before clipped content.
                        if ui.ctx().content_rect().height() < 150. {
                            let dismiss = ui.small_button("プローブを閉じる");
                            if dismiss.clicked() {
                                close_compact = true;
                                ui.memory_mut(|m| m.surrender_focus(dismiss.id));
                            }
                        }
                        ui.label(&node.name);
                        show_pinned_probe_result(ui, evaluation, stale, id);
                    });
                if !open || close_compact {
                    self.probe_source = None;
                }
            } else {
                self.probe_source = None;
            }
        }
        if !seen_keyboard_popup {
            self.close_coordinate_keyboard_popup(ui.ctx());
        }
        if let Some(action) = to_reference {
            match self.commit_cad_input(p, action) {
                Ok(Some(_)) => {
                    self.connecting = None;
                    self.wire_drag = false;
                    ui.ctx().request_repaint();
                }
                Ok(None) => {}
                Err(error) => out.error = Some(error),
            }
        }
        self.output_fanout = output_fanout;
        out
    }

    fn draw_minimap(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        p: &mut Project,
        canvas: Rect,
        map: Rect,
    ) {
        let inner = map.shrink(8.);
        let dark = theme::is_dark();
        let pixels_per_point = ui.ctx().pixels_per_point();
        let options = ui.ctx().tessellation_options(|options| *options);
        if self.minimap.as_ref().is_none_or(|drawing| {
            drawing.inner != inner
                || drawing.dark != dark
                || drawing.pixels_per_point != pixels_per_point
                || drawing.options != options
                || drawing.selected != self.selected
                // In-frame insertion can change the length after validation.
                // Position writes explicitly invalidate the drawing at their
                // mutation sites; external edits are checked on the next show.
                || drawing.nodes.len() != p.graph.nodes.len()
        }) {
            self.minimap = MinimapDrawing::new(
                &p.graph.nodes,
                &self.selected,
                inner,
                dark,
                pixels_per_point,
                options,
            );
        }
        let Some(drawing) = &self.minimap else {
            return;
        };
        let response = ui
            .interact(map, Id::new("canvas_minimap"), Sense::click_and_drag())
            .on_hover_text("ミニマップ：クリックで中心を移動・表示枠をドラッグ");
        let primary = egui::PointerButton::Primary;
        if !ui.input(|i| i.raw.focused) {
            self.minimap_drag_offset = None;
        } else {
            if response.drag_started_by(primary)
                && let Some(origin) = ui
                    .input(|i| i.pointer.press_origin())
                    .or(response.interact_pointer_pos())
            {
                self.minimap_drag_offset = Some(drawing.drag_offset(origin, canvas, p.pan, p.zoom));
            }
            let released = response.drag_stopped_by(primary);
            // Use the actual release event, not a subsequent hover in the same frame.
            let clicked = response.clicked_by(primary);
            let position = if released || clicked {
                ui.input(|i| {
                    i.events.iter().rev().find_map(|event| match event {
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            ..
                        } => Some(*pos),
                        _ => None,
                    })
                })
            } else {
                response.interact_pointer_pos()
            };
            let offset = if clicked {
                Some(Vec2::ZERO)
            } else if response.dragged_by(primary) || released {
                self.minimap_drag_offset
            } else {
                None
            };
            if let (Some(pos), Some(offset)) = (position, offset) {
                p.pan = drawing.pan_for(pos, offset, canvas, p.zoom);
                ui.ctx().request_repaint();
            }
            if released || !ui.input(|i| i.pointer.primary_down()) {
                self.minimap_drag_offset = None;
            }
        }
        painter.rect_filled(map, 8, theme::panel_bg());
        painter.rect_stroke(
            map,
            8,
            Stroke::new(1_f32, theme::card_border()),
            egui::StrokeKind::Inside,
        );
        let mini = painter.with_clip_rect(inner);
        mini.add(drawing.shape.clone());
        let view = drawing.viewport(canvas, p.pan, p.zoom);
        let visible = view.intersect(inner);
        if visible.is_positive() {
            mini.rect_filled(visible, 2, theme::teal().gamma_multiply(0.14));
            // Clip the real outline, not a replacement outline along the map edge.
            mini.rect_stroke(
                view,
                2,
                Stroke::new(1.5_f32, theme::teal()),
                egui::StrokeKind::Inside,
            );
        }
        let (marker, inside) = drawing.position_marker(view.center());
        if inside {
            mini.circle_filled(marker, 2., theme::teal());
        } else {
            // Keep a hollow position indicator visible even when the entire
            // viewport is outside the graph. Inset it to avoid clipping.
            mini.circle_stroke(marker, 3., Stroke::new(1.5_f32, theme::teal()));
        }
    }
}

#[cfg(test)]
#[path = "canvas_minimap_tests.rs"]
mod minimap_tests;

impl GraphCanvas {
    /// Coloured rectangles behind member nodes. The label band selects (click), moves
    /// (drag) and edits (right-click: rename, colour, ungroup) the group.
    fn draw_groups(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        p: &mut Project,
        rect: Rect,
        pan_active: bool,
    ) -> bool {
        let mut group_dragged = false;
        let mut remove = None;
        for layout in group_layouts(p, &self.node_indices, rect) {
            let gi = layout.index;
            let Some(group) = p.graph.groups.get(gi).cloned() else {
                continue;
            };
            let gr = annotation_group_rect(layout.bounds, &group, p.zoom);
            if !rect.intersects(gr) {
                continue;
            }
            let [r, g, b] = group.color;
            let color = Color32::from_rgb(r, g, b);
            painter.rect_filled(gr, 12, Color32::from_rgba_unmultiplied(r, g, b, 30));
            painter.rect_stroke(
                gr,
                12,
                Stroke::new(1_f32, color.gamma_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
            let band = Rect::from_min_size(gr.min, egui::vec2(gr.width(), 24. * p.zoom));
            let name = if group.name.is_empty() {
                "グループ"
            } else {
                group.name.as_str()
            };
            // Live, de-duplicated members in saved order (see group_layouts).
            let members = &layout.members;
            let label = if group.collapsed {
                format!("▸ {} ノード非表示 · {name}", members.len())
            } else {
                format!("▾ {name}")
            };
            painter.with_clip_rect(band).text(
                band.left_center() + egui::vec2(10. * p.zoom, 0.),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(12. * p.zoom),
                color,
            );
            if !group.collapsed && !group.description.is_empty() {
                let description_band =
                    Rect::from_min_size(band.left_bottom(), egui::vec2(gr.width(), 22. * p.zoom));
                painter.with_clip_rect(description_band).text(
                    description_band.left_center() + egui::vec2(10. * p.zoom, 0.),
                    Align2::LEFT_CENTER,
                    group.description.lines().next().unwrap_or_default(),
                    FontId::proportional(11. * p.zoom),
                    theme::ink(),
                );
            }
            let lr = ui
                .interact(band, Id::new(("group_band", gi)), Sense::click_and_drag())
                .on_hover_text(format!(
                    "{name}\n{}\nクリックで選択 · ドラッグで移動 · ダブルクリックで折りたたみ／展開 · 右クリックで名前・色・説明・解除\n折りたたみ中はカードと関連配線を非表示（計算・接続は維持）",
                    group.description
                ));
            let mut toggle = !pan_active && lr.double_clicked();
            if !pan_active && (lr.clicked() || lr.drag_started_by(egui::PointerButton::Primary)) {
                if group.collapsed {
                    self.selected.clear();
                } else {
                    let hidden = annotations::collapsed_members(&p.graph);
                    self.selected = members
                        .iter()
                        .copied()
                        .filter(|id| !hidden.contains(id))
                        .collect();
                }
            }
            if !pan_active && lr.dragged_by(egui::PointerButton::Primary) {
                group_dragged = true;
                // On threshold crossing, include movement since pointer-down.
                // Subsequent frames apply only their new motion.
                let delta = if lr.drag_started_by(egui::PointerButton::Primary) {
                    lr.total_drag_delta().unwrap_or_else(|| lr.drag_delta())
                } else {
                    lr.drag_delta()
                };
                let mut d = delta / p.zoom;
                // Group movement precedes later pointer queries in this frame.
                self.hit_index.invalidate_validation();
                // Clamp a single translation against every member so the group
                // keeps its shape at the coordinate limit. Legacy files may
                // contain repeated member IDs; each live node moves once, even
                // when several nested groups share it.
                for id in members {
                    if let Some(index) = self.node_indices.get(*id) {
                        let [x, y] = p.graph.nodes[index].position;
                        d.x = d.x.clamp(-1e6 - x, 1e6 - x);
                        d.y = d.y.clamp(-1e6 - y, 1e6 - y);
                    }
                }
                for id in members {
                    if let Some(index) = self.node_indices.get(*id) {
                        let m = &mut p.graph.nodes[index];
                        let before = m.position;
                        m.position[0] = (m.position[0] + d.x).clamp(-1e6, 1e6);
                        m.position[1] = (m.position[1] + d.y).clamp(-1e6, 1e6);
                        if m.position != before {
                            self.minimap = None;
                        }
                    }
                }
            }
            lr.context_menu(|ui| {
                canvas_menu_placement::constrain_menu(ui);
                if let Some(g) = p.graph.groups.get_mut(gi) {
                    ui.label(theme::small("グループ名"));
                    if ui.text_edit_singleline(&mut g.name).changed() {
                        g.name = annotations::truncate_bytes(&g.name, MAX_GROUP_NAME_BYTES);
                    }
                    ui.label(theme::small("グループの説明"));
                    if ui.text_edit_multiline(&mut g.description).changed() {
                        g.description = annotations::truncate_bytes(
                            &g.description,
                            MAX_GROUP_DESCRIPTION_BYTES,
                        );
                    }
                    ui.horizontal(|ui| {
                        for c in GROUP_COLORS {
                            let (sw, resp) =
                                ui.allocate_exact_size(egui::vec2(18., 18.), Sense::click());
                            ui.painter().circle_filled(
                                sw.center(),
                                7.,
                                Color32::from_rgb(c[0], c[1], c[2]),
                            );
                            if g.color == c {
                                ui.painter().circle_stroke(
                                    sw.center(),
                                    8.5,
                                    Stroke::new(1.5_f32, theme::ink()),
                                );
                            }
                            if resp.clicked() {
                                g.color = c;
                            }
                        }
                    });
                }
                ui.label(theme::small(
                    "所属ノードの編集はキャンバス空白の右クリックから",
                ));
                if ui
                    .button(if group.collapsed {
                        "グループを展開"
                    } else {
                        "グループを折りたたむ"
                    })
                    .clicked()
                {
                    toggle = true;
                    ui.close();
                }
                if ui.button("グループを解除（ノードは残す）").clicked() {
                    remove = Some(gi);
                    ui.close();
                }
            });
            if toggle && let Some(g) = p.graph.groups.get_mut(gi) {
                g.collapsed = !g.collapsed;
                if g.collapsed {
                    self.selected.retain(|id| !members.contains(id));
                }
                ui.ctx().request_repaint();
            }
        }
        if let Some(gi) = remove
            && gi < p.graph.groups.len()
        {
            p.graph.groups.remove(gi);
        }
        group_dragged
    }

    /// Sticky notes: drag to move, double-click to edit, right-click to delete.
    fn draw_notes(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        p: &mut Project,
        rect: Rect,
        pan_active: bool,
    ) {
        let mut remove = None;
        let width = NOTE_WIDTH * p.zoom;
        for ni in 0..p.graph.notes.len() {
            let Some(note) = p.graph.notes.get(ni).cloned() else {
                continue;
            };
            let pos = to_screen(note.position, rect, p.pan, p.zoom);
            let editing = self.editing_note == Some(ni);
            let (text, color) = if note.text.is_empty() {
                ("ダブルクリックでメモを書く".to_owned(), theme::muted())
            } else {
                (note.text.clone(), theme::ink())
            };
            let galley = painter.layout(
                text,
                FontId::proportional(12. * p.zoom),
                color,
                width - 20. * p.zoom,
            );
            let title = (!note.title.is_empty()).then(|| {
                painter.layout(
                    note.title.clone(),
                    FontId::proportional(15. * p.zoom),
                    theme::ink(),
                    width - 20. * p.zoom,
                )
            });
            let title_height = title.as_ref().map_or(0., |g| g.size().y + 6. * p.zoom);
            let h = title_height
                + (galley.size().y + 20. * p.zoom).max((if editing { 90. } else { 40. }) * p.zoom);
            let nr = Rect::from_min_size(pos, egui::vec2(width, h));
            let text_id = ui.make_persistent_id(("note_text", ni));
            let mut editor_rect = nr.shrink(6. * p.zoom);
            // The body editor starts below an optional note heading.
            editor_rect.min.y += title_height;
            let editor_rect = editor_rect.intersect(rect);
            if editing && !editor_rect.is_positive() {
                // Hidden text widgets must not hold focus or return in edit mode.
                crate::app::ime_input::discard(ui, text_id);
                ui.memory_mut(|memory| memory.surrender_focus(text_id));
                self.editing_note = None;
                self.note_focus = false;
                continue;
            }
            if !rect.intersects(nr.expand(10.)) {
                continue;
            }
            painter.rect_filled(
                nr.translate(egui::vec2(0., 2.)),
                6,
                Color32::from_black_alpha(14),
            );
            painter.rect_filled(nr, 6, note_fill());
            painter.rect_stroke(
                nr,
                6,
                Stroke::new(1_f32, theme::note_border()),
                egui::StrokeKind::Inside,
            );
            if let Some(title) = title {
                painter.galley(nr.min + egui::vec2(10., 10.) * p.zoom, title, theme::ink());
            }
            if editing {
                if let Some(n) = p.graph.notes.get_mut(ni) {
                    if self.note_focus {
                        // Widget IDs use indices; a fresh edit must not inherit
                        // composition state from a previous note at this index.
                        crate::app::ime_input::discard(ui, text_id);
                    }
                    let te = note_text_editor(
                        ui,
                        &mut n.text,
                        text_id,
                        editor_rect,
                        p.zoom,
                        self.note_focus,
                    )
                    .inner;
                    if n.text.len() > MAX_NOTE_BYTES {
                        n.text = annotations::truncate_bytes(&n.text, MAX_NOTE_BYTES);
                    }
                    if self.note_focus {
                        te.request_focus();
                        self.note_focus = false;
                    } else if te.lost_focus() {
                        // Clicking/dragging the scrollbar is part of editing,
                        // not an instruction to close the editor.
                        let inside_press = ui.input(|i| {
                            i.raw.focused
                                && i.pointer.any_down()
                                && i.pointer
                                    .interact_pos()
                                    .is_some_and(|pos| editor_rect.contains(pos))
                        });
                        if inside_press {
                            te.request_focus();
                        } else {
                            crate::app::ime_input::discard(ui, text_id);
                            self.editing_note = None;
                        }
                    }
                }
                continue;
            }
            painter.galley(
                nr.min + egui::vec2(10. * p.zoom, 10. * p.zoom + title_height),
                galley,
                color,
            );
            let r = ui
                .interact(nr, Id::new(("note", ni)), Sense::click_and_drag())
                .on_hover_text("ドラッグで移動 · ダブルクリックで編集 · 右クリックで見出し・削除");
            if r.double_clicked() {
                self.editing_note = Some(ni);
                self.note_focus = true;
            }
            if !pan_active && r.dragged_by(egui::PointerButton::Primary) {
                let delta = if r.drag_started_by(egui::PointerButton::Primary) {
                    r.total_drag_delta().unwrap_or_else(|| r.drag_delta())
                } else {
                    r.drag_delta()
                };
                let d = delta / p.zoom;
                if let Some(n) = p.graph.notes.get_mut(ni) {
                    n.position[0] = (n.position[0] + d.x).clamp(-1e6, 1e6);
                    n.position[1] = (n.position[1] + d.y).clamp(-1e6, 1e6);
                }
            }
            r.context_menu(|ui| {
                canvas_menu_placement::constrain_menu(ui);
                if let Some(n) = p.graph.notes.get_mut(ni) {
                    ui.label(theme::small("メモの見出し"));
                    let id = ui.make_persistent_id(("canvas_note_title", ni));
                    let (_response, committed) = crate::app::ime_input::composition_text(
                        ui,
                        id,
                        &n.title,
                        |ui, draft, id| ui.add(egui::TextEdit::singleline(draft).id(id)),
                    );
                    #[cfg(test)]
                    {
                        self.note_title_widget = Some((
                            ni,
                            _response.id,
                            _response.interact_rect,
                            _response.layer_id,
                        ));
                    }
                    if let Some(committed) = committed {
                        n.title = annotations::truncate_bytes(&committed, MAX_NOTE_TITLE_BYTES);
                    }
                }
                if ui.button("編集").clicked() {
                    self.editing_note = Some(ni);
                    self.note_focus = true;
                    ui.close();
                }
                if ui.button("メモを削除").clicked() {
                    remove = Some(ni);
                    ui.close();
                }
            });
        }
        if let Some(ni) = remove
            && ni < p.graph.notes.len()
        {
            p.graph.notes.remove(ni);
            if let Some(index) = self.editing_note.take() {
                let text_id = ui.make_persistent_id(("note_text", index));
                crate::app::ime_input::discard(ui, text_id);
                ui.memory_mut(|memory| memory.surrender_focus(text_id));
            }
            self.note_focus = false;
        }
        if let Some(index) = self.editing_note.filter(|i| *i >= p.graph.notes.len()) {
            let text_id = ui.make_persistent_id(("note_text", index));
            crate::app::ime_input::discard(ui, text_id);
            ui.memory_mut(|memory| memory.surrender_focus(text_id));
            self.editing_note = None;
            self.note_focus = false;
        }
    }
    /// Start editing a note that was just created.
    pub fn edit_note(&mut self, index: usize) {
        self.editing_note = Some(index);
        self.note_focus = true;
    }
}

/// First release belongs to the captured gesture, even if another pointer
/// event follows in this repaint. Losing the pointer/focus before release
/// terminates the gesture without inventing movement.
fn pointer_drag_sample(ui: &egui::Ui, button: egui::PointerButton) -> Option<(Pos2, bool)> {
    ui.input(|i| {
        if !i.raw.focused {
            return None;
        }
        for event in &i.raw.events {
            match event {
                egui::Event::PointerGone | egui::Event::WindowFocused(false) => return None,
                egui::Event::PointerButton {
                    pos,
                    button: released_button,
                    pressed: false,
                    ..
                } if *released_button == button => return Some((*pos, true)),
                _ => {}
            }
        }
        if i.pointer.button_down(button) {
            i.pointer.interact_pos().map(|pos| (pos, false))
        } else {
            None
        }
    })
}

/// Mouse modifiers are captured at the release event, before subsequent keys.
fn primary_click_has_shift(ui: &egui::Ui, hit: &egui::Response) -> bool {
    if !hit.clicked_by(egui::PointerButton::Primary) {
        // Keep keyboard/accessibility activation as a plain click.
        return false;
    }
    let to_local = ui.ctx().layer_transform_from_global(hit.layer_id);
    let max_click_distance = ui
        .ctx()
        .options(|options| options.input_options.max_click_dist);
    ui.input(|input| {
        let mut press: Option<egui::Pos2> = None;
        let mut dragged = false;
        let mut shift = None;
        for event in &input.events {
            match *event {
                egui::Event::PointerMoved(pos) => {
                    dragged |= press.is_some_and(|start| start.distance(pos) > max_click_distance);
                }
                egui::Event::PointerButton {
                    pos, pressed: true, ..
                } => {
                    press = Some(pos);
                    dragged = false;
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    modifiers,
                } => {
                    // A drag that starts and exceeds egui's click distance in this
                    // frame cannot be the already-qualified click on this response.
                    if button == egui::PointerButton::Primary
                        && !dragged
                        && hit
                            .interact_rect
                            .contains(to_local.map_or(pos, |t| t * pos))
                        && shift.replace(modifiers.shift).is_some()
                    {
                        // egui does not expose which of these clicks the response used.
                        return input.modifiers.shift;
                    }
                    press = None;
                    dragged = false;
                }
                _ => {}
            }
        }
        shift.unwrap_or(false)
    })
}

fn show_probe_result(ui: &mut egui::Ui, evaluation: Option<&Evaluation>, stale: bool, id: NodeId) {
    if stale {
        ui.label(theme::small("更新中 · 最新の値を待っています"));
        return;
    }
    match evaluation.and_then(|evaluation| evaluation.outputs.get(&id)) {
        Some(Ok(tree)) => data_view::show_probe(ui, tree),
        Some(Err(message)) => {
            ui.colored_label(
                theme::error(),
                format!("評価エラー: {}", short(message, 96)),
            );
        }
        None => {
            ui.label(theme::small("未計算"));
        }
    }
}

/// A pinned probe uses the complete paginated viewer; hover remains lightweight.
fn show_pinned_probe_result(
    ui: &mut egui::Ui,
    evaluation: Option<&Evaluation>,
    stale: bool,
    id: NodeId,
) {
    ui.label(theme::small("接続元の出力（入力変換前）"));
    if !stale && let Some(Ok(tree)) = evaluation.and_then(|evaluation| evaluation.outputs.get(&id))
    {
        data_view::show_tree(ui, tree, &format!("wire-probe-{id}"), 260.);
    } else {
        show_probe_result(ui, evaluation, stale, id);
    }
}

/// First `max` characters of `text`, with an ellipsis when cut.
fn short(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().nth(max).is_some() {
        out.push('…');
    }
    out
}

fn frame_rect_usable(rect: Rect) -> bool {
    [rect.width(), rect.height()]
        .into_iter()
        .all(|length| length.is_finite() && length >= 4.)
}

fn fit_transform(bounds: Rect, rect: Rect, margin: Vec2, min_zoom: f32) -> ([f32; 2], f32) {
    let zoom = ((rect.width() - margin.x).max(1.) / bounds.width().max(1.))
        .min((rect.height() - margin.y).max(1.) / bounds.height().max(1.))
        .clamp(min_zoom, 1.15);
    let pan = rect.size() / 2. - bounds.center().to_vec2() * zoom;
    (
        [pan.x.clamp(-1.0e7, 1.0e7), pan.y.clamp(-1.0e7, 1.0e7)],
        zoom,
    )
}

fn keyboard_zoom_delta(i: &egui::InputState) -> f32 {
    use egui::{Event, Key};
    if !i.raw.focused
        || i.pointer.any_down()
        || i.pointer.any_pressed()
        || i.raw
            .events
            .iter()
            .any(|e| matches!(e, Event::Ime(_) | Event::WindowFocused(false)))
    {
        return 0.;
    }
    let mut steps = (false, false);
    for e in &i.events {
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            repeat: false,
            ..
        } = e
        else {
            continue;
        };
        if modifiers.command || modifiers.ctrl || modifiers.mac_cmd || modifiers.alt {
            continue;
        }
        match key {
            Key::Plus => steps.0 = true, // Shift+= on US, plus on JIS, or numpad Add.
            Key::Minus if !modifiers.shift => steps.1 = true, // Never physical fallback for '_'.
            _ => {}
        }
    }
    let scroll_10pct = 1.1_f32.ln() / 0.002;
    (i32::from(steps.0) - i32::from(steps.1)) as f32 * scroll_10pct
}

fn pan_by(p: &mut Project, delta: Vec2) {
    if delta.x.is_finite() && delta.y.is_finite() {
        p.pan[0] = (p.pan[0] + delta.x).clamp(-1.0e7, 1.0e7);
        p.pan[1] = (p.pan[1] + delta.y).clamp(-1.0e7, 1.0e7);
    }
}

// egui routes Ctrl/Cmd-wheel and pinch into zoom_delta, separately from
// smooth_scroll_delta. Its smoothed zoom tail can outlive the modifier.
fn zoom_pointer(
    p: &mut Project,
    rect: Rect,
    pointer: Option<Pos2>,
    preset: ui_polish::NavPreset,
    scroll_y: f32,
    factor: f32,
) {
    let Some(pos) = pointer.filter(|pos| rect.contains(*pos)) else {
        return;
    };
    let delta = if preset == ui_polish::NavPreset::Trackpad {
        // Plain trackpad scrolling is still handled by the existing pan path.
        // Do not reinterpret its residual scroll as a second zoom.
        if !factor.is_finite() || factor <= 0. || factor == 1. {
            return;
        }
        (f64::from(factor).ln() / 0.002) as f32
    } else if scroll_y.abs() > 0.1 {
        scroll_y
    } else {
        return;
    };
    zoom_about(p, rect, pos, delta);
}

fn zoom_about(p: &mut Project, rect: Rect, pos: Pos2, scroll: f32) {
    if !scroll.is_finite()
        || scroll == 0.
        || !p.zoom.is_finite()
        || p.zoom <= 0.
        || !pos.x.is_finite()
        || !pos.y.is_finite()
        || !rect.min.x.is_finite()
        || !rect.min.y.is_finite()
        || p.pan.iter().any(|v| !v.is_finite())
    {
        return;
    }
    // A fit can start below the ordinary manual zoom floor. Recover smoothly
    // from that overview instead of jumping to 10% on the first wheel/key step.
    let min_zoom = 0.1_f32.min(p.zoom).max(MIN_CANVAS_ZOOM);
    let next = (p.zoom * (scroll.clamp(-500., 500.) * 0.002).exp()).clamp(min_zoom, 2.5);
    if next == p.zoom {
        // Saturation or sub-ULP motion must not repeatedly round the pan.
        return;
    }
    // Solve the anchor equation directly in logical screen points, with only
    // one rounding back to the stored f32 pan. Use the actual clamped zoom.
    let ratio = f64::from(next) / f64::from(p.zoom);
    let local = [
        f64::from(pos.x) - f64::from(rect.min.x),
        f64::from(pos.y) - f64::from(rect.min.y),
    ];
    let pan: [f64; 2] =
        std::array::from_fn(|i| local[i] + (f64::from(p.pan[i]) - local[i]) * ratio);
    // Clamping only the translation would break the cursor anchor. Reject
    // the entire step when the ideal translation exceeds the stored bounds.
    if pan.iter().any(|v| !v.is_finite() || v.abs() > 1.0e7) {
        return;
    }
    p.pan = pan.map(|v| v as f32);
    p.zoom = next;
}

/// Pointer reach (screen px) for the wire hover probe.
const WIRE_PROBE_RADIUS: f32 = 8.;
/// Pointer reach (screen px) for the midpoint reroute/insertion handle.
const WIRE_INSERT_RADIUS: f32 = 14.;

// All drawing and sampling use the same screen-space cubic controls.
fn wire_control_points(a: Pos2, b: Pos2) -> [Pos2; 4] {
    let handle = ((b.x - a.x).abs() * 0.5).clamp(40., 160.);
    [a, a + Vec2::new(handle, 0.), b - Vec2::new(handle, 0.), b]
}

// A cubic lies inside its control hull, but a reverse wire's horizontal handles
// can bend back outside the endpoint span. Bound the curve itself so distant
// reverse wires are culled instead of expanding towards the viewport.
fn wire_control_bounds([p0, p1, p2, p3]: [Pos2; 4]) -> Rect {
    // Exact axis extrema of the cubic. Derivative roots give the turning points;
    // endpoints cover monotone spans.
    fn extents(p0: f32, p1: f32, p2: f32, p3: f32) -> (f32, f32) {
        let (p0, p1, p2, p3) = (f64::from(p0), f64::from(p1), f64::from(p2), f64::from(p3));
        let (mut lo, mut hi) = (p0.min(p3), p0.max(p3));
        let a = p1 - p0;
        let b = p2 - p1;
        let c = p3 - p2;
        let q2 = a - 2.0 * b + c;
        let q1 = 2.0 * (b - a);
        let q0 = a;
        let mut visit = |t: f64| {
            if t > 0.0 && t < 1.0 {
                let u = 1.0 - t;
                let value =
                    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
                lo = lo.min(value);
                hi = hi.max(value);
            }
        };
        if q2 == 0.0 {
            if q1 != 0.0 {
                visit(-q0 / q1);
            }
        } else {
            let discriminant = q1 * q1 - 4.0 * q2 * q0;
            if discriminant >= 0.0 {
                let root = discriminant.sqrt();
                visit((-q1 - root) / (2.0 * q2));
                visit((-q1 + root) / (2.0 * q2));
            }
        }
        (lo as f32, hi as f32)
    }
    let (x0, x1) = extents(p0.x, p1.x, p2.x, p3.x);
    let (y0, y1) = extents(p0.y, p1.y, p2.y, p3.y);
    // The margin covers the widest wire stroke and the probe/insertion hit radii,
    // so culling never drops a wire the pointer can still reach.
    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)).expand(WIRE_INSERT_RADIUS)
}

fn wire_bounds(a: Pos2, b: Pos2) -> Rect {
    wire_control_bounds(wire_control_points(a, b))
}

const fn cubic_weights<const N: usize>() -> [[f32; 4]; N] {
    let mut weights = [[0.; 4]; N];
    let denom = if N > 1 { N - 1 } else { 1 };
    let mut i = 0;
    while i < N {
        let t = i as f32 / denom as f32;
        let u = 1. - t;
        weights[i] = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
        i += 1;
    }
    weights
}

const WIRE_SAMPLE_WEIGHTS: [[f32; 4]; 41] = cubic_weights::<41>();

fn cubic_points<const N: usize>([p0, p1, p2, p3]: [Pos2; 4], weights: &[[f32; 4]; N]) -> [Pos2; N] {
    std::array::from_fn(|i| {
        let [a, b, c, d] = weights[i];
        (p0.to_vec2() * a + p1.to_vec2() * b + p2.to_vec2() * c + p3.to_vec2() * d).to_pos2()
    })
}

fn cubic<const N: usize>(a: Pos2, b: Pos2) -> [Pos2; N] {
    cubic_points(wire_control_points(a, b), &cubic_weights::<N>())
}

// Only geometry is cached: identity, colour, style, connection and selection
// still come from the live edge. Bit-exact screen endpoints preserve the
// existing f32 sampling and hit test, including when projects reuse node IDs.
const MAX_WIRE_SAMPLE_CACHE: usize = 16_384;

struct WireSamples {
    points: [Pos2; 41],
    frame: u64,
}

#[derive(Default)]
struct WireSampleCache {
    entries: HashMap<[u32; 4], WireSamples>,
    frame: u64,
    #[cfg(test)]
    generated: usize,
}

impl WireSampleCache {
    fn get<'a>(
        &'a mut self,
        controls: [Pos2; 4],
        scratch: &'a mut Option<[Pos2; 41]>,
    ) -> &'a [Pos2; 41] {
        use std::collections::hash_map::Entry;

        let a = controls[0];
        let b = controls[3];
        let key = [a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits()];
        let admit = self.entries.len() < MAX_WIRE_SAMPLE_CACHE;
        match self.entries.entry(key) {
            Entry::Occupied(entry) => {
                let value = entry.into_mut();
                value.frame = self.frame;
                &value.points
            }
            Entry::Vacant(entry) if admit => {
                #[cfg(test)]
                {
                    self.generated += 1;
                }
                &entry
                    .insert(WireSamples {
                        points: cubic_points(controls, &WIRE_SAMPLE_WEIGHTS),
                        frame: self.frame,
                    })
                    .points
            }
            Entry::Vacant(_) => {
                #[cfg(test)]
                {
                    self.generated += 1;
                }
                scratch.insert(cubic_points(controls, &WIRE_SAMPLE_WEIGHTS))
            }
        }
    }

    fn finish_frame(&mut self) {
        self.entries
            .retain(|_, samples| samples.frame == self.frame);
        self.frame = self.frame.wrapping_add(1);
    }
}

/// Value preview only. Ties use immutable edge identity instead of draw order.
#[derive(Clone, Copy)]
struct WireProbe<'a> {
    from: NodeId,
    to: NodeId,
    key: &'a str,
    distance: f32,
    at_midpoint: bool,
}

impl WireProbe<'_> {
    fn is_closer_than(self, previous: Self) -> bool {
        self.distance
            .total_cmp(&previous.distance)
            .then_with(|| {
                (self.to, self.key, self.from).cmp(&(previous.to, previous.key, previous.from))
            })
            .is_lt()
    }
}

fn wire_probe_distance(a: Pos2, b: Pos2, bounds: Rect, pointer: Pos2) -> Option<f32> {
    if !bounds.expand(WIRE_PROBE_RADIUS).contains(pointer) {
        return None;
    }
    wire_sample_distance(&cubic::<41>(a, b), pointer)
}

fn wire_sample_distance(points: &[Pos2; 41], pointer: Pos2) -> Option<f32> {
    // Conservative local rejection: only segments near the pointer need a
    // projection/division. Four extra points cover rounding at the supported
    // large pan/zoom coordinates. The 41 samples and distance metric stay intact.
    let side = 2. * (WIRE_PROBE_RADIUS + 4.);
    let probe_rect = Rect::from_center_size(pointer, egui::vec2(side, side));
    let mut distance = f32::INFINITY;
    for segment in points.windows(2) {
        if !Rect::from_two_pos(segment[0], segment[1]).intersects(probe_rect) {
            continue;
        }
        let delta = segment[1] - segment[0];
        let length_sq = delta.length_sq();
        let t = if length_sq > 0. {
            ((pointer - segment[0]).dot(delta) / length_sq).clamp(0., 1.)
        } else {
            0.
        };
        distance = distance.min(pointer.distance_sq(segment[0] + delta * t));
        if distance == 0. {
            break;
        }
    }
    (distance <= WIRE_PROBE_RADIUS * WIRE_PROBE_RADIUS).then_some(distance)
}

fn highlight_wire_port(painter: &egui::Painter, center: Pos2, zoom: f32) {
    painter.circle_stroke(
        center,
        9. * zoom.max(0.65),
        Stroke::new(1.5_f32, theme::teal()),
    );
}

fn draw_invalid_wire_target(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(2_f32, color);
    for delta in [egui::vec2(4., 4.), egui::vec2(4., -4.)] {
        painter.line_segment([center - delta, center + delta], stroke);
    }
}

/// Parametric interval of a line segment inside the clip rectangle.
fn clip_segment(start: Pos2, end: Pos2, clip: Rect) -> Option<[f64; 2]> {
    let mut enter = 0.0_f64;
    let mut exit = 1.0_f64;
    for (a, b, min, max) in [
        (start.x, end.x, clip.min.x, clip.max.x),
        (start.y, end.y, clip.min.y, clip.max.y),
    ] {
        let a = f64::from(a);
        let delta = f64::from(b) - a;
        if delta == 0.0 {
            if a < f64::from(min) || a > f64::from(max) {
                return None;
            }
            continue;
        }
        let t0 = (f64::from(min) - a) / delta;
        let t1 = (f64::from(max) - a) / delta;
        enter = enter.max(t0.min(t1));
        exit = exit.min(t0.max(t1));
        if enter >= exit {
            return None;
        }
    }
    Some([enter, exit])
}

fn dashed_wire_shapes(
    points: &[Pos2],
    clip: Rect,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) -> Vec<Shape> {
    // Clip outside the painter's rectangle so stroke ends and antialiasing are hidden.
    let clip = clip.expand(stroke.width + 2.0);
    if points.iter().all(|point| clip.contains(*point)) {
        return Shape::dashed_line(points, stroke, dash, gap);
    }
    let dash = f64::from(dash);
    let period = dash + f64::from(gap);
    let mut phase = 0.0_f64;
    let mut shapes = Vec::new();
    for segment in points.windows(2) {
        let start = segment[0];
        let end = segment[1];
        let dx = f64::from(end.x) - f64::from(start.x);
        let dy = f64::from(end.y) - f64::from(start.y);
        let length = (dx * dx + dy * dy).sqrt();
        if length == 0.0 || !length.is_finite() {
            continue;
        }
        if let Some([enter, exit]) = clip_segment(start, end, clip) {
            let first = enter * length;
            let last = exit * length;
            // Skip every whole offscreen dash period in one operation, retaining phase
            // along the full polyline so the pattern follows the wire when panning.
            let mut at = first - (first + phase).rem_euclid(period);
            let point_at = |distance| {
                let t = distance / length;
                egui::pos2(
                    (f64::from(start.x) + dx * t) as f32,
                    (f64::from(start.y) + dy * t) as f32,
                )
            };
            while at < last {
                let from = at.max(first);
                let to = (at + dash).min(last);
                if to > from {
                    shapes.push(Shape::line_segment([point_at(from), point_at(to)], stroke));
                }
                at += period;
            }
        }
        phase = (phase + length).rem_euclid(period);
    }
    shapes
}

/// Input transform options shared by the input-port menu and node inspector.
/// The numeric values are the existing saved `PortTransform` codes.
pub(crate) const INPUT_TRANSFORM_OPTIONS: [(f64, &str); 6] = [
    (0., "そのまま"),
    (1., "Flatten（1本のリストにする）"),
    (2., "Graft（1個ずつ枝にする）"),
    (3., "Simplify（共通の枝番号を省く）"),
    (4., "Reverse（各リストを逆順）"),
    (5., "Reparameterize（曲線のパラメータを0〜1に）"),
];

pub(crate) fn input_transform_label(value: f64) -> &'static str {
    INPUT_TRANSFORM_OPTIONS
        .iter()
        .find_map(|&(mode, label)| (mode == value).then_some(label))
        .unwrap_or("入力変換の設定値が無効です")
}

/// Right-click menu of an input port: set the input transform and wire display.
/// Returns `true` to disconnect.
fn port_menu(ui: &mut egui::Ui, node: &mut Node, key: &str, linked: bool) -> bool {
    use nodes::data_tree::{PORT_PREFIX, WIRE_PREFIX};
    let mut cut = false;
    if nodes::data_tree_nodes::supports_transform(node.kind) {
        ui.label(theme::small("データの扱い"));
        let tkey = format!("{PORT_PREFIX}{key}");
        let current = node.params.get(&tkey).copied().unwrap_or(0.);
        for (value, label) in INPUT_TRANSFORM_OPTIONS {
            if ui.selectable_label(current == value, label).clicked() {
                if value == 0. {
                    node.params.remove(&tkey);
                } else {
                    node.params.insert(tkey.clone(), value);
                }
                ui.close();
            }
        }
        ui.separator();
    }
    if nodes::data_tree_nodes::supports_invert(node.kind, key) {
        let ikey = format!("{}{key}", nodes::data_tree_nodes::INVERT_PREFIX);
        let active = node.params.get(&ikey) == Some(&1.);
        if ui
            .selectable_label(active, "Invert（0 / 非0を反転）")
            .clicked()
        {
            if active {
                node.params.remove(&ikey);
            } else {
                node.params.insert(ikey, 1.);
            }
            ui.close();
        }
        ui.separator();
    }
    ui.label(theme::small("ワイヤの表示"));
    let wkey = format!("{WIRE_PREFIX}{key}");
    let current = node.params.get(&wkey).copied().unwrap_or(0.);
    for (value, label) in [
        (0., "標準"),
        (1., "うっすら（選ぶと濃くなる）"),
        (2., "非表示（選ぶと見える）"),
    ] {
        if ui.selectable_label(current == value, label).clicked() {
            if value == 0. {
                node.params.remove(&wkey);
            } else {
                node.params.insert(wkey.clone(), value);
            }
            ui.close();
        }
    }
    if linked {
        ui.separator();
        if ui.button("切断").clicked() {
            cut = true;
            ui.close();
        }
    }
    cut
}

/// The wire only needs a category, not exact item counts. In particular,
/// a multi-branch tree is dashed even if all of its branches are empty.
/// Do not visit every branch for every visible outgoing wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WireStyle {
    Empty,
    Item,
    List,
    Tree,
}

impl WireStyle {
    fn of(tree: &nodes::model::Tree) -> Self {
        match tree.branches.len() {
            0 => Self::Empty,
            1 => match tree.branches.values().next().map_or(0, Vec::len) {
                0 => Self::Empty,
                1 => Self::Item,
                _ => Self::List,
            },
            _ => Self::Tree,
        }
    }
}

/// Strength of wires that do not touch the selected nodes. Display only: the
/// graph, values and previews are the same in every mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WireFocus {
    /// Every wire keeps the same strength (the look before this setting existed).
    Off,
    /// Default: wires of the selection stay strong, the rest are faint.
    #[default]
    Faint,
    /// The rest are drawn very faintly.
    Fainter,
    /// Hide unrelated wires until the selection is cleared.
    SelectedOnly,
}

impl WireFocus {
    /// Parses the `wire_focus=` line of settings.txt. Unknown text means the default.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "off" => Some(Self::Off),
            "faint" => Some(Self::Faint),
            "fainter" => Some(Self::Fainter),
            "selected_only" => Some(Self::SelectedOnly),
            _ => None,
        }
    }

    pub fn setting(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Faint => "faint",
            Self::Fainter => "fainter",
            Self::SelectedOnly => "selected_only",
        }
    }

    /// A selected endpoint reveals even a per-input hidden wire. Without a
    /// selection, the individual input's display preference still applies.
    fn shows_wire(self, display: f64, any_selected: bool, related: bool) -> bool {
        related || (display != 2. && (!any_selected || self != Self::SelectedOnly))
    }

    /// Multiplier on the alpha of a wire that does not touch the selection.
    pub fn unrelated_factor(self) -> f32 {
        match self {
            Self::Off => 1.,
            Self::Faint => 0.35,
            Self::Fainter => 0.12,
            Self::SelectedOnly => 0.,
        }
    }
}

/// Applies `WireFocus` to one wire colour. Wires touching the selection are unchanged,
/// and with no selection every wire is unchanged.
fn focus_wire_color(
    color: Color32,
    focus: WireFocus,
    any_selected: bool,
    related: bool,
) -> Color32 {
    if focus == WireFocus::Off || !any_selected || related {
        color
    } else {
        color.gamma_multiply(focus.unrelated_factor())
    }
}

/// A wire styled by the shape of the data flowing through it:
/// one item = thin solid, list = double line, tree = dashed, empty = thin grey dots.
fn wire(
    painter: &egui::Painter,
    controls: [Pos2; 4],
    points: Option<&[Pos2; 41]>,
    shape: Option<WireStyle>,
    color: Color32,
    selected: bool,
    zoom: f32,
) {
    let w = if theme::is_melt() {
        melt::wire_width(selected)
    } else if selected {
        2.4
    } else {
        1.7_f32
    };
    match shape {
        Some(WireStyle::List) => {
            bezier_controls(painter, controls, Stroke::new(w + 2.8, color));
            bezier_controls(painter, controls, Stroke::new(1.3_f32, theme::canvas_bg()));
        }
        Some(WireStyle::Tree) => {
            let points = points.expect("tree wire samples");
            painter.extend(dashed_wire_shapes(
                points,
                painter.clip_rect(),
                Stroke::new(w + 0.6, color),
                8. * zoom.max(0.5),
                5. * zoom.max(0.5),
            ));
        }
        Some(WireStyle::Empty) => {
            let points = points.expect("empty wire samples");
            painter.extend(dashed_wire_shapes(
                points,
                painter.clip_rect(),
                Stroke::new(1.2_f32, Color32::from_gray(175)),
                3.,
                4.,
            ));
        }
        _ => bezier_controls(painter, controls, Stroke::new(w, color)),
    }
}

fn bezier(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    bezier_controls(painter, wire_control_points(a, b), stroke);
}

fn bezier_controls(painter: &egui::Painter, controls: [Pos2; 4], stroke: Stroke) {
    painter.add(Shape::CubicBezier(
        egui::epaint::CubicBezierShape::from_points_stroke(
            controls,
            false,
            Color32::TRANSPARENT,
            stroke,
        ),
    ));
}

#[cfg(test)]
#[path = "canvas_clipped_text_tests.rs"]
mod clipped_text_tests;

#[cfg(test)]
#[test]
fn clipped_card_text_keeps_original_clip_for_partial_cards() {
    let ctx = egui::Context::default();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400., 300.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let clip = Rect::from_min_max(egui::pos2(100., 100.), egui::pos2(200., 200.));
                let painter = ui.painter().with_clip_rect(clip);
                let partial = Rect::from_min_max(egui::pos2(180., 120.), egui::pos2(230., 150.));
                let outside = partial.translate(egui::vec2(100., 0.));
                assert!(clipped_card_painter(&painter, outside).is_none());
                assert_eq!(
                    clipped_card_painter(&painter, partial).unwrap().clip_rect(),
                    painter.with_clip_rect(partial).clip_rect()
                );
                assert_eq!(
                    clipped_card_painter(&painter, clip).unwrap().clip_rect(),
                    clip
                );
            });
        },
    );
}

#[cfg(test)]
#[path = "canvas_perf.rs"]
mod perf;

#[cfg(test)]
#[path = "canvas_layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
#[path = "canvas_numeric_tests.rs"]
mod numeric_tests;

#[cfg(test)]
#[path = "canvas_wire_anchor_tests.rs"]
mod wire_anchor_tests;

#[cfg(test)]
#[path = "canvas_cursor_zoom_tests.rs"]
mod cursor_zoom_tests;

#[cfg(test)]
#[path = "canvas_frame_budget_tests.rs"]
mod frame_budget_tests;

#[cfg(test)]
#[test]
fn frame_budget_dense_fanout_matches_sparse_id_reference() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Add, [50_000., 0.]).unwrap();
    graph.connect(a, b, "a").unwrap();
    graph.connect(a, b, "b").unwrap();
    let mut ids = NodeIndices::default();
    // Reorder and use large sparse IDs; scratch size still follows node count.
    let sparse = |id: NodeId| id * 100_000 + 17;
    for node in &mut graph.nodes {
        node.id = sparse(node.id);
        for source in node.inputs.values_mut() {
            *source = sparse(*source);
        }
    }
    for _ in 0..2 {
        graph.nodes.reverse();
        ids.update(&graph.nodes);
        let mut dense = vec![0; graph.nodes.len()];
        let mut reference = HashMap::<NodeId, usize>::new();
        for node in &graph.nodes {
            for source in node.inputs.values() {
                ids.count_source(&mut dense, *source).unwrap();
                *reference.entry(*source).or_default() += 1;
            }
        }
        assert!(ids.count_source(&mut dense, u64::MAX).is_none());
        for (i, node) in graph.nodes.iter().enumerate() {
            assert_eq!(dense[i], reference.get(&node.id).copied().unwrap_or(0));
        }
        assert_eq!(dense[ids.get(sparse(a)).unwrap()], 2);
    }
}

#[cfg(test)]
#[path = "canvas_node_menu_tests.rs"]
mod node_menu_tests;

#[cfg(test)]
mod keyboard_zoom_tests {
    use super::*;

    #[test]
    fn real_text_edit_ime_handoff_never_zooms_the_canvas() {
        use egui::{Event, ImeEvent, Key, Modifiers};

        for disabled_event in [false, true] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let editor = Id::new("keyboard_zoom_ime_handoff");
            let mut draft = String::new();
            let mut p = Project::new("keyboard zoom IME handoff", Graph::default());
            let mut canvas = GraphCanvas::default();
            let mut time = 0.;
            let tap = || {
                [true, false]
                    .into_iter()
                    .map(|pressed| Event::Key {
                        key: Key::Plus,
                        physical_key: Some(Key::Equals),
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::SHIFT,
                    })
                    .collect::<Vec<_>>()
            };
            let mut run = |p: &mut Project, events, relinquish: bool| {
                time += 0.15;
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(700., 500.))),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        // Same ordering as NodesApp::update: snapshot focus before
                        // the earlier panel may close/disable its active editor.
                        canvas.allow_keyboard_zoom_once(!ctx.wants_keyboard_input());
                        if relinquish {
                            assert_eq!(ctx.memory(|m| m.focused()), Some(editor));
                            ctx.memory_mut(|m| m.surrender_focus(editor));
                        }
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.add(egui::TextEdit::singleline(&mut draft).id(editor));
                            if relinquish {
                                assert!(!ctx.wants_keyboard_input());
                                ctx.input(|i| {
                                    let is_ime = |e: &Event| matches!(e, Event::Ime(_));
                                    assert_eq!(i.raw.events.iter().any(is_ime), disabled_event);
                                    assert!(!i.events.iter().any(is_ime));
                                    // The raw veto is independent of the start-focus
                                    // veto; a no-event handoff exercises the latter.
                                    assert_eq!(keyboard_zoom_delta(i) == 0., disabled_event);
                                });
                            }
                            canvas.show_with_coordinate_keys(ui, p, None, false, true);
                        });
                    },
                );
                assert_eq!(
                    frame.platform_output.ime.is_some(),
                    ctx.wants_keyboard_input()
                );
            };
            run(&mut p, vec![], false);
            ctx.memory_mut(|m| m.request_focus(editor));
            run(&mut p, vec![], false);
            run(
                &mut p,
                vec![
                    Event::Ime(ImeEvent::Enabled),
                    Event::Ime(ImeEvent::Preedit("変換中".into())),
                ],
                false,
            );
            let before = (p.zoom, p.pan);
            let mut logical_plus = tap();
            logical_plus.insert(1, Event::Text("+".into()));
            // A live preedit need not emit a new IME event in every frame.
            run(&mut p, logical_plus.clone(), false);
            assert_eq!((p.zoom, p.pan), before);
            let mut handoff = logical_plus;
            if disabled_event {
                handoff.insert(0, Event::Ime(ImeEvent::Disabled));
            }
            run(&mut p, handoff, true);
            assert_eq!((p.zoom, p.pan), before);
            // Keep keyboard-only navigation available once the handoff is done.
            run(&mut p, tap(), false);
            assert!((p.zoom - before.0 * 1.1).abs() < 1e-5);
        }
    }

    #[test]
    fn real_canvas_logical_plus_minus_zoom_only_with_idle_focus() {
        let ctx = egui::Context::default();
        let mut p = Project::new("keyboard zoom", Graph::default());
        let mut canvas = GraphCanvas::default();
        let tap = |k, mods| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key: k,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: mods,
                })
                .collect::<Vec<_>>()
        };
        let mut run = |p: &mut Project, events, gate: bool, start: bool| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(700., 500.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    canvas.allow_keyboard_zoom_once(start);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = canvas.show_with_coordinate_keys(ui, p, None, false, gate);
                    });
                },
            );
            canvas.last_rect.unwrap()
        };
        let initial = run(&mut p, vec![], true, true);
        let pos = initial.center();
        let original = p.zoom;
        let anchor = to_world(pos, initial, p.pan, p.zoom);
        let mut plus_with_text = tap(egui::Key::Plus, egui::Modifiers::SHIFT);
        plus_with_text.insert(1, egui::Event::Text("+".into()));
        let first = run(&mut p, plus_with_text, true, true);
        assert!((p.zoom - original * 1.1).abs() < 1e-5);
        assert_eq!(first.center(), pos);
        let world = to_world(pos, first, p.pan, p.zoom);
        assert!((world[0] - anchor[0]).abs() < 1e-4 && (world[1] - anchor[1]).abs() < 1e-4);
        let after = p.zoom;
        let pan = p.pan;
        let mut ime = tap(egui::Key::Plus, egui::Modifiers::NONE);
        ime.insert(0, egui::Event::Ime(egui::ImeEvent::Disabled));
        for (events, allowed, start) in [
            (tap(egui::Key::Plus, egui::Modifiers::CTRL), true, true),
            (tap(egui::Key::Plus, egui::Modifiers::NONE), false, true),
            (tap(egui::Key::Plus, egui::Modifiers::NONE), true, false),
            (ime, true, true),
            (tap(egui::Key::Minus, egui::Modifiers::SHIFT), true, true),
        ] {
            run(&mut p, events, allowed, start);
            assert_eq!(p.zoom, after);
            assert_eq!(p.pan, pan);
        }
        let _ = run(
            &mut p,
            tap(egui::Key::Minus, egui::Modifiers::NONE),
            true,
            true,
        );
        assert!((p.zoom - original).abs() < 1e-5);
    }
}

#[cfg(test)]
mod premium_tests {
    use super::*;

    #[test]
    fn wire_focus_dims_only_wires_unrelated_to_a_selection() {
        let strong = Color32::from_rgb(200, 220, 210);
        // Off keeps the previous look even with a selection.
        assert_eq!(
            focus_wire_color(strong, WireFocus::Off, true, false),
            strong
        );
        // No selection: nothing is dimmed.
        assert_eq!(
            focus_wire_color(strong, WireFocus::Faint, false, false),
            strong
        );
        // Related wires stay strong; unrelated ones are faded.
        assert_eq!(
            focus_wire_color(strong, WireFocus::Faint, true, true),
            strong
        );
        let faded = focus_wire_color(strong, WireFocus::Faint, true, false);
        assert!(faded.a() < strong.a());
        assert!(focus_wire_color(strong, WireFocus::Fainter, true, false).a() < faded.a());
        assert_eq!(WireFocus::default(), WireFocus::Faint);
        assert_eq!(WireFocus::parse(" fainter "), Some(WireFocus::Fainter));
        assert_eq!(WireFocus::parse("loud"), None);
        for mode in [
            WireFocus::Off,
            WireFocus::Faint,
            WireFocus::Fainter,
            WireFocus::SelectedOnly,
        ] {
            assert_eq!(WireFocus::parse(mode.setting()), Some(mode));
        }
    }

    #[test]
    fn selected_only_wire_focus_preserves_connections_and_evaluation() {
        use nodes::model::Value;

        fn has_wire(shape: &Shape, a: Pos2, b: Pos2) -> bool {
            match shape {
                Shape::CubicBezier(curve) => curve.points[0] == a && curve.points[3] == b,
                Shape::Vec(shapes) => shapes.iter().any(|shape| has_wire(shape, a, b)),
                _ => false,
            }
        }

        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let b = graph.add(NodeKind::Add, [330., 40.]).unwrap();
        let c = graph.add(NodeKind::Add, [630., 40.]).unwrap();
        let d = graph.add(NodeKind::Number, [30., 300.]).unwrap();
        let e = graph.add(NodeKind::Add, [330., 300.]).unwrap();
        for (id, key, value) in [
            (a, "value", 3.),
            (b, "b", 4.),
            (c, "b", 5.),
            (d, "value", 11.),
            (e, "b", 2.),
        ] {
            graph.node_mut(id).unwrap().params.insert(key.into(), value);
        }
        for (from, to) in [(a, b), (b, c), (d, e)] {
            graph.connect(from, to, "a").unwrap();
        }
        let all_visible = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);

        // The existing per-input hidden and faint preferences are independent
        // of the global focus setting and must never remove an input value.
        let key = format!("{}a", nodes::data_tree::WIRE_PREFIX);
        graph.node_mut(c).unwrap().params.insert(key.clone(), 2.);
        graph.node_mut(e).unwrap().params.insert(key, 1.);
        let mut evaluator = nodes::engine::Evaluator::default();
        let baseline = evaluator.evaluate(&graph, &|| false);
        assert_eq!(baseline.outputs, all_visible.outputs);
        for (id, expected) in [(b, 7.), (c, 12.), (e, 13.)] {
            let tree = baseline.outputs[&id].as_ref().unwrap();
            assert_eq!(tree.item_count(), 1);
            assert_eq!(
                tree.branches.values().flatten().next(),
                Some(&Value::Number(expected))
            );
        }

        let mut project = Project::new("wire focus fixture", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let before = serde_json::to_vec(&project).unwrap();
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        for (mode, selection, expected) in [
            (WireFocus::Off, vec![], [true, false, true]),
            (WireFocus::Faint, vec![b], [true, true, true]),
            (WireFocus::Fainter, vec![b], [true, true, true]),
            (WireFocus::SelectedOnly, vec![b], [true, true, false]),
            (WireFocus::SelectedOnly, vec![a], [true, false, false]),
            (WireFocus::SelectedOnly, vec![e], [false, false, true]),
            (WireFocus::SelectedOnly, vec![a, e], [true, false, true]),
            (WireFocus::SelectedOnly, vec![c], [false, true, false]),
            (WireFocus::SelectedOnly, vec![], [true, false, true]),
            (WireFocus::Off, vec![b], [true, true, true]),
        ] {
            canvas.wire_focus = WireFocus::parse(mode.setting()).unwrap();
            canvas.selected = selection.into_iter().collect();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 650.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let outcome = canvas.show(ui, &mut project, Some(&baseline), false);
                        assert!(outcome.error.is_none());
                    });
                },
            );
            let rect = canvas.last_rect.unwrap();
            for ((from, to), visible) in [(a, b), (b, c), (d, e)].into_iter().zip(expected) {
                let start = output_pos(
                    project.graph.node(from).unwrap(),
                    rect,
                    project.pan,
                    project.zoom,
                );
                let end = input_pos(
                    project.graph.node(to).unwrap(),
                    0,
                    rect,
                    project.pan,
                    project.zoom,
                );
                assert_eq!(
                    output
                        .shapes
                        .iter()
                        .any(|shape| has_wire(&shape.shape, start, end)),
                    visible,
                    "{mode:?}: {from} -> {to}, selection {:?}",
                    canvas.selected
                );
            }
            assert_eq!(serde_json::to_vec(&project).unwrap(), before);
            let result = evaluator.evaluate(&project.graph, &|| false);
            assert_eq!(result.outputs, baseline.outputs);
            assert_eq!(result.computed, 0, "focus must not invalidate evaluation");
        }

        // A click on an unrelated, hidden midpoint must not insert a reroute.
        // It is empty canvas until selection is cleared and the wire reappears.
        canvas.wire_focus = WireFocus::SelectedOnly;
        canvas.select_only(b);
        wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        let rect = canvas.last_rect.unwrap();
        let start = output_pos(
            project.graph.node(d).unwrap(),
            rect,
            project.pan,
            project.zoom,
        );
        let end = input_pos(
            project.graph.node(e).unwrap(),
            0,
            rect,
            project.pan,
            project.zoom,
        );
        wire_click(
            |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
            start.lerp(end, 0.5),
            egui::PointerButton::Primary,
            false,
        );
        assert!(canvas.probe_source.is_none());
        assert_eq!(serde_json::to_vec(&project).unwrap(), before);
    }

    #[test]
    fn wire_probe_uses_bounded_curve_distance_and_stable_nearest_ties() {
        let left = Pos2::new(0., 0.);
        let right = Pos2::new(500., 190.);
        let points = cubic::<41>(left, right);
        let pointer = points[10];
        let mid = left.lerp(right, 0.5);
        assert!(pointer.distance(mid) > 50.);
        assert_eq!(
            wire_probe_distance(left, right, wire_bounds(left, right), pointer),
            Some(0.)
        );
        assert_eq!(
            wire_probe_distance(
                left,
                right,
                wire_bounds(left, right),
                pointer + egui::vec2(0., 42.)
            ),
            None
        );
        let near = WireProbe {
            from: 5,
            to: 8,
            key: "a",
            distance: 1.,
            at_midpoint: false,
        };
        let far = WireProbe {
            from: 0,
            to: 1,
            key: "a",
            distance: 4.,
            at_midpoint: false,
        };
        let equal = WireProbe {
            distance: 1.,
            ..far
        };
        assert!(near.is_closer_than(far));
        assert!(!far.is_closer_than(near));
        assert!(equal.is_closer_than(near));
        assert!(!near.is_closer_than(equal));
    }

    // Unpruned reference with exactly the previous 41-point hover metric.
    fn reference_wire_probe(a: Pos2, b: Pos2, pointer: Pos2) -> Option<f32> {
        let distance = cubic::<41>(a, b)
            .windows(2)
            .fold(f32::INFINITY, |best, segment| {
                let delta = segment[1] - segment[0];
                let length_sq = delta.length_sq();
                let t = if length_sq > 0. {
                    ((pointer - segment[0]).dot(delta) / length_sq).clamp(0., 1.)
                } else {
                    0.
                };
                best.min(pointer.distance_sq(segment[0] + delta * t))
            });
        (distance <= 64.).then_some(distance)
    }

    fn probe_fixture(index: usize) -> (Pos2, Pos2, Pos2) {
        let i = index as f32;
        let x = (i % 173.) * 19. - 1600.;
        let y = (i % 97.) * 13. - 600.;
        let a = egui::pos2(x, y);
        let b = egui::pos2(
            x + ((i * 31.) % 2500.) - 1250.,
            y + ((i * 17.) % 1100.) - 550.,
        );
        let point = cubic::<41>(a, b)[index % 41];
        let pointer = point + egui::vec2((i % 23.) - 11., (i % 31.) - 15.);
        (a, b, pointer)
    }

    #[test]
    fn wire_probe_pruning_preserves_reference_distances_at_scale() {
        for index in 0..12_000 {
            let (a, b, pointer) = probe_fixture(index);
            assert_eq!(
                wire_probe_distance(a, b, wire_bounds(a, b), pointer),
                reference_wire_probe(a, b, pointer),
                "fixture {index}"
            );
        }
        for (a, b) in [
            (Pos2::ZERO, Pos2::ZERO),
            (egui::pos2(-1.25e7, 100.), egui::pos2(1.25e7, 200.)),
            (egui::pos2(1.25e7, -100.), egui::pos2(-1.25e7, 200.)),
        ] {
            for point in cubic::<41>(a, b) {
                for dy in [-12., -8., 0., 8., 12.] {
                    let pointer = point + egui::vec2(0., dy);
                    assert_eq!(
                        wire_probe_distance(a, b, wire_bounds(a, b), pointer),
                        reference_wire_probe(a, b, pointer)
                    );
                }
            }
        }
    }

    #[test]
    fn wire_hover_halo_is_visible_only_for_a_drawn_edge() {
        fn halos(shapes: &[egui::epaint::ClippedShape]) -> usize {
            shapes
                .iter()
                .filter(|shape| {
                    matches!(&shape.shape, Shape::CubicBezier(curve) if curve.stroke.width == 7.)
                })
                .count()
        }
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let to = graph.add(NodeKind::Add, [560., 280.]).unwrap();
        graph.connect(from, to, "a").unwrap();
        let mut project = Project::new("wire halo", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let initial = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        assert_eq!(halos(&initial.shapes), 0);
        let rect = canvas.last_rect.unwrap();
        let a = output_pos(project.graph.node(from).unwrap(), rect, project.pan, 1.);
        let b = input_pos(project.graph.node(to).unwrap(), 0, rect, project.pan, 1.);
        let pointer = cubic::<41>(a, b)[10];
        let hovered = wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerMoved(pointer)],
        );
        assert_eq!(halos(&hovered.shapes), 1);
        let away = wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerMoved(egui::pos2(450., 470.))],
        );
        assert_eq!(halos(&away.shapes), 0);

        project
            .graph
            .node_mut(to)
            .unwrap()
            .params
            .insert(format!("{}a", nodes::data_tree::WIRE_PREFIX), 2.);
        let hidden = wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerMoved(pointer)],
        );
        assert_eq!(halos(&hidden.shapes), 0);
        assert_eq!(project.graph.node(to).unwrap().inputs["a"], from);
    }

    #[test]
    #[ignore = "manual release benchmark; 12,000 actual graph connections"]
    fn benchmark_wire_probe_12000() {
        use std::{hint::black_box, time::Instant};

        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [-600., 100.]).unwrap();
        let to = graph.add(NodeKind::Add, [1600., 100.]).unwrap();
        let source = graph.nodes[0].clone();
        let target = graph.nodes[1].clone();
        graph.nodes = std::iter::once(source)
            .chain((0..12_000).map(|i| {
                let mut node = target.clone();
                node.id = to + i;
                node.position = [1600., ((i % 200) as f32) * 12.];
                node.inputs.insert("a".into(), from);
                node
            }))
            .collect();
        graph.next_id = to + 12_000;
        assert_eq!(
            graph
                .nodes
                .iter()
                .map(|node| node.inputs.len())
                .sum::<usize>(),
            12_000
        );
        assert!(graph.validate().is_ok());

        let mut project = Project::new("dense wire probe", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas {
            hide_minimap: true,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut times = Vec::new();
        for frame in 0..35 {
            let at = egui::pos2(430., 40. + (frame % 20) as f32 * 20.);
            let start = Instant::now();
            let output = wire_frame(
                &ctx,
                &mut canvas,
                &mut project,
                false,
                vec![egui::Event::PointerMoved(at)],
            );
            black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            if frame >= 5 {
                times.push(start.elapsed().as_secs_f64() * 1_000.);
            }
        }
        times.sort_unstable_by(f64::total_cmp);
        println!(
            "12000 wires headless draw+tessellate+hover p50_ms={:.3} p95_ms={:.3}",
            times[times.len() / 2],
            times[(times.len() * 95).div_ceil(100) - 1]
        );

        let cases: Vec<_> = (0..12_000).map(probe_fixture).collect();
        let mut reference = Vec::new();
        let mut pruned = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            for &(a, b, pointer) in &cases {
                black_box(reference_wire_probe(a, b, black_box(pointer)));
            }
            reference.push(start.elapsed().as_secs_f64() * 1_000.);
            let start = Instant::now();
            for &(a, b, pointer) in &cases {
                black_box(wire_probe_distance(
                    a,
                    b,
                    wire_bounds(a, b),
                    black_box(pointer),
                ));
            }
            pruned.push(start.elapsed().as_secs_f64() * 1_000.);
        }
        reference.sort_unstable_by(f64::total_cmp);
        pruned.sort_unstable_by(f64::total_cmp);
        println!(
            "12000 probe fixtures reference_ms={:.3} candidate_ms={:.3}",
            reference[reference.len() / 2],
            pruned[pruned.len() / 2]
        );
    }

    #[test]
    fn wire_preview_follows_midpoint_and_curve_quarter_but_rejects_off_curve() {
        fn labels(s: &Shape, out: &mut Vec<String>) {
            match s {
                Shape::Text(v) => out.push(v.galley.text().into()),
                Shape::Vec(s) => s.iter().for_each(|s| labels(s, out)),
                _ => (),
            }
        }
        fn at(fraction: u8) -> (bool, bool, f32) {
            use nodes::model::{Tree, Value};
            let mut graph = Graph::default();
            let source = graph.add(NodeKind::Number, [45., 60.]).unwrap();
            let target = graph.add(NodeKind::Add, [750., 265.]).unwrap();
            let tree = Tree {
                branches: [
                    (vec![1], vec![Value::Number(3.), Value::Number(4.)]),
                    (vec![2], vec![]),
                    (vec![3], vec![Value::Number(8.)]),
                ]
                .into(),
            };
            graph.bake_node(source, &tree).unwrap();
            graph.connect(source, target, "a").unwrap();
            let eval = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
            let mut project = Project::new("wire hit sample", graph);
            project.zoom = 1.;
            project.pan = [0., 0.];
            let mut canvas = GraphCanvas::default();
            let ctx = egui::Context::default();
            let frame = |canvas: &mut GraphCanvas, project: &mut Project, t, events| {
                let r = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1120., 720.))),
                        time: Some(t),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            canvas.show(ui, project, Some(&eval), false);
                        });
                    },
                );
                let mut texts = Vec::new();
                for s in &r.shapes {
                    labels(&s.shape, &mut texts);
                }
                texts
            };
            frame(&mut canvas, &mut project, 0., vec![]);
            let rect = canvas.last_rect.unwrap();
            let start = output_pos(
                project.graph.node(source).unwrap(),
                rect,
                project.pan,
                project.zoom,
            );
            let end = input_pos(
                project.graph.node(target).unwrap(),
                0,
                rect,
                project.pan,
                project.zoom,
            );
            let samples = cubic::<41>(start, end);
            let mid = start.lerp(end, 0.5);
            let pointer = if fraction > 40 {
                samples[10] + egui::vec2(0., 42.)
            } else {
                samples[usize::from(fraction)]
            };
            frame(
                &mut canvas,
                &mut project,
                0.1,
                vec![egui::Event::PointerMoved(pointer)],
            );
            let mut known = false;
            let mut branch = false;
            for t in [0.2, 0.5, 0.8, 1.2, 2., 2.6] {
                let painted = frame(&mut canvas, &mut project, t, vec![]);
                known |= painted.iter().any(|s| s == "配線の値");
                branch |= painted.iter().any(|s| s.contains("{2} · 0 個"));
            }
            if fraction == 10 {
                for pressed in [true, false] {
                    frame(
                        &mut canvas,
                        &mut project,
                        2.8,
                        vec![egui::Event::PointerButton {
                            pos: pointer,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::default(),
                        }],
                    );
                }
                assert_eq!(
                    project.graph.nodes.len(),
                    2,
                    "off-midpoint hover is not a reroute action"
                );
                assert_eq!(
                    project.graph.node(target).unwrap().inputs.get("a"),
                    Some(&source)
                );
                assert!(canvas.probe_source.is_none());
            }
            (known, branch, pointer.distance(mid))
        }
        let midpoint = at(20);
        let quarter = at(10);
        let outside = at(41);
        assert!(midpoint.0 && midpoint.1 && midpoint.2 < 14., "{midpoint:?}");
        assert!(quarter.0 && quarter.1 && quarter.2 > 40., "{quarter:?}");
        assert!(!outside.0 && !outside.1, "{outside:?}");
    }

    #[test]
    fn primary_output_anchor_uses_footer_without_changing_card_size() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Add, [24., 48.]).unwrap();
        let node = graph.node(id).unwrap();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        for zoom in [0.5, 1., 2.] {
            let pan = [17., -8.];
            let output = output_pos(node, rect, pan, zoom);
            let expected = to_screen(
                [
                    node.position[0] + WIDTH,
                    node.position[1] + height(node) - 13.,
                ],
                rect,
                pan,
                zoom,
            );
            assert_eq!(output, expected);
            let last = input_pos(node, node.kind.spec().inputs.len() - 1, rect, pan, zoom);
            assert!(output.y - last.y >= 27. * zoom);
        }
    }

    #[test]
    fn disconnect_output_preserves_other_sources_and_incoming_edges() {
        let mut graph = Graph::default();
        let upstream = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let source = graph.add(NodeKind::Add, [260., 0.]).unwrap();
        let first = graph.add(NodeKind::Add, [520., 0.]).unwrap();
        let second = graph.add(NodeKind::Add, [520., 250.]).unwrap();
        graph.connect(upstream, source, "a").unwrap();
        graph.connect(source, first, "a").unwrap();
        graph.connect(source, first, "b").unwrap();
        graph.connect(source, second, "a").unwrap();
        graph.connect(upstream, second, "b").unwrap();
        disconnect_output(&mut graph, source);
        assert!(graph.node(first).unwrap().inputs.is_empty());
        assert_eq!(graph.node(source).unwrap().inputs.get("a"), Some(&upstream));
        assert_eq!(graph.node(second).unwrap().inputs.get("b"), Some(&upstream));
        assert!(!graph.node(second).unwrap().inputs.contains_key("a"));
        assert!(graph.validate().is_ok());
        let after = graph.clone();
        disconnect_output(&mut graph, source);
        assert_eq!(graph, after);
    }

    #[test]
    fn wire_candidates_reject_ancestors_and_type_mismatches() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let middle = graph.add(NodeKind::Add, [260., 0.]).unwrap();
        let end = graph.add(NodeKind::Add, [520., 0.]).unwrap();
        let other = graph.add(NodeKind::Add, [780., 0.]).unwrap();
        graph.connect(source, middle, "a").unwrap();
        graph.connect(middle, end, "a").unwrap();
        let mut indices = NodeIndices::default();
        indices.update(&graph.nodes);
        let blocked = wire_ancestors(&graph, &indices, end);
        assert_eq!(blocked, BTreeSet::from([source, middle, end]));
        let number_input = &NodeKind::Add.spec().inputs[0];
        assert_eq!(
            wire_status(DataType::Number, &blocked, middle, number_input),
            WireStatus::Cycle
        );
        assert_eq!(
            wire_status(DataType::Mesh, &blocked, other, number_input),
            WireStatus::TypeMismatch
        );
        assert_eq!(
            wire_status(DataType::Number, &blocked, other, number_input),
            WireStatus::Compatible
        );
    }

    #[test]
    fn wire_candidates_include_live_remote_ancestors() {
        let mut graph = Graph::default();
        let upstream = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let sender = graph.add(NodeKind::RemoteSend, [260., 0.]).unwrap();
        let receiver = graph.add(NodeKind::RemoteReceive, [520., 0.]).unwrap();
        let end = graph.add(NodeKind::Add, [780., 0.]).unwrap();
        nodes::remote_nodes::set_channel(&mut graph, sender, "channel").unwrap();
        nodes::remote_nodes::set_channel(&mut graph, receiver, "channel").unwrap();
        graph.connect(upstream, sender, "value").unwrap();
        graph.connect(receiver, end, "a").unwrap();
        let mut indices = NodeIndices::default();
        indices.update(&graph.nodes);

        let blocked = wire_ancestors(&graph, &indices, end);
        assert_eq!(blocked, BTreeSet::from([upstream, sender, receiver, end]));
        let input = &NodeKind::Add.spec().inputs[0];
        assert_eq!(
            wire_status(DataType::Number, &blocked, upstream, input),
            WireStatus::Cycle
        );
        let before = graph.clone();
        assert!(graph.connect(end, upstream, "a").is_err());
        assert_eq!(graph, before);

        let sender_input = &NodeKind::RemoteSend.spec().inputs[0];
        assert_eq!(
            wire_status(DataType::Number, &blocked, sender, sender_input),
            WireStatus::Cycle
        );
        graph.disconnect(sender, "value");
        let blocked = wire_ancestors(&graph, &indices, end);
        assert_eq!(blocked, BTreeSet::from([sender, receiver, end]));
        let before = graph.clone();
        assert_eq!(
            wire_status(DataType::Number, &blocked, sender, sender_input),
            WireStatus::Cycle
        );
        assert!(graph.connect(end, sender, "value").is_err());
        assert_eq!(graph, before);
        graph.connect(upstream, sender, "value").unwrap();

        let duplicate = graph.add(NodeKind::RemoteSend, [260., 100.]).unwrap();
        nodes::remote_nodes::set_channel(&mut graph, duplicate, "channel").unwrap();
        indices.update(&graph.nodes);
        let blocked = wire_ancestors(&graph, &indices, end);
        assert_eq!(blocked, BTreeSet::from([receiver, end]));
        assert_eq!(
            wire_status(DataType::Number, &blocked, upstream, input),
            WireStatus::Compatible
        );
        graph.connect(end, upstream, "a").unwrap();
    }

    #[test]
    fn wire_target_is_screen_space_nearest_and_stable() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
        let first = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        let second = graph.add(NodeKind::Reroute, [302., 44.]).unwrap();
        let mut p = Project::new("wire targeting", graph);
        p.pan = [0., 0.];
        p.zoom = 1.;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(700., 400.));
        let point = input_pos(p.graph.node(first).unwrap(), 0, rect, p.pan, p.zoom);
        let blocked = BTreeSet::from([source]);
        let find = |p: &Project, pos| nearest_wire_target(p, rect, pos, DataType::Mesh, &blocked);
        let target = find(&p, point).unwrap();
        assert_eq!(target.node, first);
        assert_eq!(target.key, "a");
        assert_eq!(target.status, WireStatus::TypeMismatch);
        // The compatible relay two points away must not steal the invalid socket.
        let point = input_pos(p.graph.node(second).unwrap(), 0, rect, p.pan, p.zoom);
        assert_eq!(find(&p, point).unwrap().node, second);
        p.graph.nodes.reverse();
        assert_eq!(find(&p, point).unwrap().node, second);
        assert!(find(&p, egui::pos2(-1., 20.)).is_none());
        assert!(find(&p, egui::pos2(650., 350.)).is_none());
    }

    #[test]
    fn reroute_insertion_keeps_edge_and_id_on_failure() {
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let to = graph.add(NodeKind::Add, [400., 0.]).unwrap();
        graph.connect(from, to, "a").unwrap();
        let before = graph.clone();
        assert!(insert_reroute(&mut graph, from, to, "b", [200., 0.]).is_err());
        assert_eq!(graph, before);
        assert!(insert_reroute(&mut graph, from, to, "a", [f32::NAN, 0.]).is_err());
        assert_eq!(graph, before);
        let relay = insert_reroute(&mut graph, from, to, "a", [200., 0.]).unwrap();
        assert_eq!(graph.node(relay).unwrap().inputs.get("value"), Some(&from));
        assert_eq!(graph.node(to).unwrap().inputs.get("a"), Some(&relay));
        assert!(graph.validate().is_ok());
        let before = graph.clone();
        assert!(insert_reroute(&mut graph, from, to, "a", [220., 0.]).is_err());
        assert_eq!(graph, before);
    }

    #[test]
    fn automatic_layout_is_stable_and_orders_children_by_parent_position() {
        let mut graph = Graph::default();
        let lower = graph.add(NodeKind::Number, [0., 300.]).unwrap();
        let upper = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let child_lower = graph.add(NodeKind::Add, [400., 0.]).unwrap();
        let child_upper = graph.add(NodeKind::Add, [400., 300.]).unwrap();
        graph.connect(lower, child_lower, "a").unwrap();
        graph.connect(upper, child_upper, "a").unwrap();
        let mut p = Project::new("layout", graph.clone());
        let mut canvas = GraphCanvas::default();
        canvas.auto_arrange(&mut p);
        assert!(
            p.graph.node(upper).unwrap().position[1] < p.graph.node(lower).unwrap().position[1]
        );
        assert!(
            p.graph.node(child_upper).unwrap().position[1]
                < p.graph.node(child_lower).unwrap().position[1]
        );
        assert!(
            p.graph.node(child_upper).unwrap().position[0]
                > p.graph.node(upper).unwrap().position[0]
        );
        let mut reversed = Project::new("layout", graph);
        reversed.graph.nodes.reverse();
        canvas.auto_arrange(&mut reversed);
        for node in &p.graph.nodes {
            assert_eq!(
                node.position,
                reversed.graph.node(node.id).unwrap().position
            );
            assert_eq!(node.inputs, reversed.graph.node(node.id).unwrap().inputs);
        }
        assert!(p.graph.validate().is_ok());
    }

    #[test]
    fn automatic_layout_keeps_deep_graph_within_storage_limits() {
        let mut graph = Graph::default();
        graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let prototype = graph.nodes[0].clone();
        graph.nodes = (0..4_000)
            .map(|id| {
                let mut node = prototype.clone();
                node.id = id;
                if id > 0 {
                    node.inputs.insert("a".into(), id - 1);
                }
                node
            })
            .collect();
        graph.next_id = 4_000;
        let mut p = Project::new("deep layout", graph);
        GraphCanvas::default().auto_arrange(&mut p);
        assert!(p.graph.validate().is_ok());
        let unique: BTreeSet<_> = p
            .graph
            .nodes
            .iter()
            .map(|node| (node.position[0] as i32, node.position[1] as i32))
            .collect();
        assert_eq!(unique.len(), p.graph.nodes.len());
    }

    #[test]
    fn mixed_card_and_reroute_alignment_uses_visible_bounds() {
        for axis in 0..=1 {
            for edge in 0..=2 {
                let mut graph = nodes::model::Graph::default();
                let card = graph.add(NodeKind::Number, [10., 20.]).unwrap();
                let dot = graph.add(NodeKind::Reroute, [300., 200.]).unwrap();
                let mut project = Project::new("alignment regression", graph);
                let mut canvas = GraphCanvas::default();
                canvas.select_only(card);
                canvas.selected.insert(dot);
                canvas.align_selected_edge(&mut project, axis, edge);
                let bound = |id, size: f32| {
                    let position = project.graph.node(id).unwrap().position[axis];
                    position + size * f32::from(edge) / 2.
                };
                // Independent visible widths: regular card 218, reroute 34.
                let (card_size, dot_size) = if axis == 0 {
                    (218., 34.)
                } else {
                    (height(project.graph.node(card).unwrap()), 26.)
                };
                assert!(
                    (bound(card, card_size) - bound(dot, dot_size)).abs() < 0.001,
                    "axis {axis}, edge {edge}"
                );
            }
        }
    }

    #[test]
    fn reroute_hover_names_upstream_failure_without_stale_diagnostics() {
        fn labels_at_shapes(shape: &Shape, center: Pos2, out: &mut Vec<String>) -> Option<Color32> {
            match shape {
                Shape::Circle(dot)
                    if dot.center.distance(center) < 0.1 && (dot.radius - 4.4).abs() < 0.1 =>
                {
                    Some(dot.fill)
                }
                Shape::Text(text) => {
                    out.push(text.galley.text().to_owned());
                    None
                }
                Shape::Vec(shapes) => {
                    let mut signal = None;
                    for child in shapes {
                        signal = labels_at_shapes(child, center, out).or(signal);
                    }
                    signal
                }
                _ => None,
            }
        }
        for (stale, off) in [(false, false), (true, false), (false, true)] {
            let mut graph = Graph::default();
            let cause = graph.add(NodeKind::Divide, [35., 45.]).unwrap();
            let dot = graph.add(NodeKind::Reroute, [410., 45.]).unwrap();
            let root = graph.node_mut(cause).unwrap();
            root.name = "分母ゼロの原因".into();
            root.params.insert("b".into(), 0.);
            graph.connect(cause, dot, "value").unwrap();
            let checked = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
            assert!(checked.outputs[&dot].is_err());
            graph.node_mut(dot).unwrap().off = off;
            let mut project = Project::new("reroute upstream diagnostic", graph);
            project.pan = [0., 0.];
            project.zoom = 1.;
            let mut canvas = GraphCanvas::default();
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Dark);
            ctx.style_mut(|s| s.interaction.tooltip_delay = 0.);
            let mut time = 0.;
            let mut render = |events| {
                time += 0.15;
                let result = ctx.run(
                    egui::RawInput {
                        time: Some(time),
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            canvas.show(ui, &mut project, Some(&checked), stale);
                        });
                    },
                );
                let node = project.graph.node(dot).unwrap();
                let center = to_screen(
                    node.position,
                    canvas.last_rect.unwrap(),
                    project.pan,
                    project.zoom,
                ) + node_size(node) * (project.zoom * 0.5);
                (result, center)
            };
            let (_, center) = render(vec![]);
            let _ = render(vec![egui::Event::PointerMoved(center)]);
            let _ = render(vec![]);
            let (frame, _) = render(vec![]);
            let mut labels = Vec::new();
            let mut signal = None;
            for shape in &frame.shapes {
                signal = labels_at_shapes(&shape.shape, center, &mut labels).or(signal);
            }
            let live_failure = !stale && !off;
            let expected = if live_failure {
                theme::muted()
            } else {
                theme::category_color(NodeKind::Reroute.spec().category)
            };
            assert_eq!(signal, Some(expected), "{stale}/{off}: {labels:?}");
            assert_eq!(
                labels
                    .iter()
                    .any(|text| text.contains("上流のエラーで停止しています")),
                live_failure,
                "{stale}/{off}: {labels:?}"
            );
            assert_eq!(
                labels
                    .iter()
                    .any(|text| text.starts_with("原因: 「分母ゼロの原因」")),
                live_failure,
                "{stale}/{off}: {labels:?}"
            );
        }
    }

    #[test]
    fn issue31_separates_blocked_nodes_from_the_actual_failure() {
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

        let mut graph = Graph::default();
        let cause = graph.add(NodeKind::Divide, [35., 45.]).unwrap();
        let downstream = graph.add(NodeKind::Add, [410., 45.]).unwrap();
        graph.node_mut(cause).unwrap().params.insert("b".into(), 0.);
        graph.connect(cause, downstream, "a").unwrap();
        let checked = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        assert!(checked.outputs[&cause].is_err());
        assert!(checked.outputs[&downstream].is_err());
        let mut project = Project::new("issue 31", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        for stale in [false, true] {
            let result = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        canvas.show(ui, &mut project, Some(&checked), stale);
                    });
                },
            );
            let mut labels = Vec::new();
            for shape in &result.shapes {
                collect_text(&shape.shape, &mut labels);
            }
            assert_eq!(
                labels
                    .iter()
                    .filter(|s| s.as_str() == "上流のエラー")
                    .count(),
                usize::from(!stale),
                "{labels:?}"
            );
            if !stale {
                assert!(labels.iter().any(|s| s.starts_with("! ")), "{labels:?}");
            } else {
                assert!(labels.iter().any(|s| s == "更新中"), "{labels:?}");
            }
        }
    }

    #[test]
    fn restored_graph_discards_transient_gestures_and_invalid_selection() {
        let mut graph = nodes::model::Graph::default();
        let kept = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let removed = graph.add(NodeKind::Number, [300., 0.]).unwrap();
        let mut canvas = GraphCanvas {
            selected: BTreeSet::from([kept, removed]),
            connecting: Some(removed),
            probe_source: Some(kept),
            dragging: Some(kept),
            drag_pointer: Some(Pos2::ZERO),
            middle_pan_pointer: Some(Pos2::ZERO),
            wire_drag: true,
            box_start: Some(Pos2::ZERO),
            box_base: BTreeSet::from([removed]),
            editing_note: Some(0),
            note_focus: true,
            fit_selection_requested: true,
            snap: true,
            hide_grid: true,
            ..Default::default()
        };
        graph.remove(removed);
        canvas.restore_graph(&graph);
        assert_eq!(canvas.selected, BTreeSet::from([kept]));
        assert!(canvas.connecting.is_none());
        assert!(canvas.probe_source.is_none());
        assert!(canvas.dragging.is_none());
        assert!(canvas.drag_pointer.is_none());
        assert!(canvas.middle_pan_pointer.is_none());
        assert!(!canvas.wire_drag);
        assert!(canvas.box_start.is_none());
        assert!(canvas.box_base.is_empty());
        assert!(canvas.editing_note.is_none());
        assert!(!canvas.note_focus);
        assert!(!canvas.fit_selection_requested);
        assert!(canvas.snap && canvas.hide_grid);
    }

    #[test]
    fn deleted_nodes_cannot_return_through_a_drag_or_box_selection() -> Result<(), String> {
        let mut graph = nodes::model::Graph::default();
        let kept = graph.add(NodeKind::Number, [0., 0.])?;
        let mut canvas = GraphCanvas::default();
        for _ in 0..32 {
            let removed = graph.add(NodeKind::Number, [300., 0.])?;
            canvas.node_indices.update(&graph.nodes);
            canvas.selected.extend([kept, removed]);
            canvas.connecting = Some(removed);
            canvas.dragging = Some(removed);
            canvas.probe_source = Some(removed);
            canvas.wire_drag = true;
            canvas.box_start = Some(Pos2::ZERO);
            canvas.box_base.insert(removed);
            let epoch = canvas.wire_menu_epoch;
            graph.remove_nodes_checked(&BTreeSet::from([removed]))?;
            canvas.nodes_deleted(&graph);
            assert!(canvas.selected.is_empty());
            assert!(canvas.connecting.is_none());
            assert!(canvas.dragging.is_none());
            assert!(canvas.probe_source.is_none());
            assert!(!canvas.wire_drag);
            assert!(canvas.box_start.is_none());
            assert!(canvas.box_base.is_empty());
            assert_ne!(canvas.wire_menu_epoch, epoch);
            assert_eq!(canvas.node_indices.get(removed), None);
            assert_eq!(canvas.node_indices.get(kept), Some(0));
        }
        Ok(())
    }

    #[test]
    fn fit_is_finite_for_narrow_and_large_graphs() {
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [-1e6, -1e6]).unwrap();
        graph.add(NodeKind::Add, [1e6, 1e6]).unwrap();
        let mut project = Project::new("fit bounds", graph);
        let canvas = GraphCanvas::default();
        for size in [[4., 4.], [160., 90.], [640., 360.], [1920., 1080.]] {
            let rect = Rect::from_min_size(egui::pos2(36., 51.), egui::vec2(size[0], size[1]));
            canvas.fit(&mut project, rect);
            assert!((MIN_CANVAS_ZOOM..=1.15).contains(&project.zoom));
            assert!(project.pan.iter().all(|v| v.is_finite()));
            assert_framed(&project, rect, false, &canvas);
        }
    }

    fn assert_framed(project: &Project, rect: Rect, selected_only: bool, canvas: &GraphCanvas) {
        let mut bounds = Rect::NOTHING;
        for n in &project.graph.nodes {
            if !selected_only || canvas.selected.contains(&n.id) {
                let card = Rect::from_min_size(
                    to_screen(n.position, rect, project.pan, project.zoom),
                    node_size(n) * project.zoom,
                );
                assert!(
                    rect.expand(0.25).contains_rect(card),
                    "{card:?} outside {rect:?}"
                );
                bounds = bounds.union(card);
            }
        }
        assert!(bounds.is_positive());
        assert!((bounds.center() - rect.center()).length() < 0.5);
    }

    fn frame_fit(ctx: &egui::Context, canvas: &mut GraphCanvas, project: &mut Project) -> Rect {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(960., 640.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            },
        );
        canvas.last_rect.unwrap()
    }

    #[test]
    fn fit_requests_frame_far_nodes_and_preserve_graph_and_selection() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [-950_000., -900_000.]).unwrap();
        let b = graph.add(NodeKind::Add, [950_000., 900_000.]).unwrap();
        let c = graph.add(NodeKind::Reroute, [300_000., -400_000.]).unwrap();
        graph.connect(a, b, "a").unwrap();
        let mut project = Project::new("far graph", graph.clone());
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas {
            selected: BTreeSet::from([b, c]),
            fit_requested: true,
            ..Default::default()
        };
        let rect = frame_fit(&ctx, &mut canvas, &mut project);
        assert_framed(&project, rect, false, &canvas);
        assert!(project.zoom < 0.1);
        assert!(!canvas.fit_requested);
        let bytes = nodes::persistence::encode_normal_copy(&project).unwrap();
        let reopened = nodes::persistence::decode_project(&bytes).unwrap();
        assert_eq!(reopened, project);

        canvas.fit_selection_requested = true;
        let rect = frame_fit(&ctx, &mut canvas, &mut project);
        assert_framed(&project, rect, true, &canvas);
        assert_eq!(canvas.selected, BTreeSet::from([b, c]));
        canvas.select_only(b);
        canvas.fit_selection_requested = true;
        let rect = frame_fit(&ctx, &mut canvas, &mut project);
        assert_framed(&project, rect, true, &canvas);
        assert!(project.zoom > 0.62);
        assert_eq!(canvas.selected, BTreeSet::from([b]));
        assert_eq!(project.graph, graph);
        assert!(!canvas.fit_selection_requested);
    }

    #[test]
    fn empty_or_missing_selection_is_noop_but_empty_all_resets() {
        let ctx = egui::Context::default();
        let mut project = Project::new("empty fit", Graph::default());
        project.pan = [80., -25.];
        project.zoom = 0.75;
        let mut canvas = GraphCanvas {
            fit_selection_requested: true,
            ..Default::default()
        };
        let before = project.clone();
        frame_fit(&ctx, &mut canvas, &mut project);
        assert_eq!(project, before);
        assert!(!canvas.fit_selection_requested);

        let removed = project.graph.add(NodeKind::Number, [10., 20.]).unwrap();
        project.graph.remove(removed);
        project.graph.add(NodeKind::Number, [600., 400.]).unwrap();
        canvas.selected.insert(removed);
        canvas.fit_selection_requested = true;
        let before = project.clone();
        frame_fit(&ctx, &mut canvas, &mut project);
        assert_eq!(project, before);
        assert!(!canvas.fit_selection_requested);

        project.graph = Graph::default();
        canvas.selected.clear();
        canvas.fit_requested = true;
        frame_fit(&ctx, &mut canvas, &mut project);
        assert_eq!(project.pan, [40., 60.]);
        assert_eq!(project.zoom, 1.);
        assert!(!canvas.fit_requested);
    }

    #[test]
    fn fit_ten_thousand_nodes_and_leave_overview_smoothly() {
        let mut graph = Graph::default();
        for y in 0..100 {
            for x in 0..100 {
                graph
                    .add(
                        NodeKind::Number,
                        [x as f32 * 19_000. - 940_500., y as f32 * 19_000. - 940_500.],
                    )
                    .unwrap();
            }
        }
        let mut project = Project::new("10k fit", graph.clone());
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas {
            fit_requested: true,
            ..Default::default()
        };
        let rect = frame_fit(&ctx, &mut canvas, &mut project);
        assert_framed(&project, rect, false, &canvas);
        assert_eq!(project.graph, graph);
        let fitted = project.zoom;
        assert!(fitted < 0.1);
        let anchor = rect.center();
        let old = to_world(anchor, rect, project.pan, fitted);
        zoom_about(&mut project, rect, anchor, -50.);
        assert_eq!(project.zoom, fitted);
        zoom_about(&mut project, rect, anchor, 50.);
        assert!(project.zoom > fitted && project.zoom < fitted * 1.2);
        let projected = to_screen(old, rect, project.pan, project.zoom);
        assert!((projected - anchor).length() < 0.5);
        let target = graph.nodes[9999].id;
        canvas.select_only(target);
        canvas.fit_selection_requested = true;
        let rect = frame_fit(&ctx, &mut canvas, &mut project);
        assert_framed(&project, rect, true, &canvas);
        assert_eq!(project.graph, graph);
        assert_eq!(canvas.selected, BTreeSet::from([target]));
    }

    #[test]
    fn invalid_canvas_does_not_reset_the_view() {
        let mut project = Project::new("collapsed canvas", Graph::default());
        project.pan = [80., 90.];
        project.zoom = 0.5;
        let before = project.clone();
        let canvas = GraphCanvas::default();
        for rect in [
            Rect::NOTHING,
            Rect::from_min_size(Pos2::ZERO, egui::vec2(2., 0.)),
        ] {
            canvas.fit(&mut project, rect);
            assert_eq!(project, before);
        }
    }

    #[test]
    fn zoom_preserves_the_world_point_under_the_pointer() {
        let mut p = Project::new("test", Default::default());
        let r = Rect::from_min_size(egui::pos2(40., 20.), egui::vec2(900., 700.));
        let point = egui::pos2(300., 320.);
        let old = to_world(point, r, p.pan, p.zoom);
        zoom_about(&mut p, r, point, 123.);
        let new = to_world(point, r, p.pan, p.zoom);
        assert!((old[0] - new[0]).abs() < 0.001);
        assert!((old[1] - new[1]).abs() < 0.001);
    }

    #[test]
    fn saturated_or_invalid_zoom_does_not_drift_the_camera() {
        let mut project = Project::new("zoom limit", Graph::default());
        project.pan = [12_345.678, -9_876.543];
        project.zoom = 2.5;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.));
        let pos = rect.center();
        let original = (project.pan, project.zoom);
        for _ in 0..100 {
            zoom_about(&mut project, rect, pos, 120.);
        }
        zoom_about(&mut project, rect, pos, f32::NAN);
        zoom_about(&mut project, rect, egui::pos2(f32::INFINITY, 0.), -120.);
        assert_eq!((project.pan, project.zoom), original);
    }

    #[test]
    fn input_transform_choices_match_the_saved_decoder() {
        use nodes::data_tree::PortTransform;

        let decoded =
            INPUT_TRANSFORM_OPTIONS.map(|(value, _)| PortTransform::from_number(value).unwrap());
        assert_eq!(
            decoded,
            [
                PortTransform::None,
                PortTransform::Flatten,
                PortTransform::Graft,
                PortTransform::Simplify,
                PortTransform::Reverse,
                PortTransform::Reparameterize,
            ]
        );
        assert!(input_transform_label(4.).starts_with("Reverse"));
        assert!(input_transform_label(5.).starts_with("Reparameterize"));
        for invalid in [-1., 4.5, 6., f64::INFINITY, f64::NAN] {
            assert!(PortTransform::from_number(invalid).is_err());
            assert_eq!(input_transform_label(invalid), "入力変換の設定値が無効です");
        }
    }

    #[test]
    fn wire_style_matches_full_data_shape() {
        use crate::data_view::DataShape;
        use nodes::model::{Tree, Value};

        for branches in 0..=8 {
            for items in 0..=4 {
                let mut tree = Tree::default();
                for path in 0..branches {
                    tree.branches
                        .insert(vec![path], vec![Value::Number(1.); items]);
                }
                let expected = match data_view::shape_of(&tree) {
                    DataShape::Empty => WireStyle::Empty,
                    DataShape::Item => WireStyle::Item,
                    DataShape::List(_) => WireStyle::List,
                    DataShape::Tree { .. } => WireStyle::Tree,
                };
                assert_eq!(WireStyle::of(&tree), expected);
            }
        }
        let mut mixed = Tree::default();
        mixed.branches.insert(vec![0], vec![]);
        mixed.branches.insert(vec![1], vec![Value::Number(2.)]);
        assert_eq!(WireStyle::of(&mixed), WireStyle::Tree);
    }

    #[test]
    fn cubic_samples_preserve_endpoints() {
        let a = egui::pos2(-300., 12.);
        let b = egui::pos2(450., 70.);
        let samples = cubic::<41>(a, b);
        assert_eq!(samples.len(), 41);
        assert_eq!(samples[0], a);
        assert_eq!(samples[40], b);
    }

    #[test]
    fn wire_culling_preserves_reverse_and_crossing_curves() {
        for (a, b) in [
            (egui::pos2(500., 100.), egui::pos2(-500., 400.)),
            (egui::pos2(-900., -10.), egui::pos2(900., 10.)),
        ] {
            let bounds = wire_bounds(a, b);
            assert!(cubic::<81>(a, b).iter().all(|p| bounds.contains(*p)));
        }
    }

    #[test]
    fn wire_culling_drops_offscreen_forward_wires_but_keeps_drawable_curves() {
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.));
        // Both ends and the whole curve are just beyond the right edge. The
        // old fixed 165 px horizontal pad still reached into the viewport.
        let a = egui::pos2(viewport.max.x + 20., 120.);
        let b = egui::pos2(viewport.max.x + 280., 180.);
        assert!(cubic::<81>(a, b).iter().all(|p| !viewport.contains(*p)));
        assert!(!wire_bounds(a, b).intersects(viewport));

        // A curve that does reach the viewport must stay, and the culling
        // bound must still contain every drawable sample.
        let visible_a = egui::pos2(viewport.max.x - 40., 120.);
        let visible_b = egui::pos2(viewport.max.x + 140., 200.);
        let visible = wire_bounds(visible_a, visible_b);
        assert!(visible.intersects(viewport));
        assert!(
            cubic::<81>(visible_a, visible_b)
                .iter()
                .all(|p| visible.contains(*p))
        );
    }

    #[test]
    fn dashed_wire_keeps_the_pattern_when_crossing_the_clip() {
        let stroke = Stroke::new(2.0_f32, Color32::WHITE);
        let clip = Rect::from_min_max(egui::pos2(-40., -40.), egui::pos2(220., 120.));
        let mut path = cubic::<41>(egui::pos2(-550., -90.), egui::pos2(580., 210.));
        for _ in 0..2 {
            let visible_inside = |shape| match shape {
                Shape::LineSegment { points, .. } if points.iter().all(|p| clip.contains(*p)) => {
                    Some(points)
                }
                _ => None,
            };
            let expected: Vec<_> = Shape::dashed_line(&path, stroke, 8., 5.)
                .into_iter()
                .filter_map(visible_inside)
                .collect();
            let actual: Vec<_> = dashed_wire_shapes(&path, clip, stroke, 8., 5.)
                .into_iter()
                .filter_map(visible_inside)
                .collect();
            assert!(expected.len() > 10);
            assert_eq!(expected.len(), actual.len());
            for ([a, b], [c, d]) in expected.into_iter().zip(actual) {
                assert!(a.distance(c) < 0.001 && b.distance(d) < 0.001);
            }
            path.reverse();
        }
    }

    #[test]
    fn dashed_wire_shape_count_depends_on_visible_length() {
        let stroke = Stroke::new(1.2_f32, Color32::WHITE);
        let clip = Rect::from_min_max(Pos2::ZERO, egui::pos2(800., 600.));
        let path = cubic::<41>(egui::pos2(-1e6, 300.), egui::pos2(1e6, 300.));
        let shapes = dashed_wire_shapes(&path, clip, stroke, 3., 4.);
        assert!(
            (110..120).contains(&shapes.len()),
            "{} shapes",
            shapes.len()
        );
        let offscreen = cubic::<41>(egui::pos2(-1e6, -30.), egui::pos2(1e6, -30.));
        assert!(dashed_wire_shapes(&offscreen, clip, stroke, 3., 4.).is_empty());
    }

    struct NoteFixture {
        ctx: egui::Context,
        canvas: GraphCanvas,
        project: Project,
        width: f32,
    }
    impl NoteFixture {
        fn new() -> Self {
            let mut graph = Graph::default();
            annotations::add_note(&mut graph, "fixture note", [620., 100.]).unwrap();
            let mut project = Project::new("Note editing test", graph);
            project.pan = [0., 0.];
            project.zoom = 1.;
            Self {
                ctx: egui::Context::default(),
                canvas: GraphCanvas::default(),
                project,
                width: 900.,
            }
        }
        fn frame(&mut self, events: Vec<egui::Event>) {
            let _ = self.frame_output(events);
        }
        fn frame_output(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.canvas.note_title_widget = None;
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(self.width, 550.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        self.canvas.show(ui, &mut self.project, None, false);
                    });
                },
            )
        }
        fn point(&self) -> Pos2 {
            to_screen(
                self.project.graph.notes[0].position,
                self.canvas.last_rect.unwrap(),
                self.project.pan,
                self.project.zoom,
            ) + egui::vec2(42., 19.)
        }
        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        fn open_editor(&mut self) {
            self.frame(vec![]);
            self.frame(vec![]);
            let pos = self.point();
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for _ in 0..2 {
                self.button(pos, true);
                self.button(pos, false);
            }
            self.frame(vec![]);
            assert_eq!(self.canvas.editing_note, Some(0));
            assert!(self.ctx.wants_keyboard_input());
        }
    }

    #[test]
    fn japanese_note_preedit_stays_out_of_saved_model_until_commit() {
        use egui::{Event, ImeEvent, Shape};

        fn paints_text(shape: &Shape, needle: &str) -> bool {
            match shape {
                Shape::Text(text) => text.galley.text().contains(needle),
                Shape::Vec(shapes) => shapes.iter().any(|shape| paints_text(shape, needle)),
                _ => false,
            }
        }
        let mut f = NoteFixture::new();
        f.project.graph.notes[0].text = "原稿".into();
        annotations::add_note(&mut f.project.graph, "別のノート", [380., 250.]).unwrap();
        let before = f.project.graph.notes.clone();
        f.open_editor();
        let focus = f
            .ctx
            .memory(|m| m.focused())
            .expect("actual multiline note focus");
        let draft = f.frame_output(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("みかくてい".into())),
        ]);
        assert_eq!(f.canvas.editing_note, Some(0));
        assert!(f.ctx.memory(|m| m.has_focus(focus)));
        assert!(
            draft
                .shapes
                .iter()
                .any(|s| paints_text(&s.shape, "みかくてい")),
            "unqualified fixture: preedit did not reach the real note widget"
        );
        let encoded = serde_json::to_vec(&f.project).unwrap();
        let transient = serde_json::from_slice::<Project>(&encoded).unwrap();
        assert_eq!(
            transient.graph.notes[0].text, before[0].text,
            "unconfirmed Japanese preedit reached the serialized canvas note"
        );
        assert_eq!(f.project.graph.notes[1].text, before[1].text);
        f.frame(vec![Event::Ime(ImeEvent::Disabled)]);
        assert_eq!(f.project.graph.notes[0].text, before[0].text);
        assert_eq!(f.project.graph.notes[1].text, before[1].text);
        let key = |key, pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        f.frame(vec![key(egui::Key::End, true)]);
        f.frame(vec![key(egui::Key::End, false)]);
        f.frame(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("かくてい".into())),
        ]);
        assert_eq!(f.project.graph.notes[0].text, before[0].text);
        f.frame(vec![Event::Ime(ImeEvent::Commit("確定".into()))]);
        f.frame(vec![Event::Ime(ImeEvent::Disabled)]);
        f.frame(vec![]);
        assert_eq!(f.project.graph.notes[0].text, "原稿確定");
        f.frame(vec![key(egui::Key::End, true)]);
        f.frame(vec![key(egui::Key::End, false)]);
        f.frame(vec![key(egui::Key::Enter, true)]);
        f.frame(vec![key(egui::Key::Enter, false)]);
        assert_eq!(f.project.graph.notes[0].text, "原稿確定\n");
        let reopened =
            serde_json::from_slice::<Project>(&serde_json::to_vec(&f.project).unwrap()).unwrap();
        assert_eq!(reopened.graph.notes[0].text, "原稿確定\n");
        assert_eq!(reopened.graph.notes[1].text, before[1].text);
    }

    #[test]
    fn japanese_note_title_popup_preedit_stays_out_of_serialized_model() {
        use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Shape};

        fn paint_in(shape: &Shape, clip: Rect, target: Rect, needle: &str) -> bool {
            match shape {
                Shape::Text(text) => {
                    text.galley.text().contains(needle)
                        && target
                            .intersect(clip)
                            .intersect(text.visual_bounding_rect())
                            .is_positive()
                }
                Shape::Vec(shapes) => shapes
                    .iter()
                    .any(|shape| paint_in(shape, clip, target, needle)),
                _ => false,
            }
        }
        let paints = |frame: &egui::FullOutput, target, label: &str| {
            frame
                .shapes
                .iter()
                .any(|s| paint_in(&s.shape, s.clip_rect, target, label))
        };
        let mut f = NoteFixture::new();
        f.project.graph.notes[0].title = "見出し原稿".into();
        annotations::add_note(&mut f.project.graph, "別の本文", [380., 250.]).unwrap();
        f.project.graph.notes[1].title = "別の見出し".into();
        let before = f.project.graph.notes.clone();
        f.frame(vec![]);
        f.frame(vec![]);
        let point = f.point();
        assert!(f.canvas.last_rect.unwrap().contains(point));
        f.frame(vec![Event::PointerMoved(point)]);
        for pressed in [true, false] {
            f.frame(vec![Event::PointerButton {
                pos: point,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        let popup = f.frame_output(vec![]);
        assert!(
            paints(&popup, Rect::EVERYTHING, "メモの見出し")
                && paints(&popup, Rect::EVERYTHING, "メモを削除"),
            "unqualified fixture: secondary click did not visibly open the note menu"
        );
        assert_eq!(f.canvas.editing_note, None);
        let (index, id, field, layer) = f.canvas.note_title_widget.expect("real title field");
        assert_eq!(index, 0);
        assert!(field.is_positive());
        assert_eq!(layer.order, egui::Order::Foreground);

        // Move real focus rather than requesting it through the test hook.
        for _ in 0..16 {
            if f.ctx.memory(|m| m.has_focus(id)) {
                break;
            }
            for pressed in [true, false] {
                f.frame(vec![Event::Key {
                    key: Key::Tab,
                    physical_key: Some(Key::Tab),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
        assert!(
            f.ctx.memory(|m| m.has_focus(id)),
            "unqualified fixture: Tab did not focus the real title field"
        );
        assert_eq!(f.project.graph.notes, before);

        let preedit = "みかくてい";
        let draft = f.frame_output(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit(preedit.into())),
        ]);
        let (current_index, current_id, current_field, current_layer) = f
            .canvas
            .note_title_widget
            .expect("popup still open during IME");
        assert_eq!(
            (current_index, current_id, current_layer),
            (index, id, layer)
        );
        assert_eq!(f.canvas.editing_note, None);
        assert!(f.ctx.memory(|m| m.has_focus(id)));
        assert!(
            paints(&draft, current_field, preedit),
            "unqualified fixture: preedit was not painted inside the actual title field"
        );

        let bytes = serde_json::to_vec(&f.project).unwrap();
        let reopened = serde_json::from_slice::<Project>(&bytes).unwrap();
        assert_eq!(reopened.graph.notes.len(), 2);
        assert_eq!(reopened.graph.notes[1], before[1]);
        assert_eq!(reopened.graph.notes[0].text, before[0].text);
        assert_eq!(reopened.graph.notes[0].position, before[0].position);
        let persisted = &reopened.graph.notes[0].title;
        assert_eq!(
            persisted.replace(preedit, ""),
            before[0].title,
            "unexpected title modification outside the marked preedit"
        );
        assert!(
            !persisted.contains(preedit),
            "unconfirmed Japanese preedit reached the serialized canvas note title: {persisted:?}"
        );
        f.frame(vec![Event::Ime(ImeEvent::Disabled)]);
        assert_eq!(f.project.graph.notes, before);
        assert!(f.ctx.memory(|m| m.has_focus(id)));
        for pressed in [true, false] {
            f.frame(vec![Event::Key {
                key: Key::End,
                physical_key: Some(Key::End),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        f.frame(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("かくてい".into())),
        ]);
        assert_eq!(f.project.graph.notes, before);
        f.frame(vec![Event::Ime(ImeEvent::Commit("確定".into()))]);
        f.frame(vec![Event::Ime(ImeEvent::Disabled)]);
        let saved: Project =
            serde_json::from_slice(&serde_json::to_vec(&f.project).unwrap()).unwrap();
        assert_eq!(saved.graph.notes[0].title, "見出し原稿確定");
        assert_eq!(saved.graph.notes[0].text, before[0].text);
        assert_eq!(saved.graph.notes[0].position, before[0].position);
        assert_eq!(saved.graph.notes[1], before[1]);
    }

    #[test]
    fn closing_note_title_popup_drops_preedit_before_reopen() {
        use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Shape};

        fn paints_in(frame: &egui::FullOutput, target: Rect, needle: &str) -> bool {
            fn on_shape(shape: &Shape, clip: Rect, target: Rect, needle: &str) -> bool {
                match shape {
                    Shape::Text(text) => {
                        text.galley.text().contains(needle)
                            && target
                                .intersect(clip)
                                .intersect(text.visual_bounding_rect())
                                .is_positive()
                    }
                    Shape::Vec(shapes) => shapes
                        .iter()
                        .any(|shape| on_shape(shape, clip, target, needle)),
                    _ => false,
                }
            }
            frame
                .shapes
                .iter()
                .any(|s| on_shape(&s.shape, s.clip_rect, target, needle))
        }
        fn open_title(f: &mut NoteFixture, index: usize) -> (Id, Rect, egui::LayerId) {
            let viewport = f.canvas.last_rect.expect("rendered canvas");
            let note = &f.project.graph.notes[index];
            let point = to_screen(note.position, viewport, f.project.pan, f.project.zoom)
                + egui::vec2(42., 19.);
            assert!(viewport.contains(point), "fixture note is on the canvas");
            f.frame(vec![Event::PointerMoved(point)]);
            for pressed in [true, false] {
                f.frame(vec![Event::PointerButton {
                    pos: point,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            let popup = f.frame_output(vec![]);
            assert!(
                paints_in(&popup, Rect::EVERYTHING, "メモの見出し")
                    && paints_in(&popup, Rect::EVERYTHING, "メモを削除"),
                "unqualified fixture: right-click did not visibly open the real note popup"
            );
            let (actual, id, field, layer) = f.canvas.note_title_widget.expect("real title field");
            assert_eq!(actual, index);
            assert!(field.is_positive());
            assert_eq!(layer.order, egui::Order::Foreground);
            for _ in 0..16 {
                if f.ctx.memory(|m| m.has_focus(id)) {
                    break;
                }
                for pressed in [true, false] {
                    f.frame(vec![Event::Key {
                        key: Key::Tab,
                        physical_key: Some(Key::Tab),
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }]);
                }
            }
            assert!(f.ctx.memory(|m| m.has_focus(id)), "real Tab title focus");
            assert_eq!(f.canvas.editing_note, None);
            (id, field, layer)
        }
        fn close_outside(f: &mut NoteFixture, field_id: Id, layer: egui::LayerId, outside: Pos2) {
            let popup = f
                .ctx
                .memory(|m| m.area_rect(layer.id))
                .expect("measured note popup");
            let canvas = f.canvas.last_rect.expect("rendered canvas");
            assert!(
                canvas.contains(outside)
                    && !popup.expand(12.).contains(outside)
                    && f.ctx.layer_id_at(outside) == Some(egui::LayerId::background()),
                "actual empty canvas outside popup and note cards"
            );
            f.frame(vec![Event::PointerMoved(outside)]);
            f.button(outside, true);
            f.button(outside, false);
            for _ in 0..2 {
                f.frame(vec![]);
            }
            let closed = f.frame_output(vec![]);
            assert!(
                f.canvas.note_title_widget.is_none()
                    && !paints_in(&closed, Rect::EVERYTHING, "メモの見出し"),
                "unqualified fixture: physical outside click did not close the popup"
            );
            assert!(
                !f.ctx.memory(|m| m.has_focus(field_id)),
                "unqualified fixture: closed title field kept keyboard focus"
            );
        }

        let mut f = NoteFixture::new();
        f.project.graph.notes[0].title = "共通見出し".into();
        let sibling =
            annotations::add_note(&mut f.project.graph, "別の本文", [380., 250.]).unwrap();
        f.project.graph.notes[sibling].title = "共通見出し".into();
        let before = f.project.graph.notes.clone();
        f.frame(vec![]);
        f.frame(vec![]);

        let (first_id, _, first_layer) = open_title(&mut f, 0);
        let abandoned = "未確定の下書き";
        let composing = f.frame_output(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit(abandoned.into())),
        ]);
        let (_, current_id, current_field, current_layer) =
            f.canvas.note_title_widget.expect("composing title field");
        assert_eq!((current_id, current_layer), (first_id, first_layer));
        assert!(f.ctx.memory(|m| m.has_focus(first_id)));
        assert!(
            paints_in(&composing, current_field, abandoned),
            "unqualified fixture: preedit was not visible before real dismissal"
        );
        assert_eq!(f.project.graph.notes, before);

        // No synthetic Disabled/Commit: the real click dismisses the popup.
        close_outside(&mut f, first_id, first_layer, egui::pos2(70., 440.));
        assert_eq!(f.project.graph.notes, before);
        let (reopened_id, _, _) = open_title(&mut f, 0);
        assert_eq!(reopened_id, first_id, "reopen the exact same note field");
        let reopened = f.frame_output(vec![]);
        let (_, _, reopened_field, _) = f
            .canvas
            .note_title_widget
            .expect("reopened title still rendered");
        assert!(paints_in(&reopened, reopened_field, "共通見出し"));
        assert!(
            !paints_in(&reopened, reopened_field, abandoned),
            "closing and reopening the note popup resurrected abandoned title preedit"
        );
        assert_eq!(f.project.graph.notes, before);
    }

    #[test]
    fn note_title_escape_cancels_ime_before_it_closes_the_popup() {
        use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Shape};

        fn visible_text(frame: &egui::FullOutput, bounds: Rect, needle: &str) -> bool {
            fn painted(shape: &Shape, clip: Rect, bounds: Rect, needle: &str) -> bool {
                match shape {
                    Shape::Text(text) => {
                        text.galley.text().contains(needle)
                            && bounds
                                .intersect(clip)
                                .intersect(text.visual_bounding_rect())
                                .is_positive()
                    }
                    Shape::Vec(rows) => rows.iter().any(|row| painted(row, clip, bounds, needle)),
                    _ => false,
                }
            }
            frame
                .shapes
                .iter()
                .any(|shape| painted(&shape.shape, shape.clip_rect, bounds, needle))
        }
        let key = |key, pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut f = NoteFixture::new();
        f.project.graph.notes[0].title = "見出し原稿".into();
        annotations::add_note(&mut f.project.graph, "別の本文", [380., 250.]).unwrap();
        f.project.graph.notes[1].title = "別の見出し".into();
        let before = f.project.graph.notes.clone();
        f.frame(vec![]);
        f.frame(vec![]);
        let click_at = f.point();
        f.frame(vec![Event::PointerMoved(click_at)]);
        for pressed in [true, false] {
            f.frame(vec![Event::PointerButton {
                pos: click_at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        let opened = f.frame_output(vec![]);
        let (index, id, clip, layer) = f.canvas.note_title_widget.expect("actual title popup");
        assert_eq!(index, 0);
        assert!(clip.is_positive());
        assert_eq!(layer.order, egui::Order::Foreground);
        assert!(
            visible_text(&opened, Rect::EVERYTHING, "メモの見出し")
                && visible_text(&opened, Rect::EVERYTHING, "メモを削除"),
            "unqualified fixture: physical right-click did not visibly open the popup"
        );
        for _ in 0..16 {
            if f.ctx.memory(|m| m.has_focus(id)) {
                break;
            }
            f.frame(vec![key(Key::Tab, true)]);
            f.frame(vec![key(Key::Tab, false)]);
        }
        assert!(
            f.ctx.memory(|m| m.has_focus(id)),
            "unqualified fixture: the actual popup heading did not gain Tab focus"
        );
        assert_eq!(f.canvas.editing_note, None);
        let marked = "みかくてい";
        let composing = f.frame_output(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit(marked.into())),
        ]);
        let (draft_index, draft_id, draft_clip, draft_layer) = f
            .canvas
            .note_title_widget
            .expect("active title composition");
        assert_eq!((draft_index, draft_id, draft_layer), (index, id, layer));
        assert!(f.ctx.memory(|m| m.has_focus(id)));
        assert!(
            visible_text(&composing, draft_clip, marked),
            "unqualified fixture: the active preedit was not visibly painted"
        );
        assert_eq!(f.project.graph.notes, before);

        // The IME consumes the first Escape and notifies egui that conversion ended.
        f.frame(vec![key(Key::Escape, true), Event::Ime(ImeEvent::Disabled)]);
        f.frame(vec![key(Key::Escape, false)]);
        let after_cancel = f.frame_output(vec![]);
        let (same_index, same_id, after_clip, same_layer) = f
            .canvas
            .note_title_widget
            .expect("conversion Escape closed the note title popup");
        assert_eq!((same_index, same_id, same_layer), (index, id, layer));
        assert!(
            f.ctx.memory(|m| m.has_focus(id)),
            "conversion Escape removed focus from the same title field"
        );
        assert!(visible_text(&after_cancel, after_clip, "見出し原稿"));
        assert!(!visible_text(&after_cancel, after_clip, marked));
        assert_eq!(f.project.graph.notes, before);

        // A second, fresh plain Escape should still close the popup normally.
        f.frame(vec![key(Key::Escape, true)]);
        f.frame(vec![key(Key::Escape, false)]);
        let _ = f.frame_output(vec![]);
        let closed = f.frame_output(vec![]);
        assert!(
            f.canvas.note_title_widget.is_none()
                && !visible_text(&closed, Rect::EVERYTHING, "メモの見出し")
                && !f.ctx.memory(|m| m.has_focus(id)),
            "a fresh plain Escape did not close the popup and release title focus"
        );
        assert_eq!(f.project.graph.notes, before);
    }

    #[test]
    fn standalone_note_preedit_is_not_written_by_save_or_recovery() {
        use egui::{Event, ImeEvent};
        use nodes::persistence;

        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Scratch(std::env::temp_dir().join(format!(
            "nodes-note-ime-save-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("メモの作品.morph");
        let slot = persistence::RecoverySlot::new(&root.0.join("recovery.morph")).unwrap();
        let mut f = NoteFixture::new();
        f.project.graph.notes[0].text = "原稿".into();
        f.open_editor();
        let key_end = |pressed| Event::Key {
            key: egui::Key::End,
            physical_key: Some(egui::Key::End),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        f.frame(vec![key_end(true)]);
        f.frame(vec![key_end(false)]);
        assert_eq!(f.project.graph.notes[0].text, "原稿");
        persistence::save(&path, &f.project).unwrap();
        slot.save(&f.project).unwrap();
        f.frame(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("みかくてい".into())),
        ]);
        assert_eq!(f.project.graph.notes[0].text, "原稿");
        persistence::save(&path, &f.project).unwrap();
        slot.save(&f.project).unwrap();
        assert_eq!(
            persistence::load(&path).unwrap().graph.notes[0].text,
            "原稿"
        );
        assert_eq!(
            persistence::load_recovery(slot.path()).unwrap().graph.notes[0].text,
            "原稿"
        );
        assert_eq!(f.canvas.editing_note, Some(0));
        f.frame(vec![Event::Ime(ImeEvent::Commit("確定".into()))]);
        f.frame(vec![Event::Ime(ImeEvent::Disabled)]);
        assert_eq!(f.project.graph.notes[0].text, "原稿確定");
        persistence::save(&path, &f.project).unwrap();
        slot.save(&f.project).unwrap();
        assert_eq!(
            persistence::load(&path).unwrap().graph.notes[0].text,
            "原稿確定"
        );
        assert_eq!(
            persistence::load_recovery(slot.path()).unwrap().graph.notes[0].text,
            "原稿確定"
        );
    }

    #[test]
    fn resized_offscreen_note_does_not_return_stuck_in_an_unfocused_editor() {
        let mut f = NoteFixture::new();
        f.open_editor();
        f.width = 500.;
        for _ in 0..5 {
            f.frame(vec![]);
        }
        assert!(f.point().x > f.canvas.last_rect.unwrap().right());
        assert!(
            !f.ctx.wants_keyboard_input(),
            "offscreen editor must release keyboard focus"
        );
        assert_eq!(f.canvas.editing_note, None);
        f.frame(vec![egui::Event::Text("hidden-write".into())]);
        assert_eq!(f.project.graph.notes[0].text, "fixture note");
        f.width = 900.;
        for _ in 0..3 {
            f.frame(vec![]);
        }
        assert_eq!(
            f.canvas.editing_note, None,
            "a no-longer-focused invisible editor must end its edit"
        );
        let pos = f.point();
        f.frame(vec![egui::Event::PointerMoved(pos)]);
        f.button(pos, true);
        let end = pos + egui::vec2(50., 20.);
        f.frame(vec![egui::Event::PointerMoved(end)]);
        f.button(end, false);
        assert_eq!(f.project.graph.notes[0].position, [670., 120.]);
        assert_eq!(f.project.graph.notes[0].text, "fixture note");
    }

    #[test]
    fn note_editor_remains_active_while_visible_and_accepts_normal_typing() {
        let mut f = NoteFixture::new();
        f.open_editor();
        for _ in 0..3 {
            f.frame(vec![]);
        }
        f.frame(vec![egui::Event::Text(" added ".into())]);
        assert!(f.project.graph.notes[0].text.contains(" added "));
        assert_eq!(f.canvas.editing_note, Some(0));
    }

    fn note_key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn japanese_note_can_be_created_edited_cleared_and_moved() {
        let mut f = NoteFixture::new();
        f.project.graph.notes.clear();
        let index = annotations::add_note(&mut f.project.graph, "", [620., 100.]).unwrap();
        assert_eq!(index, 0);
        f.canvas.edit_note(index);
        f.frame(vec![]);
        f.frame(vec![]);
        assert!(f.ctx.wants_keyboard_input());

        let text = "日本語の説明とメモ\n".repeat(100);
        assert!(text.len() < MAX_NOTE_BYTES);
        f.frame(vec![egui::Event::Paste(text.clone())]);
        for _ in 0..3 {
            f.frame(vec![]);
        }
        assert_eq!(f.project.graph.notes[0].text, text);
        assert_eq!(f.canvas.editing_note, Some(0));

        f.frame(vec![
            note_key(egui::Key::A, egui::Modifiers::COMMAND),
            note_key(egui::Key::Backspace, egui::Modifiers::NONE),
        ]);
        f.frame(vec![]);
        assert!(f.project.graph.notes[0].text.is_empty());
        assert!(f.project.graph.validate().is_ok());

        // Clicking away ends editing; the empty placeholder remains draggable.
        let outside = f.canvas.last_rect.unwrap().left_top() + egui::vec2(20., 20.);
        f.frame(vec![egui::Event::PointerMoved(outside)]);
        f.button(outside, true);
        f.button(outside, false);
        f.frame(vec![]);
        assert_eq!(f.canvas.editing_note, None);
        let pos = f.point();
        f.frame(vec![egui::Event::PointerMoved(pos)]);
        f.button(pos, true);
        let end = pos + egui::vec2(50., 20.);
        f.frame(vec![egui::Event::PointerMoved(end)]);
        f.button(end, false);
        assert_eq!(f.project.graph.notes[0].position, [670., 120.]);
        assert!(f.project.graph.notes[0].text.is_empty());
    }

    #[test]
    fn long_note_editor_has_scrollable_content_inside_visible_canvas() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(egui::pos2(24., 36.), egui::vec2(190., 100.));
        let mut text = "日本語の説明\n".repeat(100);
        let mut scrolled = false;
        for frame in 0..8 {
            let events = match frame {
                2 => vec![egui::Event::PointerMoved(viewport.center())],
                3 => vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -100.),
                    modifiers: egui::Modifiers::NONE,
                }],
                _ => vec![],
            };
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(500., 300.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = note_text_editor(
                            ui,
                            &mut text,
                            Id::new("long_note_fixture"),
                            viewport,
                            1.,
                            frame == 0,
                        );
                        assert!(out.inner_rect.height() <= viewport.height() + 1.);
                        assert!(viewport.contains(out.inner_rect.min));
                        assert!(viewport.expand(1.).contains(out.inner_rect.max));
                        assert!(out.content_size.y > out.inner_rect.height() * 2.);
                        scrolled |= out.state.offset.y > 0.;
                    });
                },
            );
        }
        assert!(scrolled, "the wheel must scroll the note body");
        assert_eq!(text, "日本語の説明\n".repeat(100));
    }

    #[test]
    fn canvas_node_lookup_follows_reordered_and_replaced_graphs() {
        let mut graph = nodes::model::Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        let mut indices = NodeIndices::default();
        indices.update(&graph.nodes);
        assert_eq!(indices.get(b), Some(1));
        graph.nodes.reverse();
        indices.update(&graph.nodes);
        assert_eq!(indices.get(b), Some(0));
        assert_eq!(indices.get(a), Some(1));
        graph.remove(a);
        let c = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        indices.update(&graph.nodes);
        assert_eq!(indices.get(a), None);
        assert_eq!(indices.get(c), Some(1));
    }

    fn wire_frame(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        frame_shift: bool,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                modifiers: egui::Modifiers {
                    shift: frame_shift,
                    ..Default::default()
                },
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            },
        )
    }

    // Drive a group label through the same RawInput path as the desktop canvas.
    fn group_drag_positions(
        zoom: f32,
        moves: &[Vec2],
        folded: bool,
    ) -> ([Vec2; 3], BTreeSet<NodeId>) {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [100., 100.]).unwrap();
        let b = graph.add(NodeKind::Number, [330., 140.]).unwrap();
        let other = graph.add(NodeKind::Number, [100., 350.]).unwrap();
        annotations::add_group(&mut graph, &[a, b], "fixture group").unwrap();
        graph.groups[0].collapsed = folded;
        if folded {
            // A legacy group with duplicate membership still moves each node once.
            graph.groups[0].nodes.push(a);
        }
        let mut project = Project::new("group drag test", graph);
        project.pan = [0., 0.];
        project.zoom = zoom;
        wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        let bounds = group_rect(
            &project,
            &canvas.node_indices,
            &[a, b],
            canvas.last_rect.unwrap(),
        )
        .unwrap();
        let start = bounds.min + egui::vec2(44., 12. * zoom);
        let mut frame = |events| wire_frame(&ctx, &mut canvas, &mut project, false, events);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![button(start, true)]);
        for offset in moves {
            frame(vec![egui::Event::PointerMoved(start + *offset)]);
        }
        frame(vec![button(
            start + moves.last().copied().unwrap_or_default(),
            false,
        )]);
        let delta = |id: NodeId, original: Vec2| {
            let pos = project.graph.node(id).unwrap().position;
            egui::vec2(pos[0], pos[1]) - original
        };
        if folded {
            assert!(canvas.selected.is_empty());
        } else {
            assert_eq!(canvas.selected, BTreeSet::from([a, b]));
        }
        assert_eq!(project.graph.groups[0].collapsed, folded);
        (
            [
                delta(a, egui::vec2(100., 100.)),
                delta(b, egui::vec2(330., 140.)),
                delta(other, egui::vec2(100., 350.)),
            ],
            canvas.selected,
        )
    }

    #[test]
    fn group_membership_recovers_invisible_group_and_selects_only_its_members() {
        use annotations::MembershipEdit::{Add, Remove};

        for old_members in [vec![], vec![999]] {
            let ctx = egui::Context::default();
            let mut canvas = GraphCanvas::default();
            let mut graph = Graph::default();
            let a = graph.add(NodeKind::Number, [100., 100.]).unwrap();
            let b = graph.add(NodeKind::Number, [380., 100.]).unwrap();
            let c = graph.add(NodeKind::Number, [100., 350.]).unwrap();
            annotations::add_group(&mut graph, &[a, b], "同名").unwrap();
            graph.groups.push(annotations::Group {
                name: "同名".into(),
                color: GROUP_COLORS[4],
                nodes: old_members,
                description: String::new(),
                collapsed: false,
            });
            let before_nodes = graph.nodes.clone();
            let peer = graph.groups[0].clone();
            let mut project = Project::new("empty group fixture", graph);
            project.pan = [0., 0.];
            project.zoom = 1.;
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            let rect = canvas.last_rect.unwrap();
            let peer_bounds = group_rect(&project, &canvas.node_indices, &[a, b], rect);
            assert!(peer_bounds.is_some());
            assert!(
                group_rect(
                    &project,
                    &canvas.node_indices,
                    &project.graph.groups[1].nodes,
                    rect,
                )
                .is_none()
            );

            let selection = BTreeSet::from([c]);
            assert!(annotations::edit_group_members(
                &mut project.graph,
                1,
                &selection,
                Add,
            ));
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            let recovered = group_rect(
                &project,
                &canvas.node_indices,
                &project.graph.groups[1].nodes,
                rect,
            )
            .unwrap();
            assert_eq!(
                group_rect(&project, &canvas.node_indices, &[a, b], rect),
                peer_bounds
            );
            assert_eq!(project.graph.groups[1].color, GROUP_COLORS[4]);
            assert_eq!(project.graph.groups[1].name, "同名");
            canvas.select_only(a);
            wire_click(
                |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
                recovered.min + egui::vec2(44., 12.),
                egui::PointerButton::Primary,
                false,
            );
            assert_eq!(canvas.selected, selection);
            assert_eq!(project.graph.nodes, before_nodes);

            assert!(annotations::edit_group_members(
                &mut project.graph,
                1,
                &selection,
                Remove,
            ));
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            assert_eq!(project.graph.groups, vec![peer]);
            assert_eq!(project.graph.nodes, before_nodes);
            assert_eq!(
                group_rect(&project, &canvas.node_indices, &[a, b], rect),
                peer_bounds
            );
        }
    }

    #[test]
    fn nested_groups_reserve_separate_label_bands_and_preserve_saved_order() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [100., 200.]).unwrap();
        let b = graph.add(NodeKind::Number, [340., 200.]).unwrap();
        let c = graph.add(NodeKind::Number, [580., 200.]).unwrap();
        let d = graph.add(NodeKind::Number, [820., 200.]).unwrap();
        // Deliberately save the inner and middle before the outer.
        annotations::add_group(&mut graph, &[a], "inner").unwrap();
        annotations::add_group(&mut graph, &[a, b, c], "outer").unwrap();
        annotations::add_group(&mut graph, &[a, b], "middle").unwrap();
        annotations::add_group(&mut graph, &[a, d], "overlap").unwrap();
        annotations::add_group(&mut graph, &[a, b], "equal").unwrap();
        graph.groups[0].nodes.extend([a, u64::MAX]);
        let mut p = Project::new("nested", graph);
        p.pan = [0., 0.];
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1800., 1000.));
        let mut indices = NodeIndices::default();
        indices.update(&p.graph.nodes);
        for zoom in [0.3, 1., 2.] {
            p.zoom = zoom;
            let layout = group_layouts(&p, &indices, rect);
            let get = |index| layout.iter().find(|g| g.index == index).unwrap();
            assert_eq!(
                layout.iter().map(|g| g.index).collect::<Vec<_>>(),
                vec![1, 2, 3, 4, 0]
            );
            let inner = get(0);
            let middle = get(2);
            let outer = get(1);
            assert_eq!(inner.members, vec![a]);
            assert_eq!(middle.bounds, get(4).bounds);
            for (parent, child) in [(outer, middle), (middle, inner), (get(3), inner)] {
                assert!(parent.bounds.contains(child.bounds.min));
                assert!(parent.bounds.contains(child.bounds.max));
                assert!(parent.bounds.top() + 24. * zoom < child.bounds.top());
            }
            // Overlap alone does not make the outer absorb the other peer.
            assert!(outer.bounds.right() < get(3).bounds.right());
        }
        let bytes = serde_json::to_vec(&p).unwrap();
        let reloaded: Project = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(p, reloaded);
        let before = group_layouts(&p, &indices, rect);
        let after = group_layouts(&reloaded, &indices, rect);
        assert_eq!(
            before
                .iter()
                .map(|g| (g.index, g.bounds))
                .collect::<Vec<_>>(),
            after
                .iter()
                .map(|g| (g.index, g.bounds))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn nested_group_drag_moves_shared_members_once_and_keeps_history() {
        for zoom in [0.75, 1., 1.25] {
            for target in [0, 1] {
                let ctx = egui::Context::default();
                let mut canvas = GraphCanvas::default();
                let mut graph = Graph::default();
                let a = graph.add(NodeKind::Number, [100., 200.]).unwrap();
                let b = graph.add(NodeKind::Number, [340., 200.]).unwrap();
                let outside = graph.add(NodeKind::Number, [100., 420.]).unwrap();
                annotations::add_group(&mut graph, &[a], "inner").unwrap();
                annotations::add_group(&mut graph, &[a, b], "outer").unwrap();
                graph.groups[1].nodes.push(a);
                let mut p = Project::new("group history", graph);
                p.pan = [0., 0.];
                p.zoom = zoom;
                let original = p.clone();
                let mut history = nodes::persistence::History::default();
                history.checkpoint(&p);
                wire_frame(&ctx, &mut canvas, &mut p, false, vec![]);
                let layouts = group_layouts(&p, &canvas.node_indices, canvas.last_rect.unwrap());
                let gr = layouts.iter().find(|g| g.index == target).unwrap().bounds;
                let start = gr.min + egui::vec2(44. * zoom, 12. * zoom);
                let delta = egui::vec2(18., 6.);
                let button = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                for events in [
                    vec![egui::Event::PointerMoved(start)],
                    vec![button(start, true)],
                    vec![egui::Event::PointerMoved(start + delta)],
                    vec![button(start + delta, false)],
                ] {
                    wire_frame(&ctx, &mut canvas, &mut p, false, events);
                }
                let selected = if target == 0 {
                    BTreeSet::from([a])
                } else {
                    BTreeSet::from([a, b])
                };
                assert_eq!(canvas.selected, selected);
                for id in [a, b, outside] {
                    let was = original.graph.node(id).unwrap().position;
                    let now = p.graph.node(id).unwrap().position;
                    let expected = if selected.contains(&id) {
                        delta / zoom
                    } else {
                        Vec2::ZERO
                    };
                    assert!(
                        (egui::vec2(now[0] - was[0], now[1] - was[1]) - expected).length() < 0.0001
                    );
                }
                let edited = p.clone();
                assert!(history.undo(&mut p));
                assert_eq!(p, original);
                assert!(history.redo(&mut p));
                assert_eq!(p, edited);
            }
        }
    }

    #[test]
    fn slow_group_drag_moves_as_far_as_one_fast_movement() {
        let slow = [
            egui::vec2(2., 0.),
            egui::vec2(4., 0.),
            egui::vec2(9., 0.),
            egui::vec2(18., 6.),
        ];
        for zoom in [0.75, 1., 1.25] {
            let (slow, _) = group_drag_positions(zoom, &slow, false);
            let (fast, _) = group_drag_positions(zoom, &[egui::vec2(18., 6.)], false);
            let expected = egui::vec2(18., 6.) / zoom;
            for result in [fast, slow] {
                for member in &result[..2] {
                    assert!(
                        (*member - expected).length() < 0.0001,
                        "{member:?} vs {expected:?} at {zoom}"
                    );
                }
                assert_eq!(
                    result[2],
                    Vec2::ZERO,
                    "moving a group must leave outside nodes in place"
                );
            }
        }
    }

    #[test]
    fn clicking_group_label_with_small_pointer_jitter_only_selects_members() {
        let (delta, selected) = group_drag_positions(1., &[egui::vec2(2., 1.)], false);
        assert_eq!(delta, [Vec2::ZERO; 3]);
        assert_eq!(selected.len(), 2);
    }

    // Exercise the real empty-canvas context menu, including groups with no
    // drawable rectangle. Locate labels from egui's paint output, not fixed pixels.
    #[test]
    fn group_membership_menu_reaches_legacy_empty_and_stale_groups() {
        fn text_position(output: &egui::FullOutput, label: &str, below: f32) -> Option<Pos2> {
            fn find(shape: &Shape, label: &str, below: f32) -> Option<Pos2> {
                match shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        let point = text.pos + text.galley.size() * 0.5;
                        (point.y > below).then_some(point)
                    }
                    Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label, below)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .filter_map(|shape| {
                    find(&shape.shape, label, below)
                        .filter(|point| shape.clip_rect.contains(*point))
                })
                .min_by(|a, b| a.y.total_cmp(&b.y))
        }

        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [320., 160.]).unwrap();
        let b = graph.add(NodeKind::Add, [610., 300.]).unwrap();
        graph.connect(a, b, "a").unwrap();
        let empty = annotations::Group {
            name: "legacy empty".into(),
            color: GROUP_COLORS[2],
            nodes: vec![],
            description: String::new(),
            collapsed: false,
        };
        let stale = annotations::Group {
            name: "legacy stale".into(),
            color: GROUP_COLORS[3],
            nodes: vec![u64::MAX],
            description: String::new(),
            collapsed: false,
        };
        graph.groups.extend([empty.clone(), stale.clone()]);
        annotations::add_group(&mut graph, &[a, b], "peer").unwrap();
        let peer = graph.groups[2].clone();
        let original_nodes = graph.nodes.clone();
        let mut filled = empty.clone();
        filled.nodes = vec![a];
        let mut project = Project::new("legacy group menu", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;

        for (header, action, expected) in [
            (
                "1: legacy empty（0 ノード）",
                "選択ノードを追加",
                vec![filled, stale.clone(), peer.clone()],
            ),
            (
                "1: legacy empty（1 ノード）",
                "選択ノードを除外",
                vec![stale, peer.clone()],
            ),
            (
                "1: legacy stale（0 ノード）",
                "空グループを削除",
                vec![peer],
            ),
        ] {
            let ctx = egui::Context::default();
            let mut canvas = GraphCanvas {
                hide_minimap: true,
                selected: BTreeSet::from([a]),
                ..Default::default()
            };
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            let blank = canvas.last_rect.unwrap().left_top() + egui::vec2(50., 50.);
            wire_click(
                |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
                blank,
                egui::PointerButton::Secondary,
                false,
            );
            let menu = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            let submenu = text_position(&menu, "グループの所属ノードを編集", f32::NEG_INFINITY)
                .expect("empty canvas must expose group membership editing");
            wire_frame(
                &ctx,
                &mut canvas,
                &mut project,
                false,
                vec![egui::Event::PointerMoved(submenu)],
            );
            let mut menu = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            // Egui may open a submenu on hover; click only if it is not open.
            if text_position(&menu, header, f32::NEG_INFINITY).is_none() {
                wire_click(
                    |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
                    submenu,
                    egui::PointerButton::Primary,
                    false,
                );
                menu = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            }
            let row = text_position(&menu, header, f32::NEG_INFINITY)
                .expect("legacy group must appear without a canvas rectangle");
            let target = text_position(&menu, action, row.y)
                .expect("the first group must expose the requested action");
            wire_click(
                |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
                target,
                egui::PointerButton::Primary,
                false,
            );
            assert_eq!(project.graph.groups, expected);
            assert_eq!(project.graph.nodes, original_nodes);
            assert_eq!(canvas.selected, BTreeSet::from([a]));
            project.validate().unwrap();
        }
    }

    #[test]
    fn folded_group_drag_moves_unique_members_without_selecting_hidden_cards() {
        for zoom in [0.75, 1., 1.25] {
            let (delta, selected) = group_drag_positions(zoom, &[egui::vec2(18., 6.)], true);
            let expected = egui::vec2(18., 6.) / zoom;
            assert!((delta[0] - expected).length() < 0.0001);
            assert!((delta[1] - expected).length() < 0.0001);
            assert_eq!(delta[2], Vec2::ZERO);
            assert!(selected.is_empty());
        }
    }

    #[test]
    fn folded_group_hides_card_and_wire_targets_and_restores_history() {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [80., 100.]).unwrap();
        let target = graph.add(NodeKind::Add, [390., 100.]).unwrap();
        graph.connect(source, target, "a").unwrap();
        annotations::add_group(&mut graph, &[target], "fold me").unwrap();
        let mut project = Project::new("fold test", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        let rect = canvas.last_rect.unwrap();
        let original = project.clone();
        let card = to_screen([420., 120.], rect, project.pan, project.zoom);
        let port = input_pos(
            project.graph.node(target).unwrap(),
            0,
            rect,
            project.pan,
            project.zoom,
        );
        assert!(point_over_card(&project, rect, card));
        assert!(
            nearest_wire_target(&project, rect, port, DataType::Number, &BTreeSet::new()).is_some()
        );
        let bounds = group_rect(&project, &canvas.node_indices, &[target], rect).unwrap();
        let header = bounds.min + egui::vec2(50., 12.);
        let click = |pressed| egui::Event::PointerButton {
            pos: header,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerMoved(header)],
        );
        for _ in 0..2 {
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![click(true)]);
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![click(false)]);
        }
        assert!(project.graph.groups[0].collapsed);
        assert!(!point_over_card(&project, rect, card));
        assert!(
            nearest_wire_target(&project, rect, port, DataType::Number, &BTreeSet::new()).is_none()
        );
        assert_eq!(project.graph.nodes, original.graph.nodes);
        let mut history = nodes::persistence::History::default();
        history.checkpoint(&original);
        assert!(history.undo(&mut project));
        assert!(point_over_card(&project, rect, card));
        assert!(history.redo(&mut project));
        assert!(!point_over_card(&project, rect, card));
    }

    fn wire_midpoint_fixture() -> (egui::Context, GraphCanvas, Project, NodeId, NodeId, Pos2) {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let to = graph.add(NodeKind::Add, [560., 40.]).unwrap();
        graph.connect(from, to, "a").unwrap();
        let mut project = Project::new("wire probe test", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        let rect = canvas.last_rect.unwrap();
        let from_pos = output_pos(
            project.graph.node(from).unwrap(),
            rect,
            project.pan,
            project.zoom,
        );
        let to_pos = input_pos(
            project.graph.node(to).unwrap(),
            0,
            rect,
            project.pan,
            project.zoom,
        );
        (ctx, canvas, project, from, to, from_pos.lerp(to_pos, 0.5))
    }

    fn wire_click(
        mut frame: impl FnMut(Vec<egui::Event>) -> egui::FullOutput,
        pos: Pos2,
        button: egui::PointerButton,
        shift: bool,
    ) -> egui::FullOutput {
        frame(vec![egui::Event::PointerMoved(pos)]);
        let pointer = |pressed| {
            vec![egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers {
                    shift,
                    ..Default::default()
                },
            }]
        };
        frame(pointer(true));
        frame(pointer(false))
    }

    fn canvas_selection_fixture(
        kind: NodeKind,
        zoom: f32,
    ) -> (egui::Context, GraphCanvas, Project, NodeId, NodeId) {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [60., 120.]).unwrap();
        let second = graph.add(kind, [340., 120.]).unwrap();
        let mut project = Project::new("canvas selection", graph);
        project.pan = [0., 0.];
        project.zoom = zoom;
        let mut canvas = GraphCanvas::default();
        canvas.select_only(first);
        wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        (ctx, canvas, project, first, second)
    }

    fn canvas_selection_click(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        pos: Pos2,
        release_shift: bool,
        end_shift: bool,
    ) {
        wire_click(
            |events| {
                let is_release = matches!(
                    events.as_slice(),
                    [egui::Event::PointerButton { pressed: false, .. }]
                );
                let shift = if is_release { end_shift } else { release_shift };
                wire_frame(ctx, canvas, project, shift, events)
            },
            pos,
            egui::PointerButton::Primary,
            release_shift,
        );
    }

    fn primary_event(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn node_drag_keeps_threshold_and_release_motion_for_the_entire_selection() {
        for (kind, zoom, dx) in [
            (NodeKind::Number, 1., 35.),
            (NodeKind::Number, 0.3, 35.),
            (NodeKind::Reroute, 0.7, DOT_W / 2.),
        ] {
            for offsets in [
                vec![egui::vec2(18., 6.)],
                vec![
                    egui::vec2(2., 0.),
                    egui::vec2(4., 0.),
                    egui::vec2(9., 1.),
                    egui::vec2(18., 6.),
                ],
            ] {
                let (ctx, mut canvas, mut project, first, second) =
                    canvas_selection_fixture(kind, zoom);
                canvas.selected.insert(second);
                let start = to_screen(
                    [340. + dx, 120. + DOT_H / 2.],
                    canvas.last_rect.unwrap(),
                    project.pan,
                    zoom,
                );
                let mut frame = |events| wire_frame(&ctx, &mut canvas, &mut project, false, events);
                frame(vec![egui::Event::PointerMoved(start)]);
                frame(vec![primary_event(start, true)]);
                for offset in offsets {
                    frame(vec![egui::Event::PointerMoved(start + offset)]);
                }
                let delta = egui::vec2(34., 12.);
                frame(vec![
                    primary_event(start + delta, false),
                    egui::Event::PointerMoved(start + egui::vec2(90., 60.)),
                ]);
                for (id, x) in [(first, 60.), (second, 340.)] {
                    let pos = project.graph.node(id).unwrap().position;
                    let actual = egui::vec2(pos[0] - x, pos[1] - 120.);
                    assert!(
                        (actual - delta / zoom).length() < 0.001,
                        "{kind:?} at {zoom}: {actual:?}"
                    );
                }
                assert_eq!(canvas.selected, BTreeSet::from([first, second]));
                assert!(canvas.dragging.is_none() && canvas.drag_pointer.is_none());
            }
        }
    }

    #[test]
    fn node_drag_keeps_capture_after_source_leaves_the_visible_canvas() {
        let (ctx, mut canvas, mut project, first, second) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let start = to_screen(
            [375., 133.],
            canvas.last_rect.unwrap(),
            project.pan,
            project.zoom,
        );
        let mut frame = |events| wire_frame(&ctx, &mut canvas, &mut project, false, events);
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![primary_event(start, true)]);
        frame(vec![egui::Event::PointerMoved(start + egui::vec2(18., 0.))]);
        frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(1_000., 0.),
        )]);
        frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(1_200., 0.),
        )]);
        frame(vec![primary_event(start + egui::vec2(1_300., 0.), false)]);
        assert_eq!(project.graph.node(second).unwrap().position, [1_640., 120.]);
        assert_eq!(project.graph.node(first).unwrap().position, [60., 120.]);
        assert_eq!(canvas.selected, BTreeSet::from([second]));
        assert!(canvas.dragging.is_none() && canvas.drag_pointer.is_none());
    }

    #[test]
    fn marquee_uses_the_release_position_not_later_pointer_motion() {
        let (ctx, mut canvas, mut project, first, _) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let rect = canvas.last_rect.unwrap();
        let start = rect.min + egui::vec2(20., 75.);
        let end = rect.min + egui::vec2(160., 180.);
        let mut frame = |events| wire_frame(&ctx, &mut canvas, &mut project, false, events);
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![primary_event(start, true)]);
        frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(20., 30.),
        )]);
        frame(vec![
            primary_event(end, false),
            egui::Event::PointerMoved(rect.min + egui::vec2(750., 450.)),
        ]);
        assert_eq!(canvas.selected, BTreeSet::from([first]));
        assert!(canvas.box_start.is_none());
    }

    #[test]
    fn losing_pointer_clears_node_capture_without_moving_it_again() {
        let (ctx, mut canvas, mut project, _, second) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let start = to_screen(
            [375., 133.],
            canvas.last_rect.unwrap(),
            project.pan,
            project.zoom,
        );
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerMoved(start)],
        );
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![primary_event(start, true)],
        );
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerMoved(start + egui::vec2(18., 0.))],
        );
        assert!(canvas.dragging.is_some());
        let previous = project.graph.node(second).unwrap().position;
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![egui::Event::PointerGone],
        );
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![primary_event(start + egui::vec2(90., 0.), false)],
        );
        assert_eq!(project.graph.node(second).unwrap().position, previous);
        assert!(canvas.dragging.is_none() && canvas.drag_pointer.is_none());
    }

    #[test]
    fn middle_pan_consumes_only_motion_between_press_and_release() {
        let (ctx, mut canvas, mut project, first, _) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let start = canvas.last_rect.unwrap().min + egui::vec2(500., 340.);
        let middle = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Middle,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut frame = |events| wire_frame(&ctx, &mut canvas, &mut project, false, events);
        frame(vec![egui::Event::PointerMoved(
            start - egui::vec2(300., 0.),
        )]);
        frame(vec![egui::Event::PointerMoved(start), middle(start, true)]);
        frame(vec![egui::Event::PointerMoved(start + egui::vec2(20., 5.))]);
        frame(vec![
            middle(start + egui::vec2(45., 10.), false),
            egui::Event::PointerMoved(start + egui::vec2(100., 50.)),
        ]);
        assert_eq!(project.pan, [45., 10.]);
        assert_eq!(canvas.selected, BTreeSet::from([first]));
        assert!(canvas.middle_pan_pointer.is_none());
    }

    /// Headless CPU frame benchmark with real pointer events and tessellation.
    /// cargo test --release --locked --bin NODES benchmark_canvas_selection_gestures -- --ignored --nocapture
    #[test]
    #[ignore = "manual release benchmark; no machine-dependent timing assertion"]
    fn benchmark_canvas_selection_gestures() {
        use std::{hint::black_box, time::Instant};

        for (count, zoom) in [(1_000, 1.), (4_000, 0.3)] {
            let mut graph = Graph::default();
            for i in 0..count {
                graph
                    .add(
                        NodeKind::Number,
                        [60. + (i % 80) as f32 * 300., 120. + (i / 80) as f32 * 165.],
                    )
                    .unwrap();
            }
            assert!(graph.validate().is_ok());
            for scenario in ["selected-drag", "marquee", "middle-pan"] {
                let ctx = egui::Context::default();
                let mut canvas = GraphCanvas {
                    hide_minimap: true,
                    ..Default::default()
                };
                let mut project = Project::new("canvas gesture benchmark", graph.clone());
                project.pan = [0., 0.];
                project.zoom = zoom;
                if scenario == "selected-drag" {
                    canvas
                        .selected
                        .extend(project.graph.nodes.iter().map(|node| node.id));
                }
                wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
                let rect = canvas.last_rect.unwrap();
                let start = if scenario == "selected-drag" {
                    to_screen([95., 133.], rect, project.pan, zoom)
                } else {
                    rect.min + egui::vec2(12., 10.)
                };
                let button = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: if scenario == "middle-pan" {
                        egui::PointerButton::Middle
                    } else {
                        egui::PointerButton::Primary
                    },
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                let offset = |frame| {
                    if scenario == "marquee" {
                        egui::vec2(500. + (frame % 2) as f32 * 40., 350.)
                    } else {
                        egui::vec2(18. + (frame % 2) as f32 * 12., 6.)
                    }
                };
                wire_frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    false,
                    vec![egui::Event::PointerMoved(start)],
                );
                wire_frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    false,
                    vec![button(start, true)],
                );
                let mut elapsed = Vec::with_capacity(60);
                for frame in 0..70 {
                    let started = Instant::now();
                    let output = wire_frame(
                        &ctx,
                        &mut canvas,
                        &mut project,
                        false,
                        vec![egui::Event::PointerMoved(start + offset(frame))],
                    );
                    black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
                    if frame >= 10 {
                        elapsed.push(started.elapsed().as_secs_f64() * 1_000.);
                    }
                }
                wire_frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    false,
                    vec![button(start + offset(69), false)],
                );
                match scenario {
                    "selected-drag" => {
                        assert_eq!(canvas.selected.len(), count);
                        let pos = project.graph.nodes[count - 1].position;
                        let before = graph.nodes[count - 1].position;
                        let expected = offset(69) / zoom;
                        let actual = egui::vec2(pos[0] - before[0], pos[1] - before[1]);
                        assert!((actual - expected).length() < 0.05);
                    }
                    "marquee" => assert!(!canvas.selected.is_empty()),
                    _ => assert_eq!(project.pan, [offset(69).x, offset(69).y]),
                }
                elapsed.sort_unstable_by(f64::total_cmp);
                let percentile =
                    |percent: usize| elapsed[(elapsed.len() * percent).div_ceil(100) - 1];
                println!(
                    "{scenario} nodes={count} zoom={zoom} frames={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3}",
                    elapsed.len(),
                    percentile(50),
                    percentile(95),
                    percentile(99)
                );
            }
        }
    }

    #[test]
    fn context_action_preserves_an_existing_multi_selection() {
        let mut canvas = GraphCanvas {
            selected: BTreeSet::from([1, 2]),
            ..Default::default()
        };
        canvas.select_for_action(2);
        assert_eq!(canvas.selected, BTreeSet::from([1, 2]));
        canvas.select_for_action(3);
        assert_eq!(canvas.selected, BTreeSet::from([3]));
    }

    // Exercise the real canvas response, live preview, and committed selection.
    fn assert_marquee_drag(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        start: Pos2,
        end: Pos2,
        shift: bool,
        expected: &[NodeId],
    ) {
        let expected: BTreeSet<_> = expected.iter().copied().collect();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers {
                shift,
                ..Default::default()
            },
        };
        let mut frame = |events| wire_frame(ctx, canvas, project, shift, events);
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![button(start, true)]);
        frame(vec![egui::Event::PointerMoved(end)]);
        assert_eq!(
            canvas.selected, expected,
            "live marquee {start:?} -> {end:?}"
        );
        assert!(canvas.box_start.is_some());
        wire_frame(ctx, canvas, project, shift, vec![button(end, false)]);
        assert_eq!(canvas.selected, expected, "released marquee");
        assert!(canvas.box_start.is_none());
        assert!(canvas.box_base.is_empty());
    }

    #[test]
    fn marquee_partial_cards_at_zoom_in_all_drag_directions() {
        for zoom in [0.3, 0.75, 1.25, 2.5] {
            let ctx = egui::Context::default();
            let mut graph = Graph::default();
            let a = graph
                .add(NodeKind::Number, [60. / zoom, 130. / zoom])
                .unwrap();
            // Keep the reroute drag origins clear of the Number output socket,
            // whose hit rectangle extends beyond the card at high zoom.
            let b = graph
                .add(NodeKind::Reroute, [710. / zoom, 280. / zoom])
                .unwrap();
            let mut project = Project::new("marquee zoom", graph);
            project.pan = [30., 20.];
            project.zoom = zoom;
            let mut canvas = GraphCanvas::default();
            wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            let rect = canvas.last_rect.unwrap();
            for (target, other) in [(a, b), (b, a)] {
                let node = project.graph.node(target).unwrap();
                let nr = Rect::from_min_size(
                    to_screen(node.position, rect, project.pan, zoom),
                    node_size(node) * zoom,
                );
                // Both endpoints are on blank canvas; only part of the card
                // is enclosed. Reverse both axes independently.
                let left = nr.left() - 20.;
                let right = nr.left() + nr.width() * 0.4;
                let top = nr.top() - 20.;
                let bottom = nr.bottom() + 20.;
                for (start, end) in [
                    (egui::pos2(left, top), egui::pos2(right, bottom)),
                    (egui::pos2(right, bottom), egui::pos2(left, top)),
                    (egui::pos2(left, bottom), egui::pos2(right, top)),
                    (egui::pos2(right, top), egui::pos2(left, bottom)),
                ] {
                    assert!(rect.contains(start) && rect.contains(end));
                    assert!(!point_over_card(&project, rect, start));
                    canvas.select_only(other);
                    assert_marquee_drag(
                        &ctx,
                        &mut canvas,
                        &mut project,
                        start,
                        end,
                        false,
                        &[target],
                    );
                }
            }
        }
    }

    #[test]
    fn marquee_empty_line_replaces_or_preserves_shift_selection() {
        let (ctx, mut canvas, mut project, _, second) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let rect = canvas.last_rect.unwrap();
        let start = rect.min + egui::vec2(20., 145.);
        let end = rect.min + egui::vec2(310., 145.);
        for shift in [false, true] {
            canvas.select_only(second);
            let expected = if shift { vec![second] } else { Vec::new() };
            assert_marquee_drag(
                &ctx,
                &mut canvas,
                &mut project,
                start,
                end,
                shift,
                &expected,
            );
        }
    }

    #[test]
    fn marquee_group_background_is_not_a_group_selection() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [100., 100.]).unwrap();
        let b = graph.add(NodeKind::Number, [500., 100.]).unwrap();
        let other = graph.add(NodeKind::Number, [100., 350.]).unwrap();
        annotations::add_group(&mut graph, &[a, b], "marquee group").unwrap();
        let mut project = Project::new("marquee groups", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        canvas.select_only(other);
        wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        let rect = canvas.last_rect.unwrap();
        let before: Vec<_> = project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node.position))
            .collect();
        let start = rect.min + egui::vec2(350., 125.);
        let end = rect.min + egui::vec2(155., 260.);
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            start,
            end,
            true,
            &[a, other],
        );
        // A positive-sized marquee wholly in the gap between group members
        // does not select the group, and clears the old selection.
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            start,
            rect.min + egui::vec2(430., 150.),
            false,
            &[],
        );
        let after: Vec<_> = project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node.position))
            .collect();
        assert_eq!(after, before);
        assert_eq!(project.graph.groups[0].name, "marquee group");
        assert_eq!(project.graph.groups[0].nodes, vec![a, b]);
    }

    #[test]
    fn marquee_clipping_excludes_invisible_cards_and_empty_rectangles() {
        let bounds = Rect::from_min_max(Pos2::ZERO, egui::pos2(100., 100.));
        let selection =
            Rect::from_two_pos(egui::pos2(80., 70.), egui::pos2(140., 90.)).intersect(bounds);
        let card = |left, right| Rect::from_min_max(egui::pos2(left, 60.), egui::pos2(right, 85.));
        assert!(marquee_hits_card(selection, card(90., 120.), bounds));
        assert!(marquee_hits_card(selection, card(60., 80.), bounds));
        assert!(!marquee_hits_card(selection, card(100., 120.), bounds));
        assert!(!marquee_hits_card(selection, card(105., 130.), bounds));
        let line = Rect::from_two_pos(egui::pos2(20., 75.), egui::pos2(95., 75.));
        assert!(!marquee_hits_card(line, card(90., 120.), bounds));
        let point = Rect::from_two_pos(egui::pos2(95., 75.), egui::pos2(95., 75.));
        assert!(!marquee_hits_card(point, card(90., 120.), bounds));
    }

    #[test]
    fn marquee_containment_multiple_cards_and_blank_area() {
        let (ctx, mut canvas, mut project, first, second) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let rect = canvas.last_rect.unwrap();
        let pos = |x, y| rect.min + egui::vec2(x, y);
        let first_min = pos(20., 90.);
        let first_max = pos(310., 270.);
        let second_min = pos(310., 90.);
        let both_max = pos(600., 270.);
        let before: Vec<_> = project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node.position))
            .collect();

        // Plain containment replaces the previous selection.
        canvas.select_only(second);
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            first_min,
            first_max,
            false,
            &[first],
        );
        // One Shift marquee adds a different fully contained card.
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            second_min,
            both_max,
            true,
            &[first, second],
        );
        // A single reversed marquee selects both cards from an empty set.
        canvas.selected.clear();
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            both_max,
            first_min,
            false,
            &[first, second],
        );
        let empty_min = pos(20., 320.);
        let empty_max = pos(120., 370.);
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            empty_min,
            empty_max,
            true,
            &[first, second],
        );
        assert_marquee_drag(
            &ctx,
            &mut canvas,
            &mut project,
            empty_max,
            empty_min,
            false,
            &[],
        );
        let after: Vec<_> = project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node.position))
            .collect();
        assert_eq!(after, before);
    }

    #[test]
    fn canvas_shift_click_uses_release_on_full_overview_and_reroute_cards() {
        for (kind, zoom, dx) in [
            (NodeKind::Number, 1., 35.),
            (NodeKind::Number, 0.3, 35.),
            (NodeKind::Reroute, 0.7, DOT_W / 2.),
        ] {
            let (ctx, mut canvas, mut project, first, second) =
                canvas_selection_fixture(kind, zoom);
            let pos = to_screen(
                [340. + dx, 120. + DOT_H / 2.],
                canvas.last_rect.unwrap(),
                project.pan,
                zoom,
            );
            canvas_selection_click(&ctx, &mut canvas, &mut project, pos, true, false);
            assert_eq!(
                canvas.selected,
                BTreeSet::from([first, second]),
                "{kind:?} at {zoom}"
            );
        }
    }

    #[test]
    fn node_selection_toggle_and_replace_are_identical_across_card_types() {
        for (kind, zoom, dx) in [
            (NodeKind::Number, 1., 35.),
            (NodeKind::Number, 0.3, 35.),
            (NodeKind::Reroute, 0.7, DOT_W / 2.),
        ] {
            let (ctx, mut canvas, mut project, first, second) =
                canvas_selection_fixture(kind, zoom);
            let original = project.graph.clone();
            let pos = to_screen(
                [340. + dx, 120. + DOT_H / 2.],
                canvas.last_rect.unwrap(),
                project.pan,
                zoom,
            );
            for (shift, expected) in [
                (true, BTreeSet::from([first, second])),
                (true, BTreeSet::from([first])),
                (true, BTreeSet::from([first, second])),
                (false, BTreeSet::from([second])),
                (true, BTreeSet::new()),
            ] {
                // Allow one ordinary repaint between clicks.
                wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
                canvas_selection_click(&ctx, &mut canvas, &mut project, pos, shift, !shift);
                assert_eq!(canvas.selected, expected, "{kind:?} at {zoom}");
                assert_eq!(project.graph, original);
            }
        }
    }

    #[test]
    fn node_selection_all_replaces_stale_ids_and_handles_empty_graph() {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let removed = graph.add(NodeKind::Number, [100., 100.]).unwrap();
        let distant = graph.add(NodeKind::Number, [100_000., 100_000.]).unwrap();
        let mut canvas = GraphCanvas::default();
        canvas.select_only(removed);
        graph.remove(removed);
        let original = graph.clone();
        for _ in 0..2 {
            canvas.select_all(&graph);
            assert_eq!(canvas.selected, BTreeSet::from([first, distant]));
            assert_eq!(graph, original);
        }
        canvas.select_all(&Graph::default());
        assert!(canvas.selected.is_empty());
        canvas.select_all(&graph);
        canvas.clear_selection();
        canvas.clear_selection();
        assert!(canvas.selected.is_empty());
        assert_eq!(graph, original);
    }

    #[test]
    fn canvas_shift_click_is_not_overridden_by_later_drag_release() {
        let (ctx, mut canvas, mut project, first, second) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let pos = to_screen([375., 133.], canvas.last_rect.unwrap(), project.pan, 1.);
        let moved = pos + egui::vec2(55., 0.);
        let event = |pos, pressed, shift| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers {
                shift,
                ..Default::default()
            },
        };
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            true,
            vec![egui::Event::PointerMoved(pos), event(pos, true, true)],
        );
        wire_frame(
            &ctx,
            &mut canvas,
            &mut project,
            false,
            vec![
                event(pos, false, true),
                event(pos, true, false),
                egui::Event::PointerMoved(moved),
                event(moved, false, false),
            ],
        );
        assert_eq!(canvas.selected, BTreeSet::from([first, second]));
    }

    #[test]
    fn canvas_plain_click_does_not_add_if_shift_was_pressed_after_release() {
        let (ctx, mut canvas, mut project, _, second) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        let pos = to_screen([375., 133.], canvas.last_rect.unwrap(), project.pan, 1.);
        canvas_selection_click(&ctx, &mut canvas, &mut project, pos, false, true);
        assert_eq!(canvas.selected, BTreeSet::from([second]));
    }

    #[test]
    fn canvas_empty_shift_click_keeps_selection_but_plain_click_clears_it() {
        let (ctx, mut canvas, mut project, first, _) =
            canvas_selection_fixture(NodeKind::Number, 1.);
        canvas_selection_click(
            &ctx,
            &mut canvas,
            &mut project,
            egui::pos2(800., 450.),
            true,
            false,
        );
        assert_eq!(canvas.selected, BTreeSet::from([first]));
        canvas_selection_click(
            &ctx,
            &mut canvas,
            &mut project,
            egui::pos2(825., 470.),
            false,
            false,
        );
        assert!(canvas.selected.is_empty());
    }

    fn click_wire_midpoint(
        shift: bool,
        frame_shift: bool,
    ) -> (GraphCanvas, Project, NodeId, NodeId) {
        let (ctx, mut canvas, mut project, from, to, pos) = wire_midpoint_fixture();
        wire_click(
            |events| wire_frame(&ctx, &mut canvas, &mut project, frame_shift, events),
            pos,
            egui::PointerButton::Primary,
            shift,
        );
        (canvas, project, from, to)
    }

    #[test]
    fn midpoint_insert_menu_can_be_dismissed_without_an_edit() {
        fn has_label(shape: &Shape) -> bool {
            match shape {
                Shape::Text(text) => text.galley.text().contains("ノードを途中に挿入"),
                Shape::Vec(shapes) => shapes.iter().any(has_label),
                _ => false,
            }
        }

        let (ctx, mut canvas, mut project, _, _, midpoint) = wire_midpoint_fixture();
        let before = project.graph.clone();
        wire_click(
            |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
            midpoint,
            egui::PointerButton::Secondary,
            false,
        );
        let menu = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
        assert!(menu.shapes.iter().any(|s| has_label(&s.shape)));
        assert_eq!(project.graph, before);
        // Opening a menu and clicking outside it must never create a node.
        wire_click(
            |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
            egui::pos2(60., 450.),
            egui::PointerButton::Primary,
            false,
        );
        assert_eq!(project.graph, before);
    }

    #[test]
    fn wire_context_pin_reaches_menu_but_not_after_restore() {
        fn pin_position(shape: &Shape) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == "値のプローブを固定" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                Shape::Vec(shapes) => shapes.iter().find_map(pin_position),
                _ => None,
            }
        }

        for restore in [false, true] {
            let (ctx, mut canvas, mut project, from, to, midpoint) = wire_midpoint_fixture();
            wire_click(
                |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
                midpoint,
                egui::PointerButton::Secondary,
                false,
            );
            let menu = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
            let pin = menu
                .shapes
                .iter()
                .find_map(|shape| pin_position(&shape.shape))
                .expect("right-click must open the wire probe menu");
            // Measure the actual button rather than relying on its font or screen coordinates.
            assert!(pin.distance(midpoint) >= 60., "{pin:?} vs {midpoint:?}");
            if restore {
                // Replacing the graph can reuse both node IDs and the input key.
                canvas.restore_graph(&project.graph);
                let restored = wire_frame(&ctx, &mut canvas, &mut project, false, vec![]);
                assert!(
                    restored
                        .shapes
                        .iter()
                        .all(|shape| pin_position(&shape.shape).is_none()),
                    "a pointer still over the restored edge must not revive the old menu"
                );
            }
            wire_click(
                |events| wire_frame(&ctx, &mut canvas, &mut project, false, events),
                pin,
                egui::PointerButton::Primary,
                false,
            );
            assert_eq!(canvas.probe_source, (!restore).then_some(from));
            assert_eq!(project.graph.nodes.len(), 2);
            assert_eq!(project.graph.node(to).unwrap().inputs.get("a"), Some(&from));
        }
    }

    #[test]
    fn shift_click_wire_pins_source_without_changing_connections() {
        let (canvas, project, from, to) = click_wire_midpoint(true, false);
        assert_eq!(canvas.probe_source, Some(from));
        assert_eq!(project.graph.nodes.len(), 2);
        assert_eq!(project.graph.node(to).unwrap().inputs.get("a"), Some(&from));
    }

    fn detail_probe_frame(stale: bool, page: usize) -> Vec<String> {
        fn gather(shape: &Shape, labels: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        gather(shape, labels);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        let tree = nodes::model::Tree {
            branches: (0..33)
                .map(|branch| {
                    let values = if branch == 32 {
                        vec![]
                    } else {
                        vec![nodes::model::Value::Number(f64::from(branch))]
                    };
                    (vec![branch], values)
                })
                .collect(),
        };
        let eval = Evaluation {
            outputs: [(1, Ok(tree))].into(),
            ..Evaluation::default()
        };
        let result = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let page_id = ui.make_persistent_id(("wire-probe-1", "branches"));
                    ui.data_mut(|data| data.insert_temp(page_id, page));
                    show_pinned_probe_result(ui, Some(&eval), stale, 1);
                });
            },
        );
        let mut labels = Vec::new();
        for shape in &result.shapes {
            gather(&shape.shape, &mut labels);
        }
        labels
    }

    #[test]
    fn compact_pinned_probe_pointer_close_survives_viewport_collapse() {
        compact_probe_close_fixture(false);
    }

    #[test]
    fn compact_pinned_probe_keyboard_close_survives_viewport_collapse() {
        compact_probe_close_fixture(true);
    }

    fn compact_probe_close_fixture(keyboard: bool) {
        let physical = egui::vec2(780., 660.);
        let dpr = 3.;
        use nodes::gcode_job::{GcodeJob, Issue, Preset, Printer};
        let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCenter));
        job.notes.push(Issue {
            error: true,
            text: format!("診断の始点 {}\n診断の末尾", "日本語の長い診断".repeat(70)),
        });
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Dark);
        ctx.style_mut(|s| s.interaction.tooltip_delay = 0.);
        let editor = Id::new("gcode_port_diagnostic_editor");
        let mut draft = String::new();
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::GcodeSafety, [12., 45.]).unwrap();
        let mut project = Project::new("G-code probe", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let eval = Evaluation {
            outputs: [(
                source,
                Ok(nodes::model::Tree::single(nodes::model::Value::Gcode(
                    std::sync::Arc::new(job),
                ))),
            )]
            .into(),
            ..Evaluation::default()
        };
        let bounds = Rect::from_min_size(Pos2::ZERO, physical / dpr);
        let live_bounds = std::cell::Cell::new(bounds);
        let saved_before = serde_json::to_vec_pretty(&project).unwrap();
        let mut time = 0.;
        let mut run = |events| {
            time += 0.15;
            let mut raw = egui::RawInput {
                screen_rect: Some(live_bounds.get()),
                time: Some(time),
                events,
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpr);
            let frame = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut draft).id(editor));
                    let edit = canvas.show(ui, &mut project, Some(&eval), false);
                    assert!(
                        edit.add_at.is_none()
                            && edit.delete.is_none()
                            && !edit.duplicate
                            && !edit.bake
                            && !edit.unbake
                            && edit.coordinates.is_none()
                    );
                });
            });
            let rect = canvas.last_rect.unwrap();
            (
                frame,
                output_pos(
                    project.graph.node(source).unwrap(),
                    rect,
                    project.pan,
                    project.zoom,
                ),
                canvas.probe_source,
                draft.clone(),
            )
        };
        fn label_pos(output: &egui::FullOutput, needle: &str) -> Option<Pos2> {
            fn find(shape: &Shape, needle: &str) -> Option<Pos2> {
                match shape {
                    Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(t.visual_bounding_rect().center())
                    }
                    Shape::Vec(parts) => parts.iter().find_map(|s| find(s, needle)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|s| find(&s.shape, needle).filter(|p| s.clip_rect.contains(*p)))
        }
        let (_, port, ..) = run(vec![]);
        wire_click(
            |events| run(events).0,
            port,
            egui::PointerButton::Secondary,
            false,
        );
        let (menu, ..) = run(vec![]);
        let pin = label_pos(&menu, "値のプローブを固定").unwrap();
        wire_click(
            |events| run(events).0,
            pin,
            egui::PointerButton::Primary,
            false,
        );
        let (_, _, open, _) = run(vec![]);
        assert_eq!(open, Some(source));
        {
            let tiny = Rect::from_min_size(Pos2::ZERO, egui::vec2(174., 108.));
            live_bounds.set(tiny);
            for _ in 0..8 {
                run(vec![]);
            }
            let (frame, _, opened, _) = run(vec![]);
            assert_eq!(opened, Some(source));
            let window = ctx
                .memory(|m| m.area_rect(Id::new("canvas_data_probe")))
                .unwrap();
            fn diagonals(shape: &Shape, title: Rect, out: &mut Vec<(Pos2, bool)>) {
                match shape {
                    Shape::LineSegment { points: [a, b], .. } => {
                        let d = *b - *a;
                        let center = a.lerp(*b, 0.5);
                        if d.x.abs() > 4.
                            && d.x.abs() <= 22.
                            && (d.x.abs() - d.y.abs()).abs() < 1.
                            && title.contains(center)
                        {
                            out.push((center, d.x * d.y > 0.));
                        }
                    }
                    Shape::Vec(values) => {
                        for v in values {
                            diagonals(v, title, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut lines = Vec::new();
            let mut title = window;
            title.max.y = title.min.y + 28.;
            for s in &frame.shapes {
                diagonals(&s.shape, title, &mut lines);
            }
            let close = lines
                .iter()
                .filter_map(|(a, slope)| {
                    lines
                        .iter()
                        .any(|(b, s)| a.distance(*b) < 1. && s != slope)
                        .then_some(*a)
                })
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .expect("painted close X");
            assert!(
                tiny.contains(close),
                "close X {close:?} not visible in {tiny:?}; window {window:?}"
            );
            let key = |key, pressed| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            if keyboard {
                ctx.memory_mut(|m| m.request_focus(editor));
                run(vec![]);
                for _ in 0..20 {
                    let (frame, _, _, _) = run(vec![key(egui::Key::Tab, true)]);
                    run(vec![key(egui::Key::Tab, false)]);
                    if frame.platform_output.events.iter().any(|e| {
                        matches!(e, egui::output::OutputEvent::FocusGained(info)
                            if info.label.as_deref() == Some("プローブを閉じる"))
                    }) {
                        let action = label_pos(&frame, "プローブを閉じる")
                            .expect("visible Japanese close action");
                        assert!(tiny.contains(action));
                        run(vec![key(egui::Key::Enter, true)]);
                        break;
                    }
                }
            } else {
                wire_click(
                    |events| run(events).0,
                    close,
                    egui::PointerButton::Primary,
                    false,
                );
            }
            let (_, _, after, _) = run(vec![]);
            assert!(
                after.is_none(),
                "close action did not dismiss the probe (keyboard={keyboard})"
            );
            for _ in 0..20 {
                if ctx.memory(|m| m.focused()) == Some(editor) {
                    break;
                }
                run(vec![key(egui::Key::Tab, true)]);
                run(vec![key(egui::Key::Tab, false)]);
            }
            assert_eq!(
                ctx.memory(|m| m.focused()),
                Some(editor),
                "closed probe strands Tab focus"
            );
            let (_, _, _, draft) = run(vec![egui::Event::Text("入力".into())]);
            assert_eq!(draft, "入力");
            assert_eq!(serde_json::to_vec_pretty(&project).unwrap(), saved_before);
        }
    }

    #[test]
    fn pinned_probe_shows_full_second_page_and_waits_for_fresh_values() {
        let fresh = detail_probe_frame(false, 1);
        assert!(fresh.iter().any(|s| s.contains("接続元の出力")));
        assert!(fresh.iter().any(|s| s.contains("{32}")), "{fresh:?}");
        assert!(fresh.iter().any(|s| s == "ページ 2"), "{fresh:?}");
        assert!(fresh.iter().any(|s| s == "/ 2"), "{fresh:?}");
        let stale = detail_probe_frame(true, 1);
        assert!(stale.iter().any(|s| s.contains("最新の値を待っています")));
        assert!(!stale.iter().any(|s| s.contains("{32}")));
    }

    #[test]
    fn plain_click_wire_still_inserts_only_a_reroute() {
        let (canvas, project, from, to) = click_wire_midpoint(false, true);
        assert!(canvas.probe_source.is_none());
        assert_eq!(project.graph.nodes.len(), 3);
        let reroute = project
            .graph
            .node(project.graph.node(to).unwrap().inputs["a"])
            .unwrap();
        assert_eq!(reroute.kind, NodeKind::Reroute);
        assert_eq!(reroute.inputs.values().copied().collect::<Vec<_>>(), [from]);
    }

    struct WireDragTest {
        ctx: egui::Context,
        canvas: GraphCanvas,
        project: Project,
        from: NodeId,
        inputs: [NodeId; 2],
    }

    impl WireDragTest {
        fn start() -> Self {
            let mut graph = Graph::default();
            let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
            let first = graph.add(NodeKind::Add, [560., 40.]).unwrap();
            let second = graph.add(NodeKind::Add, [560., 280.]).unwrap();
            let mut test = Self::with_graph(graph, from, [first, second]);
            test.begin_drag();
            test
        }

        fn with_graph(graph: Graph, from: NodeId, inputs: [NodeId; 2]) -> Self {
            let mut project = Project::new("wire drop", graph);
            project.pan = [0., 0.];
            project.zoom = 1.;
            let mut test = Self {
                ctx: egui::Context::default(),
                canvas: GraphCanvas::default(),
                project,
                from,
                inputs,
            };
            test.frame(vec![]);
            test
        }

        fn output(&self) -> Pos2 {
            output_pos(
                self.project.graph.node(self.from).unwrap(),
                self.canvas.last_rect.unwrap(),
                self.project.pan,
                self.project.zoom,
            )
        }

        fn begin_drag(&mut self) {
            let output = self.output();
            self.frame(vec![egui::Event::PointerMoved(output)]);
            self.frame(vec![Self::button(output, true)]);
            self.frame(vec![egui::Event::PointerMoved(
                output + egui::vec2(80., 0.),
            )]);
            assert!(self.canvas.wire_drag);
        }

        fn click(&mut self, at: Pos2) -> CanvasOutcome {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![Self::button(at, true)]);
            self.frame(vec![Self::button(at, false)])
        }

        fn button(pos: Pos2, pressed: bool) -> egui::Event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }
        }

        fn input(&self, index: usize) -> Pos2 {
            input_pos(
                self.project.graph.node(self.inputs[index]).unwrap(),
                0,
                self.canvas.last_rect.unwrap(),
                self.project.pan,
                self.project.zoom,
            )
        }

        fn source_of(&self, index: usize) -> Option<NodeId> {
            self.project
                .graph
                .node(self.inputs[index])
                .unwrap()
                .inputs
                .get("a")
                .copied()
        }

        fn release(&mut self, at: Pos2, later: egui::Event) -> CanvasOutcome {
            let result = self.frame(vec![Self::button(at, false), later]);
            assert!(!self.canvas.wire_drag);
            assert!(self.canvas.connecting.is_none());
            result
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> CanvasOutcome {
            self.frame_with_modifiers(events, egui::Modifiers::NONE)
        }

        fn frame_with_modifiers(
            &mut self,
            events: Vec<egui::Event>,
            modifiers: egui::Modifiers,
        ) -> CanvasOutcome {
            let mut out = CanvasOutcome::default();
            let _ = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        out = self.canvas.show(ui, &mut self.project, None, false);
                    });
                },
            );
            out
        }
    }

    fn wire_escape(pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn wire_cancel_click_keeps_selection_and_existing_connections() {
        let mut test = WireDragTest::start();
        let at = test.input(0);
        test.release(at, egui::Event::PointerMoved(at));
        test.canvas.select_only(test.inputs[1]);
        let before = test.project.graph.clone();
        test.click(test.output());
        assert_eq!(test.canvas.connecting, Some(test.from));
        let out = test.click(egui::pos2(430., 250.));
        assert!(test.canvas.connecting.is_none());
        assert!(!test.canvas.wire_drag);
        assert_eq!(test.canvas.selected, BTreeSet::from([test.inputs[1]]));
        assert_eq!(test.project.graph, before);
        assert!(out.error.is_none() && out.drop_wire.is_none() && out.add_at.is_none());
    }

    #[test]
    fn wire_escape_cancels_before_release_and_next_gesture_can_reconnect() {
        let mut test = WireDragTest::start();
        test.canvas.select_only(test.inputs[1]);
        let before = test.project.graph.clone();
        let at = test.input(0);
        let out = test.frame(vec![wire_escape(true), WireDragTest::button(at, false)]);
        assert_eq!(test.project.graph, before);
        assert_eq!(test.canvas.selected, BTreeSet::from([test.inputs[1]]));
        assert!(!test.canvas.wire_drag && test.canvas.connecting.is_none());
        assert!(out.error.is_none() && out.drop_wire.is_none());
        test.frame(vec![wire_escape(false)]);
        test.begin_drag();
        let out = test.release(at, egui::Event::PointerMoved(at));
        assert_eq!(test.source_of(0), Some(test.from));
        assert!(out.error.is_none() && out.drop_wire.is_none());
    }

    #[test]
    fn wire_escape_during_output_press_cannot_rearm_on_mouse_up() {
        let mut test = WireDragTest::start();
        let at = test.input(0);
        test.release(at, egui::Event::PointerMoved(at));
        let before = test.project.graph.clone();
        let output = test.output();
        test.frame(vec![egui::Event::PointerMoved(output)]);
        test.frame(vec![WireDragTest::button(output, true)]);
        test.frame(vec![wire_escape(true)]);
        test.frame(vec![
            wire_escape(false),
            WireDragTest::button(output, false),
        ]);
        assert!(test.canvas.connecting.is_none());
        assert!(!test.canvas.wire_drag && !test.canvas.wire_cancelled_until_release);
        assert_eq!(test.project.graph, before);
    }

    #[test]
    fn wire_pointer_loss_before_release_is_not_a_drop() {
        let mut test = WireDragTest::start();
        test.canvas.select_only(test.inputs[1]);
        let before = test.project.graph.clone();
        let at = test.input(0);
        let out = test.frame(vec![
            egui::Event::PointerGone,
            WireDragTest::button(at, false),
        ]);
        assert_eq!(test.project.graph, before);
        assert_eq!(test.canvas.selected, BTreeSet::from([test.inputs[1]]));
        assert!(!test.canvas.wire_drag && test.canvas.connecting.is_none());
        assert!(out.error.is_none() && out.drop_wire.is_none());
    }

    #[test]
    fn wire_focus_loss_cancels_click_and_drag_without_replacing_edges() {
        for drag in [false, true] {
            let mut graph = Graph::default();
            let source = graph.add(NodeKind::Number, [30., 40.]).unwrap();
            let old = graph.add(NodeKind::Number, [30., 280.]).unwrap();
            let target = graph.add(NodeKind::Add, [560., 40.]).unwrap();
            graph.connect(old, target, "a").unwrap();
            graph.connect(old, target, "b").unwrap();
            let mut test = WireDragTest::with_graph(graph, source, [target, target]);
            test.canvas.select_only(target);
            let before = test.project.graph.clone();
            if drag {
                test.begin_drag();
            } else {
                test.click(test.output());
                assert_eq!(test.canvas.connecting, Some(source));
            }
            let at = test.input(0);
            test.frame(vec![egui::Event::WindowFocused(false)]);
            let out = if drag {
                test.frame(vec![WireDragTest::button(at, false)])
            } else {
                test.click(at)
            };
            assert_eq!(test.project.graph, before);
            assert_eq!(test.canvas.selected, BTreeSet::from([target]));
            assert!(test.canvas.connecting.is_none() && !test.canvas.wire_drag);
            assert!(out.error.is_none() && out.drop_wire.is_none());
        }
    }

    #[test]
    fn wire_secondary_disconnect_reroute_and_reconnect_preserves_other_edges() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let old = graph.add(NodeKind::Number, [30., 280.]).unwrap();
        let relay = graph.add(NodeKind::Reroute, [560., 40.]).unwrap();
        let other = graph.add(NodeKind::Add, [560., 280.]).unwrap();
        graph.connect(old, relay, "value").unwrap();
        graph.connect(old, other, "a").unwrap();
        let mut test = WireDragTest::with_graph(graph, source, [relay, other]);
        test.canvas.select_only(other);
        test.click(test.output());
        assert_eq!(test.canvas.connecting, Some(source));
        let at = test.input(0);
        test.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            test.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert!(test.canvas.connecting.is_none() && !test.canvas.wire_drag);
        assert!(test.project.graph.node(relay).unwrap().inputs.is_empty());
        assert_eq!(test.source_of(1), Some(old));
        assert_eq!(test.canvas.selected, BTreeSet::from([other]));
        test.begin_drag();
        let out = test.release(at, egui::Event::PointerMoved(at));
        assert_eq!(
            test.project.graph.node(relay).unwrap().inputs["value"],
            source
        );
        assert_eq!(test.source_of(1), Some(old));
        assert!(out.error.is_none() && out.drop_wire.is_none());
    }

    #[test]
    fn input_rewire_is_atomic_on_occupied_cycle_invalid_and_stale_origin() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let original = graph.add(NodeKind::Add, [300., 0.]).unwrap();
        let target = graph.add(NodeKind::Add, [600., 0.]).unwrap();
        let other = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        graph.connect(source, original, "a").unwrap();
        graph.connect(other, target, "a").unwrap();
        let rewire = InputWireMove {
            from: source,
            old_to: original,
            old_key: "a",
        };
        let before = graph.clone();
        for (to, key) in [(target, "a"), (source, "a"), (target, "invalid")] {
            assert!(rewire.commit(&mut graph, to, key).is_err());
            assert_eq!(graph, before);
        }
        rewire.commit(&mut graph, original, "a").unwrap();
        assert_eq!(graph, before);
        rewire.commit(&mut graph, target, "b").unwrap();
        assert!(!graph.node(original).unwrap().inputs.contains_key("a"));
        assert_eq!(graph.node(target).unwrap().inputs.get("b"), Some(&source));
        assert_eq!(graph.node(target).unwrap().inputs.get("a"), Some(&other));
        let moved = graph.clone();
        assert!(rewire.commit(&mut graph, original, "b").is_err());
        assert_eq!(graph, moved);
    }

    #[test]
    fn ctrl_input_drag_moves_only_on_valid_release() {
        for valid in [true, false] {
            let mut graph = Graph::default();
            let source = graph.add(NodeKind::Number, [30., 40.]).unwrap();
            let a = graph.add(NodeKind::Add, [560., 40.]).unwrap();
            let b = graph.add(NodeKind::Add, [560., 280.]).unwrap();
            graph.connect(source, a, "a").unwrap();
            let mut test = WireDragTest::with_graph(graph, source, [a, b]);
            let start = test.input(0);
            let ctrl = egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            };
            test.frame_with_modifiers(vec![egui::Event::PointerMoved(start)], ctrl);
            test.frame_with_modifiers(
                vec![egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: ctrl,
                }],
                ctrl,
            );
            test.frame_with_modifiers(
                vec![egui::Event::PointerMoved(start - egui::vec2(60., 0.))],
                ctrl,
            );
            assert!(test.canvas.rewire.is_some());
            assert_eq!(test.source_of(0), Some(source));
            let at = if valid {
                test.input(1)
            } else {
                egui::pos2(430., 250.)
            };
            let result = test.release(at, egui::Event::PointerMoved(test.input(0)));
            assert!(test.canvas.rewire.is_none());
            assert!(result.drop_wire.is_none() && result.error.is_none());
            assert_eq!(test.source_of(0), if valid { None } else { Some(source) });
            assert_eq!(test.source_of(1), if valid { Some(source) } else { None });
        }
    }

    #[test]
    fn shift_wire_release_keeps_source_for_the_next_input() {
        let mut test = WireDragTest::start();
        let first = test.input(0);
        let second = test.input(1);
        // A queued pointer move and the frame's unshifted modifiers must not
        // overwrite the Shift state at the release event.
        let out = test.frame(vec![
            egui::Event::PointerButton {
                pos: first,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Event::PointerMoved(second),
        ]);
        assert!(out.error.is_none() && out.drop_wire.is_none());
        assert_eq!(test.source_of(0), Some(test.from));
        assert_eq!(test.source_of(1), None);
        assert_eq!(test.canvas.connecting, Some(test.from));
        assert!(!test.canvas.wire_drag);

        let out = test.click(second);
        assert!(out.error.is_none());
        assert_eq!([test.source_of(0), test.source_of(1)], [Some(test.from); 2]);
        assert!(test.canvas.connecting.is_none());
    }

    #[test]
    fn shift_click_wire_continues_and_can_replace_one_input() {
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let old = graph.add(NodeKind::Number, [30., 280.]).unwrap();
        let first = graph.add(NodeKind::Add, [560., 40.]).unwrap();
        let second = graph.add(NodeKind::Add, [560., 280.]).unwrap();
        graph.connect(old, first, "a").unwrap();
        graph.connect(old, second, "a").unwrap();
        let mut test = WireDragTest::with_graph(graph, from, [first, second]);
        let out = test.click(test.output());
        assert!(out.error.is_none());
        let first = test.input(0);
        test.frame(vec![egui::Event::PointerMoved(first)]);
        test.frame(vec![WireDragTest::button(first, true)]);
        let out = test.frame(vec![egui::Event::PointerButton {
            pos: first,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::SHIFT,
        }]);
        assert!(out.error.is_none());
        assert_eq!(test.source_of(0), Some(from));
        assert_eq!(test.source_of(1), Some(old));
        assert_eq!(test.canvas.connecting, Some(from));
        test.frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(test.canvas.connecting.is_none());
        assert_eq!(test.source_of(1), Some(old));
    }

    #[test]
    fn wire_drag_uses_released_socket_not_a_later_hovered_socket() {
        let mut test = WireDragTest::start();
        let out = test.release(test.input(0), egui::Event::PointerMoved(test.input(1)));
        assert_eq!(test.source_of(0), Some(test.from));
        assert_eq!(test.source_of(1), None);
        assert!(out.drop_wire.is_none() && out.error.is_none());
    }

    #[test]
    fn empty_wire_drop_keeps_released_canvas_position() {
        let mut test = WireDragTest::start();
        let at = egui::pos2(430., 250.);
        let expected = to_world(
            at,
            test.canvas.last_rect.unwrap(),
            test.project.pan,
            test.project.zoom,
        );
        let out = test.release(at, egui::Event::PointerMoved(test.input(1)));
        assert_eq!(out.drop_wire, Some((test.from, expected)));
        assert_eq!([test.source_of(0), test.source_of(1)], [None, None]);
    }

    #[test]
    fn releasing_over_card_body_does_not_open_add_popup_after_move() {
        let mut test = WireDragTest::start();
        let card_body = test.input(0) + egui::vec2(100., 0.);
        let out = test.release(card_body, egui::Event::PointerMoved(egui::pos2(430., 250.)));
        assert!(out.drop_wire.is_none());
        assert_eq!([test.source_of(0), test.source_of(1)], [None, None]);
    }

    #[test]
    fn wire_drag_keeps_valid_release_before_pointer_leaves_window() {
        let mut test = WireDragTest::start();
        let out = test.release(test.input(0), egui::Event::PointerGone);
        assert_eq!(test.source_of(0), Some(test.from));
        assert!(out.drop_wire.is_none() && out.error.is_none());
    }

    #[test]
    fn direct_socket_drag_and_click_keep_a_valid_curve_when_a_reroute_carries_numbers() {
        use nodes::model::Value;

        for by_drag in [false, true] {
            for compatible in [false, true] {
                let mut graph = Graph::default();
                let a = graph.add(NodeKind::Point, [30., 40.]).unwrap();
                let b = graph.add(NodeKind::Point, [30., 240.]).unwrap();
                let b_params = &mut graph.node_mut(b).unwrap().params;
                b_params.insert("x".into(), 3.);
                b_params.insert("y".into(), 4.);
                let line = graph.add(NodeKind::CurveLine, [300., 240.]).unwrap();
                graph.connect(a, line, "a").unwrap();
                graph.connect(b, line, "b").unwrap();
                let number = graph.add(NodeKind::Number, [280., 40.]).unwrap();
                let relay = graph.add(NodeKind::Reroute, [520., 40.]).unwrap();
                graph
                    .connect(if compatible { line } else { number }, relay, "value")
                    .unwrap();
                let target = graph.add(NodeKind::CurveLength, [650., 40.]).unwrap();
                graph.connect(line, target, "curve").unwrap();
                let mut test = WireDragTest::with_graph(graph, relay, [target, target]);

                let expected_source = if compatible { relay } else { line };
                let baseline = nodes::persistence::encode_normal_copy(&test.project).unwrap();
                let at = test.input(0);
                let out = if by_drag {
                    test.begin_drag();
                    test.release(at, egui::Event::PointerMoved(at))
                } else {
                    let out = test.click(test.output());
                    assert!(out.error.is_none());
                    assert_eq!(test.canvas.connecting, Some(relay));
                    assert!(!test.canvas.wire_drag);
                    test.click(at)
                };
                assert_eq!(
                    out.error.as_deref(),
                    (!compatible).then_some(WireStatus::TypeMismatch.message())
                );
                assert!(out.drop_wire.is_none());
                let saved = nodes::persistence::encode_normal_copy(&test.project).unwrap();
                if !compatible {
                    assert_eq!(
                        saved, baseline,
                        "rejected gesture must not change the project"
                    );
                }
                let reopened = nodes::persistence::decode_project(&saved).unwrap();
                for graph in [&test.project.graph, &reopened.graph] {
                    assert_eq!(graph.node(target).unwrap().inputs["curve"], expected_source);
                    let evaluation = nodes::engine::Evaluator::default().evaluate(graph, &|| false);
                    let result = evaluation.outputs[&target].as_ref().expect("5 mm curve");
                    assert!(matches!(
                        result.branches.values().flatten().next(),
                        Some(Value::Number(length)) if (*length - 5.).abs() < 1e-9
                    ));
                }
            }
        }
    }

    #[test]
    fn wire_rejection_fixed_input_preview_and_gesture_agree() {
        for kind in [NodeKind::Add, NodeKind::Reroute] {
            for by_drag in [false, true] {
                let mut graph = Graph::default();
                let source = graph.add(NodeKind::Number, [30., 40.]).unwrap();
                let target = graph.add(kind, [560., 40.]).unwrap();
                let key = kind.spec().inputs[0].key;
                graph.connect(source, target, key).unwrap();
                let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
                let tree = evaluation.outputs[&target].as_ref().unwrap();
                graph.bake_node(target, tree).unwrap();
                let before = graph.clone();
                let expected = graph.connect(source, target, key).unwrap_err();
                assert_eq!(graph, before);

                let mut test = WireDragTest::with_graph(graph, source, [target, target]);
                let saved = nodes::persistence::encode_normal_copy(&test.project).unwrap();
                let at = test.input(0);
                let hit = nearest_wire_target(
                    &test.project,
                    test.canvas.last_rect.unwrap(),
                    at,
                    DataType::Number,
                    &BTreeSet::from([source]),
                )
                .unwrap();
                assert_eq!(hit.status, WireStatus::Fixed);
                assert_eq!(hit.status.message(), expected);
                let out = if by_drag {
                    test.begin_drag();
                    test.release(at, egui::Event::PointerMoved(at))
                } else {
                    test.click(test.output());
                    assert_eq!(test.canvas.connecting, Some(source));
                    test.click(at)
                };
                assert_eq!(out.error.as_deref(), Some(expected.as_str()));
                assert!(out.drop_wire.is_none() && test.canvas.connecting.is_none());
                assert_eq!(test.project.graph, before);
                assert_eq!(
                    nodes::persistence::encode_normal_copy(&test.project).unwrap(),
                    saved
                );
            }
        }
    }

    #[test]
    fn wire_rejection_self_and_reverse_edges_preserve_existing_input() {
        for reverse in [false, true] {
            for by_drag in [false, true] {
                let mut graph = Graph::default();
                let original = graph.add(NodeKind::Number, [30., 250.]).unwrap();
                let upstream = graph.add(NodeKind::Add, [30., 40.]).unwrap();
                let downstream = graph.add(NodeKind::Add, [560., 40.]).unwrap();
                graph.connect(original, upstream, "a").unwrap();
                graph.connect(upstream, downstream, "a").unwrap();
                let source = if reverse { downstream } else { upstream };
                let target = upstream;
                let before = graph.clone();
                assert!(graph.connect(source, target, "a").is_err());
                assert_eq!(graph, before);
                let mut test = WireDragTest::with_graph(graph, source, [target, target]);
                let at = test.input(0);
                let out = if by_drag {
                    test.begin_drag();
                    test.release(at, egui::Event::PointerMoved(at))
                } else {
                    test.click(test.output());
                    assert_eq!(test.canvas.connecting, Some(source));
                    test.click(at)
                };
                assert_eq!(out.error.as_deref(), Some(WireStatus::Cycle.message()));
                assert!(out.drop_wire.is_none() && test.canvas.connecting.is_none());
                assert_eq!(test.project.graph, before);
            }
        }
    }

    #[test]
    fn wire_rejection_repeat_same_edge_is_an_existing_noop_not_an_error() {
        for by_drag in [false, true] {
            let mut graph = Graph::default();
            let source = graph.add(NodeKind::Number, [30., 40.]).unwrap();
            let target = graph.add(NodeKind::Add, [560., 40.]).unwrap();
            graph.connect(source, target, "a").unwrap();
            let before = graph.clone();
            let mut test = WireDragTest::with_graph(graph, source, [target, target]);
            let at = test.input(0);
            let out = if by_drag {
                test.begin_drag();
                test.release(at, egui::Event::PointerMoved(at))
            } else {
                test.click(test.output());
                test.click(at)
            };
            assert!(out.error.is_none() && out.drop_wire.is_none());
            assert!(test.canvas.connecting.is_none());
            assert_eq!(test.project.graph, before);
        }
    }

    #[test]
    fn wire_rejection_missing_endpoint_reports_authoritative_error_at_commit() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let target = graph.add(NodeKind::Add, [560., 40.]).unwrap();
        graph.connect(source, target, "a").unwrap();
        let missing = graph.add(NodeKind::Number, [30., 300.]).unwrap();
        graph.remove(missing);
        let before = graph.clone();
        for (from, to, key, expected) in [
            (source, target, "not-a-port", "入力が見つかりません。"),
            (missing, target, "a", "接続元が見つかりません。"),
            (source, missing, "a", "接続先が見つかりません。"),
        ] {
            let mut out = CanvasOutcome::default();
            commit_wire(&mut graph, &mut out, from, to, key);
            assert_eq!(out.error.as_deref(), Some(expected));
            assert!(out.drop_wire.is_none());
            assert_eq!(graph, before);
        }
    }

    #[test]
    fn canvas_slider_still_edits_its_node_and_panning_reuses_the_minimap() {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = nodes::model::Graph::default();
        let id = graph.add(NodeKind::Number, [40., 40.]).unwrap();
        for row in 0..11 {
            graph
                .add(NodeKind::Number, [1_000., row as f32 * 185.])
                .unwrap();
        }
        let mut project = Project::new("test", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let frame = |canvas: &mut GraphCanvas, project: &mut Project, events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            });
        };
        let minimap_mesh = |canvas: &GraphCanvas| match &canvas.minimap.as_ref().unwrap().shape {
            Shape::Mesh(mesh) => mesh.clone(),
            _ => panic!("minimap should be a mesh"),
        };
        frame(&mut canvas, &mut project, vec![]);
        let original = minimap_mesh(&canvas);
        project.pan = [28., 10.];
        frame(&mut canvas, &mut project, vec![]);
        assert!(std::sync::Arc::ptr_eq(&original, &minimap_mesh(&canvas)));

        project.graph.nodes.reverse();
        frame(&mut canvas, &mut project, vec![]);
        let reordered = minimap_mesh(&canvas);
        assert!(!std::sync::Arc::ptr_eq(&original, &reordered));
        let node = project.graph.node(id).unwrap();
        let key = node.kind.spec().inputs[0].key;
        let before = node.params[key];
        let point = input_pos(
            node,
            0,
            canvas.last_rect.unwrap(),
            project.pan,
            project.zoom,
        ) + egui::vec2(141., 0.);
        for pressed in [true, false] {
            frame(
                &mut canvas,
                &mut project,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_ne!(project.graph.node(id).unwrap().params[key], before);
        assert!(
            project
                .graph
                .nodes
                .iter()
                .filter(|node| node.id != id)
                .all(|node| node.params[key] == before)
        );
        assert!(std::sync::Arc::ptr_eq(&reordered, &minimap_mesh(&canvas)));

        project.graph.node_mut(id).unwrap().position[0] += 200.;
        frame(&mut canvas, &mut project, vec![]);
        let moved = minimap_mesh(&canvas);
        assert!(!std::sync::Arc::ptr_eq(&reordered, &moved));
        canvas.select_only(id);
        frame(&mut canvas, &mut project, vec![]);
        assert!(!std::sync::Arc::ptr_eq(&moved, &minimap_mesh(&canvas)));
    }
}

#[cfg(test)]
#[path = "canvas_cad_reference_tests.rs"]
mod cad_reference_menu_tests;

#[cfg(test)]
mod output_port_menu_tests {
    use super::*;
    use nodes::model::Graph;

    fn frame(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 570.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            },
        )
    }

    fn button(pos: Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn find_text(output: &egui::FullOutput, expected: &str) -> Option<Pos2> {
        fn find(shape: &egui::Shape, expected: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == expected => {
                    Some(text.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, expected)),
                _ => None,
            }
        }
        output.shapes.iter().find_map(|shape| {
            find(&shape.shape, expected).filter(|point| shape.clip_rect.contains(*point))
        })
    }

    fn fixture(distance_from_map: f32) -> (egui::Context, GraphCanvas, Project, NodeId, Rect) {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        for i in 0..9 {
            graph
                .add(
                    NodeKind::Number,
                    [20. + (i % 3) as f32 * 215., 20. + (i / 3) as f32 * 110.],
                )
                .unwrap();
        }
        let mut project = Project::new("output menu", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        frame(&ctx, &mut canvas, &mut project, vec![]);
        let rect = canvas.last_rect.unwrap();
        let map = Rect::from_min_size(
            rect.right_bottom() - egui::vec2(166., 138.),
            egui::vec2(154., 96.),
        );
        let port = map.left_top() + egui::vec2(distance_from_map, 12.);
        let world = to_world(port, rect, project.pan, project.zoom);
        let node = project.graph.node_mut(source).unwrap();
        node.position = [world[0] - WIDTH, world[1] - height(node) + 13.];
        frame(&ctx, &mut canvas, &mut project, vec![]);
        assert!(canvas.minimap.is_some());
        (ctx, canvas, project, source, map)
    }

    #[test]
    fn output_port_context_menu_stays_clickable_over_the_minimap() {
        use egui::{Event::PointerMoved, PointerButton};
        let (ctx, mut canvas, mut project, source, map) = fixture(-8.);
        let rect = canvas.last_rect.unwrap();
        let out = output_pos(
            project.graph.node(source).unwrap(),
            rect,
            project.pan,
            project.zoom,
        );
        assert!(!map.contains(out));
        frame(&ctx, &mut canvas, &mut project, vec![PointerMoved(out)]);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut canvas,
                &mut project,
                vec![button(out, PointerButton::Secondary, pressed)],
            );
        }
        let painted = frame(&ctx, &mut canvas, &mut project, vec![]);
        let target =
            find_text(&painted, "値のプローブを固定").expect("right-click output opens real menu");
        assert!(
            map.contains(target),
            "fixture must actually overlap the menu with the minimap"
        );
        let over = frame(&ctx, &mut canvas, &mut project, vec![PointerMoved(target)]);
        assert!(
            find_text(&over, "値のプローブを固定").is_some(),
            "open menu must still paint over the minimap"
        );
        let pan = project.pan;
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut canvas,
                &mut project,
                vec![button(target, PointerButton::Primary, pressed)],
            );
        }
        assert_eq!(canvas.probe_source, Some(source));
        assert_eq!(
            project.pan, pan,
            "menu interaction must not pan the minimap"
        );
    }

    #[test]
    fn minimap_does_not_open_a_new_output_menu_behind_it() {
        use egui::{Event::PointerMoved, PointerButton};
        let (ctx, mut canvas, mut project, source, map) = fixture(15.);
        let rect = canvas.last_rect.unwrap();
        let out = output_pos(
            project.graph.node(source).unwrap(),
            rect,
            project.pan,
            project.zoom,
        );
        assert!(map.contains(out));
        frame(&ctx, &mut canvas, &mut project, vec![PointerMoved(out)]);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut canvas,
                &mut project,
                vec![button(out, PointerButton::Secondary, pressed)],
            );
        }
        let final_frame = frame(&ctx, &mut canvas, &mut project, vec![]);
        assert!(find_text(&final_frame, "値のプローブを固定").is_none());
        assert!(canvas.probe_source.is_none());
    }
}

#[cfg(test)]
mod coordinates_camera_tests {
    use super::*;

    #[test]
    fn already_visible_coordinates_do_not_change_the_camera() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [60., 150.]).unwrap();
        let ids = insert_point_coordinates(&mut graph, source).unwrap();
        let mut project = Project::new("point", graph);
        project.pan = [12., 15.];
        project.zoom = 0.8;
        let canvas = GraphCanvas {
            last_rect: Some(Rect::from_min_size(
                egui::pos2(100., 100.),
                egui::vec2(930., 700.),
            )),
            ..Default::default()
        };
        canvas.reveal_coordinates(&mut project, source, ids);
        canvas.assert_coordinates_in_view(&project, [source, ids[0], ids[1], ids[2]]);
        assert_eq!((project.pan, project.zoom), ([12., 15.], 0.8));
    }
}

#[cfg(test)]
mod japanese_gcode_camera_tests {
    use super::*;
    use egui::{Event, ImeEvent, Key, Modifiers, PointerButton};

    #[test]
    fn ime_space_candidate_does_not_start_a_primary_canvas_pan() {
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let editor = Id::new("gcode_japanese_camera_test");
        let mut draft = String::new();
        let mut p = Project::new("G-code candidate input", Graph::default());
        p.zoom = 1.;
        p.pan = [0., 0.];
        let mut canvas = GraphCanvas::default();
        let mut now = 0.;
        let mut run = |events: Vec<Event>| {
            now += 0.15;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(710., 510.))),
                    time: Some(now),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    canvas.allow_keyboard_zoom_once(!ctx.wants_keyboard_input());
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut draft).id(editor));
                        canvas.show_with_coordinate_keys(ui, &mut p, None, false, true);
                    });
                },
            );
            (p.pan, p.zoom, canvas.last_rect.unwrap(), draft.clone())
        };
        let key = |pressed| Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let button = |pos, button, pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (_, _, rect, _) = run(vec![]);
        let pt = rect.center();
        let moved = pt + egui::vec2(23., -9.);
        run(vec![Event::PointerMoved(pt)]);
        ctx.memory_mut(|m| m.request_focus(editor));
        run(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("へんかん".into())),
        ]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(editor));
        let (before_pan, before_zoom, ..) = run(vec![]);
        let (started_pan, started_zoom, ..) = run(vec![
            Event::Ime(ImeEvent::Preedit("変換".into())),
            key(true),
            button(pt, PointerButton::Primary, true),
            Event::PointerMoved(moved),
        ]);
        assert_eq!(
            (started_pan, started_zoom),
            (before_pan, before_zoom),
            "IME Space leaked to camera on the same frame"
        );
        if ctx.memory(|m| m.focused()) == Some(editor) {
            ctx.memory_mut(|m| m.surrender_focus(editor));
        }
        let moved_again = moved + egui::vec2(11., 4.);
        let (held_after_handoff, zoom_after_handoff, ..) =
            run(vec![Event::PointerMoved(moved_again)]);
        assert_eq!(
            (held_after_handoff, zoom_after_handoff),
            (before_pan, before_zoom),
            "the same already-blocked Space cannot start panning after focus is handed off"
        );

        let repeat = Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        };
        let progressed = moved_again + egui::vec2(4., 6.);
        let (repeat_pan, repeat_zoom, ..) = run(vec![repeat, Event::PointerMoved(progressed)]);
        assert_eq!((repeat_pan, repeat_zoom), (before_pan, before_zoom));

        // No pre-press motion in this focus-free frame, so the genuine
        // ordered release-and-press can immediately begin a new pan.
        let after_fresh = progressed + egui::vec2(7., 3.);
        let (fresh_pan, fresh_zoom, ..) = run(vec![
            key(false),
            key(true),
            Event::PointerMoved(after_fresh),
        ]);
        assert_eq!(
            (fresh_pan, fresh_zoom),
            ([before_pan[0] + 7., before_pan[1] + 3.], before_zoom),
            "ordered release and genuine new Space should re-arm in a focus-free frame"
        );

        // Re-block this hold through an actual editor IME focus. A later
        // raw delta crossing the new press must not drag the old motion.
        ctx.memory_mut(|m| m.request_focus(editor));
        run(vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("再変換".into())),
        ]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(editor));
        ctx.memory_mut(|m| m.surrender_focus(editor));
        let too_early = after_fresh + egui::vec2(6., -2.);
        let after_ambiguous_press = too_early + egui::vec2(5., 4.);
        let (mixed_pan, mixed_zoom, ..) = run(vec![
            Event::PointerMoved(too_early),
            key(false),
            key(true),
            Event::PointerMoved(after_ambiguous_press),
        ]);
        assert_eq!((mixed_pan, mixed_zoom), (fresh_pan, fresh_zoom));
        let after_clean_motion = after_ambiguous_press + egui::vec2(2., 9.);
        let (rearmed_pan, rearmed_zoom, ..) = run(vec![Event::PointerMoved(after_clean_motion)]);
        assert_eq!(
            (rearmed_pan, rearmed_zoom),
            ([fresh_pan[0] + 2., fresh_pan[1] + 9.], before_zoom)
        );
        run(vec![
            key(false),
            button(after_clean_motion, PointerButton::Primary, false),
        ]);

        if ctx.memory(|m| m.focused()) == Some(editor) {
            ctx.memory_mut(|m| m.surrender_focus(editor));
        }
        run(vec![
            Event::Ime(ImeEvent::Disabled),
            Event::PointerMoved(pt),
        ]);
        assert!(ctx.memory(|m| m.focused()).is_none());
        run(vec![key(true), button(pt, PointerButton::Primary, true)]);
        let (panned, zoomed, ..) = run(vec![Event::PointerMoved(moved)]);
        assert_eq!(panned, [rearmed_pan[0] + 23., rearmed_pan[1] - 9.]);
        assert_eq!(zoomed, before_zoom);
        run(vec![
            key(false),
            button(moved, PointerButton::Primary, false),
        ]);
        let (prior_middle, before_middle_zoom, ..) = run(vec![Event::PointerMoved(pt)]);
        run(vec![button(pt, PointerButton::Middle, true)]);
        let (middle_pan, middle_zoom, ..) = run(vec![Event::PointerMoved(moved)]);
        assert_eq!(middle_pan, [prior_middle[0] + 23., prior_middle[1] - 9.]);
        assert_eq!(middle_zoom, before_middle_zoom);
    }
}

#[cfg(test)]
mod port_inspection_status_tests {
    use super::*;

    fn labels(result: Option<Result<nodes::model::Tree, String>>, stale: bool) -> Vec<String> {
        fn gather(shape: &egui::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        gather(shape, labels);
                    }
                }
                _ => {}
            }
        }

        let eval = Evaluation {
            outputs: result.into_iter().map(|result| (1, result)).collect(),
            ..Evaluation::default()
        };
        let ctx = egui::Context::default();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 550.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_pinned_probe_result(ui, Some(&eval), stale, 1);
                });
            },
        );
        let mut labels = Vec::new();
        for shape in &out.shapes {
            gather(&shape.shape, &mut labels);
        }
        labels
    }

    #[test]
    fn ordinary_pinned_probe_distinguishes_missing_empty_error_and_stale() {
        let missing = labels(None, false);
        assert!(missing.iter().any(|s| s == "未計算"));
        let empty = labels(Some(Ok(nodes::model::Tree::default())), false);
        assert!(empty.iter().any(|s| s == "値はありません。"));
        assert!(empty.iter().any(|s| s == "型（全要素）: 値なし"));
        let error = labels(Some(Err("fixture failure".into())), false);
        assert!(error.iter().any(|s| s == "評価エラー: fixture failure"));
        let stale = labels(Some(Err("fixture failure".into())), true);
        assert!(stale.iter().any(|s| s.contains("最新の値を待っています")));
        assert!(!stale.iter().any(|s| s.contains("fixture failure")));
    }
}

#[cfg(test)]
mod shelf_drop_coordinate_fixture {
    use super::*;

    #[test]
    fn zoom_pan_and_logical_dpi_are_mapped_to_world() {
        let rect = Rect::from_min_size(egui::pos2(180., 95.), egui::vec2(900., 620.));
        let canvas = GraphCanvas {
            last_rect: Some(rect),
            ..Default::default()
        };
        let mut project = Project::new("drop", Graph::default());
        for (zoom, pan, point) in [
            (1., [0., 0.], [120., 80.]),
            (0.5, [-70., 45.], [280., 230.]),
            (2., [110., -95.], [80., 90.]),
            (2.5, [-150., -90.], [180., 155.]),
        ] {
            project.zoom = zoom;
            project.pan = pan;
            let screen = to_screen(point, rect, pan, zoom);
            let actual = canvas.empty_drop_world_at(&project, screen).unwrap();
            assert!((actual[0] - point[0]).abs() < 0.001);
            assert!((actual[1] - point[1]).abs() < 0.001);
            // egui input coordinates are logical pixels; a 150% monitor maps
            // physical positions to the same logical screen point.
            let physical = screen.to_vec2() * 1.5;
            let logical = egui::pos2(physical.x / 1.5, physical.y / 1.5);
            assert_eq!(canvas.empty_drop_world_at(&project, logical), Some(actual));
        }
    }

    #[test]
    fn outside_node_minimap_and_invalid_camera_reject_drop() {
        let rect = Rect::from_min_size(egui::pos2(100., 100.), egui::vec2(900., 620.));
        let mut project = Project::new("drop", Graph::default());
        let mut canvas = GraphCanvas {
            last_rect: Some(rect),
            ..Default::default()
        };
        assert_eq!(
            canvas.empty_drop_world_at(&project, egui::pos2(20., 20.)),
            None
        );
        assert_eq!(
            canvas.empty_drop_world_at(&project, egui::pos2(f32::NAN, 200.)),
            None
        );
        let id = project.graph.add(NodeKind::Number, [150., 120.]).unwrap();
        assert!(project.graph.node(id).is_some());
        let occupied = to_screen([180., 150.], rect, project.pan, project.zoom);
        assert_eq!(canvas.empty_drop_world_at(&project, occupied), None);
        for i in 0..9 {
            project
                .graph
                .add(NodeKind::Number, [2000. + i as f32 * 250., 100.])
                .unwrap();
        }
        let map = Rect::from_min_size(
            rect.right_bottom() - egui::vec2(166., 138.),
            egui::vec2(154., 96.),
        );
        assert_eq!(canvas.empty_drop_world_at(&project, map.center()), None);
        canvas.hide_minimap = true;
        assert!(canvas.empty_drop_world_at(&project, map.center()).is_some());
        project.zoom = 0.;
        assert_eq!(
            canvas.empty_drop_world_at(&project, egui::pos2(400., 400.)),
            None
        );
    }
}

#[cfg(test)]
mod temporary_preview_tests {
    use super::*;

    #[test]
    fn hover_chooses_topmost_card_and_respects_canvas_bounds() {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let top = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let mut project = Project::new("temporary preview", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 400.));
        let point = Pos2::new(10., 10.);
        assert_eq!(hovered_preview_card(&project, rect, point), Some(top));
        project.graph.node_mut(top).unwrap().off = true;
        assert_eq!(hovered_preview_card(&project, rect, point), None);
        project.graph.remove(top);
        assert_eq!(hovered_preview_card(&project, rect, point), Some(first));
        assert_eq!(
            hovered_preview_card(&project, rect, Pos2::new(-1., 10.)),
            None
        );
    }

    #[test]
    fn held_key_and_release_do_not_mutate_preview_flags() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let mut project = Project::new("temporary preview key", graph);
        project.pan = [40., 40.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let input = |events| egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = canvas.show(ui, &mut project, None, false);
            });
        });
        let pointer = to_screen(
            project.graph.node(id).unwrap().position,
            canvas.last_rect.unwrap(),
            project.pan,
            project.zoom,
        ) + egui::vec2(10., 10.);
        let before = project.graph.clone();
        let key = |pressed| egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = ctx.run(
            input(vec![egui::Event::PointerMoved(pointer), key(true)]),
            |ctx| {
                assert_eq!(canvas.temporary_preview_target(ctx, &project), Some(id));
            },
        );
        let _ = ctx.run(input(vec![key(false)]), |ctx| {
            assert_eq!(canvas.temporary_preview_target(ctx, &project), None);
        });
        assert_eq!(project.graph, before);
        assert!(canvas.selected.is_empty());
    }
}

#[cfg(test)]
mod minimap_cache_tests {
    use super::*;
    use std::hint::black_box;
    use std::sync::Arc;
    use std::time::Instant;

    fn graph_with_nodes(count: usize) -> Graph {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let template = graph.nodes[0].clone();
        // Avoid the quadratic ID search in Graph::add during fixture setup.
        graph.nodes = (0..count)
            .map(|i| {
                let mut node = template.clone();
                node.id = first + i as NodeId;
                node.position = [(i % 100) as f32 * 240., (i / 100) as f32 * 180.];
                node
            })
            .collect();
        graph.next_id = first + count as NodeId;
        graph
    }

    fn frame(ctx: &egui::Context, canvas: &mut GraphCanvas, project: &mut Project) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            },
        );
    }

    fn mesh(canvas: &GraphCanvas) -> Arc<egui::Mesh> {
        match &canvas.minimap.as_ref().unwrap().shape {
            Shape::Mesh(mesh) => mesh.clone(),
            _ => panic!("minimap should be a mesh"),
        }
    }

    fn assert_current(canvas: &GraphCanvas, project: &Project) {
        let drawing = canvas.minimap.as_ref().unwrap();
        assert!(
            drawing
                .nodes
                .iter()
                .copied()
                .eq(project.graph.nodes.iter().map(MinimapNode::from))
        );
        assert!(
            canvas.node_indices.order.iter().copied().eq(project
                .graph
                .nodes
                .iter()
                .map(|node| node.id))
        );
    }

    #[test]
    fn minimap_cache_updates_for_graph_edits_and_reuses_viewport_only_frames() {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut project = Project::new("minimap", graph_with_nodes(16));
        frame(&ctx, &mut canvas, &mut project);
        let original = mesh(&canvas);
        project.pan = [-300., 120.];
        project.zoom = 0.4;
        frame(&ctx, &mut canvas, &mut project);
        assert!(Arc::ptr_eq(&original, &mesh(&canvas)));
        assert_current(&canvas, &project);

        let added = project.graph.add(NodeKind::Number, [-200., -500.]).unwrap();
        frame(&ctx, &mut canvas, &mut project);
        let after_add = mesh(&canvas);
        assert!(!Arc::ptr_eq(&original, &after_add));
        assert_current(&canvas, &project);
        project.graph.remove(added);
        frame(&ctx, &mut canvas, &mut project);
        let after_remove = mesh(&canvas);
        assert!(!Arc::ptr_eq(&after_add, &after_remove));
        assert_current(&canvas, &project);

        canvas.hide_minimap = true;
        frame(&ctx, &mut canvas, &mut project);
        project.graph.nodes[3].position = [-800., 700.];
        project.graph.nodes.swap(2, 5);
        frame(&ctx, &mut canvas, &mut project);
        canvas.hide_minimap = false;
        frame(&ctx, &mut canvas, &mut project);
        let after_hidden_edit = mesh(&canvas);
        assert!(!Arc::ptr_eq(&after_remove, &after_hidden_edit));
        assert_current(&canvas, &project);

        // Equal length, IDs and order, but different positions in a new graph.
        let mut replacement = project.graph.clone();
        replacement.nodes[0].position = [600., 600.];
        canvas.restore_graph(&replacement);
        assert!(canvas.minimap.is_none());
        project.graph = replacement;
        frame(&ctx, &mut canvas, &mut project);
        assert!(!Arc::ptr_eq(&after_hidden_edit, &mesh(&canvas)));
        assert_current(&canvas, &project);
    }

    #[test]
    fn minimap_cache_detects_same_length_edits_and_snapping_after_validation() {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut project = Project::new("minimap", graph_with_nodes(16));
        frame(&ctx, &mut canvas, &mut project);
        let initial = mesh(&canvas);
        project.graph.nodes[0].kind = NodeKind::Reroute;
        frame(&ctx, &mut canvas, &mut project);
        let changed_kind = mesh(&canvas);
        assert!(!Arc::ptr_eq(&initial, &changed_kind));
        assert_current(&canvas, &project);

        let id = project.graph.nodes[1].id;
        project.graph.nodes[1].position = [13., 13.];
        canvas.select_only(id);
        frame(&ctx, &mut canvas, &mut project);
        canvas.update_minimap_and_node_indices(&project.graph.nodes, true);
        let before_snap = mesh(&canvas);
        canvas.snap_selected(&mut project);
        assert!(canvas.minimap.is_none());
        frame(&ctx, &mut canvas, &mut project);
        assert!(!Arc::ptr_eq(&before_snap, &mesh(&canvas)));
        assert_current(&canvas, &project);

        // Index may already have been updated by a hidden frame while the
        // drawing still has the old order. The two snapshots must not alias.
        let before_reorder = mesh(&canvas);
        project.graph.nodes.reverse();
        canvas.update_minimap_and_node_indices(&project.graph.nodes, false);
        canvas.update_minimap_and_node_indices(&project.graph.nodes, true);
        assert!(canvas.minimap.is_none());
        frame(&ctx, &mut canvas, &mut project);
        assert!(!Arc::ptr_eq(&before_reorder, &mesh(&canvas)));
        assert_current(&canvas, &project);
    }

    #[test]
    #[ignore = "release-only timing; no wall-clock pass threshold"]
    fn minimap_cache_validation_benchmark() {
        for count in [1_000, 10_000] {
            let graph = graph_with_nodes(count);
            let mut indices = NodeIndices::default();
            indices.update(&graph.nodes);
            let drawing = MinimapDrawing::new(
                &graph.nodes,
                &BTreeSet::new(),
                Rect::from_min_size(Pos2::ZERO, egui::vec2(138., 80.)),
                false,
                1.,
                TessellationOptions::default(),
            )
            .unwrap();
            let baseline = || {
                let nodes = black_box(graph.nodes.as_slice());
                let order = black_box(indices.order.as_slice());
                let cached = black_box(drawing.nodes.as_slice());
                order.len() == nodes.len()
                    && order.iter().copied().eq(nodes.iter().map(|node| node.id))
                    && cached.len() == nodes.len()
                    && nodes
                        .iter()
                        .map(MinimapNode::from)
                        .eq(cached.iter().copied())
            };
            let fused = || {
                black_box(&drawing).matches_indexed_nodes(
                    black_box(graph.nodes.as_slice()),
                    black_box(indices.order.as_slice()),
                )
            };
            assert!(baseline() && fused());
            fn measure(check: impl Fn() -> bool) -> f64 {
                let rounds = 1_000;
                let start = Instant::now();
                for _ in 0..rounds {
                    assert!(black_box(check()));
                }
                start.elapsed().as_secs_f64() * 1e6 / f64::from(rounds)
            }
            let mut before = Vec::new();
            let mut after = Vec::new();
            for i in 0..7 {
                if i % 2 == 0 {
                    before.push(measure(baseline));
                    after.push(measure(fused));
                } else {
                    after.push(measure(fused));
                    before.push(measure(baseline));
                }
            }
            before.sort_by(f64::total_cmp);
            after.sort_by(f64::total_cmp);
            eprintln!(
                "nodes={count}: baseline={:.3} us, fused={:.3} us (median of 7 batches; validation only)",
                before[3], after[3]
            );
        }
    }
}
