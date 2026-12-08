//! Interaction policy for viewport selection. No renderer or geometry mutation.
//! A hit identifies the generating node; tessellated features are not stable
//! CAD topology identifiers.
use std::collections::{HashMap, HashSet};

use super::{
    BoxSelectMode, BoxSelection, Camera, Projection, in_triangle, raster_position, segment_distance,
};
use eframe::egui::{self, Pos2, Rect, Vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SelectionMode {
    #[default]
    Object,
    Vertex,
    Edge,
    Face,
}

impl SelectionMode {
    pub(super) const ALL: [Self; 4] = [Self::Object, Self::Vertex, Self::Edge, Self::Face];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Object => "オブジェクト",
            Self::Vertex => "表示頂点",
            Self::Edge => "表示辺",
            Self::Face => "表示面",
        }
    }

    pub(super) fn mesh_features(self) -> bool {
        matches!(self, Self::Vertex | Self::Edge)
    }

    pub(super) fn points(self) -> bool {
        matches!(self, Self::Object | Self::Vertex)
    }

    pub(super) fn segments(self) -> bool {
        matches!(self, Self::Object | Self::Edge)
    }

    pub(super) fn faces(self) -> bool {
        matches!(self, Self::Object | Self::Face)
    }
}

/// Use release-time modifiers, never a later keyboard event in the same frame.
/// Ambiguous input batches cannot produce a selection or clear it.
pub(super) fn primary_release(events: &[egui::Event]) -> Option<(Pos2, egui::Modifiers)> {
    let mut releases = events.iter().filter_map(|event| match event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        } => Some((*pos, *modifiers)),
        _ => None,
    });
    let release = releases.next()?;
    releases.next().is_none().then_some(release)
}

pub(super) fn click_edit(hit: Option<u64>, modifiers: egui::Modifiers) -> Option<BoxSelection> {
    let mode = super::box_select_mode(modifiers.shift, modifiers.command || modifiers.ctrl);
    // Modified blank clicks and an Alt-cycle with no candidate are no-ops.
    if hit.is_none() && (mode != BoxSelectMode::Replace || modifiers.alt) {
        return None;
    }
    Some(BoxSelection {
        nodes: hit.into_iter().collect(),
        mode,
    })
}

#[derive(Clone, Copy)]
struct Anchor {
    geometry: Option<u64>,
    camera: Camera,
    mode: SelectionMode,
    point: Pos2,
    node: u64,
}

#[derive(Default)]
pub(super) struct Cycle {
    previous: Option<Anchor>,
}

impl Cycle {
    pub(super) fn clear(&mut self) {
        self.previous = None;
    }

    pub(super) fn choose(
        &self,
        candidates: &[u64],
        geometry: Option<u64>,
        camera: Camera,
        mode: SelectionMode,
        point: Pos2,
    ) -> Option<u64> {
        if candidates.is_empty() {
            return None;
        }
        // A selection-color rebuild must not reset the cycle. Geometry, camera,
        // mode, position and the current candidate list must still agree.
        let index = self
            .previous
            .filter(|old| {
                old.geometry == geometry
                    && old.camera == camera
                    && old.mode == mode
                    && old.point.distance(point) <= 3.0
            })
            .and_then(|old| candidates.iter().position(|&id| id == old.node))
            .map_or(0, |index| (index + 1) % candidates.len());
        Some(candidates[index])
    }

    pub(super) fn remember(
        &mut self,
        node: Option<u64>,
        geometry: Option<u64>,
        camera: Camera,
        mode: SelectionMode,
        point: Pos2,
    ) {
        self.previous = node.map(|node| Anchor {
            geometry,
            camera,
            mode,
            point,
            node,
        });
    }
}

fn valid_point(projection: &Projection, point: Pos2) -> bool {
    point.x.is_finite() && point.y.is_finite() && projection.rect.contains(point)
}

/// Adapter over the existing one-based depth-buffer owner IDs. No new ray
/// intersection, depth sorting, BVH or GPU readback is introduced.
fn face_at(projection: &Projection, point: Pos2) -> Option<u64> {
    if !valid_point(projection, point) {
        return None;
    }
    if !projection.raster {
        return projection
            .triangles
            .iter()
            .rev()
            .find(|triangle| in_triangle(point, triangle.p))
            .map(|triangle| triangle.node_id);
    }
    let pos = raster_position(projection.rect, projection.raster_size, point);
    let [width, height] = projection.raster_size;
    if !(0.0..width as f32).contains(&pos.x) || !(0.0..height as f32).contains(&pos.y) {
        return None;
    }
    let owner = *projection
        .raster_owners
        .get(pos.y.floor() as usize * width + pos.x.floor() as usize)?;
    projection
        .raster_nodes
        .get(owner.checked_sub(1)? as usize)
        .copied()
}

fn nearest_feature(point: Pos2, triangle: [Pos2; 3], mode: SelectionMode) -> Pos2 {
    let mut nearest = triangle[0];
    let mut distance = nearest.distance(point);
    for i in 0..3 {
        let a = triangle[i];
        let b = triangle[(i + 1) % 3];
        let candidate = if mode == SelectionMode::Vertex {
            a
        } else {
            let ab = b - a;
            let squared = ab.length_sq();
            if squared > 0.0 {
                a + ab * ((point - a).dot(ab) / squared).clamp(0.0, 1.0)
            } else {
                a
            }
        };
        let d = candidate.distance(point);
        if d < distance {
            nearest = candidate;
            distance = d;
        }
    }
    nearest
}

/// Only the rendered raster's winning triangles can supply a mesh feature.
/// Sample a bounded cursor neighborhood in actual texture pixels, not logical
/// pixels. A winner must have a visible pixel near the candidate feature.
fn mesh_hits(projection: &Projection, point: Pos2, mode: SelectionMode) -> Vec<u64> {
    let tolerance = if mode == SelectionMode::Vertex {
        8.0
    } else {
        6.0
    };
    let mut hits = Vec::<(f32, u64)>::new();
    if projection.raster {
        let [width, height] = projection.raster_size;
        if width == 0 || height == 0 || projection.feature_triangles.is_empty() {
            return Vec::new();
        }
        let region =
            Rect::from_center_size(point, Vec2::splat(2.0 * tolerance)).intersect(projection.rect);
        let lo = raster_position(projection.rect, projection.raster_size, region.min);
        let hi = raster_position(projection.rect, projection.raster_size, region.max);
        let step = Vec2::new(
            projection.rect.width() / width as f32,
            projection.rect.height() / height as f32,
        );
        let pixel_tolerance = 1.5 * step.x.max(step.y) + 0.5;
        let mut features = HashMap::<usize, Option<(Pos2, f32, u64)>>::new();
        let mut accepted = HashSet::new();
        for y in lo.y.floor().max(0.0) as usize..(hi.y.ceil() as usize).min(height) {
            for x in lo.x.floor().max(0.0) as usize..(hi.x.ceil() as usize).min(width) {
                let Some(index) = projection
                    .raster_owners
                    .get(y * width + x)
                    .and_then(|owner| owner.checked_sub(1))
                    .map(|owner| owner as usize)
                else {
                    continue;
                };
                if accepted.contains(&index) {
                    continue;
                }
                let feature = features.entry(index).or_insert_with(|| {
                    let triangle = *projection.feature_triangles.get(index)?;
                    let node = *projection.raster_nodes.get(index)?;
                    let nearest = nearest_feature(point, triangle, mode);
                    let distance = nearest.distance(point);
                    (distance < tolerance).then_some((nearest, distance, node))
                });
                if let Some((nearest, distance, node)) = *feature {
                    let pixel = projection.rect.min
                        + Vec2::new((x as f32 + 0.5) * step.x, (y as f32 + 0.5) * step.y);
                    if pixel.distance(nearest) <= pixel_tolerance {
                        accepted.insert(index);
                        hits.push((distance, node));
                    }
                }
            }
        }
    // Painter mode can only guarantee the topmost covering triangle.
    // Fail closed outside its fill rather than guessing a hidden edge.
    } else if let Some(triangle) = projection
        .triangles
        .iter()
        .rev()
        .find(|triangle| in_triangle(point, triangle.p))
    {
        let distance = nearest_feature(point, triangle.p, mode).distance(point);
        if distance < tolerance {
            hits.push((distance, triangle.node_id));
        }
    }
    // Deterministic distance order, with node ID as a stable tie break.
    hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut seen = HashSet::new();
    hits.into_iter()
        .filter_map(|(_, node)| seen.insert(node).then_some(node))
        .collect()
}

/// Visible candidates in existing overlay paint order. Raster surfaces expose
/// only the foremost owner; hidden surfaces are never guessed from their bbox.
pub(super) fn candidates(projection: &Projection, point: Pos2, mode: SelectionMode) -> Vec<u64> {
    if !valid_point(projection, point) {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mut push = |id| {
        if seen.insert(id) {
            result.push(id);
        }
    };
    if mode.points() {
        for p in projection.points.iter().rev() {
            if p.p.distance(point) < 8.0 {
                push(p.node_id);
            }
        }
    }
    if mode.segments() {
        for s in projection.segments.iter().rev() {
            if segment_distance(point, s.a, s.b) < 6.0 {
                push(s.node_id);
            }
        }
    }
    if mode.mesh_features() {
        for node in mesh_hits(projection, point, mode) {
            push(node);
        }
    } else if mode.faces()
        && let Some(node) = face_at(projection, point)
    {
        push(node);
    }
    result
}

/// First filtered hit; do not allocate a candidate list on the normal object
/// path (the parent calls the existing picker for that path).
pub(super) fn first_filtered(
    projection: &Projection,
    point: Pos2,
    mode: SelectionMode,
) -> Option<u64> {
    if !valid_point(projection, point) {
        return None;
    }
    match mode {
        SelectionMode::Object => candidates(projection, point, mode).first().copied(),
        SelectionMode::Vertex => projection
            .points
            .iter()
            .rev()
            .find(|p| p.p.distance(point) < 8.0)
            .map(|p| p.node_id)
            .or_else(|| mesh_hits(projection, point, mode).first().copied()),
        SelectionMode::Edge => projection
            .segments
            .iter()
            .rev()
            .find(|s| segment_distance(point, s.a, s.b) < 6.0)
            .map(|s| s.node_id)
            .or_else(|| mesh_hits(projection, point, mode).first().copied()),
        SelectionMode::Face => face_at(projection, point),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use crate::viewport::{PickPoint, PickSegment, Viewport};

    fn fixture() -> Projection {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let view = Viewport::default();
        let camera = view.camera(rect);
        let mut projection = view.project(camera, rect, 1.0, true, 0);
        projection.raster = true;
        projection.raster_size = [100, 100];
        projection.raster_owners = vec![0; 10_000];
        projection.raster_nodes = vec![7, 99];
        projection.feature_triangles = vec![
            [
                Pos2::new(20.0, 20.0),
                Pos2::new(80.0, 20.0),
                Pos2::new(20.0, 80.0),
            ],
            [
                Pos2::new(20.0, 20.0),
                Pos2::new(80.0, 20.0),
                Pos2::new(20.0, 80.0),
            ],
        ];
        for y in 20..80 {
            for x in 20..80 {
                if x + y < 100 {
                    projection.raster_owners[y * 100 + x] = 1;
                }
            }
        }
        projection.points = vec![
            PickPoint {
                p: Pos2::new(30.0, 30.0),
                node_id: 3,
            },
            PickPoint {
                p: Pos2::new(30.0, 30.0),
                node_id: 3,
            },
            PickPoint {
                p: Pos2::new(30.0, 30.0),
                node_id: 4,
            },
        ];
        projection.segments = vec![PickSegment {
            a: Pos2::new(25.0, 30.0),
            b: Pos2::new(50.0, 30.0),
            node_id: 5,
        }];
        projection
    }

    #[test]
    fn overlap_order_is_unique_and_respects_modes_and_depth() {
        let p = fixture();
        let at = Pos2::new(30.0, 30.0);
        assert_eq!(candidates(&p, at, SelectionMode::Object), [4, 3, 5, 7]);
        assert_eq!(candidates(&p, at, SelectionMode::Vertex), [4, 3]);
        assert_eq!(candidates(&p, at, SelectionMode::Edge), [5]);
        assert_eq!(candidates(&p, at, SelectionMode::Face), [7]);
        assert_eq!(first_filtered(&p, at, SelectionMode::Face), Some(7));
        assert!(candidates(&p, Pos2::new(101.0, 30.0), SelectionMode::Object).is_empty());
        assert!(candidates(&p, Pos2::new(f32::NAN, 30.0), SelectionMode::Face).is_empty());
    }

    #[test]
    fn mesh_features_use_only_visible_raster_owners() {
        let p = fixture();
        assert_eq!(
            candidates(&p, Pos2::new(20.0, 20.0), SelectionMode::Vertex),
            [7]
        );
        assert_eq!(
            candidates(&p, Pos2::new(55.0, 20.0), SelectionMode::Edge),
            [7]
        );
        assert!(candidates(&p, Pos2::new(55.0, 20.0), SelectionMode::Vertex).is_empty());
        assert!(candidates(&p, Pos2::new(45.0, 45.0), SelectionMode::Edge).is_empty());
    }

    #[test]
    fn mesh_feature_hits_follow_texture_pixel_scale() {
        let mut p = fixture();
        let original = std::mem::take(&mut p.raster_owners);
        p.raster_size = [200, 200];
        p.raster_owners = vec![0; 40_000];
        for y in 0..200 {
            for x in 0..200 {
                p.raster_owners[y * 200 + x] = original[(y / 2) * 100 + x / 2];
            }
        }
        assert_eq!(
            first_filtered(&p, Pos2::new(20.0, 20.0), SelectionMode::Vertex),
            Some(7)
        );
        assert_eq!(
            first_filtered(&p, Pos2::new(55.0, 20.0), SelectionMode::Edge),
            Some(7)
        );
        assert_eq!(
            first_filtered(&p, Pos2::new(40.0, 35.0), SelectionMode::Face),
            Some(7)
        );
    }

    #[test]
    fn cycle_wraps_and_resets_on_geometry_camera_or_mode_change() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let view = Viewport::default();
        let camera = view.camera(rect);
        let point = Pos2::new(30.0, 30.0);
        let mut cycle = Cycle::default();
        let ids = [4, 3, 5];
        let choose =
            |cycle: &Cycle, geometry, mode, at| cycle.choose(&ids, geometry, camera, mode, at);
        assert_eq!(
            choose(&cycle, Some(1), SelectionMode::Object, point),
            Some(4)
        );
        cycle.remember(Some(4), Some(1), camera, SelectionMode::Object, point);
        assert_eq!(
            choose(&cycle, Some(1), SelectionMode::Object, point),
            Some(3)
        );
        assert_eq!(
            choose(&cycle, Some(2), SelectionMode::Object, point),
            Some(4)
        );
        assert_eq!(
            choose(&cycle, Some(1), SelectionMode::Vertex, point),
            Some(4)
        );
        assert_eq!(
            choose(
                &cycle,
                Some(1),
                SelectionMode::Object,
                point + Vec2::splat(5.0)
            ),
            Some(4)
        );
        let mut moved = camera;
        moved.scale *= 2.0;
        assert_eq!(
            cycle.choose(&ids, Some(1), moved, SelectionMode::Object, point),
            Some(4)
        );
        cycle.remember(Some(5), Some(1), camera, SelectionMode::Object, point);
        assert_eq!(
            choose(&cycle, Some(1), SelectionMode::Object, point),
            Some(4)
        );
    }

    #[test]
    fn blank_and_modified_clicks_are_not_confused() {
        let plain = egui::Modifiers::NONE;
        let shift = egui::Modifiers {
            shift: true,
            ..plain
        };
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..plain
        };
        let alt = egui::Modifiers { alt: true, ..plain };
        assert_eq!(click_edit(None, plain).unwrap().nodes, BTreeSet::new());
        assert_eq!(
            click_edit(Some(0), plain).unwrap().nodes,
            BTreeSet::from([0])
        );
        assert_eq!(click_edit(Some(4), shift).unwrap().mode, BoxSelectMode::Add);
        assert_eq!(
            click_edit(Some(4), ctrl).unwrap().mode,
            BoxSelectMode::Subtract
        );
        assert!(click_edit(None, shift).is_none());
        assert!(click_edit(None, ctrl).is_none());
        assert!(click_edit(None, alt).is_none());
    }

    #[test]
    fn ambiguous_and_nonprimary_releases_do_not_edit() {
        let release = egui::Event::PointerButton {
            pos: Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        let right = egui::Event::PointerButton {
            pos: Pos2::ZERO,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(primary_release(std::slice::from_ref(&right)).is_none());
        assert_eq!(
            primary_release(&[right, release.clone()]),
            Some((Pos2::ZERO, egui::Modifiers::SHIFT))
        );
        assert!(primary_release(&[release.clone(), release]).is_none());
    }

    /// Front/back and coincident shapes are represented by the already
    /// projected pick owners; this fixture must never invent hidden hits.
    #[test]
    fn overlap_fixture_front_back_and_coincident_points() {
        let mut p = fixture();
        let point = Pos2::new(30.0, 30.0);
        assert_eq!(candidates(&p, point, SelectionMode::Object), [4, 3, 5, 7]);
        // The back raster owner (99) is fully hidden by owner 7.
        assert!(!candidates(&p, point, SelectionMode::Object).contains(&99));
        // Two coincident points from one source are one cycle candidate.
        assert_eq!(candidates(&p, point, SelectionMode::Vertex), [4, 3]);
        p.raster_owners[30 * 100 + 30] = 2;
        assert_eq!(candidates(&p, point, SelectionMode::Face), [99]);
        assert_eq!(candidates(&p, point, SelectionMode::Object), [4, 3, 5, 99]);
    }

    #[test]
    fn overlap_cycle_walks_all_candidates_wraps_and_cancel_resets() {
        let p = fixture();
        let point = Pos2::new(30.0, 30.0);
        let nodes = candidates(&p, point, SelectionMode::Object);
        let camera = Viewport::default().camera(p.rect);
        let mut cycle = Cycle::default();
        for &expected in nodes.iter().chain(nodes.first()) {
            let chosen = cycle.choose(
                &nodes,
                Some(17),
                camera,
                SelectionMode::Object,
                point,
            );
            assert_eq!(chosen, Some(expected));
            cycle.remember(chosen, Some(17), camera, SelectionMode::Object, point);
        }
        // Cancel discards the anchor, without mutating any selection set.
        cycle.clear();
        assert_eq!(
            cycle.choose(&nodes, Some(17), camera, SelectionMode::Object, point),
            nodes.first().copied()
        );
        cycle.remember(Some(nodes[0]), Some(17), camera, SelectionMode::Object, point);
        // A blank Alt click does not clear the selection or advance the cycle.
        assert!(click_edit(None, egui::Modifiers::ALT).is_none());
        assert_eq!(
            cycle.choose(&[], Some(17), camera, SelectionMode::Object, point),
            None
        );
        assert_eq!(
            cycle.choose(&nodes, Some(17), camera, SelectionMode::Object, point),
            Some(nodes[1])
        );
    }

    #[test]
    fn explicit_cancel_and_empty_click_have_distinct_edits() {
        let plain = egui::Modifiers::NONE;
        let alt = egui::Modifiers::ALT;
        assert!(click_edit(None, alt).is_none());
        let cleared = click_edit(None, plain).expect("plain empty click clears");
        assert_eq!(cleared.mode, BoxSelectMode::Replace);
        assert!(cleared.nodes.is_empty());
        let selected = click_edit(Some(99), alt).expect("alt cycles valid hit");
        assert_eq!(selected.nodes, BTreeSet::from([99]));
        assert_eq!(selected.mode, BoxSelectMode::Replace);
    }

    /// Opt-in CPU policy timing; not an end-to-end UI or GPU measurement.
    #[test]
    #[ignore = "manual release-mode benchmark"]
    fn benchmark_overlap_selection() {
        let mut p = fixture();
        p.segments = (0..18_000)
            .map(|id| PickSegment {
                a: Pos2::new(25.0, 30.0),
                b: Pos2::new(50.0, 30.0),
                node_id: id,
            })
            .collect();
        p.points = (0..6_000)
            .map(|id| PickPoint {
                p: Pos2::new(30.0, 30.0),
                node_id: id,
            })
            .collect();
        let mut samples = Vec::new();
        for i in 0..110 {
            let start = std::time::Instant::now();
            let hits =
                std::hint::black_box(candidates(&p, Pos2::new(30.0, 30.0), SelectionMode::Object));
            let elapsed = start.elapsed().as_micros();
            assert_eq!(hits.len(), 18_000);
            if i >= 10 {
                samples.push(elapsed);
            }
        }
        samples.sort_unstable();
        eprintln!(
            "overlap policy: p50={} us, p95={} us (100 samples)",
            samples[49], samples[94]
        );
    }
}
