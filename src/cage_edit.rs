//! Direct editing of SubD / T-spline cages in the viewport (ケージ編集 node).
//!
//! The node keeps its edits as a JSON list in `Node::script` (`nodes::subd::EditOp`); this
//! module only appends to that list. While editing, the viewport draws the cage's control net
//! of the node's *output* and reports picks and Ctrl+drags; indices in new edits refer to that
//! output, so the list replays exactly.
use crate::theme;
use eframe::egui::{self, Color32, Pos2, Response, RichText, Shape, Stroke};
use nodes::engine::Evaluation;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::subd::{BrushAction, BrushEdit, Cage, EditOp, Falloff, edits_text, parse_edits};
use std::collections::BTreeSet;
use std::sync::Arc;

mod edge_loop;

type V3 = [f64; 3];

/// What the user picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Vertex,
    Edge,
    Face,
}

/// The control net drawn over the viewport while editing.
#[derive(Clone, Debug)]
pub struct CageOverlay {
    pub points: Vec<V3>,
    pub edges: Vec<(u32, u32)>,
    pub faces: Vec<Vec<u32>>,
    pub mode: Mode,
    pub selected: BTreeSet<usize>,
    /// Points moved by the drag in progress (drawn displaced).
    pub moving: BTreeSet<usize>,
    pub offset: V3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CageEvent {
    Pick { index: usize, add: bool },
    Clear,
    Drag(V3),
    DragEnd,
}

/// Screen projection and the camera's screen axes (mm per pixel = 1 / scale).
pub struct View<'a> {
    pub project: &'a dyn Fn(V3) -> Pos2,
    pub right: V3,
    pub up: V3,
    pub scale: f64,
}

fn mid(a: V3, b: V3) -> V3 {
    [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2., (a[2] + b[2]) / 2.]
}

// egui reports the most recent pointer position and frame modifiers separately
// from the click. A release followed by more input may differ from both.
fn pick_click(response: &Response, fallback_add: bool) -> Option<(Pos2, bool)> {
    if response.clicked_by(egui::PointerButton::Primary) {
        let to_local = response.ctx.layer_transform_from_global(response.layer_id);
        let release = response.ctx.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                } => {
                    let pos = to_local.map_or(*pos, |transform| transform * *pos);
                    response
                        .interact_rect
                        .contains(pos)
                        .then_some((pos, modifiers.shift || modifiers.command || modifiers.ctrl))
                }
                _ => None,
            })
        });
        if release.is_some() {
            return release;
        }
    }
    response
        .interact_pointer_pos()
        .map(|pos| (pos, fallback_add))
}

impl CageOverlay {
    fn point(&self, i: u32) -> V3 {
        let p = self.points.get(i as usize).copied().unwrap_or([0.; 3]);
        if self.moving.contains(&(i as usize)) {
            [
                p[0] + self.offset[0],
                p[1] + self.offset[1],
                p[2] + self.offset[2],
            ]
        } else {
            p
        }
    }

    fn handles(&self) -> Vec<V3> {
        match self.mode {
            Mode::Vertex => (0..self.points.len() as u32)
                .map(|i| self.point(i))
                .collect(),
            Mode::Edge => self
                .edges
                .iter()
                .map(|&(a, b)| mid(self.point(a), self.point(b)))
                .collect(),
            Mode::Face => self
                .faces
                .iter()
                .map(|f| {
                    let n = f.len().max(1) as f64;
                    let s = f.iter().fold([0.; 3], |s, &i| {
                        let p = self.point(i);
                        [s[0] + p[0], s[1] + p[1], s[2] + p[2]]
                    });
                    [s[0] / n, s[1] / n, s[2] / n]
                })
                .collect(),
        }
    }

    /// Draw the net and its handles.
    pub fn paint(&self, painter: &egui::Painter, view: &View, dark: bool) {
        let net = if dark {
            Color32::from_rgb(205, 170, 235)
        } else {
            Color32::from_rgb(120, 84, 150)
        };
        let hot = Color32::from_rgb(255, 170, 60);
        for (k, &(a, b)) in self.edges.iter().enumerate() {
            let sel = self.mode == Mode::Edge && self.selected.contains(&k);
            painter.line_segment(
                [(view.project)(self.point(a)), (view.project)(self.point(b))],
                Stroke::new(
                    if sel { 3.0_f32 } else { 1.2_f32 },
                    if sel { hot } else { net },
                ),
            );
        }
        if self.mode == Mode::Face {
            for k in &self.selected {
                if let Some(f) = self.faces.get(*k) {
                    let pts: Vec<Pos2> = f.iter().map(|&i| (view.project)(self.point(i))).collect();
                    painter.add(Shape::convex_polygon(
                        pts,
                        hot.gamma_multiply(0.35),
                        Stroke::new(2.0_f32, hot),
                    ));
                }
            }
        }
        for (k, p) in self.handles().into_iter().enumerate() {
            let sel = self.selected.contains(&k);
            painter.circle_filled(
                (view.project)(p),
                if sel { 5.0_f32 } else { 3.2_f32 },
                if sel { hot } else { net },
            );
        }
    }

    /// The handle nearest the pointer, within 14 px.
    pub fn pick(&self, at: Pos2, view: &View) -> Option<usize> {
        self.handles()
            .into_iter()
            .enumerate()
            .map(|(k, p)| (k, (view.project)(p).distance(at)))
            .filter(|(_, d)| *d <= 14.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    }

    /// Picks, clicks on empty space and Ctrl+drags as events. Returns true when the input was
    /// used by the cage (the viewport then neither rotates nor picks a node).
    pub fn interact(
        &self,
        response: &Response,
        ctrl: bool,
        shift: bool,
        view: &View,
        events: &mut Vec<CageEvent>,
    ) -> bool {
        let mut used = false;
        if ctrl && response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta();
            let (dx, dy) = (f64::from(d.x) / view.scale, -f64::from(d.y) / view.scale);
            let mut w = [
                view.right[0] * dx + view.up[0] * dy,
                view.right[1] * dx + view.up[1] * dy,
                view.right[2] * dx + view.up[2] * dy,
            ];
            // Hold X, Y or Z while dragging to move along that axis only.
            let axis = response.ctx.input(|i| {
                [egui::Key::X, egui::Key::Y, egui::Key::Z]
                    .iter()
                    .position(|k| i.key_down(*k))
            });
            if let Some(a) = axis {
                for (k, x) in w.iter_mut().enumerate() {
                    if k != a {
                        *x = 0.;
                    }
                }
            }
            events.push(CageEvent::Drag(w));
            used = true;
        }
        if response.drag_stopped() && !self.moving.is_empty() {
            events.push(CageEvent::DragEnd);
            used = true;
        }
        if response.clicked()
            && let Some((at, add)) = pick_click(response, shift || ctrl)
        {
            match self.pick(at, view) {
                Some(index) => events.push(CageEvent::Pick { index, add }),
                None => events.push(CageEvent::Clear),
            }
            used = true;
        }
        used
    }
}

/// Editing state kept by the app.
#[derive(Default)]
pub struct CageEdit {
    node: Option<NodeId>,
    source: Option<NodeId>,
    wait_primary_release: bool,
    block_viewport_input: bool,
    reselect: bool,
    mode: Mode,
    selected: BTreeSet<usize>,
    symmetry: Option<u8>,
    offset: V3,
    dragging: bool,
    move_by: V3,
    brush_radius: f64,
    brush_falloff: Falloff,
    brush_strength: f64,
    crease_weight: f64,
    extrude: f64,
    scale: f64,
    message: Option<String>,
}

fn output_cage_slot(
    evaluation: Option<&Evaluation>,
    id: NodeId,
) -> Option<(&[u32], usize, &Arc<Cage>)> {
    let tree = evaluation?.outputs.get(&id)?.as_ref().ok()?;
    tree.branches.iter().find_map(|(path, items)| {
        items
            .iter()
            .enumerate()
            .find_map(|(index, value)| match value {
                Value::Cage(cage) => Some((path.as_slice(), index, cage)),
                _ => None,
            })
    })
}

fn output_cage_ref(evaluation: Option<&Evaluation>, id: NodeId) -> Option<&Cage> {
    output_cage_slot(evaluation, id).map(|(_, _, cage)| cage.as_ref())
}

fn output_cage(evaluation: Option<&Evaluation>, id: NodeId) -> Option<Cage> {
    output_cage_ref(evaluation, id).cloned()
}

impl CageEdit {
    /// Called once per accepted evaluation, before it replaces the old one.
    pub fn reconcile_evaluation(
        &mut self,
        graph: &Graph,
        previous: Option<&Evaluation>,
        next: &Evaluation,
        primary_busy: bool,
    ) {
        let Some(id) = self.node else { return };
        let source = graph
            .node(id)
            .and_then(|node| node.inputs.get("cage"))
            .copied();
        let before = output_cage_slot(previous, id);
        let after = output_cage_slot(Some(next), id);
        let same_binding = self.source == source;
        let same_slot = match (before, after) {
            (Some((old_path, old_index, old)), Some((new_path, new_index, new))) => {
                old_path == new_path
                    && old_index == new_index
                    && (Arc::ptr_eq(old, new)
                        || (old.vertices().len() == new.vertices().len()
                            && old.faces() == new.faces()))
            }
            (None, None) => true,
            _ => false,
        };
        let new_reference = match (before, after) {
            (Some((_, _, old)), Some((_, _, new))) => !Arc::ptr_eq(old, new),
            (None, None) => false,
            _ => true,
        };
        self.source = source;
        let lost_selection_space = !same_binding || !same_slot;
        if lost_selection_space {
            self.reselect |= !self.selected.is_empty() || self.dragging;
            self.selected.clear();
        }
        // Keep existing selection on point-only changes, but an in-flight pick
        // still belongs to the pose that was visible under the original press.
        let pending_pose_change = !lost_selection_space
            && !self.wait_primary_release
            && !self.dragging
            && primary_busy
            && new_reference
            && matches!((before, after), (Some((_, _, old)), Some((_, _, new)))
                if old.vertices() != new.vertices());
        // The stale preview omits cage events, so the old drag may not have
        // received its release even when the result reuses the same cage.
        if lost_selection_space || self.dragging || pending_pose_change {
            self.dragging = false;
            self.offset = [0.; 3];
            self.wait_primary_release |= primary_busy;
        }
    }

    /// Drop the release frame too, including pointer input coalesced with acceptance.
    pub fn begin_viewport_frame(&mut self, primary_down: bool) {
        self.block_viewport_input = self.wait_primary_release;
        self.wait_primary_release &= primary_down;
    }

    /// The overlay for the viewport, when a ケージ編集 node is being edited and has a result.
    pub fn overlay(
        &mut self,
        graph: &Graph,
        evaluation: Option<&Evaluation>,
    ) -> Option<CageOverlay> {
        let id = self.node?;
        if graph
            .node(id)
            .is_none_or(|n| n.kind != NodeKind::SubdCageEdit)
        {
            self.node = None;
            return None;
        }
        let cage = output_cage(evaluation, id)?;
        let moving = if self.dragging {
            self.moving_points(&cage)
        } else {
            BTreeSet::new()
        };
        Some(CageOverlay {
            points: cage.vertices().to_vec(),
            edges: cage.edges(),
            faces: cage.faces().to_vec(),
            mode: self.mode,
            selected: self.selected.clone(),
            moving,
            offset: self.offset,
        })
    }

    /// Selection only: no graph edit, recalculation, or undo entry is created.
    fn select_edge_loop(&mut self, cage: &Cage) {
        if self.mode != Mode::Edge || self.dragging || self.selected.len() != 1 {
            return;
        }
        let Some(seed) = self.selected.first().copied() else {
            return;
        };
        let edges = cage.edges();
        if seed >= edges.len() {
            return;
        }
        let result = edge_loop::expand(cage.faces(), &edges, seed);
        if result.contains(&seed) {
            self.selected = result;
        }
    }

    fn moving_points(&self, cage: &Cage) -> BTreeSet<usize> {
        match self.mode {
            Mode::Vertex => self.selected.clone(),
            Mode::Edge => {
                let edges = cage.edges();
                self.selected
                    .iter()
                    .filter_map(|k| edges.get(*k))
                    .flat_map(|&(a, b)| [a as usize, b as usize])
                    .collect()
            }
            Mode::Face => self
                .selected
                .iter()
                .filter_map(|k| cage.faces().get(*k))
                .flatten()
                .map(|&i| i as usize)
                .collect(),
        }
    }

    fn push(&mut self, graph: &mut Graph, op: EditOp) {
        let Some(node) = self.node.and_then(|id| graph.node_mut(id)) else {
            return;
        };
        match parse_edits(&node.script) {
            Ok(mut ops) => {
                ops.push(op);
                node.script = edits_text(&ops);
                self.message = None;
            }
            Err(e) => self.message = Some(e),
        }
    }

    fn push_move(&mut self, graph: &mut Graph, evaluation: Option<&Evaluation>, d: V3) {
        let Some(cage) = self.node.and_then(|id| output_cage(evaluation, id)) else {
            return;
        };
        let verts: Vec<usize> = self.moving_points(&cage).into_iter().collect();
        if verts.is_empty() || d.iter().all(|x| x.abs() < 1e-12) {
            return;
        }
        self.push(
            graph,
            EditOp::Move {
                verts,
                d,
                sym: self.symmetry,
            },
        );
    }

    /// Apply the viewport's events.
    pub fn handle(
        &mut self,
        events: Vec<CageEvent>,
        graph: &mut Graph,
        evaluation: Option<&Evaluation>,
    ) {
        if self.block_viewport_input {
            return;
        }
        for e in events {
            match e {
                CageEvent::Pick { index, add } => {
                    self.reselect = false;
                    if !add {
                        self.selected.clear();
                        self.selected.insert(index);
                    } else if !self.selected.remove(&index) {
                        self.selected.insert(index);
                    }
                }
                CageEvent::Clear => self.selected.clear(),
                CageEvent::Drag(d) => {
                    if !self.selected.is_empty() {
                        self.dragging = true;
                        for (o, x) in self.offset.iter_mut().zip(d) {
                            *o += x;
                        }
                    }
                }
                CageEvent::DragEnd => {
                    if self.dragging {
                        let d = self.offset;
                        self.push_move(graph, evaluation, d);
                    }
                    self.dragging = false;
                    self.offset = [0.; 3];
                }
            }
        }
    }

    /// Inspector panel for a ケージ編集 node.
    pub fn panel(
        &mut self,
        ui: &mut egui::Ui,
        graph: &mut Graph,
        id: NodeId,
        evaluation: Option<&Evaluation>,
    ) {
        ui.add_space(6.);
        ui.label(RichText::new("ケージの直接編集").strong());
        let editing = self.node == Some(id);
        if !editing {
            if ui.button("ビューポートで編集を始める").clicked() {
                *self = CageEdit {
                    node: Some(id),
                    source: graph
                        .node(id)
                        .and_then(|node| node.inputs.get("cage"))
                        .copied(),
                    extrude: 10.,
                    scale: 1.2,
                    brush_radius: 20.,
                    brush_strength: 0.35,
                    crease_weight: 1.5,
                    ..CageEdit::default()
                };
            }
            ui.label(theme::small(
                "編集中は、クリックで選択（Shift で追加）、Ctrl＋ドラッグで移動します（X・Y・Z キーを押しながらだとその軸だけ）。",
            ));
            return;
        }
        if self.extrude == 0. {
            self.extrude = 10.;
        }
        if self.scale == 0. {
            self.scale = 1.2;
        }
        ui.horizontal(|ui| {
            for (m, label) in [(Mode::Vertex, "点"), (Mode::Edge, "辺"), (Mode::Face, "面")] {
                if ui.selectable_label(self.mode == m, label).clicked() && self.mode != m {
                    self.mode = m;
                    self.selected.clear();
                }
            }
            if ui.button("編集を終える").clicked() {
                self.node = None;
            }
        });
        ui.horizontal(|ui| {
            ui.label("対称");
            for (v, label) in [
                (None, "なし"),
                (Some(0u8), "X"),
                (Some(1), "Y"),
                (Some(2), "Z"),
            ] {
                if ui.selectable_label(self.symmetry == v, label).clicked() {
                    self.symmetry = v;
                }
            }
        });
        ui.label(theme::small(format!(
            "選択: {} 個。クリックで選択、Shift＋クリックで追加、Ctrl＋ドラッグで移動。",
            self.selected.len()
        )));
        if self.reselect {
            ui.label(theme::small(
                "ケージ構成が変わりました。選び直してください。",
            ));
        }
        ui.horizontal(|ui| {
            for k in 0..3 {
                ui.add(
                    egui::DragValue::new(&mut self.move_by[k])
                        .speed(0.5)
                        .prefix(["X ", "Y ", "Z "][k]),
                );
            }
            if ui.button("移動").clicked() {
                let d = self.move_by;
                self.push_move(graph, evaluation, d);
            }
        });
        let interior_cage = output_cage_ref(evaluation, id)
            .filter(|c| c.tspline().is_none() && self.symmetry.is_none());
        if ui
            .add_enabled(
                interior_cage.is_some() && !self.selected.is_empty() && !self.dragging,
                egui::Button::new("境界固定移動"),
            )
            .on_hover_text("開いた境界の点を固定し、選択した内部の点だけを上の XYZ 量で移動します。対称なしで使用できます。")
            .clicked()
            && let Some(cage) = interior_cage
        {
            let verts = self.moving_points(cage).into_iter().collect();
            self.push(
                graph,
                EditOp::MoveInterior {
                    topology: cage.brush_topology_key(),
                    verts,
                    d: self.move_by,
                },
            );
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.scale)
                    .speed(0.01)
                    .range(0.01..=100.0)
                    .prefix("倍率 "),
            );
            if ui.button("拡大縮小").clicked()
                && let Some(cage) = output_cage(evaluation, id)
            {
                let verts: Vec<usize> = self.moving_points(&cage).into_iter().collect();
                if !verts.is_empty() {
                    let s = self.scale;
                    self.push(graph, EditOp::Scale { verts, s });
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.extrude)
                    .speed(0.5)
                    .prefix("距離 "),
            );
            if ui
                .add_enabled(
                    self.mode == Mode::Face && !self.selected.is_empty(),
                    egui::Button::new("面を押し出す"),
                )
                .clicked()
            {
                let faces: Vec<usize> = self.selected.iter().copied().collect();
                let d = self.extrude;
                self.push(graph, EditOp::Extrude { faces, d });
                self.selected.clear();
            }
        });
        let region_cage = output_cage_ref(evaluation, id).filter(|c| c.tspline().is_none());
        if ui
            .add_enabled(
                region_cage.is_some()
                    && self.mode == Mode::Face
                    && !self.selected.is_empty()
                    && !self.dragging,
                egui::Button::new("面領域を一体で押し出す"),
            )
            .on_hover_text("隣接面を共通法線方向へ押し出し、共有辺に壁を作りません。格子は通常の SubD になります。")
            .clicked()
            && let Some(cage) = region_cage
        {
            let faces = self.selected.iter().copied().collect();
            self.push(
                graph,
                EditOp::ExtrudeRegion {
                    topology: cage.brush_topology_key(),
                    faces,
                    d: self.extrude,
                },
            );
            self.selected.clear();
        }
        if self.mode == Mode::Edge {
            let seed_ready = self.selected.len() == 1 && !self.dragging;
            // An errored/empty evaluation can outlive a previously selected edge.
            // Borrow the cage rather than cloning it each Inspector frame.
            let cage = seed_ready
                .then(|| output_cage_ref(evaluation, id))
                .flatten();
            let response = ui
                .add_enabled(cage.is_some(), egui::Button::new("辺ループを選択"))
                .on_hover_text(
                    "選んだ1辺から、分岐せずにつながる辺をまとめて選びます。形は変わりません。",
                )
                .on_disabled_hover_text(if !seed_ready {
                    "ドラッグを終え、辺を1本だけ選んでください。"
                } else {
                    "編集できるケージがありません。上流の出力を確認してください。"
                });
            if response.clicked()
                && let Some(cage) = cage
            {
                self.select_edge_loop(cage);
            }
            let ring_cage = cage.filter(|c| c.tspline().is_none());
            if ui
                .add_enabled(ring_cage.is_some(), egui::Button::new("辺リングを挿入"))
                .on_hover_text("選択した1辺から四角形を横断して中点を結びます。閉じるか境界に達するまで挿入します。格子は通常の SubD になります。")
                .clicked()
                && let Some(cage) = ring_cage
                && let Some(seed) = self.selected.first().copied()
            {
                self.push(
                    graph,
                    EditOp::InsertRing {
                        topology: cage.brush_topology_key(),
                        seed,
                    },
                );
                self.selected.clear();
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.mode == Mode::Edge && !self.selected.is_empty(),
                    egui::Button::new("折り目"),
                )
                .clicked()
            {
                let edges: Vec<usize> = self.selected.iter().copied().collect();
                self.push(graph, EditOp::Crease { edges });
            }
            if ui.button("折り目を消す").clicked() {
                self.push(graph, EditOp::Uncrease);
            }
            if ui
                .add_enabled(
                    self.mode == Mode::Face && !self.selected.is_empty(),
                    egui::Button::new("局所細分"),
                )
                .on_hover_text("T-spline パッチケージで、選んだ面だけ点を増やします")
                .clicked()
            {
                let faces: Vec<usize> = self.selected.iter().copied().collect();
                self.push(graph, EditOp::Refine { faces });
                self.selected.clear();
            }
            if ui.button("細分").clicked() {
                self.push(graph, EditOp::Subdivide);
                self.selected.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.crease_weight)
                    .range(0. ..=nodes::subd::MAX_SHARPNESS)
                    .speed(0.1)
                    .prefix("強さ "),
            );
            if ui
                .add_enabled(
                    self.mode == Mode::Edge
                        && !self.selected.is_empty()
                        && output_cage(evaluation, id).is_some_and(|cage| cage.tspline().is_none()),
                    egui::Button::new("有限折り目"),
                )
                .clicked()
            {
                let edges = self.selected.iter().copied().collect();
                self.push(
                    graph,
                    EditOp::SemiSharp {
                        edges,
                        weight: self.crease_weight,
                    },
                );
            }
        });
        ui.label(theme::small(
            "有限折り目: 細分ごとに強さが 1 減ります。0 は選んだ辺の折り目を解除します。",
        ));
        ui.horizontal(|ui| {
            if ui.button("1 つ戻す").clicked()
                && let Some(node) = graph.node_mut(id)
                && let Ok(mut ops) = parse_edits(&node.script)
            {
                ops.pop();
                node.script = edits_text(&ops);
                self.selected.clear();
            }
            if ui.button("編集をリセット").clicked()
                && let Some(node) = graph.node_mut(id)
            {
                node.script.clear();
                self.selected.clear();
            }
        });
        if let Some(cage) = output_cage(evaluation, id) {
            ui.separator();
            ui.label(RichText::new("ソフト選択ブラシ").strong());
            if cage.tspline().is_some() {
                ui.label(theme::small("通常の SubD・格子ケージ専用です。"));
            } else {
                ui.add(
                    egui::DragValue::new(&mut self.brush_radius)
                        .range(0.001..=1e6)
                        .speed(0.5)
                        .prefix("半径 mm "),
                );
                ui.horizontal(|ui| {
                    for (f, label) in [
                        (Falloff::Linear, "直線"),
                        (Falloff::Smooth, "滑らか"),
                        (Falloff::Gaussian, "ガウス"),
                    ] {
                        ui.selectable_value(&mut self.brush_falloff, f, label);
                    }
                });
                ui.add(
                    egui::DragValue::new(&mut self.brush_strength)
                        .range(0.0..=1.0)
                        .speed(0.01)
                        .prefix("緩和強度 "),
                );
                let seeds: Vec<_> = self.moving_points(&cage).into_iter().collect();
                let enabled = !seeds.is_empty() && self.symmetry.is_none();
                let mut action = None;
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(enabled, egui::Button::new("ソフト移動"))
                        .clicked()
                    {
                        action = Some(BrushAction::Move {
                            delta: self.move_by,
                        });
                    }
                    if ui.add_enabled(enabled, egui::Button::new("緩和")).clicked() {
                        action = Some(BrushAction::Relax {
                            strength: self.brush_strength,
                        });
                    }
                });
                if self.symmetry.is_some() {
                    ui.label(theme::small("ブラシを使うには対称編集を解除してください。"));
                }
                if let Some(action) = action {
                    self.push(
                        graph,
                        EditOp::Brush {
                            brush: BrushEdit {
                                topology: cage.brush_topology_key(),
                                seeds,
                                pinned: Vec::new(),
                                radius: self.brush_radius,
                                falloff: self.brush_falloff,
                                action,
                            },
                        },
                    );
                }
                ui.label(theme::small(
                    "選択点を中心に、上の XYZ 移動量または緩和を適用します。",
                ));
            }
        }
        if let Some(node) = graph.node(id) {
            let count = parse_edits(&node.script).map(|o| o.len()).unwrap_or(0);
            ui.label(theme::small(format!("記録された編集: {count} 件")));
        }
        if let Some(m) = &self.message {
            ui.colored_label(theme::error(), m);
        }
    }
}

#[cfg(test)]
mod pick_tests {
    use super::*;

    fn cage_result(id: NodeId, path: Vec<u32>, cage: Arc<Cage>) -> Evaluation {
        use nodes::model::Tree;
        let mut result = Evaluation::default();
        let mut tree = Tree::default();
        tree.branches.insert(path, vec![Value::Cage(cage)]);
        result.outputs.insert(id, Ok(tree));
        result
    }

    #[test]
    fn replacing_cylinder_segments_drops_a_still_in_range_seed_and_queued_release() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::SubdCylinderCage, [0., 0.]).unwrap();
        let id = graph.add(NodeKind::SubdCageEdit, [180., 0.]).unwrap();
        graph.connect(source, id, "cage").unwrap();
        let old = Arc::new(Cage::cylinder_cage(8., 20., 8, 5, 0.2, &|| false).unwrap());
        let new = Arc::new(Cage::cylinder_cage(8., 20., 4, 5, 0.2, &|| false).unwrap());
        assert_eq!(old.edges()[7], (3, 4));
        assert_eq!(new.edges()[7], (3, 7));
        let before = cage_result(id, vec![0], old);
        let after = cage_result(id, vec![0], new);
        let unchanged = graph.clone();
        let mut edit = CageEdit {
            node: Some(id),
            source: Some(source),
            mode: Mode::Edge,
            selected: BTreeSet::from([7]),
            dragging: true,
            offset: [6., 0., 0.],
            ..Default::default()
        };
        edit.reconcile_evaluation(&graph, Some(&before), &after, true);
        assert!(edit.selected.is_empty() && edit.reselect && !edit.dragging);
        assert_eq!(edit.offset, [0.; 3]);

        // The old physical press is still held. Its eventual release must not pick
        // the new cage or commit the old pending Move.
        edit.begin_viewport_frame(true);
        edit.handle(
            vec![CageEvent::Drag([2., 0., 0.])],
            &mut graph,
            Some(&after),
        );
        edit.begin_viewport_frame(false);
        edit.handle(
            vec![
                CageEvent::DragEnd,
                CageEvent::Pick {
                    index: 7,
                    add: false,
                },
            ],
            &mut graph,
            Some(&after),
        );
        assert!(edit.selected.is_empty());
        assert_eq!(graph, unchanged);
        edit.begin_viewport_frame(false);
        edit.handle(
            vec![CageEvent::Pick {
                index: 7,
                add: false,
            }],
            &mut graph,
            Some(&after),
        );
        assert_eq!(edit.selected, BTreeSet::from([7]));
        assert!(!edit.reselect);
        assert_eq!(graph, unchanged);
    }

    #[test]
    fn accepted_coordinate_change_keeps_edge_indices_but_new_path_or_source_does_not() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::SubdCylinderCage, [0., 0.]).unwrap();
        let alternate = graph.add(NodeKind::SubdCylinderCage, [0., 120.]).unwrap();
        let id = graph.add(NodeKind::SubdCageEdit, [180., 0.]).unwrap();
        graph.connect(source, id, "cage").unwrap();
        let old = Arc::new(Cage::cylinder_cage(8., 20., 8, 5, 0.2, &|| false).unwrap());
        let new = Arc::new(Cage::cylinder_cage(12., 26., 8, 5, 0.3, &|| false).unwrap());
        assert_ne!(old.vertices(), new.vertices());
        assert_eq!(old.faces(), new.faces());
        let before = cage_result(id, vec![0], old);
        let after = cage_result(id, vec![0], Arc::clone(&new));
        let shifted = cage_result(id, vec![1], new);
        let mut edit = CageEdit {
            node: Some(id),
            source: Some(source),
            mode: Mode::Edge,
            selected: BTreeSet::from([7]),
            ..Default::default()
        };
        edit.reconcile_evaluation(&graph, Some(&before), &after, false);
        assert_eq!(edit.selected, BTreeSet::from([7]));
        assert!(!edit.reselect);
        edit.reconcile_evaluation(&graph, Some(&after), &shifted, false);
        assert!(edit.selected.is_empty() && edit.reselect);

        edit.selected.insert(7);
        graph.connect(alternate, id, "cage").unwrap();
        edit.reconcile_evaluation(&graph, Some(&shifted), &shifted, false);
        assert!(edit.selected.is_empty());

        edit.selected.insert(7);
        let no_cage = Evaluation::default();
        edit.reconcile_evaluation(&graph, Some(&shifted), &no_cage, true);
        edit.begin_viewport_frame(false);
        assert!(edit.selected.is_empty() && edit.block_viewport_input);
        edit.begin_viewport_frame(false);
        assert!(!edit.block_viewport_input);
    }

    #[test]
    fn cached_cage_acceptance_retires_the_drag_whose_release_arrived_while_stale() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::SubdCylinderCage, [0., 0.]).unwrap();
        let id = graph.add(NodeKind::SubdCageEdit, [180., 0.]).unwrap();
        graph.connect(source, id, "cage").unwrap();
        let cage = Arc::new(Cage::cylinder_cage(8., 20., 8, 5, 0.2, &|| false).unwrap());
        let unchanged = graph.clone();
        let before = cage_result(id, vec![0], Arc::clone(&cage));
        let cached = cage_result(id, vec![0], cage);
        let mut edit = CageEdit {
            node: Some(id),
            source: Some(source),
            mode: Mode::Edge,
            selected: BTreeSet::from([7]),
            dragging: true,
            offset: [34., 0., 0.],
            ..Default::default()
        };
        // The stale preview did not deliver DragEnd before accepting the cache hit.
        edit.reconcile_evaluation(&graph, Some(&before), &cached, false);
        assert_eq!(edit.selected, BTreeSet::from([7]));
        assert!(!edit.dragging);
        assert_eq!(edit.offset, [0.; 3]);
        assert_eq!(graph, unchanged);

        edit.begin_viewport_frame(true);
        edit.handle(
            vec![CageEvent::Drag([22., 0., 0.]), CageEvent::DragEnd],
            &mut graph,
            Some(&cached),
        );
        let edits = parse_edits(&graph.node(id).unwrap().script).unwrap();
        assert!(matches!(
            edits.as_slice(),
            [EditOp::Move { verts, d, .. }] if verts.as_slice() == [3, 4] && *d == [22., 0., 0.]
        ));
    }

    #[test]
    fn edge_loop_expands_one_ring_without_editing_the_cylinder_cage() {
        let cage = Cage::cylinder_cage(8., 20., 8, 5, 0.2, &|| false).unwrap();
        let original_vertices = cage.vertices().to_vec();
        let original_faces = cage.faces().to_vec();
        let edges = cage.edges();
        let seed = edges.iter().position(|&e| e == (8, 9)).unwrap();
        let mut ui = CageEdit {
            mode: Mode::Edge,
            selected: BTreeSet::from([seed]),
            ..CageEdit::default()
        };
        ui.dragging = true;
        ui.select_edge_loop(&cage);
        assert_eq!(ui.selected, BTreeSet::from([seed]));
        ui.dragging = false;
        ui.select_edge_loop(&cage);
        assert_eq!(ui.selected.len(), 8);
        assert_eq!(ui.moving_points(&cage), (8..16).collect());
        assert_eq!(cage.vertices(), original_vertices);
        assert_eq!(cage.faces(), original_faces);
        let selected = ui.selected.clone();
        ui.select_edge_loop(&cage);
        assert_eq!(ui.selected, selected);
    }

    #[test]
    fn cage_click_uses_release_position_and_modifiers_not_later_frame_input() {
        let a = egui::pos2(30., 35.);
        let b = egui::pos2(85., 85.);
        let click = |pos: Pos2, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::SHIFT,
        };
        let ctx = egui::Context::default();
        let mut picked = None;
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(a)],
            vec![click(a, true)],
            vec![click(a, false), egui::Event::PointerMoved(b)],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(500., 500.),
                    )),
                    events,
                    modifiers: egui::Modifiers::NONE,
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, response) = ui.allocate_exact_size(
                            egui::vec2(120., 120.),
                            egui::Sense::click_and_drag(),
                        );
                        if response.clicked() {
                            picked = pick_click(&response, false);
                        }
                    });
                },
            );
        }
        assert_eq!(picked, Some((a, true)));
    }
}
