//! Canvas-only smart editing. The graph, wire renderer, sockets and evaluator
//! remain authoritative; these helpers only propose or invoke existing edits.
use super::*;

const GUIDE_RADIUS: f32 = 5.;

/// Reuse the existing socket geometry at unit zoom, removing the world
/// translation. This is only a layout score, not a socket change.
pub(super) fn port_alignment_offset(source: &Node, target: &Node, input_index: usize) -> f32 {
    let origin = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    let source_pan = [-source.position[0], -source.position[1]];
    let target_pan = [-target.position[0], -target.position[1]];
    output_pos(source, origin, source_pan, 1.).y
        - input_pos(target, input_index, origin, target_pan, 1.).y
}

/// Keep a local layout at its previous top-left and reject collisions with
/// stationary cards before applying anything. Each planned column has
/// non-overlapping, vertically ordered cards, so collision queries need only
/// examine nearby columns and the vertical interval found by binary search.
pub(super) fn anchor_selected_layout(
    graph: &Graph,
    selected: &BTreeSet<NodeId>,
    indices: &[usize],
    positions: &mut [[f32; 2]],
) -> Result<(), &'static str> {
    let mut old_min = [f32::INFINITY; 2];
    let mut new_min = [f32::INFINITY; 2];
    for &index in indices {
        old_min[0] = old_min[0].min(graph.nodes[index].position[0]);
        old_min[1] = old_min[1].min(graph.nodes[index].position[1]);
        new_min[0] = new_min[0].min(positions[index][0]);
        new_min[1] = new_min[1].min(positions[index][1]);
    }
    let offset = [old_min[0] - new_min[0], old_min[1] - new_min[1]];
    let mut cards = Vec::with_capacity(indices.len());
    for &index in indices {
        let pos = &mut positions[index];
        pos[0] += offset[0];
        pos[1] += offset[1];
        if pos.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
            return Err("整列結果が座標の上限を超えています。");
        }
        cards.push(Rect::from_min_size(
            egui::pos2(pos[0], pos[1]),
            node_size(&graph.nodes[index]),
        ));
    }
    cards.sort_unstable_by(|a, b| {
        a.left()
            .total_cmp(&b.left())
            .then(a.top().total_cmp(&b.top()))
    });
    let columns: Vec<_> = cards.chunk_by(|a, b| a.left() == b.left()).collect();
    for node in graph.nodes.iter().filter(|n| !selected.contains(&n.id)) {
        let bounds = Rect::from_min_size(
            egui::pos2(node.position[0], node.position[1]),
            node_size(node),
        );
        let first = columns.partition_point(|col| col[0].left() + WIDTH < bounds.left());
        for col in columns[first..]
            .iter()
            .take_while(|col| col[0].left() <= bounds.right())
        {
            let i = col.partition_point(|card| card.bottom() < bounds.top());
            if col[i..]
                .iter()
                .take_while(|card| card.top() <= bounds.bottom())
                .any(|card| card.intersects(bounds))
            {
                return Err("選択外のノードと重なるため、整列を中止しました。");
            }
        }
    }
    Ok(())
}

fn anchors(bounds: Rect, axis: usize) -> [f32; 3] {
    if axis == 0 {
        [bounds.left(), bounds.center().x, bounds.right()]
    } else {
        [bounds.top(), bounds.center().y, bounds.bottom()]
    }
}

/// One nearest anchor per axis, independent of iteration order. Compare all
/// three anchors on each axis (including edge-to-center) in logical UI points.
fn alignment_guides(moving: Rect, stationary: impl Iterator<Item = Rect>) -> [Option<f32>; 2] {
    if !moving.is_positive() {
        return [None; 2];
    }
    let moving = [anchors(moving, 0), anchors(moving, 1)];
    let mut best: [Option<(f32, f32)>; 2] = [None; 2];
    for bounds in stationary.filter(|bounds| bounds.is_positive()) {
        for axis in 0..2 {
            for target in anchors(bounds, axis) {
                for source in moving[axis] {
                    let distance = (target - source).abs();
                    if distance <= GUIDE_RADIUS
                        && best[axis].is_none_or(|(old, coordinate)| {
                            distance
                                .total_cmp(&old)
                                .then(target.total_cmp(&coordinate))
                                .is_lt()
                        })
                    {
                        best[axis] = Some((distance, target));
                    }
                }
            }
        }
    }
    best.map(|hit| hit.map(|(_, coordinate)| coordinate))
}

pub(super) fn draw_guides(
    painter: &egui::Painter,
    p: &Project,
    rect: Rect,
    indices: &NodeIndices,
    selected: &BTreeSet<NodeId>,
    visible_cards: &[(usize, Node, Rect)],
) {
    let moving = selected
        .iter()
        .filter_map(|id| indices.get(*id))
        .filter_map(|index| p.graph.nodes.get(index))
        .fold(Rect::NOTHING, |bounds, node| {
            bounds.union(Rect::from_min_size(
                to_screen(node.position, rect, p.pan, p.zoom),
                node_size(node) * p.zoom,
            ))
        });
    // Reuse the visible-card pass; do not clone nodes, allocate a second card
    // list or compare every selected node with every other node.
    let [x, y] = alignment_guides(
        moving,
        visible_cards
            .iter()
            .filter(|(_, node, bounds)| !selected.contains(&node.id) && rect.intersects(*bounds))
            .map(|(_, _, bounds)| *bounds),
    );
    let stroke = Stroke::new(1.0_f32, theme::teal());
    if let Some(x) = x.filter(|x| *x >= rect.left() && *x <= rect.right()) {
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            stroke,
        );
    }
    if let Some(y) = y.filter(|y| *y >= rect.top() && *y <= rect.bottom()) {
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            stroke,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct InsertionHit {
    pub(super) a: Pos2,
    pub(super) b: Pos2,
    from: NodeId,
    to: NodeId,
    key: &'static str,
    distance: f32,
}

/// Restore the dropped-card insertion from #701 without touching the core wire
/// path. Reuse the renderer's curve distance and its cheap control-hull rejection.
/// Hidden wires and wires already touching the card are not insertion targets.
pub(super) fn nearest_insertion(
    p: &Project,
    indices: &NodeIndices,
    rect: Rect,
    dragged: NodeId,
) -> Option<InsertionHit> {
    let node = p.graph.nodes.get(indices.get(dragged)?)?;
    let centre = to_screen(node.position, rect, p.pan, p.zoom) + node_size(node) * p.zoom / 2.;
    if !rect.contains(centre) {
        return None;
    }
    let mut nearest: Option<InsertionHit> = None;
    let mut display_key = String::new();
    for target in &p.graph.nodes {
        if target.id == dragged {
            continue;
        }
        for (key, &from) in &target.inputs {
            if from == dragged {
                continue;
            }
            let Some((input_index, spec)) = target
                .kind
                .spec()
                .inputs
                .iter()
                .enumerate()
                .find(|(_, spec)| spec.key == key)
            else {
                continue;
            };
            let Some(source) = indices.get(from).and_then(|i| p.graph.nodes.get(i)) else {
                continue;
            };
            let a = output_pos(source, rect, p.pan, p.zoom);
            let b = input_pos(target, input_index, rect, p.pan, p.zoom);
            let Some(distance) = wire_probe_distance(a, b, wire_bounds(a, b), centre) else {
                continue;
            };
            display_key.clear();
            display_key.push_str(nodes::data_tree::WIRE_PREFIX);
            display_key.push_str(spec.key);
            if target.params.get(&display_key).copied() == Some(2.) {
                continue;
            }
            let hit = InsertionHit {
                a,
                b,
                from,
                to: target.id,
                key: spec.key,
                distance,
            };
            if nearest.is_none_or(|old| {
                hit.distance
                    .total_cmp(&old.distance)
                    .then((hit.to, hit.key, hit.from).cmp(&(old.to, old.key, old.from)))
                    .is_lt()
            }) {
                nearest = Some(hit);
            }
        }
    }
    nearest
}

#[derive(Clone, Copy, Debug)]
pub(super) struct InsertionPlan {
    from: NodeId,
    to: NodeId,
    key: &'static str,
    dragged: NodeId,
    input: &'static str,
}

/// Validate only the nearest edge, never jump through a closer incompatible
/// edge. Unlike #701, do not replace an occupied input on the inserted card.
pub(super) fn insertion_plan(
    graph: &Graph,
    indices: &NodeIndices,
    dragged: NodeId,
    hit: InsertionHit,
) -> Result<InsertionPlan, &'static str> {
    let lookup = |id| indices.get(id).and_then(|i| graph.nodes.get(i));
    let (Some(node), Some(source), Some(target)) =
        (lookup(dragged), lookup(hit.from), lookup(hit.to))
    else {
        return Err("ノードが見つかりません。");
    };
    if node.off || node.baked.is_some() || target.baked.is_some() {
        return Err("停止中または固定中のノードには挿入できません。");
    }
    if target.inputs.get(hit.key) != Some(&hit.from) {
        return Err("配線が変更されたため、挿入できません。");
    }
    let Some(target_input) = target.kind.spec().inputs.iter().find(|s| s.key == hit.key) else {
        return Err("接続先の入力が見つかりません。");
    };
    let declared_source = source.kind.spec().output;
    let effective_source =
        ui_polish::wire_output_type_with(hit.from, lookup).unwrap_or(declared_source);
    let declared_output = node.kind.spec().output;
    let effective_output = if node.kind == NodeKind::Reroute {
        effective_source
    } else {
        declared_output
    };
    if !target_input.kind.accepts(declared_output) || !target_input.kind.accepts(effective_output) {
        return Err("挿入するノードの出力型が合いません。");
    }
    let Some(input) = node
        .kind
        .spec()
        .inputs
        .iter()
        .filter(|s| {
            !node.inputs.contains_key(s.key)
                && s.kind.accepts(declared_source)
                && s.kind.accepts(effective_source)
        })
        .min_by_key(|s| {
            if s.kind == effective_source {
                0
            } else if s.kind == DataType::Any {
                2
            } else {
                1
            }
        })
    else {
        return Err("型の合う空き入力がありません。既存の入力は置き換えません。");
    };
    if wire_ancestors(graph, indices, hit.from).contains(&dragged)
        || wire_ancestors(graph, indices, dragged).contains(&hit.to)
    {
        return Err("循環する接続はできません。");
    }
    Ok(InsertionPlan {
        from: hit.from,
        to: hit.to,
        key: hit.key,
        dragged,
        input: input.key,
    })
}

/// Graph::connect is still the authority for invariants. The first edit is
/// rolled back if the second fails; the original downstream edge is preserved.
pub(super) fn commit_insertion(graph: &mut Graph, plan: InsertionPlan) -> Result<(), String> {
    if graph.node(plan.to).and_then(|n| n.inputs.get(plan.key)) != Some(&plan.from)
        || graph
            .node(plan.dragged)
            .is_none_or(|n| n.inputs.contains_key(plan.input))
    {
        return Err("配線が変更されたため、挿入できません。".into());
    }
    graph.connect(plan.from, plan.dragged, plan.input)?;
    if let Err(error) = graph.connect(plan.dragged, plan.to, plan.key) {
        graph.disconnect(plan.dragged, plan.input);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    #[test]
    fn guides_match_edges_centres_and_clear_outside_radius() {
        let moving = rect(20., 30., 40., 20.);
        assert_eq!(
            alignment_guides(moving, [rect(19., 100., 40., 20.)].into_iter()),
            [Some(19.), None]
        );
        assert_eq!(
            alignment_guides(moving, [rect(100., 39., 20., 2.)].into_iter()),
            [None, Some(40.)]
        );
        assert_eq!(
            alignment_guides(moving, [rect(100., 100., 20., 20.)].into_iter()),
            [None, None]
        );
        let ties = [rect(18., 100., 40., 20.), rect(22., 100., 40., 20.)];
        assert_eq!(
            alignment_guides(moving, ties.into_iter()),
            [Some(18.), None]
        );
        assert_eq!(
            alignment_guides(moving, ties.into_iter().rev()),
            [Some(18.), None]
        );
    }

    #[test]
    fn guides_match_group_envelope_and_ten_thousand_cards() {
        let moving = rect(20., 20., 200., 100.).union(rect(280., 130., 100., 100.));
        let mut cards: Vec<_> = (0..9_999)
            .map(|i| rect(1_000. + i as f32 * 10., 1_000., 5., 5.))
            .collect();
        cards.push(rect(377., 1_000., 3., 5.));
        assert_eq!(
            alignment_guides(moving, cards.iter().copied()),
            [Some(380.), None]
        );
        assert_eq!(
            alignment_guides(moving, cards.iter().rev().copied()),
            [Some(380.), None]
        );
    }

    fn fixture() -> (Project, NodeIndices, NodeId, NodeId, NodeId, InsertionHit) {
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [20., 20.]).unwrap();
        let to = graph.add(NodeKind::Reroute, [600., 64.]).unwrap();
        let dragged = graph.add(NodeKind::Reroute, [350., 64.]).unwrap();
        graph.connect(from, to, "value").unwrap();
        let p = Project::new("smart edit", graph);
        let mut indices = NodeIndices::default();
        indices.update(&p.graph.nodes);
        let hit = InsertionHit {
            a: Pos2::ZERO,
            b: Pos2::ZERO,
            from,
            to,
            key: "value",
            distance: 0.,
        };
        (p, indices, from, to, dragged, hit)
    }

    #[test]
    fn insertion_preserves_edge_on_stale_or_occupied_input_and_round_trips() {
        let (mut p, indices, from, to, dragged, hit) = fixture();
        let before = p.graph.clone();
        let plan = insertion_plan(&p.graph, &indices, dragged, hit).unwrap();
        commit_insertion(&mut p.graph, plan).unwrap();
        assert_eq!(p.graph.node(to).unwrap().inputs["value"], dragged);
        assert_eq!(p.graph.node(dragged).unwrap().inputs["value"], from);
        let inserted = p.graph.clone();
        assert!(commit_insertion(&mut p.graph, plan).is_err());
        assert_eq!(p.graph, inserted);
        p.graph = before;
        p.graph.connect(from, dragged, "value").unwrap();
        let occupied = p.graph.clone();
        assert!(insertion_plan(&p.graph, &indices, dragged, hit).is_err());
        assert_eq!(p.graph, occupied);
    }

    #[test]
    fn insertion_refuses_cycle_and_type_mismatch() {
        let (mut p, mut indices, _, to, dragged, hit) = fixture();
        p.graph.connect(to, dragged, "value").unwrap();
        assert!(insertion_plan(&p.graph, &indices, dragged, hit).is_err());
        let curve_only = p.graph.add(NodeKind::CurveLength, [350., 300.]).unwrap();
        indices.update(&p.graph.nodes);
        assert!(insertion_plan(&p.graph, &indices, curve_only, hit).is_err());
    }

    #[test]
    fn insertion_rollback_if_second_connect_rejects() {
        let (mut p, mut indices, _, to, _, hit) = fixture();
        let dragged = p.graph.add(NodeKind::Add, [350., 300.]).unwrap();
        indices.update(&p.graph.nodes);
        let plan = insertion_plan(&p.graph, &indices, dragged, hit).unwrap();
        assert_eq!(plan.input, "a");
        // A concurrent edit after preview creates a downstream dependency
        // on another input. First connect succeeds; second creates a cycle.
        p.graph.connect(to, dragged, "b").unwrap();
        let before = p.graph.clone();
        assert!(p.graph.validate().is_ok());
        assert!(commit_insertion(&mut p.graph, plan).is_err());
        assert_eq!(p.graph, before);
    }

    #[test]
    fn nearest_wire_ties_are_stable_and_hidden_edges_are_ignored() {
        let (mut p, mut indices, from, to, dragged, _) = fixture();
        let duplicate = p.graph.add(NodeKind::Reroute, [600., 64.]).unwrap();
        p.graph.connect(from, duplicate, "value").unwrap();
        p.pan = [0., 0.];
        p.zoom = 1.;
        let viewport = rect(0., 0., 900., 550.);
        let a = output_pos(p.graph.node(from).unwrap(), viewport, p.pan, p.zoom);
        let b = input_pos(p.graph.node(to).unwrap(), 0, viewport, p.pan, p.zoom);
        let mid = a.lerp(b, 0.5);
        p.graph.node_mut(dragged).unwrap().position = [mid.x - DOT_W / 2., mid.y - DOT_H / 2.];
        indices.update(&p.graph.nodes);
        assert_eq!(
            nearest_insertion(&p, &indices, viewport, dragged)
                .unwrap()
                .to,
            to
        );
        p.graph.nodes.reverse();
        indices.update(&p.graph.nodes);
        assert_eq!(
            nearest_insertion(&p, &indices, viewport, dragged)
                .unwrap()
                .to,
            to
        );
        p.graph
            .node_mut(to)
            .unwrap()
            .params
            .insert(format!("{}value", nodes::data_tree::WIRE_PREFIX), 2.);
        assert_eq!(
            nearest_insertion(&p, &indices, viewport, dragged)
                .unwrap()
                .to,
            duplicate
        );
    }

    #[test]
    fn sparse_layer_aligns_actual_ports_without_moving_edges_or_overlapping_cards() {
        let mut graph = Graph::default();
        let mut sources = Vec::new();
        for i in 0..5 {
            sources.push(graph.add(NodeKind::Number, [0., i as f32 * 200.]).unwrap());
        }
        let child = graph.add(NodeKind::Add, [400., 0.]).unwrap();
        graph.connect(sources[4], child, "a").unwrap();
        let mut p = Project::new("port-aware layout", graph);
        let before = p.graph.clone();
        GraphCanvas::default().auto_arrange(&mut p);
        let root = p.graph.node(sources[4]).unwrap();
        let child = p.graph.node(child).unwrap();
        // Number has one input row (98-unit card), output at offset 85.
        // Add input a is at offset 57. Root top is 30 + 4*(98+45).
        assert_eq!(root.position[1], 602.);
        assert_eq!(child.position[1], 630.);
        assert_eq!(child.position[0], 315.);
        for pair in sources.windows(2) {
            let a = p.graph.node(pair[0]).unwrap();
            let b = p.graph.node(pair[1]).unwrap();
            assert!(a.position[1] + height(a) < b.position[1]);
        }
        for (a, b) in p.graph.nodes.iter().zip(before.nodes.iter()) {
            assert_eq!(a.inputs, b.inputs);
        }
    }

    #[test]
    fn selection_layout_is_local_and_rejects_stationary_collision() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [100., 200.]).unwrap();
        let target = graph.add(NodeKind::Add, [140., 400.]).unwrap();
        let external = graph.add(NodeKind::Number, [-500., -500.]).unwrap();
        graph.connect(source, target, "a").unwrap();
        graph.connect(external, target, "b").unwrap();
        let mut p = Project::new("local layout", graph);
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([source, target]);
        let before = p.graph.clone();
        canvas.auto_arrange_selected(&mut p).unwrap();
        assert_eq!(p.graph.node(source).unwrap().position, [100., 200.]);
        assert_eq!(p.graph.node(target).unwrap().position, [385., 228.]);
        assert_eq!(p.graph.node(external), before.node(external));
        assert_eq!(
            p.graph.node(target).unwrap().inputs,
            before.node(target).unwrap().inputs
        );
        assert!(canvas.fit_selection_requested);

        p.graph = before;
        p.graph.node_mut(external).unwrap().position = [390., 230.];
        let obstructed = p.graph.clone();
        assert!(canvas.auto_arrange_selected(&mut p).is_err());
        assert_eq!(p.graph, obstructed);
    }

    #[test]
    fn local_layout_collision_search_checks_later_wider_card_in_column() {
        let mut graph = Graph::default();
        let narrow = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        let wide = graph.add(NodeKind::Number, [0., 100.]).unwrap();
        graph.add(NodeKind::Add, [100., 10.]).unwrap();
        let selected = BTreeSet::from([narrow, wide]);
        let mut positions = vec![[0., 0.], [0., 100.], [0., 0.]];
        assert!(anchor_selected_layout(&graph, &selected, &[0, 1], &mut positions).is_err());
    }

    fn large_graph() -> (Project, NodeIndices, NodeId) {
        let mut graph = Graph::default();
        for i in 0..4_999 {
            let x = (i % 100) as f32 * 300.;
            let y = (i / 100) as f32 * 120.;
            let source = graph.add(NodeKind::Number, [x, y]).unwrap();
            let sink = graph.add(NodeKind::Reroute, [x + 260., y + 44.]).unwrap();
            // Construct the acyclic fixture directly, avoiding thousands of
            // unrelated topological validations during benchmark setup.
            graph
                .node_mut(sink)
                .unwrap()
                .inputs
                .insert("value".into(), source);
        }
        graph.add(NodeKind::Number, [20., 8_000.]).unwrap();
        let dragged = graph.add(NodeKind::Reroute, [238., 44.]).unwrap();
        let mut p = Project::new("10k smart editing", graph);
        p.zoom = 0.5;
        p.pan = [0., 0.];
        let mut indices = NodeIndices::default();
        indices.update(&p.graph.nodes);
        (p, indices, dragged)
    }

    #[test]
    fn layout_and_insertion_lookup_keep_ten_thousand_node_fixture_intact() {
        let (mut p, indices, dragged) = large_graph();
        let viewport = rect(0., 0., 1280., 720.);
        assert_eq!(p.graph.nodes.len(), 10_000);
        let before = p.graph.clone();
        let _ = nearest_insertion(&p, &indices, viewport, dragged);
        assert_eq!(p.graph, before);
        GraphCanvas::default().auto_arrange(&mut p);
        assert!(p.graph.topological_order().is_ok());
        for (new, old) in p.graph.nodes.iter().zip(&before.nodes) {
            assert_eq!(new.id, old.id);
            assert_eq!(new.inputs, old.inputs);
            assert!(new.position.iter().all(|v| v.is_finite() && v.abs() <= 1e6));
        }
    }

    #[test]
    fn selected_layout_on_ten_thousand_node_document_preserves_outside_cards() {
        let (mut p, _, _) = large_graph();
        let mut canvas = GraphCanvas::default();
        // Arrange a sparse subset far from the unselected cards.
        for (i, node) in p.graph.nodes.iter_mut().take(200).enumerate() {
            canvas.selected.insert(node.id);
            node.position = [100_000., 100_000. + i as f32 * 300.];
        }
        let before = p.graph.clone();
        canvas.auto_arrange_selected(&mut p).unwrap();
        for (new, old) in p.graph.nodes.iter().zip(&before.nodes) {
            assert_eq!(new.inputs, old.inputs);
            if !canvas.selected.contains(&new.id) {
                assert_eq!(new, old);
            }
        }
        let arranged = p.graph.clone();
        p.graph = before;
        p.graph.nodes.reverse();
        canvas.auto_arrange_selected(&mut p).unwrap();
        for node in &p.graph.nodes {
            assert_eq!(Some(node), arranged.node(node.id));
        }
    }

    #[test]
    #[ignore = "manual release CPU microbenchmark; not a GPU or GUI FPS measurement"]
    fn benchmark_smart_edit_10000() {
        let (p, indices, dragged) = large_graph();
        let viewport = rect(0., 0., 1280., 720.);
        let cards: Vec<_> = p
            .graph
            .nodes
            .iter()
            .map(|n| rect(n.position[0], n.position[1], 218., 70.))
            .collect();
        let mut times = Vec::with_capacity(100);
        for i in 0..110 {
            let start = Instant::now();
            std::hint::black_box(alignment_guides(
                rect(i as f32, 20., 218., 70.),
                cards.iter().copied(),
            ));
            std::hint::black_box(nearest_insertion(&p, &indices, viewport, dragged));
            if i >= 10 {
                times.push(start.elapsed().as_secs_f64() * 1_000.);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "10k nodes, 4999 wires; guide scan + insertion hit-test CPU ms p50={:.3} p95={:.3} p99={:.3}",
            times[49], times[94], times[98]
        );
        let mut layout = p.clone();
        let start = Instant::now();
        GraphCanvas::default().auto_arrange(&mut layout);
        println!(
            "10k auto-layout CPU ms={:.3}",
            start.elapsed().as_secs_f64() * 1_000.
        );
    }
}
