//! Explicit selection-only grid placement in canvas world coordinates.
use super::{GRID, GraphCanvas, Project, node_size};

impl GraphCanvas {
    pub(crate) fn can_grid_arrange_selection(&self, project: &Project) -> bool {
        self.selected.len() >= 2
            && project
                .graph
                .nodes
                .iter()
                .filter(|node| self.selected.contains(&node.id))
                .take(2)
                .count()
                == 2
    }

    /// Arrange live selected cards in a near-square, row-major grid.
    /// The complete layout fits the persisted origin range before any edit.
    pub(crate) fn grid_arrange_selected(&self, project: &mut Project) {
        let mut cards: Vec<_> = project
            .graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| self.selected.contains(&node.id))
            .map(|(index, node)| (index, node.id, node.position, node_size(node)))
            .collect();
        if cards.len() < 2
            || cards.iter().any(|card| {
                !card.2.iter().all(|v| v.is_finite())
                    || !card.3.x.is_finite()
                    || !card.3.y.is_finite()
                    || card.3.x <= 0.
                    || card.3.y <= 0.
            })
        {
            return;
        }

        // Use the visible size, not the nominal full-card size, and leave
        // at least one grid interval between adjacent cell bounds.
        let pitch = [
            cards.iter().map(|c| c.3.x).fold(0., f32::max),
            cards.iter().map(|c| c.3.y).fold(0., f32::max),
        ]
        .map(|extent| ((extent + GRID) / GRID).ceil() * GRID);
        let columns = (cards.len() as f64).sqrt().ceil() as usize;
        let rows = cards.len().div_ceil(columns);
        let span = [
            (columns - 1) as f32 * pitch[0],
            (rows - 1) as f32 * pitch[1],
        ];
        let limit = (1e6 / GRID).floor() * GRID;
        if span.iter().any(|v| !v.is_finite() || *v > 2. * limit) {
            return;
        }
        let anchor: [f32; 2] = std::array::from_fn(|axis| {
            let min = cards
                .iter()
                .map(|c| c.2[axis])
                .fold(f32::INFINITY, f32::min);
            ((min / GRID).floor() * GRID).clamp(-limit, limit - span[axis])
        });

        // World Y, then X, then stable node ID. Independent of zoom, pan,
        // selection insertion order, and the graph's storage order.
        cards.sort_unstable_by(|a, b| {
            a.2[1]
                .total_cmp(&b.2[1])
                .then(a.2[0].total_cmp(&b.2[0]))
                .then(a.1.cmp(&b.1))
        });
        for (i, (index, _, _, _)) in cards.into_iter().enumerate() {
            project.graph.nodes[index].position = [
                anchor[0] + (i % columns) as f32 * pitch[0],
                anchor[1] + (i / columns) as f32 * pitch[1],
            ];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{Graph, NodeId, NodeKind};

    fn mixed_selection() -> (GraphCanvas, Project, [NodeId; 3]) {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Add, [12., 24.]).unwrap();
        let b = graph.add(NodeKind::Reroute, [299., 195.]).unwrap();
        let c = graph.add(NodeKind::Add, [657., 482.]).unwrap();
        let outside = graph.add(NodeKind::Add, [17., 19.]).unwrap();
        graph.connect(a, b, "value").unwrap();
        graph.connect(outside, c, "a").unwrap();
        // Disabled evaluation is not a position lock.
        graph.node_mut(c).unwrap().off = true;
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([c, a, b, NodeId::MAX]);
        (canvas, Project::new("mixed layout", graph), [a, b, c])
    }

    fn assert_only_positions_changed(
        original: &Graph,
        project: &Project,
        ids: [NodeId; 3],
        positions: [[f32; 2]; 3],
    ) {
        let mut expected = original.clone();
        for (id, position) in ids.into_iter().zip(positions) {
            expected.node_mut(id).unwrap().position = position;
        }
        assert_eq!(project.graph, expected);
        assert!(project.graph.validate().is_ok());
    }

    #[test]
    fn alignment_commands_exact_world_coordinates_at_multiple_zooms() {
        // Add cards are 218 x 126; reroute is 34 x 26.
        let expectations = [
            (0, 0, [12., 12., 12.]),
            (0, 1, [292., 384., 292.]),
            (0, 2, [657., 841., 657.]),
            (1, 0, [24., 24., 24.]),
            (1, 1, [217., 267., 217.]),
            (1, 2, [482., 582., 482.]),
        ];
        for zoom in [0.25, 1., 2.] {
            for (axis, edge, coordinates) in expectations {
                let (canvas, mut project, ids) = mixed_selection();
                project.zoom = zoom;
                project.pan = [150., -90.];
                let original = project.graph.clone();
                let expected = std::array::from_fn(|i| {
                    let mut position = original.node(ids[i]).unwrap().position;
                    position[axis] = coordinates[i];
                    position
                });
                if edge == 0 {
                    canvas.align_selected(&mut project, axis);
                } else {
                    canvas.align_selected_edge(&mut project, axis, edge);
                }
                assert_only_positions_changed(&original, &project, ids, expected);
                assert_eq!(project.zoom, zoom);
                assert_eq!(project.pan, [150., -90.]);
            }
        }
    }

    #[test]
    fn distribution_commands_exact_edge_gaps_at_multiple_zooms() {
        for zoom in [0.25, 1., 2.] {
            for (axis, coordinates) in [(0, [12., 426.5, 657.]), (1, [24., 303., 482.])] {
                let (canvas, mut project, ids) = mixed_selection();
                project.zoom = zoom;
                let original = project.graph.clone();
                let expected = std::array::from_fn(|i| {
                    let mut position = original.node(ids[i]).unwrap().position;
                    position[axis] = coordinates[i];
                    position
                });
                canvas.distribute_selected(&mut project, axis);
                assert_only_positions_changed(&original, &project, ids, expected);
                assert_eq!(project.zoom, zoom);
            }
        }
    }

    #[test]
    fn grid_exact_coordinates_preserve_graph_and_are_idempotent() {
        for zoom in [0.25, 1., 2.] {
            let (canvas, mut project, ids) = mixed_selection();
            project.zoom = zoom;
            project.pan = [92., -230.];
            let original = project.graph.clone();
            let expected = [[0., 24.], [264., 24.], [0., 192.]];
            for _ in 0..2 {
                canvas.grid_arrange_selected(&mut project);
                assert_only_positions_changed(&original, &project, ids, expected);
                assert_eq!(project.zoom, zoom);
                assert_eq!(project.pan, [92., -230.]);
            }
        }
    }

    #[test]
    fn grid_negative_anchor_and_ties_ignore_storage_order() {
        let mut graph = Graph::default();
        let ids: Vec<_> = (0..4)
            .map(|_| graph.add(NodeKind::Reroute, [-1., -25.]).unwrap())
            .collect();
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend(ids.iter().rev().copied());
        let expected = [[-24., -48.], [48., -48.], [-24., 24.], [48., 24.]];
        for reverse in [false, true] {
            let mut project = Project::new("ties", graph.clone());
            if reverse {
                project.graph.nodes.reverse();
            }
            canvas.grid_arrange_selected(&mut project);
            for (&id, position) in ids.iter().zip(expected) {
                assert_eq!(project.graph.node(id).unwrap().position, position);
            }
            assert!(project.graph.validate().is_ok());
        }
    }

    #[test]
    fn grid_shifts_whole_layout_inside_persisted_limit() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Add, [1e6, 1e6]).unwrap();
        let b = graph.add(NodeKind::Reroute, [1e6, 1e6]).unwrap();
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([a, b]);
        let mut project = Project::new("bounded grid", graph);
        canvas.grid_arrange_selected(&mut project);
        assert_eq!(
            project.graph.node(a).unwrap().position,
            [999_720., 999_984.]
        );
        assert_eq!(
            project.graph.node(b).unwrap().position,
            [999_984., 999_984.]
        );
        assert!(project.graph.validate().is_ok());
    }

    #[test]
    fn grid_keeps_fixed_values_annotations_and_existing_history() {
        use nodes::{
            annotations::{GROUP_COLORS, Group, Note},
            model::{Tree, Value},
            persistence::History,
        };

        let (canvas, mut project, ids) = mixed_selection();
        let fixed = ids[2];
        project.graph.node_mut(fixed).unwrap().off = false;
        project
            .graph
            .bake_node(fixed, &Tree::single(Value::Number(42.)))
            .unwrap();
        project.graph.groups.push(Group {
            name: "group".into(),
            color: GROUP_COLORS[0],
            nodes: ids.to_vec(),
            description: String::new(),
            collapsed: false,
        });
        project.graph.notes.push(Note {
            text: "note".into(),
            position: [77., 33.],
            title: String::new(),
        });

        let before = project.clone();
        let mut history = History::default();
        history.checkpoint(&before);
        canvas.grid_arrange_selected(&mut project);
        assert_only_positions_changed(
            &before.graph,
            &project,
            ids,
            [[0., 24.], [264., 24.], [0., 192.]],
        );
        let after = project.clone();
        assert!(history.undo(&mut project));
        assert_eq!(project, before);
        assert!(history.redo(&mut project));
        assert_eq!(project, after);
    }

    #[test]
    fn grid_ignores_stale_ids_and_requires_two_live_cards() {
        let (mut canvas, mut project, ids) = mixed_selection();
        let original = project.graph.clone();
        assert!(canvas.can_grid_arrange_selection(&project));
        for selection in [vec![], vec![NodeId::MAX], vec![ids[0], NodeId::MAX]] {
            canvas.selected = selection.into_iter().collect();
            assert!(!canvas.can_grid_arrange_selection(&project));
            canvas.grid_arrange_selected(&mut project);
            assert_eq!(project.graph, original);
        }
    }
}
