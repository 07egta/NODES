//! Selection-only acceleration for the already projected primitives.
//! Keep the existing exact tests and paint priority; the kernel's public BVH
//! is only a broad phase. Nothing here changes the rendered geometry.

use super::{PickPoint, PickSegment, PickTriangle};
use eframe::egui::{Pos2, Rect};
use solidcraft_geom::{Aabb3, Bvh, Vec3};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

pub(super) const MIN_INDEX_ITEMS: usize = 256;

#[derive(Clone, Copy)]
struct Bounds {
    min: [f64; 2],
    max: [f64; 2],
}

impl Bounds {
    fn of(points: &[Pos2]) -> Option<Self> {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for point in points {
            for (axis, value) in [f64::from(point.x), f64::from(point.y)]
                .into_iter()
                .enumerate()
            {
                if !value.is_finite() {
                    return None;
                }
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        (!points.is_empty()).then_some(Self { min, max })
    }

    fn viewport(rect: Rect) -> Option<Self> {
        Self::of(&[rect.min, rect.max])
    }

    fn expanded(self, pad: f64) -> Self {
        Self {
            min: self.min.map(|v| v - pad),
            max: self.max.map(|v| v + pad),
        }
    }

    fn extent(self) -> f64 {
        (self.max[0] - self.min[0]).max(self.max[1] - self.min[1])
    }

    fn magnitude(self) -> f64 {
        self.min
            .into_iter()
            .chain(self.max)
            .map(f64::abs)
            .fold(0.0, f64::max)
    }

    fn max_distance(self, other: Self) -> f64 {
        (0..2)
            .map(|axis| {
                (self.min[axis] - other.max[axis])
                    .abs()
                    .max((self.max[axis] - other.min[axis]).abs())
            })
            .fold(self.extent(), f64::max)
    }

    fn at_order(self, index: usize, count: usize) -> Aabb3 {
        // The third axis encodes paint order, not physical depth. Normalizing
        // it keeps BVH splits spatial rather than dominated by item number.
        let z = index as f64 / count as f64;
        Aabb3 {
            min: Vec3::new(self.min[0], self.min[1], z),
            max: Vec3::new(self.max[0], self.max[1], z),
        }
    }
}

fn overlay_bounds(points: &[Pos2], view: Bounds, tolerance: f64) -> Bounds {
    let Some(bounds) = Bounds::of(points) else {
        return view;
    };
    // The exact overlay predicates operate on f32, including subtraction and
    // the segment closest-point calculation. Conservatively cover cancellation
    // and rounding, especially when a segment has far offscreen endpoints.
    let magnitude = bounds.magnitude().max(view.magnitude()).max(1.0);
    if magnitude > 1.0e15 {
        return view;
    }
    bounds.expanded(tolerance + 32.0 * f64::from(f32::EPSILON) * magnitude)
}

fn triangle_bounds(points: [Pos2; 3], view: Bounds) -> Bounds {
    let Some(bounds) = Bounds::of(&points) else {
        return view;
    };
    if bounds.magnitude().max(view.magnitude()) > 1.0e15 {
        return view;
    }
    let [a, b, c] = points.map(|p| [f64::from(p.x), f64::from(p.y)]);
    let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
    let edge = bounds.extent();
    // The legacy in_triangle accepts a signed cross-product slack of 0.01
    // (not a fixed pixel distance). Bound f32 subtraction, products and
    // cancellation using the maximum edge and point displacements over the
    // viewport, then convert that slack to a conservative barycentric margin.
    // Ill-conditioned triangles use the entire viewport, never a false miss.
    let slack = 0.01000001 + 32.0 * f64::from(f32::EPSILON) * edge * bounds.max_distance(view);
    if area <= 3.0 * slack {
        return view;
    }
    bounds.expanded(3.0 * slack / area * edge)
}

struct Index {
    tree: Bvh,
    count: usize,
}

impl Index {
    fn new(count: usize, bounds: impl Iterator<Item = Bounds>) -> Self {
        let boxes: Vec<_> = bounds
            .enumerate()
            .map(|(i, bounds)| bounds.at_order(i, count))
            .collect();
        Self {
            tree: Bvh::new(&boxes),
            count,
        }
    }

    fn last_hit(&self, point: Pos2, mut hit: impl FnMut(usize) -> bool) -> Option<usize> {
        // Ray along the synthetic paint-order axis: nearest == last painted.
        // The exact callback, not the box, determines a hit. This preserves
        // priority even if BVH leaf/traversal order is different from drawing.
        self.tree
            .nearest(
                Vec3::new(f64::from(point.x), f64::from(point.y), 1.0),
                Vec3::new(0.0, 0.0, -1.0),
                |i| {
                    let index = i as usize;
                    hit(index).then_some(1.0 - index as f64 / self.count as f64)
                },
            )
            .map(|(_, index)| index as usize)
    }
}

pub(super) struct PickIndices {
    points: Option<Index>,
    segments: Option<Index>,
    triangles: Option<Index>,
}

impl PickIndices {
    pub(super) fn build(
        rect: Rect,
        points: &[PickPoint],
        segments: &[PickSegment],
        triangles: &[PickTriangle],
    ) -> Option<Self> {
        let view = Bounds::viewport(rect)?;
        Some(Self {
            points: (points.len() >= MIN_INDEX_ITEMS).then(|| {
                Index::new(
                    points.len(),
                    points.iter().map(|p| {
                        overlay_bounds(&[p.p], view, f64::from(super::POINT_PICK_TOLERANCE))
                    }),
                )
            }),
            segments: (segments.len() >= MIN_INDEX_ITEMS).then(|| {
                Index::new(
                    segments.len(),
                    segments.iter().map(|s| {
                        overlay_bounds(&[s.a, s.b], view, f64::from(super::SEGMENT_PICK_TOLERANCE))
                    }),
                )
            }),
            triangles: (triangles.len() >= MIN_INDEX_ITEMS).then(|| {
                Index::new(
                    triangles.len(),
                    triangles.iter().map(|t| triangle_bounds(t.p, view)),
                )
            }),
        })
    }

    pub(super) fn point(&self, at: Pos2, items: &[PickPoint]) -> Option<usize> {
        last_hit(self.points.as_ref(), at, items.len(), |i| {
            items[i].p.distance(at) < super::POINT_PICK_TOLERANCE
        })
    }

    pub(super) fn segment(&self, at: Pos2, items: &[PickSegment]) -> Option<usize> {
        last_hit(self.segments.as_ref(), at, items.len(), |i| {
            super::segment_distance(at, items[i].a, items[i].b) < super::SEGMENT_PICK_TOLERANCE
        })
    }

    pub(super) fn triangle(&self, at: Pos2, items: &[PickTriangle]) -> Option<usize> {
        last_hit(self.triangles.as_ref(), at, items.len(), |i| {
            super::in_triangle(at, items[i].p)
        })
    }
}

fn last_hit(
    index: Option<&Index>,
    at: Pos2,
    count: usize,
    mut hit: impl FnMut(usize) -> bool,
) -> Option<usize> {
    if let Some(index) = index {
        index.last_hit(at, hit)
    } else {
        (0..count).rev().find(|&i| hit(i))
    }
}

struct BuildPermit(Arc<AtomicBool>);
impl Drop for BuildPermit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// At most one worker per viewport. The worker owns immutable projected pick
/// arrays and a result slot belonging only to that projection. It never
/// selects anything or waits on the UI thread. Old projections cannot publish
/// their index into a newer one; when busy, use the exact linear fallback.
pub(super) fn request(
    busy: &Arc<AtomicBool>,
    result: &Arc<OnceLock<PickIndices>>,
    rect: Rect,
    points: &Arc<Vec<PickPoint>>,
    segments: &Arc<Vec<PickSegment>>,
    triangles: &Arc<Vec<PickTriangle>>,
) {
    if result.get().is_some()
        || points.len().max(segments.len()).max(triangles.len()) < MIN_INDEX_ITEMS
        || busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
    {
        return;
    }
    // The guard is also dropped if spawning fails or a worker unwinds.
    let permit = BuildPermit(Arc::clone(busy));
    let result = Arc::clone(result);
    let points = Arc::clone(points);
    let segments = Arc::clone(segments);
    let triangles = Arc::clone(triangles);
    let _ = std::thread::Builder::new()
        .name("viewport-pick-index".into())
        .spawn(move || {
            let _permit = permit;
            if let Some(index) = PickIndices::build(rect, &points, &segments, &triangles) {
                let _ = result.set(index);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn viewport() -> Rect {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(4000.0, 2500.0))
    }

    fn triangles_100k() -> Vec<PickTriangle> {
        (0..100_000)
            .map(|i| {
                let x = (i % 400) as f32 * 10.0;
                let y = (i / 400) as f32 * 10.0;
                PickTriangle {
                    p: [
                        Pos2::new(x, y),
                        Pos2::new(x + 5.0, y),
                        Pos2::new(x, y + 5.0),
                    ],
                    node_id: i as u64,
                }
            })
            .collect()
    }

    fn probe(i: usize) -> Pos2 {
        let item = (i * 7919) % 100_000;
        let x = (item % 400) as f32 * 10.0;
        let y = (item / 400) as f32 * 10.0;
        // Alternate known hits and empty space.
        let offset = if i.is_multiple_of(2) { 1.0 } else { 8.0 };
        Pos2::new(x + offset, y + offset)
    }

    #[test]
    fn sparse_100k_distinct_objects_match_linear_with_fewer_exact_tests() {
        let triangles = triangles_100k();
        let view = Bounds::viewport(viewport()).unwrap();
        let index = Index::new(
            triangles.len(),
            triangles.iter().map(|t| triangle_bounds(t.p, view)),
        );
        let mut exact_tests = 0;
        for i in 0..128 {
            let at = probe(i);
            let hit = |n: usize| super::super::in_triangle(at, triangles[n].p);
            let old = (0..triangles.len()).rev().find(|&n| hit(n));
            let new = index.last_hit(at, |n| {
                exact_tests += 1;
                hit(n)
            });
            assert_eq!(new, old, "probe {i}: {at:?}");
            assert_eq!(
                new.map(|n| triangles[n].node_id),
                (i % 2 == 0).then_some(((i * 7919) % 100_000) as u64)
            );
        }
        assert!(exact_tests < 128 * 128, "{exact_tests} narrow-phase tests");
    }

    #[test]
    fn paint_order_overlay_tolerances_and_triangle_slack_match_linear() {
        let rect = viewport();
        let points: Vec<_> = (0..300)
            .map(|i| PickPoint {
                p: Pos2::new(100.0, 100.0),
                node_id: i,
            })
            .collect();
        let segments: Vec<_> = (0..300)
            .map(|i| PickSegment {
                a: Pos2::new(-10000.0, 150.0),
                b: Pos2::new(10000.0, 150.0),
                node_id: i,
            })
            .collect();
        let mut triangles = triangles_100k();
        triangles.truncate(300);
        triangles.push(PickTriangle {
            p: [
                Pos2::new(100.0, 100.0),
                Pos2::new(101.0, 100.0),
                Pos2::new(100.0, 101.0),
            ],
            node_id: 300,
        });
        // Nearly degenerate, plus very large finite coordinates.
        triangles.push(PickTriangle {
            p: [
                Pos2::new(100.0, 100.0),
                Pos2::new(100.01, 100.0),
                Pos2::new(101.0, 100.01),
            ],
            node_id: 301,
        });
        triangles.push(PickTriangle {
            p: [
                Pos2::new(-1.0e17, -1.0e17),
                Pos2::new(1.0e17, -1.0e17),
                Pos2::new(0.0, 1.0e17),
            ],
            node_id: 302,
        });
        let index = PickIndices::build(rect, &points, &segments, &triangles).unwrap();
        for at in [
            Pos2::new(107.999, 100.0),
            Pos2::new(108.0, 100.0),
            Pos2::new(100.0, 155.999),
            Pos2::new(100.0, 156.0),
            Pos2::new(99.995, 100.2),
            Pos2::new(2000.0, 1000.0),
        ] {
            assert_eq!(
                index.point(at, &points),
                points
                    .iter()
                    .rposition(|p| p.p.distance(at) < super::super::POINT_PICK_TOLERANCE)
            );
            assert_eq!(
                index.segment(at, &segments),
                segments.iter().rposition(|s| {
                    super::super::segment_distance(at, s.a, s.b)
                        < super::super::SEGMENT_PICK_TOLERANCE
                })
            );
            assert_eq!(
                index.triangle(at, &triangles),
                triangles
                    .iter()
                    .rposition(|t| super::super::in_triangle(at, t.p))
            );
        }
        assert_eq!(index.point(Pos2::new(100.0, 100.0), &points), Some(299));
        assert_eq!(index.segment(Pos2::new(100.0, 150.0), &segments), Some(299));
        // Test a non-overlapping regular triangle's epsilon-expanded edge
        // separately, so the huge triangle cannot mask a broad-phase miss.
        let v = Bounds::viewport(rect).unwrap();
        let p = [
            Pos2::new(100.0, 100.0),
            Pos2::new(101.0, 100.0),
            Pos2::new(100.0, 101.0),
        ];
        let single = Index::new(1, std::iter::once(triangle_bounds(p, v)));
        let at = Pos2::new(99.995, 100.2);
        assert!(super::super::in_triangle(at, p));
        assert_eq!(
            single.last_hit(at, |_| super::super::in_triangle(at, p)),
            Some(0)
        );
    }

    #[test]
    fn worker_does_not_publish_into_replacement_snapshot() {
        let busy = Arc::new(AtomicBool::new(false));
        let old = Arc::new(OnceLock::new());
        let replacement = Arc::new(OnceLock::<PickIndices>::new());
        let points = Arc::new(Vec::new());
        let segments = Arc::new(Vec::new());
        let triangles = Arc::new(triangles_100k());
        request(&busy, &old, viewport(), &points, &segments, &triangles);
        let deadline = Instant::now() + Duration::from_secs(15);
        while busy.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!busy.load(Ordering::Acquire));
        assert!(old.get().is_some());
        assert!(replacement.get().is_none());
    }

    // Run in release, on the same machine, with --ignored --nocapture.
    // Reports CPU picking only; no GPU, full frame, or actual device claim.
    #[test]
    #[ignore = "100k projected object selection microbenchmark"]
    fn viewport_pick_100k_benchmark() {
        let triangles = triangles_100k();
        let view = Bounds::viewport(viewport()).unwrap();
        let start = Instant::now();
        let index = Index::new(
            triangles.len(),
            triangles.iter().map(|t| triangle_bounds(t.p, view)),
        );
        let build = start.elapsed();
        let mut baseline = Vec::new();
        let mut indexed = Vec::new();
        let mut mismatches = 0;
        for i in 0..1000 {
            let at = probe(i);
            let hit = |n: usize| super::super::in_triangle(at, triangles[n].p);
            let start = Instant::now();
            let old = std::hint::black_box((0..triangles.len()).rev().find(|&n| hit(n)));
            baseline.push(start.elapsed());
            let start = Instant::now();
            let new = std::hint::black_box(index.last_hit(at, hit));
            indexed.push(start.elapsed());
            mismatches += usize::from(old != new);
        }
        fn stats(mut values: Vec<Duration>) -> [Duration; 4] {
            values.sort_unstable();
            [
                values[values.len() / 2],
                values[values.len() * 95 / 100],
                values[values.len() * 99 / 100],
                values[values.len() - 1],
            ]
        }
        eprintln!(
            "100k objects, 1000 probes, CPU index build={build:?}, baseline p50/p95/p99/max={:?}, indexed p50/p95/p99/max={:?}, mismatches={mismatches}",
            stats(baseline),
            stats(indexed)
        );
        assert_eq!(mismatches, 0);
    }
}
