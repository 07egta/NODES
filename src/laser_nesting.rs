//! Conservative single-sheet laser-cut nesting. No graph, Boolean or CAM dependency.
//!
//! Valid planar regions are placed by their conservative rotated bounding boxes.
//! This intentionally does not attempt interlocking or part-in-hole nesting.
use solidcraft_geom::{Aabb2, Loop2, MAX_BEZIER_DEGREE, Region2, Seg2, Similarity2, Vec2};

const MAX_PARTS: usize = 512;
const MAX_ROTATIONS: usize = 16;
const MAX_SEGMENTS: usize = 20_000;
const MAX_SIZE: f64 = 1e9;

#[derive(Clone, Debug)]
pub struct NestingSettings {
    pub width: f64,
    pub height: f64,
    /// Clearance from each sheet edge, in mm.
    pub margin: f64,
    /// Minimum part-to-part clearance in mm. Zero permits boundary contact.
    pub gap: f64,
    /// Allowed counter-clockwise rotations in degrees, in preference order.
    pub rotations_degrees: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NestingError {
    InvalidSettings,
    InvalidPart(usize),
    BudgetExceeded,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub part_index: usize,
    pub angle_degrees: f64,
    pub region: Region2,
    pub bounds: Aabb2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NestingResult {
    /// Ordered by placement sequence. Use part_index to restore input order.
    pub placed: Vec<Placement>,
    /// Original indices, in ascending order. No fit found is not a proof of infeasibility.
    pub unplaced: Vec<usize>,
    /// Placed net material area (excluding holes) / complete sheet area.
    pub utilization: f64,
}

impl NestingResult {
    pub fn success_rate(&self) -> f64 {
        let total = self.placed.len() + self.unplaced.len();
        if total == 0 {
            0.0
        } else {
            self.placed.len() as f64 / total as f64
        }
    }
}

/// Bounds of all boundary segments. Positive-weight conics and Beziers stay
/// within their control hull; an arc stays within its complete circle.
/// Partial arcs and control hulls may overestimate the occupied space.
fn region_bounds(region: &Region2) -> Option<Aabb2> {
    let mut bounds = Aabb2::EMPTY;
    for outline in region.loops() {
        if outline.segs.is_empty() {
            return None;
        }
        for segment in &outline.segs {
            let mut add = |p: Vec2| -> Option<()> {
                if !p.is_finite() {
                    return None;
                }
                bounds.add(p);
                Some(())
            };
            match *segment {
                Seg2::Line { a, b } => {
                    add(a)?;
                    add(b)?;
                }
                Seg2::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                } => {
                    if !radius.is_finite()
                        || radius <= 0.0
                        || !start.is_finite()
                        || start.abs() > 1e6
                        || !sweep.is_finite()
                        || sweep.abs() > std::f64::consts::TAU + 1e-9
                        || sweep == 0.0
                    {
                        return None;
                    }
                    let extent = Vec2::new(radius, radius);
                    add(center - extent)?;
                    add(center + extent)?;
                }
                Seg2::Cubic { p0, p1, p2, p3 } => {
                    for p in [p0, p1, p2, p3] {
                        add(p)?;
                    }
                }
                Seg2::Conic { a, apex, b, w } => {
                    if !w.is_finite() || w <= 0.0 {
                        return None;
                    }
                    for p in [a, apex, b] {
                        add(p)?;
                    }
                }
                Seg2::Bezier { n, p } => {
                    let degree = usize::from(n);
                    if !(4..=MAX_BEZIER_DEGREE).contains(&degree) {
                        return None;
                    }
                    for point in &p[..=degree] {
                        add(*point)?;
                    }
                }
            }
        }
    }
    (!bounds.is_empty()).then_some(bounds)
}

/// Existing segment transformations preserve curve type and control weights.
/// Exact cardinal rotations avoid tiny sine/cosine residues at 90 degrees.
fn transform(region: &Region2, degrees: f64, shift: Vec2) -> Option<Region2> {
    let angle = degrees.to_radians();
    let similarity = Similarity2::new(1.0, angle, shift)?;
    let map = |p: Vec2| {
        (match degrees {
            0.0 => p,
            90.0 => Vec2::new(-p.y, p.x),
            180.0 => -p,
            270.0 => Vec2::new(p.y, -p.x),
            _ => return similarity.apply(p),
        }) + shift
    };
    let map_loop = |outline: &Loop2| Loop2 {
        segs: outline
            .segs
            .iter()
            .map(|segment| match *segment {
                Seg2::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                } => Seg2::Arc {
                    center: map(center),
                    radius,
                    start: start + angle,
                    sweep,
                },
                _ => segment.map_controls(map),
            })
            .collect(),
    };
    Some(Region2 {
        outer: map_loop(&region.outer),
        holes: region.holes.iter().map(map_loop).collect(),
    })
}

fn separated(a: Aabb2, b: Aabb2, gap: f64) -> bool {
    b.min.x - a.max.x >= gap
        || a.min.x - b.max.x >= gap
        || b.min.y - a.max.y >= gap
        || a.min.y - b.max.y >= gap
}

fn push_free(free: &mut Vec<Aabb2>, min: Vec2, max: Vec2) {
    if max.x > min.x && max.y > min.y {
        free.push(Aabb2 { min, max });
    }
}

#[derive(Clone, Copy)]
enum SplitDirection {
    Adaptive,
    Vertical,
    Horizontal,
}

/// Split an occupied lower-left corner into two nonoverlapping free rectangles.
/// Reserve the positive-side gap in the allocated rectangle, not at each sheet edge.
fn split_free(free: &mut Vec<Aabb2>, slot: usize, cut: Vec2, split: SplitDirection) {
    let old = free.remove(slot);
    let vertical = match split {
        SplitDirection::Adaptive => old.max.x - cut.x > old.max.y - cut.y,
        SplitDirection::Vertical => true,
        SplitDirection::Horizontal => false,
    };
    if vertical {
        push_free(free, Vec2::new(cut.x, old.min.y), old.max);
        push_free(
            free,
            Vec2::new(old.min.x, cut.y),
            Vec2::new(cut.x, old.max.y),
        );
    } else {
        push_free(free, Vec2::new(old.min.x, cut.y), old.max);
        push_free(
            free,
            Vec2::new(cut.x, old.min.y),
            Vec2::new(old.max.x, cut.y),
        );
    }
}

struct Oriented {
    angle: f64,
    region: Region2,
    bounds: Aabb2,
}

struct Candidate {
    slot: usize,
    orientation: usize,
    score: [f64; 4],
}

/// Nest already-valid, simple closed planar regions on one rectangular sheet.
/// All geometry is in mm. Caller owns topology validity (self-intersections,
/// disjoint holes, etc.). Invalid/unsupported segment parameters are rejected.
/// No output is returned for invalid input or input-budget overflow.
///
/// Uses descending net area, best-short-side-fit over disjoint guillotine
/// free rectangles, and explicit stable ties. Tries alternate split directions
/// only when a part remains unplaced. No randomness or time-based cutoff.
/// A conservative actual transformed-box check is performed before publication.
/// This is a floating-point heuristic, not a certified manufacturing clearance
/// test; allow a machining safety margin and validate before cutting.
pub fn nest(parts: &[Region2], settings: &NestingSettings) -> Result<NestingResult, NestingError> {
    nest_with_stop(parts, settings, &|| false)
}

fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), NestingError> {
    if stop() {
        Err(NestingError::Cancelled)
    } else {
        Ok(())
    }
}

/// Try at most three deterministic guillotine layouts; keep the highest net
/// material utilization, then largest part count, then the original layout.
/// A cancellation discards the entire result, including completed passes.
/// The caller may use a deadline in `stop`; no clock-dependent partial layout
/// is published. The original input and rotation limits still apply.
pub fn nest_with_stop(
    parts: &[Region2],
    settings: &NestingSettings,
    stop: &dyn Fn() -> bool,
) -> Result<NestingResult, NestingError> {
    check_stop(stop)?;
    let NestingSettings {
        width,
        height,
        margin,
        gap,
        rotations_degrees,
    } = settings;
    if ![width, height, margin, gap]
        .iter()
        .all(|v| v.is_finite() && **v >= 0.0 && **v <= MAX_SIZE)
        || *width <= 2.0 * margin
        || *height <= 2.0 * margin
        || rotations_degrees.is_empty()
        || rotations_degrees.iter().any(|a| !a.is_finite())
    {
        return Err(NestingError::InvalidSettings);
    }
    if parts.len() > MAX_PARTS || rotations_degrees.len() > MAX_ROTATIONS {
        return Err(NestingError::BudgetExceeded);
    }
    let mut rotations = Vec::new();
    for &angle in rotations_degrees {
        let angle = angle.rem_euclid(360.0);
        if !rotations.contains(&angle) {
            rotations.push(angle);
        }
    }

    let mut total_segments = 0usize;
    let mut input = Vec::with_capacity(parts.len());
    for (index, region) in parts.iter().enumerate() {
        check_stop(stop)?;
        for outline in region.loops() {
            check_stop(stop)?;
            total_segments = total_segments.saturating_add(outline.segs.len());
            if total_segments > MAX_SEGMENTS {
                return Err(NestingError::BudgetExceeded);
            }
        }
        let invalid = NestingError::InvalidPart(index);
        let bounds = region_bounds(region).ok_or(invalid)?;
        if [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
            .iter()
            .any(|v| v.abs() > MAX_SIZE)
            || region.loops().any(|l| !l.is_closed(1e-6))
        {
            return Err(invalid);
        }
        // Rebase before rotation, so large source translations do not dominate
        // the placement arithmetic or the area calculation.
        let local = transform(region, 0.0, -bounds.min).ok_or(invalid)?;
        let area = local.area();
        if !area.is_finite() || area <= 0.0 {
            return Err(invalid);
        }
        input.push((index, area, local));
    }
    input.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut best = nest_pass(&input, settings, &rotations, SplitDirection::Adaptive, stop)?;
    for split in [SplitDirection::Vertical, SplitDirection::Horizontal] {
        // With all parts placed there is no material-utilization gain possible.
        if best.unplaced.is_empty() {
            break;
        }
        let candidate = nest_pass(&input, settings, &rotations, split, stop)?;
        if candidate.utilization > best.utilization
            || (candidate.utilization == best.utilization
                && candidate.placed.len() > best.placed.len())
        {
            best = candidate;
        }
    }
    check_stop(stop)?;
    Ok(best)
}

fn nest_pass(
    input: &[(usize, f64, Region2)],
    settings: &NestingSettings,
    rotations: &[f64],
    split: SplitDirection,
    stop: &dyn Fn() -> bool,
) -> Result<NestingResult, NestingError> {
    check_stop(stop)?;
    let NestingSettings {
        width,
        height,
        margin,
        gap,
        ..
    } = settings;
    let sheet = Aabb2 {
        min: Vec2::new(*margin, *margin),
        max: Vec2::new(width - margin, height - margin),
    };
    let mut free = vec![Aabb2 {
        min: sheet.min,
        max: sheet.max + Vec2::new(*gap, *gap),
    }];
    let mut result = NestingResult {
        placed: Vec::with_capacity(input.len()),
        unplaced: Vec::new(),
        utilization: 0.0,
    };
    let mut area_placed = 0.0;
    for &(index, area, ref local) in input {
        check_stop(stop)?;
        let mut oriented = Vec::with_capacity(rotations.len());
        for &angle in rotations {
            check_stop(stop)?;
            let invalid = NestingError::InvalidPart(index);
            let region = transform(local, angle, Vec2::ZERO).ok_or(invalid)?;
            let bounds = region_bounds(&region).ok_or(invalid)?;
            oriented.push(Oriented {
                angle,
                region,
                bounds,
            });
        }
        let mut candidates = Vec::new();
        for (slot, available) in free.iter().enumerate() {
            check_stop(stop)?;
            for (orientation, variant) in oriented.iter().enumerate() {
                let size = variant.bounds.size() + Vec2::new(*gap, *gap);
                let left = available.size() - size;
                if left.x >= 0.0 && left.y >= 0.0 {
                    candidates.push(Candidate {
                        slot,
                        orientation,
                        score: [
                            left.x.min(left.y),
                            left.x.max(left.y),
                            available.min.y,
                            available.min.x,
                        ],
                    });
                }
            }
        }
        candidates.sort_unstable_by(|a, b| {
            a.score[0]
                .total_cmp(&b.score[0])
                .then(a.score[1].total_cmp(&b.score[1]))
                .then(a.score[2].total_cmp(&b.score[2]))
                .then(a.score[3].total_cmp(&b.score[3]))
                .then(a.orientation.cmp(&b.orientation))
                .then(a.slot.cmp(&b.slot))
        });
        let mut accepted = false;
        for candidate in candidates {
            check_stop(stop)?;
            let available = free[candidate.slot];
            let variant = &oriented[candidate.orientation];
            let invalid = NestingError::InvalidPart(index);
            let region = transform(&variant.region, 0.0, available.min - variant.bounds.min)
                .ok_or(invalid)?;
            let bounds = region_bounds(&region).ok_or(invalid)?;
            let cut = bounds.max + Vec2::new(*gap, *gap);
            // Check the actual transformed geometry, not just planned dimensions.
            if !sheet.contains(bounds.min)
                || !sheet.contains(bounds.max)
                || !available.contains(bounds.min)
                || !available.contains(cut)
                || result
                    .placed
                    .iter()
                    .any(|other| !separated(bounds, other.bounds, *gap))
            {
                continue;
            }
            split_free(&mut free, candidate.slot, cut, split);
            result.placed.push(Placement {
                part_index: index,
                angle_degrees: variant.angle,
                region,
                bounds,
            });
            area_placed += area;
            accepted = true;
            break;
        }
        if !accepted {
            result.unplaced.push(index);
        }
    }
    result.unplaced.sort_unstable();
    result.utilization = area_placed / (width * height);
    Ok(result)
}
