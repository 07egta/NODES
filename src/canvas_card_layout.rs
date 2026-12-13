//! Cached world-space card geometry. The wire renderer and hit tests retain
//! their existing paths; this index is used only for card enumeration.
use super::{node_size, to_screen};
use eframe::egui::{Rect, Vec2};
use nodes::model::{Node, NodeKind};
use std::ops::Range;

const CARD_MARGIN: f32 = 28.;

struct Entry {
    position: [f32; 2],
    kind: NodeKind,
    size: Vec2,
}

#[derive(Default)]
pub(super) struct CardLayout {
    entries: Vec<Entry>,
    axes: [Vec<usize>; 2],
    max_size: [f32; 2],
    finite_positions: bool,
    visible: Vec<(usize, Rect)>,
    #[cfg(test)]
    pub(super) scalar_only: bool,
}

impl CardLayout {
    fn update(&mut self, nodes: &[Node]) {
        // Position/kind/order may be changed by import, undo, or another UI.
        // Do not depend on a graph revision that may miss those edits.
        if self.entries.len() == nodes.len()
            && self
                .entries
                .iter()
                .zip(nodes)
                .all(|(entry, node)| entry.position == node.position && entry.kind == node.kind)
        {
            return;
        }
        self.entries.clear();
        self.max_size = [0.; 2];
        self.finite_positions = true;
        for node in nodes {
            let size = node_size(node);
            self.max_size[0] = self.max_size[0].max(size.x);
            self.max_size[1] = self.max_size[1].max(size.y);
            self.finite_positions &= node.position.iter().all(|v| v.is_finite());
            self.entries.push(Entry {
                position: node.position,
                kind: node.kind,
                size,
            });
        }
        for (axis, order) in self.axes.iter_mut().enumerate() {
            order.clear();
            order.extend(0..nodes.len());
            order.sort_unstable_by(|&a, &b| {
                self.entries[a].position[axis].total_cmp(&self.entries[b].position[axis])
            });
        }
    }

    fn candidates(&self, axis: usize, rect: Rect, pan: [f32; 2], zoom: f32) -> Range<usize> {
        let order = &self.axes[axis];
        let min = [rect.min.x, rect.min.y][axis];
        let max = [rect.max.x, rect.max.y][axis];
        let extent = self.max_size[axis] * zoom;
        // Match to_screen's arithmetic order. Using a world-space inverse
        // here could drop edge-touching cards due to floating-point rounding.
        let screen = |index: usize| min + (self.entries[index].position[axis] * zoom + pan[axis]);
        let start = order.partition_point(|&index| screen(index) + extent + CARD_MARGIN < min);
        let end = order.partition_point(|&index| screen(index) - CARD_MARGIN <= max);
        start.min(end)..end
    }

    pub(super) fn visible(
        &mut self,
        nodes: &[Node],
        rect: Rect,
        pan: [f32; 2],
        zoom: f32,
    ) -> &[(usize, Rect)] {
        // Opt-in reference path for same-scene, full-frame CPU benchmarks.
        // The release application does not compile this switch.
        #[cfg(test)]
        if self.scalar_only {
            self.visible.clear();
            self.visible
                .extend(nodes.iter().enumerate().filter_map(|(index, node)| {
                    let bounds = Rect::from_min_size(
                        to_screen(node.position, rect, pan, zoom),
                        node_size(node) * zoom,
                    );
                    bounds
                        .expand(CARD_MARGIN)
                        .intersects(rect)
                        .then_some((index, bounds))
                }));
            return &self.visible;
        }

        self.update(nodes);
        self.visible.clear();
        let entries = &self.entries;
        let bounds = |index: usize| {
            let entry = &entries[index];
            let bounds = Rect::from_min_size(
                to_screen(entry.position, rect, pan, zoom),
                entry.size * zoom,
            );
            bounds
                .expand(CARD_MARGIN)
                .intersects(rect)
                .then_some((index, bounds))
        };
        if !entries.is_empty()
            && self.finite_positions
            && zoom.is_finite()
            && zoom > 0.
            && pan.iter().all(|v| v.is_finite())
            && [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
                .iter()
                .all(|v| v.is_finite())
            && self.max_size.iter().all(|v| (v * zoom).is_finite())
        {
            let x = self.candidates(0, rect, pan, zoom);
            let y = self.candidates(1, rect, pan, zoom);
            // A tall single column or a wide single row should not force
            // a full scan. Query the more selective axis, then test both.
            let (axis, range) = if x.len() <= y.len() { (0, x) } else { (1, y) };
            if range.len() == entries.len() {
                // When both axes cover every card, use graph order directly.
                // Avoid an index-order permutation and O(N log N) resort
                // when the view is dense or fully zoomed out.
                self.visible.extend((0..entries.len()).filter_map(bounds));
            } else {
                self.visible
                    .extend(self.axes[axis][range].iter().copied().filter_map(bounds));
                // Preserve layering, egui widget order and gesture semantics.
                self.visible.sort_unstable_by_key(|&(index, _)| index);
            }
        } else {
            // Degenerate camera or imported nonfinite positions: use the
            // exact previous scalar predicate, never a nonmonotonic search.
            self.visible.extend((0..entries.len()).filter_map(bounds));
        }
        &self.visible
    }
}
