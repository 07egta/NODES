//! Explicit selection layout. The existing edge/gap algorithms stay in canvas.rs.
//! Pins are transient command exclusions, not evaluation or general drag locks.
use super::{GRID, Graph, GraphCanvas, NodeId, Project, node_size};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub(crate) enum SelectionLayout {
    Align(usize, u8),
    Distribute(usize),
    Grid,
}

impl GraphCanvas {
    fn movable_layout_selection(&self, graph: &Graph) -> BTreeSet<NodeId> {
        graph
            .nodes
            .iter()
            .filter(|n| self.selected.contains(&n.id) && !self.layout_pins.contains(&n.id))
            .map(|n| n.id)
            .collect()
    }

    pub(crate) fn layout_movable_count(&self, graph: &Graph) -> usize {
        graph
            .nodes
            .iter()
            .filter(|n| self.selected.contains(&n.id) && !self.layout_pins.contains(&n.id))
            .count()
    }

    pub(crate) fn layout_pinned_count(&self, graph: &Graph) -> usize {
        graph
            .nodes
            .iter()
            .filter(|n| self.layout_pins.contains(&n.id))
            .count()
    }

    pub(crate) fn pin_layout_selection(&mut self, graph: &Graph) {
        let movable = self.movable_layout_selection(graph);
        self.layout_pins.extend(movable);
    }

    pub(crate) fn unpin_layout_selection(&mut self) {
        self.layout_pins.retain(|id| !self.selected.contains(id));
    }

    pub(crate) fn clear_layout_pins(&mut self) {
        self.layout_pins.clear();
    }

    /// Invoke the existing position-only commands with a live, movable selection.
    /// The user's selection remains unchanged (including pinned nodes).
    pub(crate) fn run_selection_layout(
        &mut self,
        p: &mut Project,
        command: SelectionLayout,
    ) -> bool {
        let movable = self.movable_layout_selection(&p.graph);
        let minimum = match command {
            SelectionLayout::Distribute(_) => 3,
            _ => 2,
        };
        if movable.len() < minimum {
            return true;
        }
        // The commands are selection readers. Keep the original selection and
        // all other gesture state in this canvas; no graph or history copy.
        let original = std::mem::replace(&mut self.selected, movable);
        let fits = match command {
            SelectionLayout::Align(axis, 0) => {
                self.align_selected(p, axis);
                true
            }
            SelectionLayout::Align(axis, edge) => {
                self.align_selected_edge(p, axis, edge);
                true
            }
            SelectionLayout::Distribute(axis) => {
                self.distribute_selected(p, axis);
                true
            }
            SelectionLayout::Grid => self.arrange_selected_grid(p),
        };
        self.selected = original;
        fits
    }

    /// Near-square row-major layout on the world grid. Use the largest actual
    /// card dimensions to choose cell pitches; no overlap within movable cards.
    /// Every candidate is computed before touching the graph.
    fn arrange_selected_grid(&self, p: &mut Project) -> bool {
        let mut cards = Vec::new();
        let mut min = [f64::INFINITY; 2];
        let mut size = [0_f64; 2];
        for (index, node) in p.graph.nodes.iter().enumerate() {
            if !self.selected.contains(&node.id) {
                continue;
            }
            let pos = node.position.map(f64::from);
            let extent = node_size(node);
            if pos.iter().any(|v| !v.is_finite()) {
                return false;
            }
            min[0] = min[0].min(pos[0]);
            min[1] = min[1].min(pos[1]);
            size[0] = size[0].max(f64::from(extent.x));
            size[1] = size[1].max(f64::from(extent.y));
            cards.push((index, node.id, pos));
        }
        if cards.len() < 2 {
            return true;
        }
        cards.sort_unstable_by(|a, b| {
            a.2[1]
                .total_cmp(&b.2[1])
                .then(a.2[0].total_cmp(&b.2[0]))
                .then(a.1.cmp(&b.1))
        });
        let step = f64::from(GRID);
        let bound = (1e6 / step).floor();
        // Work in integer lattice units; leave at least one full grid gap.
        let pitch = size.map(|v| (v / step).ceil() + 1.);
        let cols = (cards.len() as f64).sqrt().ceil() as usize;
        let rows = cards.len().div_ceil(cols);
        let span = [(cols - 1) as f64 * pitch[0], (rows - 1) as f64 * pitch[1]];
        if span.iter().any(|v| !v.is_finite() || *v > 2. * bound) {
            return false;
        }
        let origin = [
            (min[0] / step).round().clamp(-bound, bound - span[0]),
            (min[1] / step).round().clamp(-bound, bound - span[1]),
        ];
        for (i, (index, _, _)) in cards.into_iter().enumerate() {
            p.graph.nodes[index].position = [
                ((origin[0] + (i % cols) as f64 * pitch[0]) * step) as f32,
                ((origin[1] + (i / cols) as f64 * pitch[1]) * step) as f32,
            ];
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::NodeKind;

    fn fixture() -> (GraphCanvas, Project, [NodeId; 5]) {
        let mut g = Graph::default();
        let a = g.add(NodeKind::Number, [13., 25.]).unwrap();
        let b = g.add(NodeKind::Reroute, [420., 27.]).unwrap();
        let c = g.add(NodeKind::Number, [55., 222.]).unwrap();
        let pin = g.add(NodeKind::Number, [-321., -123.]).unwrap();
        let other = g.add(NodeKind::Reroute, [777., 888.]).unwrap();
        g.connect(a, b, "value").unwrap();
        let mut canvas = GraphCanvas::default();
        canvas.selected.insert(pin);
        canvas.pin_layout_selection(&g);
        canvas.selected.extend([a, b, c, NodeId::MAX]);
        (
            canvas,
            Project::new("selection layout", g),
            [a, b, c, pin, other],
        )
    }

    #[test]
    fn grid_exact_world_positions_at_different_zooms_and_storage_orders() {
        for zoom in [0.25, 1., 2., 4.] {
            for reverse in [false, true] {
                let (mut canvas, mut p, [a, b, c, pin, other]) = fixture();
                if reverse {
                    p.graph.nodes.reverse();
                }
                p.zoom = zoom;
                p.pan = [-80., 310.];
                let before = p.clone();
                let selection = canvas.selected.clone();
                assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Grid));
                // Width 218 -> pitch 264; Number height 98 -> pitch 144.
                // Lattice origin (24, 24), two columns, row-major by y then x.
                for (id, expected) in [
                    (a, [24., 24.]),
                    (b, [288., 24.]),
                    (c, [24., 168.]),
                    (pin, [-321., -123.]),
                    (other, [777., 888.]),
                ] {
                    assert_eq!(p.graph.node(id).unwrap().position, expected);
                }
                assert_eq!(canvas.selected, selection);
                assert_eq!(p.zoom, zoom);
                assert_eq!(p.pan, before.pan);
                assert!(p.graph.validate().is_ok());
                let after = p.clone();
                assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Grid));
                assert_eq!(p, after);
                // Position is the only model field the operation may edit.
                for node in &mut p.graph.nodes {
                    node.position = before.graph.node(node.id).unwrap().position;
                }
                assert_eq!(p, before);
            }
        }
    }

    #[test]
    fn pins_are_excluded_from_all_six_edges_and_both_gap_commands() {
        // Number = 218 x 98; Reroute = 34 x 26.
        for (axis, edge, expected) in [
            (0, 0, [13., 13., 13.]),
            (0, 1, [132., 224., 132.]),
            (0, 2, [236., 420., 236.]),
            (1, 0, [25., 25., 25.]),
            (1, 1, [79.333_336, 115.333_336, 79.333_336]),
            (1, 2, [222., 294., 222.]),
        ] {
            let (mut canvas, mut p, [a, b, c, pin, other]) = fixture();
            let before = p.clone();
            assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Align(axis, edge)));
            for (id, target) in [a, b, c].into_iter().zip(expected) {
                let pos = p.graph.node(id).unwrap().position;
                assert!((pos[axis] - target).abs() < 0.001, "{axis} {edge} {pos:?}");
                assert_eq!(
                    pos[1 - axis],
                    before.graph.node(id).unwrap().position[1 - axis]
                );
            }
            for id in [pin, other] {
                assert_eq!(p.graph.node(id), before.graph.node(id));
            }
        }
        for (axis, ids_expected) in [
            (0, [(0, 13.), (2, 231.), (1, 449.)]),
            (1, [(0, 25.), (1, 159.5), (2, 222.)]),
        ] {
            let (mut canvas, mut p, ids) = fixture();
            let before = p.clone();
            assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Distribute(axis)));
            for (index, expected) in ids_expected {
                assert_eq!(p.graph.node(ids[index]).unwrap().position[axis], expected);
            }
            assert_eq!(p.graph.node(ids[3]), before.graph.node(ids[3]));
            assert_eq!(p.graph.node(ids[4]), before.graph.node(ids[4]));
        }
    }

    #[test]
    fn grid_round_trips_via_existing_history() {
        let (mut canvas, mut p, _) = fixture();
        let before = p.clone();
        let mut history = nodes::persistence::History::default();
        history.checkpoint(&p);
        assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Grid));
        let after = p.clone();
        assert_ne!(before, after);
        assert!(history.undo(&mut p));
        canvas.restore_graph(&p.graph);
        assert_eq!(p, before);
        assert_eq!(canvas.layout_pinned_count(&p.graph), 0);
        assert!(history.redo(&mut p));
        canvas.restore_graph(&p.graph);
        assert_eq!(p, after);
    }

    #[test]
    fn grid_boundary_ties_and_insufficient_movable_selection() {
        let mut g = Graph::default();
        let a = g.add(NodeKind::Number, [1e6, -1e6]).unwrap();
        let b = g.add(NodeKind::Reroute, [1e6, -1e6]).unwrap();
        let mut p = Project::new("limits", g);
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([a, b]);
        assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Grid));
        assert_eq!(p.graph.node(a).unwrap().position, [999_720., -999_984.]);
        assert_eq!(p.graph.node(b).unwrap().position, [999_984., -999_984.]);
        assert!(p.graph.validate().is_ok());
        canvas.pin_layout_selection(&p.graph);
        let before = p.clone();
        assert_eq!(canvas.layout_movable_count(&p.graph), 0);
        for cmd in [
            SelectionLayout::Align(0, 2),
            SelectionLayout::Distribute(1),
            SelectionLayout::Grid,
        ] {
            assert!(canvas.run_selection_layout(&mut p, cmd));
            assert_eq!(p, before);
        }
        canvas.select_only(a);
        canvas.unpin_layout_selection();
        assert_eq!(canvas.layout_pinned_count(&p.graph), 1);
        canvas.selected.extend([b, NodeId::MAX]);
        assert_eq!(canvas.layout_movable_count(&p.graph), 1);
        assert!(canvas.run_selection_layout(&mut p, SelectionLayout::Grid));
        assert_eq!(p, before);
        canvas.restore_graph(&p.graph);
        assert_eq!(canvas.layout_pinned_count(&p.graph), 0);
        assert_eq!(canvas.layout_movable_count(&p.graph), 2);
    }
}
