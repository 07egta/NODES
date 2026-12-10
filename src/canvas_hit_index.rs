//! Broad phase for existing card and input-socket hit tests. Screen-space
//! predicates remain authoritative; no rendering or egui widget order changes.
use super::{
    DataType, Node, NodeId, NodeKind, Pos2, Project, Rect, WireTarget, card_contains,
    nearest_wire_target, nearest_wire_target_in, node_size,
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct HitIndex {
    layout: Vec<([f32; 2], NodeKind)>,
    orders: [Vec<usize>; 2],
    max_size: [f32; 2],
    usable: bool,
    current: bool,
}

impl HitIndex {
    /// Graph positions/kinds can change outside the canvas (undo/import) or
    /// during group dragging. Validate lazily, once per unchanged frame phase.
    pub(super) fn begin_frame(&mut self) {
        self.current = false;
    }

    fn refresh(&mut self, nodes: &[Node]) {
        if self.current {
            return;
        }
        self.current = true;
        if self.layout.len() == nodes.len()
            && self
                .layout
                .iter()
                .zip(nodes)
                .all(|(entry, node)| *entry == (node.position, node.kind))
        {
            return;
        }
        self.layout.clear();
        self.layout
            .extend(nodes.iter().map(|node| (node.position, node.kind)));
        self.usable = self
            .layout
            .iter()
            .all(|(position, _)| position.iter().all(|v| v.is_finite()));
        self.max_size = [0.; 2];
        for order in &mut self.orders {
            order.clear();
        }
        if !self.usable {
            return;
        }
        for node in nodes {
            let size = node_size(node);
            self.max_size[0] = self.max_size[0].max(size.x);
            self.max_size[1] = self.max_size[1].max(size.y);
        }
        for (axis, order) in self.orders.iter_mut().enumerate() {
            order.extend(0..nodes.len());
            order.sort_unstable_by(|&a, &b| {
                self.layout[a].0[axis]
                    .total_cmp(&self.layout[b].0[axis])
                    .then_with(|| a.cmp(&b))
            });
        }
    }

    /// Use the exact forward f32 transform (not an inverse with rounding
    /// error). Positive zoom makes each sorted axis monotonic. The maximum
    /// card extent and original screen margin conservatively bound all cards.
    /// Choose the shorter slice; exact rectangle/port tests reject extras.
    fn candidates(
        &mut self,
        p: &Project,
        rect: Rect,
        point: Pos2,
        margin: f32,
    ) -> Option<&[usize]> {
        self.refresh(&p.graph.nodes);
        let origin = [rect.min.x, rect.min.y];
        let point = [point.x, point.y];
        let zoom = p.zoom;
        if !self.usable
            || !zoom.is_finite()
            || zoom <= 0.
            || !margin.is_finite()
            || margin < 0.
            || !origin
                .iter()
                .chain(p.pan.iter())
                .chain(point.iter())
                .all(|v| v.is_finite())
        {
            return None;
        }
        let orders = &self.orders;
        let layout = &self.layout;
        let max_size = self.max_size;
        let range = |axis: usize| {
            let order = &orders[axis];
            let screen = |index: usize| origin[axis] + (layout[index].0[axis] * zoom + p.pan[axis]);
            let extent = max_size[axis] * zoom;
            if !extent.is_finite()
                || order.first().is_some_and(|&i| !screen(i).is_finite())
                || order.last().is_some_and(|&i| !screen(i).is_finite())
            {
                return None;
            }
            let start = order.partition_point(|&i| screen(i) + extent + margin < point[axis]);
            let end = order.partition_point(|&i| screen(i) - margin <= point[axis]);
            order.get(start..end)
        };
        let x = range(0)?;
        let y = range(1)?;
        Some(if x.len() <= y.len() { x } else { y })
    }

    pub(super) fn over_card(&mut self, p: &Project, rect: Rect, point: Pos2) -> bool {
        match self.candidates(p, rect, point, 12.) {
            Some(indices) => indices
                .iter()
                .any(|&i| card_contains(p, rect, point, &p.graph.nodes[i])),
            None => super::point_over_card(p, rect, point),
        }
    }

    pub(super) fn wire_target(
        &mut self,
        p: &Project,
        rect: Rect,
        point: Pos2,
        source: DataType,
        blocked: &BTreeSet<NodeId>,
    ) -> Option<WireTarget> {
        if !rect.contains(point) {
            return None;
        }
        let margin = (12. * p.zoom).max(16.);
        match self.candidates(p, rect, point, margin) {
            Some(indices) => nearest_wire_target_in(
                p,
                rect,
                point,
                source,
                blocked,
                indices.iter().map(|&i| &p.graph.nodes[i]),
            ),
            None => nearest_wire_target(p, rect, point, source, blocked),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{WireStatus, input_pos, point_over_card, to_screen};
    use eframe::egui;
    use nodes::model::Graph;
    use std::{hint::black_box, time::Instant};

    fn screen() -> Rect {
        Rect::from_min_size(egui::pos2(13., 17.), egui::vec2(1280., 800.))
    }

    fn grid(count: usize, columns: usize) -> Project {
        let mut graph = Graph::default();
        graph.add(NodeKind::Add, [0., 0.]).unwrap();
        graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        let add = graph.nodes[0].clone();
        let relay = graph.nodes[1].clone();
        graph.nodes = (0..count)
            .map(|i| {
                let mut n = if i % 7 == 0 {
                    relay.clone()
                } else {
                    add.clone()
                };
                n.id = i as NodeId;
                n.position = [(i % columns) as f32 * 300., (i / columns) as f32 * 180.];
                n
            })
            .collect();
        graph.next_id = count as NodeId;
        Project::new("hit index", graph)
    }

    fn signature(t: Option<WireTarget>) -> Option<(NodeId, &'static str, Pos2, WireStatus, bool)> {
        t.map(|t| (t.node, t.key, t.position, t.status, t.linked))
    }

    fn compare(index: &mut HitIndex, p: &Project, rect: Rect, point: Pos2) {
        assert_eq!(
            index.over_card(p, rect, point),
            point_over_card(p, rect, point),
            "card: {point:?}, zoom={}",
            p.zoom
        );
        let blocked = BTreeSet::from([1]);
        for source in [DataType::Number, DataType::Mesh] {
            assert_eq!(
                signature(index.wire_target(p, rect, point, source, &blocked)),
                signature(nearest_wire_target(p, rect, point, source, &blocked)),
                "socket: {point:?}, zoom={}",
                p.zoom
            );
        }
    }

    #[test]
    fn indexed_hits_match_scalar_10000() {
        let mut p = grid(10_000, 100);
        let rect = screen();
        let mut index = HitIndex::default();
        for zoom in [0.15, 0.3, 0.5, 1., 2., 3.] {
            p.zoom = zoom;
            for sample in 0..24 {
                let i = (sample * 431 + 1) % p.graph.nodes.len();
                let node = &p.graph.nodes[i];
                p.pan = [
                    200. - node.position[0] * zoom,
                    150. - node.position[1] * zoom,
                ];
                index.begin_frame();
                let corner = to_screen(node.position, rect, p.pan, zoom);
                for point in [
                    corner - egui::vec2(12., 12.),
                    corner - egui::vec2(12.01, 12.),
                    corner,
                    corner + egui::vec2(90., 80.) * zoom,
                    rect.min,
                    rect.max,
                    rect.max + egui::vec2(1., 0.),
                ] {
                    compare(&mut index, &p, rect, point);
                }
                for port in 0..node.kind.spec().inputs.len() {
                    let at = input_pos(node, port, rect, p.pan, zoom);
                    compare(&mut index, &p, rect, at);
                    compare(&mut index, &p, rect, at + egui::vec2(16., 0.));
                }
                let candidates = index
                    .candidates(&p, rect, corner, (12. * zoom).max(16.))
                    .unwrap();
                assert!(candidates.len() < 400, "sparse grid broad phase");
            }
        }
    }

    #[test]
    fn overlap_edits_and_invalid_camera_keep_scalar_contract() {
        let mut p = grid(3, 3);
        p.zoom = 1.;
        p.pan = [80., 80.];
        p.graph.nodes[0].kind = NodeKind::Add;
        p.graph.nodes[1].position = [0., 0.];
        p.graph.nodes[2].position = [2., 0.];
        let rect = screen();
        let mut index = HitIndex::default();
        let point = input_pos(&p.graph.nodes[0], 1, rect, p.pan, p.zoom);
        compare(&mut index, &p, rect, point);
        let blocked = BTreeSet::new();
        let picked = index
            .wire_target(&p, rect, point, DataType::Number, &blocked)
            .unwrap();
        assert_eq!(picked.node, 0);
        assert_eq!(picked.key, NodeKind::Add.spec().inputs[1].key);
        assert!(!picked.linked);

        // Connection/compatibility changes do not affect layout, but must
        // be read from the live node rather than from the cached snapshot.
        p.graph.nodes[0].inputs.insert(picked.key.into(), 2);
        let linked = index
            .wire_target(&p, rect, point, DataType::Number, &BTreeSet::from([0]))
            .unwrap();
        assert_eq!(linked.node, 0);
        assert_eq!(linked.status, WireStatus::Cycle);
        assert!(linked.linked);
        p.graph.nodes[0].inputs.remove(picked.key);

        // Reorder overlapping cards without changing their stable-ID priority.
        p.graph.nodes.reverse();
        index.begin_frame();
        compare(&mut index, &p, rect, point);
        assert_eq!(
            index
                .wire_target(&p, rect, point, DataType::Number, &blocked)
                .unwrap()
                .node,
            0
        );

        // Group movement can happen between gesture queries in one frame.
        for node in &mut p.graph.nodes {
            node.position = [400., 300.];
        }
        index.begin_frame();
        compare(&mut index, &p, rect, point);
        assert!(!index.over_card(&p, rect, point));
        let moved = input_pos(&p.graph.nodes[0], 0, rect, p.pan, p.zoom);
        compare(&mut index, &p, rect, moved);
        assert!(index.over_card(&p, rect, moved));

        p.graph.nodes.truncate(1);
        index.begin_frame();
        compare(&mut index, &p, rect, moved);
        p.graph.nodes[0].kind = NodeKind::Reroute;
        index.begin_frame();
        compare(&mut index, &p, rect, moved);
        p.zoom = 0.;
        index.begin_frame();
        assert!(index.candidates(&p, rect, point, 12.).is_none());
        compare(&mut index, &p, rect, point);
    }

    #[test]
    fn forward_transform_preserves_large_coordinate_boundary() {
        let mut p = grid(2, 2);
        let mut index = HitIndex::default();
        let rect = screen();
        p.graph.nodes[0].position = [999_999., -999_999.];
        p.graph.nodes[1].position = [999_997., -999_997.];
        for zoom in [0.3, 1., 2.7] {
            p.zoom = zoom;
            p.pan = [-999_999. * zoom + 200., 999_999. * zoom + 200.];
            index.begin_frame();
            let min = to_screen(p.graph.nodes[0].position, rect, p.pan, zoom);
            for delta in [-12.01, -12., -11.99, 0., 12.] {
                compare(&mut index, &p, rect, min + egui::vec2(delta, delta));
            }
        }
    }

    /// cargo test --release --locked --bin NODES benchmark_canvas_hit_queries -- --ignored --nocapture
    #[test]
    #[ignore = "manual CPU query benchmark; not full-frame FPS"]
    fn benchmark_canvas_hit_queries() {
        let rect = screen();
        let blocked = BTreeSet::new();
        for (count, columns) in [(1_000, 40), (10_000, 100)] {
            let mut p = grid(count, columns);
            for zoom in [0.3, 1., 2.] {
                p.zoom = zoom;
                let mut index = HitIndex::default();
                let mut scalar = Vec::new();
                let mut indexed = Vec::new();
                let mut warm = Vec::new();
                let mut cards_scalar = Vec::new();
                let mut cards_indexed = Vec::new();
                let mut card_index = HitIndex::default();
                let mut candidate_count = 0;
                for sample in 0..220 {
                    let node = &p.graph.nodes[(sample * 431 + 1) % count];
                    p.pan = [
                        200. - node.position[0] * zoom,
                        150. - node.position[1] * zoom,
                    ];
                    let point = input_pos(node, 0, rect, p.pan, zoom);
                    let point = if sample % 2 == 0 {
                        point
                    } else {
                        point + egui::vec2(65., 130.)
                    };
                    let started = Instant::now();
                    let old = signature(black_box(nearest_wire_target(
                        black_box(&p),
                        rect,
                        point,
                        DataType::Number,
                        &blocked,
                    )));
                    let old_time = started.elapsed();
                    // Include lazy layout validation in the per-frame timing.
                    index.begin_frame();
                    let started = Instant::now();
                    let new = signature(black_box(index.wire_target(
                        black_box(&p),
                        rect,
                        point,
                        DataType::Number,
                        &blocked,
                    )));
                    let new_time = started.elapsed();
                    assert_eq!(old, new);
                    let started = Instant::now();
                    let _ =
                        black_box(index.wire_target(&p, rect, point, DataType::Number, &blocked));
                    let warm_time = started.elapsed();

                    let started = Instant::now();
                    let old_card = black_box(point_over_card(black_box(&p), rect, point));
                    let old_card_time = started.elapsed();
                    card_index.begin_frame();
                    let started = Instant::now();
                    let new_card = black_box(card_index.over_card(black_box(&p), rect, point));
                    let new_card_time = started.elapsed();
                    assert_eq!(old_card, new_card);
                    if sample >= 20 {
                        scalar.push(old_time.as_secs_f64() * 1e6);
                        indexed.push(new_time.as_secs_f64() * 1e6);
                        warm.push(warm_time.as_secs_f64() * 1e6);
                        cards_scalar.push(old_card_time.as_secs_f64() * 1e6);
                        cards_indexed.push(new_card_time.as_secs_f64() * 1e6);
                        candidate_count += index
                            .candidates(&p, rect, point, (12. * zoom).max(16.))
                            .unwrap()
                            .len();
                    }
                }
                for times in [
                    &mut scalar,
                    &mut indexed,
                    &mut warm,
                    &mut cards_scalar,
                    &mut cards_indexed,
                ] {
                    times.sort_unstable_by(f64::total_cmp);
                }
                println!(
                    "nodes={count} zoom={zoom} scalar_p50_us={:.2} scalar_p95_us={:.2} indexed_frame_p50_us={:.2} indexed_frame_p95_us={:.2} indexed_warm_p50_us={:.2} indexed_warm_p95_us={:.2} avg_candidates={:.1}",
                    scalar[100],
                    scalar[189],
                    indexed[100],
                    indexed[189],
                    warm[100],
                    warm[189],
                    candidate_count as f64 / 200.
                );
                println!(
                    "card nodes={count} zoom={zoom} scalar_p50_us={:.2} scalar_p95_us={:.2} indexed_frame_p50_us={:.2} indexed_frame_p95_us={:.2}",
                    cards_scalar[100], cards_scalar[189], cards_indexed[100], cards_indexed[189]
                );
            }
        }
    }
}
