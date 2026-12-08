//! Conservative broad phase for canvas pointer queries only.
//!
//! Graph nodes are publicly mutable; validate the position/kind/order snapshot
//! lazily once per query-bearing frame (and after in-frame group movement).
//! Pan/zoom never rebuild the sorted world-space anchors. The exact legacy
//! screen-space rectangles and socket distances remain the narrow phase.

use super::{
    DataType, NodeId, NodeKind, Pos2, Project, Rect, WireTarget, card_contains, nearest_wire_target,
    nearest_wire_target_in, node_size, point_over_card,
};
use nodes::model::Node;
use std::{collections::BTreeSet, ops::Range};

const MIN_INDEXED_NODES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    id: NodeId,
    kind: NodeKind,
    position: [u32; 2],
}

impl From<&Node> for LayoutKey {
    fn from(node: &Node) -> Self {
        Self {
            id: node.id,
            kind: node.kind,
            position: node.position.map(f32::to_bits),
        }
    }
}

#[derive(Default)]
pub(super) struct HitIndex {
    layout: Vec<LayoutKey>,
    axes: [Vec<usize>; 2],
    max_extent: [f32; 2],
    finite: bool,
    validated: bool,
}

impl HitIndex {
    pub(super) fn invalidate_validation(&mut self) {
        self.validated = false;
    }

    fn validate(&mut self, nodes: &[Node]) {
        if self.validated {
            return;
        }
        self.validated = true;
        if self.layout.len() == nodes.len()
            && self
                .layout
                .iter()
                .copied()
                .eq(nodes.iter().map(LayoutKey::from))
        {
            return;
        }
        self.layout.clear();
        self.layout.extend(nodes.iter().map(LayoutKey::from));
        self.finite = nodes
            .iter()
            .all(|node| node.position.iter().all(|value| value.is_finite()));
        self.max_extent = [0.; 2];
        for axis in &mut self.axes {
            axis.clear();
        }
        if !self.finite {
            return;
        }
        for node in nodes {
            let size = node_size(node);
            self.max_extent[0] = self.max_extent[0].max(size.x);
            self.max_extent[1] = self.max_extent[1].max(size.y);
        }
        for (axis, indices) in self.axes.iter_mut().enumerate() {
            indices.extend(0..nodes.len());
            indices.sort_unstable_by(|&a, &b| {
                nodes[a].position[axis]
                    .total_cmp(&nodes[b].position[axis])
                    .then_with(|| a.cmp(&b))
            });
        }
    }

    fn axis_range(
        &self,
        p: &Project,
        rect: Rect,
        point: Pos2,
        padding: f32,
        axis: usize,
    ) -> Range<usize> {
        let (origin, pointer) = if axis == 0 {
            (rect.min.x, point.x)
        } else {
            (rect.min.y, point.y)
        };
        let screen_extent = self.max_extent[axis] * p.zoom;
        // Search using the same forward f32 operations as to_screen and
        // Rect::from_min_size().expand(). An inverse world transform could
        // lose candidates at rounded boundaries, especially after large pans.
        let screen_start = |index: usize| {
            origin + (p.graph.nodes[index].position[axis] * p.zoom + p.pan[axis])
        };
        let indices = &self.axes[axis];
        let lo = indices.partition_point(|&i| screen_start(i) + screen_extent + padding < pointer);
        let hi = indices.partition_point(|&i| screen_start(i) - padding <= pointer);
        lo..hi
    }

    /// None requests the scalar path (small graph or non-finite transform).
    /// Some is a conservative candidate slice, never an exact hit result.
    fn candidates(
        &mut self,
        p: &Project,
        rect: Rect,
        point: Pos2,
        padding: f32,
    ) -> Option<&[usize]> {
        if p.graph.nodes.len() < MIN_INDEXED_NODES
            || !p.zoom.is_finite()
            || p.zoom <= 0.
            || !p.pan.iter().all(|value| value.is_finite())
            || ![rect.min.x, rect.min.y, point.x, point.y, padding]
                .iter()
                .all(|value| value.is_finite())
            || padding < 0.
        {
            return None;
        }
        self.validate(&p.graph.nodes);
        if !self.finite
            || !self
                .max_extent
                .iter()
                .all(|size| (size * p.zoom).is_finite())
        {
            return None;
        }
        let x = self.axis_range(p, rect, point, padding, 0);
        let y = self.axis_range(p, rect, point, padding, 1);
        if x.len() <= y.len() {
            self.axes[0].get(x)
        } else {
            self.axes[1].get(y)
        }
    }

    pub(super) fn over_card(&mut self, p: &Project, rect: Rect, point: Pos2, padding: f32) -> bool {
        if let Some(indices) = self.candidates(p, rect, point, padding) {
            card_contains(
                p,
                rect,
                point,
                padding,
                indices.iter().map(|&i| &p.graph.nodes[i]),
            )
        } else if padding == 12. {
            point_over_card(p, rect, point)
        } else {
            card_contains(p, rect, point, padding, p.graph.nodes.iter())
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
        let radius = (12. * p.zoom).max(16.);
        if let Some(indices) = self.candidates(p, rect, point, radius) {
            // The legacy distance and (node ID, input key) tie break are
            // independent of candidate order for valid (unique-ID) graphs.
            nearest_wire_target_in(
                p,
                rect,
                point,
                source,
                blocked,
                indices.iter().map(|&i| &p.graph.nodes[i]),
            )
        } else {
            nearest_wire_target(p, rect, point, source, blocked)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{WireStatus, input_pos, to_screen};
    use eframe::egui::{pos2, vec2};
    use nodes::model::Graph;
    use std::{hint::black_box, time::Instant};

    fn fixture(count: usize, columns: usize) -> Project {
        let mut graph = Graph::default();
        for kind in [NodeKind::Number, NodeKind::Add, NodeKind::Reroute] {
            graph.add(kind, [0., 0.]).unwrap();
        }
        let templates = graph.nodes.clone();
        graph.nodes = (0..count)
            .map(|i| {
                let mut node = templates[i % templates.len()].clone();
                node.id = i as NodeId;
                node.position = [(i % columns) as f32 * 300., (i / columns) as f32 * 165.];
                node
            })
            .collect();
        graph.next_id = count as NodeId;
        let mut p = Project::new("pointer hit fixture", graph);
        p.pan = [0., 0.];
        p.zoom = 1.;
        p
    }

    fn rect() -> Rect {
        Rect::from_min_size(pos2(17., 31.), vec2(40_000., 40_000.))
    }

    type TargetKey = (NodeId, &'static str, Pos2, WireStatus, bool);

    fn target_key(target: Option<WireTarget>) -> Option<TargetKey> {
        target.map(|t| (t.node, t.key, t.position, t.status, t.linked))
    }

    fn compare(index: &mut HitIndex, p: &Project, rect: Rect, point: Pos2) {
        for padding in [0., 12.] {
            assert_eq!(
                index.over_card(p, rect, point, padding),
                card_contains(p, rect, point, padding, p.graph.nodes.iter()),
                "point={point:?}, zoom={}, padding={padding}",
                p.zoom,
            );
        }
        let blocked = BTreeSet::from([1, 2]);
        for source in [DataType::Number, DataType::Mesh] {
            assert_eq!(
                target_key(index.wire_target(p, rect, point, source, &blocked)),
                target_key(nearest_wire_target(p, rect, point, source, &blocked)),
                "point={point:?}, zoom={}",
                p.zoom,
            );
        }
    }

    #[test]
    fn mixed_cards_and_ports_match_scalar_at_zoom_pan_and_boundaries() {
        let mut p = fixture(1_000, 32);
        let mut index = HitIndex::default();
        let clip = rect();
        for (zoom, pan) in [
            (0.1, [0., 0.]),
            (0.5, [-40., 19.]),
            (1., [12., -18.]),
            (2.5, [-13., 20.]),
            (1., [-10_000_000., 10_000_000.]),
        ] {
            p.zoom = zoom;
            p.pan = pan;
            index.invalidate_validation();
            for node in p.graph.nodes.iter().step_by(37) {
                let anchor = to_screen(node.position, clip, p.pan, p.zoom);
                let size = node_size(node) * p.zoom;
                for point in [
                    anchor - vec2(12., 12.),
                    anchor,
                    anchor + size,
                    anchor + size + vec2(12., 12.),
                    anchor + size + vec2(12.01, 12.01),
                ] {
                    compare(&mut index, &p, clip, point);
                }
                for port in 0..node.kind.spec().inputs.len() {
                    let pos = input_pos(node, port, clip, p.pan, p.zoom);
                    compare(&mut index, &p, clip, pos);
                    compare(
                        &mut index,
                        &p,
                        clip,
                        pos + vec2((12. * zoom).max(16.), 0.),
                    );
                }
            }
            compare(&mut index, &p, clip, clip.min - vec2(1., 1.));
            compare(&mut index, &p, clip, clip.max);
        }
    }

    #[test]
    fn moved_reordered_retyped_and_overlapping_nodes_keep_exact_hits() {
        let mut p = fixture(100, 10);
        let mut index = HitIndex::default();
        let clip = rect();
        let old = input_pos(&p.graph.nodes[1], 0, clip, p.pan, p.zoom);
        compare(&mut index, &p, clip, old);
        p.graph.nodes[1].position = [8_000., 8_000.];
        // Same-frame group drag invalidates the earlier occupancy snapshot.
        index.invalidate_validation();
        compare(&mut index, &p, clip, old);
        let new = input_pos(&p.graph.nodes[1], 0, clip, p.pan, p.zoom);
        compare(&mut index, &p, clip, new);

        // Two equal-distance Add inputs with different IDs. Invalid (cycle)
        // lower-ID socket must still win; reversing storage must not change it.
        p.graph.nodes[2].kind = NodeKind::Add;
        p.graph.nodes[2].position = p.graph.nodes[1].position;
        p.graph.nodes[2].inputs.insert("a".into(), 0);
        index.invalidate_validation();
        let blocked = BTreeSet::from([1]);
        let first = index
            .wire_target(&p, clip, new, DataType::Number, &blocked)
            .unwrap();
        assert_eq!(
            (first.node, first.key, first.status),
            (1, "a", WireStatus::Cycle)
        );
        p.graph.nodes.reverse();
        index.invalidate_validation();
        assert_eq!(
            target_key(index.wire_target(&p, clip, new, DataType::Number, &blocked)),
            target_key(nearest_wire_target(&p, clip, new, DataType::Number, &blocked)),
        );
        compare(&mut index, &p, clip, new);
        p.graph.nodes.retain(|n| n.id != 1);
        index.invalidate_validation();
        let hit = index
            .wire_target(&p, clip, new, DataType::Number, &blocked)
            .unwrap();
        assert_eq!((hit.node, hit.key, hit.linked), (2, "a", true));

        // A replacement can have the same number/order of IDs and new positions.
        p.graph.nodes[0].position = [8_000., 8_000.];
        index.invalidate_validation();
        compare(&mut index, &p, clip, new);
    }

    #[test]
    fn small_or_nonfinite_input_uses_scalar_fallback() {
        let clip = rect();
        let point = pos2(30., 35.);
        let mut index = HitIndex::default();
        let mut p = fixture(10, 10);
        assert!(index.candidates(&p, clip, point, 12.).is_none());
        compare(&mut index, &p, clip, point);
        p = fixture(100, 10);
        p.graph.nodes[0].position[0] = f32::NAN;
        index.invalidate_validation();
        assert!(index.candidates(&p, clip, point, 12.).is_none());
        compare(&mut index, &p, clip, point);
        p.graph.nodes[0].position[0] = 0.;
        p.zoom = 0.;
        index.invalidate_validation();
        assert!(index.candidates(&p, clip, point, 12.).is_none());
        compare(&mut index, &p, clip, point);
    }

    fn query_points(p: &Project, clip: Rect) -> Vec<Pos2> {
        (0..256)
            .map(|i| {
                let node = &p.graph.nodes[(i * 97) % p.graph.nodes.len()];
                to_screen(node.position, clip, p.pan, p.zoom)
                    + if i % 2 == 0 {
                        vec2(0., 57.)
                    } else {
                        vec2(250., 150.)
                    }
            })
            .collect()
    }

    #[test]
    fn large_grid_reduces_candidate_work_without_changing_results() {
        for (count, columns) in [(1_000, 32), (10_000, 100)] {
            let p = fixture(count, columns);
            let clip = rect();
            let mut index = HitIndex::default();
            let points = query_points(&p, clip);
            let candidates: usize = points
                .iter()
                .map(|&point| index.candidates(&p, clip, point, 16.).unwrap().len())
                .sum();
            assert!(candidates < points.len() * count / 10);
            for point in points {
                compare(&mut index, &p, clip, point);
            }
        }
    }

    /// Run:
    /// cargo test --release --locked --bin NODES benchmark_pointer_hit_index -- --ignored --nocapture
    #[test]
    #[ignore = "manual release benchmark of pointer queries, not full canvas frames"]
    fn benchmark_pointer_hit_index() {
        for (count, columns) in [(100, 10), (1_000, 32), (10_000, 100)] {
            let p = fixture(count, columns);
            let clip = rect();
            let points = query_points(&p, clip);
            let blocked = BTreeSet::new();
            let source = DataType::Number;
            let mut index = HitIndex::default();
            for &point in &points {
                assert_eq!(
                    target_key(index.wire_target(&p, clip, point, source, &blocked)),
                    target_key(nearest_wire_target(&p, clip, point, source, &blocked)),
                );
            }
            let candidates: usize = points
                .iter()
                .map(|&point| index.candidates(&p, clip, point, 16.).unwrap().len())
                .sum();
            let rounds = 8;
            let started = Instant::now();
            for _ in 0..rounds {
                for &point in &points {
                    let _ = black_box(nearest_wire_target(&p, clip, point, source, &blocked));
                }
            }
            let scalar = started.elapsed().as_secs_f64();
            let started = Instant::now();
            for _ in 0..rounds {
                for &point in &points {
                    let _ = black_box(index.wire_target(&p, clip, point, source, &blocked));
                }
            }
            let cached = started.elapsed().as_secs_f64();
            let started = Instant::now();
            for _ in 0..rounds {
                for &point in &points {
                    index.invalidate_validation();
                    let _ = black_box(index.wire_target(&p, clip, point, source, &blocked));
                }
            }
            let validated = started.elapsed().as_secs_f64();
            let queries = (rounds * points.len()) as f64;
            println!(
                "nodes={count} queries={queries} scalar_us={:.3} cached_us={:.3} validated_us={:.3} candidates_per_query={:.2} scalar_nodes_per_query={count}",
                scalar * 1e6 / queries,
                cached * 1e6 / queries,
                validated * 1e6 / queries,
                candidates as f64 / points.len() as f64,
            );
        }
    }
}
