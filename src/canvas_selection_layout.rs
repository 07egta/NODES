//! Selection-only canvas layout commands. No graph, evaluator or history changes.
use super::{GRID, GraphCanvas, NodeId, Project, node_size};
use eframe::egui;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum LayoutCommand {
    Align { axis: usize, edge: u8 },
    Distribute { axis: usize },
    Grid,
}

impl GraphCanvas {
    fn layout_selection(&self, p: &Project) -> BTreeSet<NodeId> {
        p.graph
            .nodes
            .iter()
            .filter(|n| self.selected.contains(&n.id) && !self.layout_locked.contains(&n.id))
            .map(|n| n.id)
            .collect()
    }

    fn set_layout_locked(&mut self, p: &Project, locked: bool) {
        for node in &p.graph.nodes {
            if self.selected.contains(&node.id) {
                if locked {
                    self.layout_locked.insert(node.id);
                } else {
                    self.layout_locked.remove(&node.id);
                }
            }
        }
    }

    fn run_selection_layout(&self, p: &mut Project, command: LayoutCommand) {
        // The existing commands use only selected IDs and world-space card bounds.
        // Supply a filtered selection without mutating real selection or gestures.
        let layout = Self {
            selected: self.layout_selection(p),
            ..Self::default()
        };
        match command {
            LayoutCommand::Align { axis, edge: 0 } => layout.align_selected(p, axis),
            LayoutCommand::Align { axis, edge } => layout.align_selected_edge(p, axis, edge),
            LayoutCommand::Distribute { axis } => layout.distribute_selected(p, axis),
            LayoutCommand::Grid => place_grid(p, &layout.selected),
        }
    }

    pub(crate) fn selection_layout_menu(&mut self, ui: &mut egui::Ui, p: &mut Project) {
        // This menu is not on the per-card rendering path. Remove stale IDs
        // without repeating linear Graph::node lookups for each excluded card.
        let live: BTreeSet<_> = p.graph.nodes.iter().map(|n| n.id).collect();
        self.layout_locked.retain(|id| live.contains(id));
        let selected = self.selected.intersection(&live).count();
        let excluded = self.selected.intersection(&self.layout_locked).count();
        let movable = selected - excluded;

        if ui
            .add_enabled(
                self.layout_locked.is_empty(),
                egui::Button::new("全体を自動整列"),
            )
            .on_disabled_hover_text("整列ロックをすべて解除してから実行してください")
            .clicked()
        {
            self.auto_arrange(p);
            ui.close();
        }
        ui.separator();
        for (label, axis, edge) in [
            ("選択：左端を揃える", 0, 0),
            ("選択：上端を揃える", 1, 0),
            ("選択：右端を揃える", 0, 2),
            ("選択：左右の中央を揃える", 0, 1),
            ("選択：下端を揃える", 1, 2),
            ("選択：上下の中央を揃える", 1, 1),
        ] {
            if ui
                .add_enabled(movable >= 2, egui::Button::new(label))
                .clicked()
            {
                self.run_selection_layout(p, LayoutCommand::Align { axis, edge });
                ui.close();
            }
        }
        for (label, axis) in [
            ("選択：横方向の均等間隔", 0),
            ("選択：縦方向の均等間隔", 1),
        ] {
            if ui
                .add_enabled(movable >= 3, egui::Button::new(label))
                .clicked()
            {
                self.run_selection_layout(p, LayoutCommand::Distribute { axis });
                ui.close();
            }
        }
        if ui
            .add_enabled(movable >= 2, egui::Button::new("選択：格子状に配置"))
            .on_hover_text("24単位の格子上に、カードサイズに応じた重ならない配置")
            .clicked()
        {
            self.run_selection_layout(p, LayoutCommand::Grid);
            ui.close();
        }

        ui.separator();
        ui.label(format!(
            "整列ロック {} 件（選択中 {} 件）",
            self.layout_locked.len(),
            excluded
        ))
        .on_hover_text("整列・均等間隔・格子状配置のみ。ドラッグや保存には影響しません");
        if ui
            .add_enabled(movable > 0, egui::Button::new("選択を整列ロック"))
            .clicked()
        {
            self.set_layout_locked(p, true);
            ui.close();
        }
        if ui
            .add_enabled(excluded > 0, egui::Button::new("選択の整列ロックを解除"))
            .clicked()
        {
            self.set_layout_locked(p, false);
            ui.close();
        }
        if ui
            .add_enabled(
                !self.layout_locked.is_empty(),
                egui::Button::new("整列ロックをすべて解除"),
            )
            .clicked()
        {
            self.layout_locked.clear();
            ui.close();
        }
    }
}

/// Place the selected origins on a square-ish, world-space grid. Use the
/// largest actual card bounds, one grid unit of clearance and row-major
/// order by original y, x, then ID. Shift the entire grid into the valid
/// coordinate range rather than independently clamping its cells.
fn place_grid(p: &mut Project, selected: &BTreeSet<NodeId>) {
    let mut cards: Vec<_> = p
        .graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| selected.contains(&n.id))
        .map(|(index, n)| (index, n.id, n.position, node_size(n)))
        .collect();
    if cards.len() < 2
        || cards
            .iter()
            .any(|c| c.2.iter().any(|v| !v.is_finite() || v.abs() > 1e6))
    {
        return;
    }
    cards.sort_unstable_by(|a, b| {
        a.2[1]
            .total_cmp(&b.2[1])
            .then(a.2[0].total_cmp(&b.2[0]))
            .then(a.1.cmp(&b.1))
    });
    let width = cards.iter().map(|c| c.3.x).fold(0., f32::max);
    let height = cards.iter().map(|c| c.3.y).fold(0., f32::max);
    let step = [width, height].map(|size| ((size + GRID) / GRID).ceil() * GRID);
    let columns = (cards.len() - 1).isqrt() + 1;
    let rows = cards.len().div_ceil(columns);
    let span = [
        (columns - 1) as f32 * step[0],
        (rows - 1) as f32 * step[1],
    ];
    let limit = (1e6 / GRID).floor() * GRID;
    if span.iter().any(|v| !v.is_finite() || *v > 2. * limit) {
        return;
    }
    let origin = [0, 1].map(|axis| {
        let min = cards
            .iter()
            .map(|c| c.2[axis])
            .fold(f32::INFINITY, f32::min);
        ((min / GRID).round() * GRID).clamp(-limit, limit - span[axis])
    });
    for (i, (index, _, _, _)) in cards.into_iter().enumerate() {
        p.graph.nodes[index].position = [
            origin[0] + (i % columns) as f32 * step[0],
            origin[1] + (i / columns) as f32 * step[1],
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{Graph, NodeKind};

    fn fixture() -> (GraphCanvas, Project, [NodeId; 5]) {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [10., 20.]).unwrap();
        let b = graph.add(NodeKind::Reroute, [311., 220.]).unwrap();
        let c = graph.add(NodeKind::Add, [611., 421.]).unwrap();
        let locked = graph.add(NodeKind::Number, [-200., -300.]).unwrap();
        let other = graph.add(NodeKind::Number, [45., 55.]).unwrap();
        graph.connect(a, c, "a").unwrap();
        let p = Project::new("selection layout", graph);
        let mut canvas = GraphCanvas::default();
        canvas.select_only(locked);
        canvas.set_layout_locked(&p, true);
        canvas.selected.extend([a, b, c, NodeId::MAX]);
        (canvas, p, [a, b, c, locked, other])
    }

    fn assert_positions(p: &Project, before: &Project, ids: [NodeId; 5], expected: [[f32; 2]; 3]) {
        let mut oracle = before.clone();
        for (id, position) in ids.into_iter().zip(expected) {
            oracle.graph.node_mut(id).unwrap().position = position;
        }
        // Full equality also checks unselected and locked cards, wires, inputs,
        // parameters, IDs, pan/zoom and every other persisted field.
        assert_eq!(*p, oracle);
        assert!(p.graph.validate().is_ok());
    }

    #[test]
    fn mixed_card_expected_edges_and_centers_at_three_zooms() {
        // Independent dimensions: Number 218x98, Reroute 34x26, Add 218x126.
        for zoom in [0.25, 1., 2.] {
            for (axis, edge, expected) in [
                (0, 0, [[10., 20.], [10., 220.], [10., 421.]]),
                (0, 1, [[280., 20.], [372., 220.], [280., 421.]]),
                (0, 2, [[611., 20.], [795., 220.], [611., 421.]]),
                (1, 0, [[10., 20.], [311., 20.], [611., 20.]]),
                (1, 1, [[10., 213.], [311., 249.], [611., 199.]]),
                (1, 2, [[10., 449.], [311., 521.], [611., 421.]]),
            ] {
                let (canvas, mut p, ids) = fixture();
                p.zoom = zoom;
                p.pan = [173., -48.];
                let before = p.clone();
                let selection = canvas.selected.clone();
                canvas.run_selection_layout(&mut p, LayoutCommand::Align { axis, edge });
                assert_positions(&p, &before, ids, expected);
                assert_eq!(canvas.selected, selection);
            }
        }
    }

    #[test]
    fn distribution_preserves_exact_gap_and_locked_card() {
        for zoom in [0.25, 1., 2.] {
            for (axis, expected) in [
                (0, [[10., 20.], [402.5, 220.], [611., 421.]]),
                (1, [[10., 20.], [311., 256.5], [611., 421.]]),
            ] {
                let (canvas, mut p, ids) = fixture();
                p.zoom = zoom;
                let before = p.clone();
                canvas.run_selection_layout(&mut p, LayoutCommand::Distribute { axis });
                assert_positions(&p, &before, ids, expected);
            }
        }
    }

    #[test]
    fn grid_is_size_aware_world_space_and_idempotent() {
        for zoom in [0.25, 1., 2.] {
            let (canvas, mut p, ids) = fixture();
            p.zoom = zoom;
            p.pan = [173., -48.];
            let before = p.clone();
            canvas.run_selection_layout(&mut p, LayoutCommand::Grid);
            let expected = [[0., 24.], [264., 24.], [0., 192.]];
            assert_positions(&p, &before, ids, expected);
            canvas.run_selection_layout(&mut p, LayoutCommand::Grid);
            assert_positions(&p, &before, ids, expected);
        }
    }

    #[test]
    fn grid_boundary_and_tie_order_do_not_depend_on_storage_order() {
        for boundary in [-1e6, 1e6] {
            let (canvas, mut p, ids) = fixture();
            for id in &ids[..3] {
                p.graph.node_mut(*id).unwrap().position = [boundary, boundary];
            }
            p.graph.nodes.reverse();
            let before = p.clone();
            let origin = if boundary < 0. {
                [-999_984., -999_984.]
            } else {
                [999_720., 999_816.]
            };
            let expected = [
                origin,
                [origin[0] + 264., origin[1]],
                [origin[0], origin[1] + 168.],
            ];
            canvas.run_selection_layout(&mut p, LayoutCommand::Grid);
            assert_positions(&p, &before, ids, expected);
        }
    }

    #[test]
    fn insufficient_live_unlocked_selection_is_no_op_and_restore_clears_locks() {
        let (mut canvas, mut p, ids) = fixture();
        canvas.selected = BTreeSet::from([ids[0], ids[3], NodeId::MAX]);
        let before = p.clone();
        for command in [
            LayoutCommand::Align { axis: 0, edge: 0 },
            LayoutCommand::Align { axis: 1, edge: 2 },
            LayoutCommand::Distribute { axis: 0 },
            LayoutCommand::Grid,
        ] {
            canvas.run_selection_layout(&mut p, command);
            assert_eq!(p, before);
        }
        canvas.set_layout_locked(&p, false);
        assert!(canvas.layout_locked.is_empty());
        canvas.set_layout_locked(&p, true);
        assert_eq!(canvas.layout_locked.len(), 2);
        for command in [
            LayoutCommand::Align { axis: 0, edge: 1 },
            LayoutCommand::Distribute { axis: 1 },
            LayoutCommand::Grid,
        ] {
            canvas.run_selection_layout(&mut p, command);
            assert_eq!(p, before);
        }
        canvas.restore_graph(&p.graph);
        assert!(canvas.layout_locked.is_empty());
        assert!(!canvas.selected.contains(&NodeId::MAX));
    }

    #[test]
    fn grid_uses_existing_history_and_is_independent_of_drag_snap() {
        let (mut canvas, mut p, ids) = fixture();
        let before = p.clone();
        let mut history = nodes::persistence::History::default();
        history.checkpoint(&p);
        canvas.snap = true;
        canvas.run_selection_layout(&mut p, LayoutCommand::Grid);
        let expected = [[0., 24.], [264., 24.], [0., 192.]];
        assert_positions(&p, &before, ids, expected);
        let after = p.clone();

        assert!(history.undo(&mut p));
        canvas.restore_graph(&p.graph);
        assert_eq!(p, before);
        assert!(canvas.layout_locked.is_empty());
        assert!(canvas.snap);

        assert!(history.redo(&mut p));
        canvas.restore_graph(&p.graph);
        assert_eq!(p, after);
        assert!(canvas.layout_locked.is_empty());
        assert!(canvas.snap);
    }

    #[test]
    fn five_card_grid_fills_three_columns_then_second_row() {
        let mut graph = Graph::default();
        let ids = [
            graph.add(NodeKind::Reroute, [-13., -13.]).unwrap(),
            graph.add(NodeKind::Number, [-13., -13.]).unwrap(),
            graph.add(NodeKind::Add, [11., -13.]).unwrap(),
            graph.add(NodeKind::Reroute, [55., 5.]).unwrap(),
            graph.add(NodeKind::Number, [8., 80.]).unwrap(),
        ];
        let mut p = Project::new("five card grid", graph);
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend(ids);
        canvas.run_selection_layout(&mut p, LayoutCommand::Grid);
        let expected = [
            [-24., -24.],
            [240., -24.],
            [504., -24.],
            [-24., 144.],
            [240., 144.],
        ];
        for (id, expected) in ids.into_iter().zip(expected) {
            assert_eq!(p.graph.node(id).unwrap().position, expected);
        }
        assert!(p.graph.validate().is_ok());
    }
}
