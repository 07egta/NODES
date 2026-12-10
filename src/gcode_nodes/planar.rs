//! Bounded planar contour validation and first-layer adhesion planning.
//! Topology-changing offsets are rejected, not silently turned into invalid toolpaths.

use super::{MAX_LOOPS_PER_LAYER, MAX_POINTS, depths, offset_left};

pub(super) type Ring = Vec<[f64; 2]>;
type Point = [f64; 2];
type RankedRing = (u8, Ring);
type FirstLayer = (Vec<Ring>, Vec<RankedRing>);

const EPS: f64 = 1e-7; // mm, absolute planar tolerance
const MAX_CHECKS: usize = 32_000_000;

pub(super) struct Budget<'a> {
    left: usize,
    cancel: &'a dyn Fn() -> bool,
}

impl<'a> Budget<'a> {
    pub(super) fn new(cancel: &'a dyn Fn() -> bool) -> Self {
        Self {
            left: MAX_CHECKS,
            cancel,
        }
    }

    fn tick(&mut self) -> Result<(), String> {
        self.left = self
            .left
            .checked_sub(1)
            .ok_or("輪郭検証の計算量が上限を超えました。")?;
        if self.left.is_multiple_of(1024) {
            super::cancelled(self.cancel)?;
        }
        Ok(())
    }
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn norm(a: Point) -> f64 {
    a[0].hypot(a[1])
}

fn area(r: &[Point]) -> f64 {
    let Some(&o) = r.first() else {
        return 0.;
    };
    r.iter()
        .zip(r.iter().cycle().skip(1))
        .map(|(&a, &b)| cross(sub(a, o), sub(b, o)))
        .sum::<f64>()
        * 0.5
}

fn edges(r: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    r.iter().copied().zip(r.iter().copied().cycle().skip(1))
}

fn point_segment(p: Point, a: Point, b: Point) -> f64 {
    let v = sub(b, a);
    let l2 = dot(v, v);
    if l2 <= EPS * EPS {
        return norm(sub(p, a));
    }
    let t = (dot(sub(p, a), v) / l2).clamp(0., 1.);
    norm(sub(sub(p, a), [t * v[0], t * v[1]]))
}

fn opposite(a: f64, b: f64) -> bool {
    (a < 0. && b > 0.) || (a > 0. && b < 0.)
}

// Minimum Euclidean segment separation: zero for proper crossings and touches.
fn separation(a: Point, b: Point, c: Point, d: Point) -> f64 {
    let ab = sub(b, a);
    let cd = sub(d, c);
    if opposite(cross(ab, sub(c, a)), cross(ab, sub(d, a)))
        && opposite(cross(cd, sub(a, c)), cross(cd, sub(b, c)))
    {
        return 0.;
    }
    point_segment(a, c, d)
        .min(point_segment(b, c, d))
        .min(point_segment(c, a, b))
        .min(point_segment(d, a, b))
}

// Remove only duplicate points and straight-through triangulation vertices.
// Keep real corners; uniform arclength resampling can cut across a concave corner.
fn clean(r: &[Point], budget: &mut Budget<'_>) -> Result<Ring, String> {
    let mut points = Vec::with_capacity(r.len());
    for &p in r {
        budget.tick()?;
        if p.iter().any(|v| !v.is_finite() || v.abs() > 1e7) {
            return Err("輪郭座標が無効、または公差を保証できる範囲外です。".into());
        }
        if points.last().is_none_or(|&q| norm(sub(p, q)) > EPS) {
            points.push(p);
        }
    }
    if points.len() > 1 && norm(sub(points[0], points[points.len() - 1])) <= EPS {
        points.pop();
    }
    if points.len() < 3 {
        return Err("輪郭が退化しています。".into());
    }
    let mut result = Vec::with_capacity(points.len());
    for k in 0..points.len() {
        budget.tick()?;
        let a = points[(k + points.len() - 1) % points.len()];
        let p = points[k];
        let b = points[(k + 1) % points.len()];
        let u = sub(p, a);
        let v = sub(b, p);
        if cross(u, v).abs() <= EPS * norm(u).min(norm(v)) {
            if dot(u, v) <= 0. {
                return Err("輪郭に折り返しがあります。".into());
            }
        } else {
            result.push(p);
        }
    }
    if result.len() < 3 || area(&result).abs() <= EPS * EPS {
        return Err("輪郭の面積が公差以下です。".into());
    }
    Ok(result)
}

fn simple(r: &[Point], budget: &mut Budget<'_>) -> Result<(), String> {
    for (i, (a, b)) in edges(r).enumerate() {
        for (j, (c, d)) in edges(r).enumerate().skip(i + 2) {
            if i == 0 && j + 1 == r.len() {
                continue;
            }
            budget.tick()?;
            if separation(a, b, c, d) <= EPS {
                return Err("輪郭が自己交差または自己接触しています。".into());
            }
        }
    }
    Ok(())
}

fn apart(a: &[Point], b: &[Point], min: f64, budget: &mut Budget<'_>) -> Result<(), String> {
    for (p, q) in edges(a) {
        for (r, s) in edges(b) {
            budget.tick()?;
            let distance = separation(p, q, r, s);
            if distance <= EPS || distance + EPS < min {
                return Err("輪郭同士が交差・接触、または必要な間隔を確保できません。".into());
            }
        }
    }
    Ok(())
}

fn classify(rings: &[Ring], clearance: f64, budget: &mut Budget<'_>) -> Result<Vec<usize>, String> {
    for (i, r) in rings.iter().enumerate() {
        simple(r, budget)?;
        for other in &rings[..i] {
            apart(r, other, clearance, budget)?;
        }
    }
    // All boundaries are simple and disjoint, so one vertex determines containment.
    Ok(depths(rings))
}

pub(super) fn prepare(
    loops: &[Ring],
    budget: &mut Budget<'_>,
) -> Result<(Vec<Ring>, Vec<usize>), String> {
    super::cancelled(budget.cancel)?;
    if loops.is_empty() || loops.len() > MAX_LOOPS_PER_LAYER {
        return Err("輪郭の数が範囲外です。".into());
    }
    let mut rings = Vec::with_capacity(loops.len());
    for ring in loops {
        rings.push(clean(ring, budget)?);
    }
    let depth = classify(&rings, 0., budget)?;
    for (ring, &d) in rings.iter_mut().zip(&depth) {
        if (area(ring) > 0.) != d.is_multiple_of(2) {
            ring.reverse();
        }
    }
    Ok((rings, depth))
}

// Positive distance moves the boundary to the material side (outer shrinks, hole expands).
// Require the old and new boundaries to be separated by the requested distance. In
// particular, a square offset past its centre must not reappear as a smaller square.
fn offset_one(ring: &[Point], d: f64, budget: &mut Budget<'_>) -> Result<Ring, String> {
    if d == 0. {
        return Ok(ring.to_vec());
    }
    let candidate = offset_left(ring, d).ok_or("輪郭のオフセットに失敗しました。")?;
    let candidate = clean(&candidate, budget)?;
    let old = area(ring);
    let new = area(&candidate);
    let expands = (old > 0.) != (d > 0.);
    if old.signum() != new.signum()
        || (expands && new.abs() <= old.abs())
        || (!expands && new.abs() >= old.abs())
    {
        return Err("オフセットで輪郭が消滅、または反転しました。".into());
    }
    simple(&candidate, budget)?;
    apart(ring, &candidate, d.abs(), budget)?;
    // A nonintersecting smaller ring must be inside its parent (and vice versa).
    let contained = if expands {
        super::point_in(&candidate, ring[0])
    } else {
        super::point_in(ring, candidate[0])
    };
    if !contained {
        return Err("オフセットで輪郭の包含関係が変わりました。".into());
    }
    Ok(candidate)
}

pub(super) fn offset_set(
    rings: &[Ring],
    depth: &[usize],
    distance: impl Fn(usize) -> f64,
    clearance: f64,
    budget: &mut Budget<'_>,
) -> Result<Vec<Ring>, String> {
    let mut result = Vec::with_capacity(rings.len());
    for (ring, &d) in rings.iter().zip(depth) {
        result.push(offset_one(ring, distance(d), budget)?);
    }
    if classify(&result, clearance, budget)? != depth {
        return Err("オフセットで輪郭の穴・島の関係が変わりました。".into());
    }
    Ok(result)
}

// Preserve corners while limiting maximum straight segment length.
pub(super) fn sample(
    ring: &[Point],
    spacing: f64,
    budget: &mut Budget<'_>,
) -> Result<Ring, String> {
    if !(0.2..=10.).contains(&spacing) {
        return Err("サンプル間隔は 0.2〜10 mm で指定してください。".into());
    }
    let mut result = Vec::new();
    for (a, b) in edges(ring) {
        let count = (norm(sub(b, a)) / spacing).ceil().max(1.) as usize;
        if count > MAX_POINTS.saturating_sub(result.len()) {
            return Err("サンプル点数が上限を超えました。".into());
        }
        for k in 0..count {
            budget.tick()?;
            let t = k as f64 / count as f64;
            result.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    Ok(result)
}

// Even-odd scan conversion of the innermost wall centreline contours.
// Pitch controls density; width controls endpoint clearance, independently.
// Parallel rows begin one full bead width inside the wall centreline so a
// solid rectangular layer does not over-extrude by overlapping the walls.
type Segment = (Point, Point);

// Cross-section of the radius-r capsule swept by the boundary segment.
// The capsule is the union of its two endpoint disks and a parallel strip
// bounded at the endpoints. Its horizontal section is a single interval.
fn capsule_span(a: Point, b: Point, y: f64, r: f64) -> Option<[f64; 2]> {
    if y < a[1].min(b[1]) - r || y > a[1].max(b[1]) + r {
        return None;
    }
    let mut bounds = [f64::INFINITY, f64::NEG_INFINITY];
    let mut include = |x: f64| {
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].max(x);
    };
    for p in [a, b] {
        let dy = y - p[1];
        if dy.abs() <= r {
            let dx = (r * r - dy * dy).max(0.).sqrt();
            include(p[0] - dx);
            include(p[0] + dx);
        }
    }
    let delta = sub(b, a);
    let len = norm(delta);
    if len > EPS {
        let n = [-delta[1] * r / len, delta[0] * r / len];
        let corners = [
            [a[0] + n[0], a[1] + n[1]],
            [b[0] + n[0], b[1] + n[1]],
            [b[0] - n[0], b[1] - n[1]],
            [a[0] - n[0], a[1] - n[1]],
        ];
        for (p, q) in edges(&corners) {
            if y < p[1].min(q[1]) || y > p[1].max(q[1]) {
                continue;
            }
            if p[1] == q[1] {
                include(p[0]);
                include(q[0]);
            } else {
                include(p[0] + (y - p[1]) * (q[0] - p[0]) / (q[1] - p[1]));
            }
        }
    }
    (bounds[1] > bounds[0]).then_some(bounds)
}

pub(super) fn scan_lines(
    rings: &[Ring],
    pitch: f64,
    width: f64,
    budget: &mut Budget<'_>,
) -> Result<Vec<Segment>, String> {
    if !pitch.is_finite() || !width.is_finite() || pitch < width || width <= 0. {
        return Err("充填間隔または線幅が無効です。".into());
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in rings.iter().flatten() {
        lo = lo.min(p[1]);
        hi = hi.max(p[1]);
    }
    if !lo.is_finite() || hi - lo + EPS < 2. * width {
        return Ok(Vec::new());
    }
    let rows = (((hi - lo - 2. * width + EPS) / pitch).floor().max(0.) as usize).saturating_add(1);
    let edge_count = rings.iter().map(Vec::len).sum::<usize>();
    if rows.saturating_mul(edge_count) > budget.left {
        return Err("充填の計算量が上限を超えます。".into());
    }
    let mut result = Vec::new();
    for row in 0..rows {
        super::cancelled(budget.cancel)?;
        let y = lo + width + row as f64 * pitch;
        let mut crossings = Vec::new();
        let mut blocked = Vec::new();
        for ring in rings {
            for (a, b) in edges(ring) {
                budget.tick()?;
                if (a[1] <= y && y < b[1]) || (b[1] <= y && y < a[1]) {
                    crossings.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
                if let Some(span) = capsule_span(a, b, y, width / 2.) {
                    blocked.push(span);
                }
            }
        }
        crossings.sort_by(f64::total_cmp);
        if !crossings.len().is_multiple_of(2) {
            return Err("充填走査で輪郭の交点が対になりません。".into());
        }
        // Merge all boundary exclusion intervals; subtract them from the
        // material spans. This also handles a row tangent to a hole or running
        // along its horizontal edge, without bridging over the cavity.
        blocked.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut merged: Vec<[f64; 2]> = Vec::new();
        for span in blocked {
            budget.tick()?;
            match merged.last_mut() {
                Some(last) if span[0] <= last[1] + EPS => {
                    last[1] = last[1].max(span[1]);
                }
                _ => merged.push(span),
            }
        }
        let mut spans = Vec::new();
        let mut add = |a: f64, b: f64| -> Result<(), String> {
            if b - a > EPS {
                if spans.len() >= crate::gcode_job::MAX_PATHS.saturating_sub(result.len()) {
                    return Err("充填経路が上限を超えました。".into());
                }
                spans.push(([a, y], [b, y]));
            }
            Ok(())
        };
        let mut next = 0;
        for c in crossings.as_chunks::<2>().0.iter() {
            budget.tick()?;
            let mut x = c[0];
            while next < merged.len() && merged[next][1] <= x {
                budget.tick()?;
                next += 1;
            }
            while next < merged.len() && merged[next][0] < c[1] {
                budget.tick()?;
                let [a, b] = merged[next];
                add(x, a.min(c[1]))?;
                x = x.max(b);
                if x >= c[1] {
                    break;
                }
                next += 1;
            }
            add(x, c[1])?;
        }
        if row.is_multiple_of(2) {
            result.extend(spans);
        } else {
            result.extend(spans.into_iter().rev().map(|(a, b)| (b, a)));
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, Default)]
pub(super) enum FillPattern {
    #[default]
    Zigzag,
    Grid,
    Triangle,
}

impl FillPattern {
    pub(super) fn from_index(index: i64) -> Option<Self> {
        match index {
            0 => Some(Self::Zigzag),
            1 => Some(Self::Grid),
            2 => Some(Self::Triangle),
            _ => None,
        }
    }

    fn directions(self) -> &'static [f64] {
        match self {
            Self::Zigzag => &[0.],
            Self::Grid => &[0., 90.],
            Self::Triangle => &[0., 60., 120.],
        }
    }
}

// Reuse the bounded parity scanner. Divide the nominal material budget among
// direction families while keeping bead width independent of row pitch.
pub(super) fn scan_pattern(
    rings: &[Ring],
    pitch: f64,
    width: f64,
    pattern: FillPattern,
    angle: f64,
    budget: &mut Budget<'_>,
) -> Result<Vec<Segment>, String> {
    if !angle.is_finite() {
        return Err("充填角が無効です。".into());
    }
    let directions = pattern.directions();
    let family_pitch = pitch * directions.len() as f64;
    let mut result = Vec::new();
    for direction in directions {
        super::cancelled(budget.cancel)?;
        let angle = (angle + direction).rem_euclid(180.);
        let segments = if angle == 0. {
            scan_lines(rings, family_pitch, width, budget)?
        } else {
            let (sin, cos) = angle.to_radians().sin_cos();
            let turn = |p: Point| [p[0] * cos + p[1] * sin, -p[0] * sin + p[1] * cos];
            let back = |p: Point| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
            let mut rotated = Vec::with_capacity(rings.len());
            for ring in rings {
                let mut points = Vec::with_capacity(ring.len());
                for &p in ring {
                    budget.tick()?;
                    points.push(turn(p));
                }
                rotated.push(points);
            }
            let mut segments = scan_lines(&rotated, family_pitch, width, budget)?;
            for (a, b) in &mut segments {
                budget.tick()?;
                *a = back(*a);
                *b = back(*b);
            }
            segments
        };
        if segments.len() > crate::gcode_job::MAX_PATHS.saturating_sub(result.len()) {
            return Err("充填経路が上限を超えました。".into());
        }
        result.extend(segments);
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Adhesion {
    pub compensation: f64,
    pub target: i64, // 0 outer, 1 holes, 2 both
    pub brim_width: f64,
    pub brim_gap: f64,
    pub skirt_gap: f64, // zero = disabled; measured from brim or body envelope
}

impl Adhesion {
    pub(super) fn enabled(self) -> bool {
        self.compensation != 0. || self.brim_width != 0. || self.skirt_gap != 0.
    }

    pub(super) fn validate(self) -> Result<(), String> {
        if !(0.0..=5.).contains(&self.compensation)
            || !(0..=2).contains(&self.target)
            || !(0.0..=30.).contains(&self.brim_width)
            || !(0.0..=10.).contains(&self.brim_gap)
            || !(0.0..=30.).contains(&self.skirt_gap)
        {
            return Err("初層補正・ブリム・スカートの設定が範囲外です。".into());
        }
        Ok(())
    }
}

pub(super) fn first_layer(
    source: &[Ring],
    width: f64,
    cfg: Adhesion,
    budget: &mut Budget<'_>,
) -> Result<FirstLayer, String> {
    cfg.validate()?;
    if !(0.1..=20.).contains(&width) {
        return Err("線幅が範囲外です。".into());
    }
    let (rings, depth) = prepare(source, budget)?;
    let corrected = offset_set(
        &rings,
        &depth,
        |d| {
            if cfg.target == 2
                || (cfg.target == 0 && d.is_multiple_of(2))
                || (cfg.target == 1 && !d.is_multiple_of(2))
            {
                cfg.compensation
            } else {
                0.
            }
        },
        0.,
        budget,
    )
    .map_err(|e| format!("初層補正: {e}"))?;
    let outside: Vec<Ring> = corrected
        .iter()
        .zip(&depth)
        .filter(|(_, d)| **d == 0)
        .map(|(r, _)| r.clone())
        .collect();
    let exterior_depth = vec![0; outside.len()];
    let count = (cfg.brim_width / width + 1e-9).floor() as usize;
    if cfg.brim_width > 0. && count == 0 {
        return Err("ブリム幅が線幅未満です。".into());
    }

    let mut brim = Vec::new();
    let mut points = 0usize;
    let envelope = if count > 0 {
        // Validate the bead envelope (not only its centre lines), including
        // collision of neighbouring brims. Refuse topology changes explicitly.
        let envelope = offset_set(
            &outside,
            &exterior_depth,
            |_| -(cfg.brim_gap + count as f64 * width),
            0.,
            budget,
        )?;
        for index in 0..count {
            let d = cfg.brim_gap + (index as f64 + 0.5) * width;
            for ring in offset_set(&outside, &exterior_depth, |_| -d, 0., budget)? {
                points = points.saturating_add(ring.len());
                if points > MAX_POINTS || brim.len() >= crate::gcode_job::MAX_PATHS {
                    return Err("接地経路が上限を超えました。".into());
                }
                brim.push((1, ring));
            }
        }
        envelope
    } else {
        outside
    };

    let mut result = Vec::new();
    if cfg.skirt_gap > 0. {
        // One conservative rectangular skirt enclosing every exterior and brim.
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in envelope.iter().flatten() {
            for axis in 0..2 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
        let d = cfg.skirt_gap + width / 2.;
        result.push((
            0,
            vec![
                [lo[0] - d, lo[1] - d],
                [hi[0] + d, lo[1] - d],
                [hi[0] + d, hi[1] + d],
                [lo[0] - d, hi[1] + d],
            ],
        ));
    }
    result.extend(brim);
    Ok((corrected, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, s: f64) -> Ring {
        vec![[x, y], [x + s, y], [x + s, y + s], [x, y + s]]
    }

    #[test]
    fn arbitrary_winding_is_normalized_and_a_tiny_hole_survives() {
        let mut outer = square(0., 0., 10.);
        outer.reverse();
        let hole = square(4., 4., 0.5);
        let (rings, depth) = prepare(&[hole, outer], &mut Budget::new(&|| false)).unwrap();
        assert_eq!(depth, [1, 0]);
        assert!((area(&rings[0]) + 0.25).abs() < 1e-9);
        assert!((area(&rings[1]) - 100.).abs() < 1e-9);
    }

    #[test]
    fn rejects_crossing_touching_and_collapsed_contours() {
        let mut b = Budget::new(&|| false);
        let bow = vec![[0., 0.], [4., 4.], [0., 4.], [4., 0.]];
        assert!(prepare(&[bow], &mut b).is_err());
        assert!(prepare(&[square(0., 0., 4.), square(4., 0., 4.)], &mut b).is_err());
        let (rings, depth) = prepare(&[square(0., 0., 1.)], &mut b).unwrap();
        assert!(offset_set(&rings, &depth, |_| 0.6, 0., &mut b).is_err());
        assert!(prepare(&[square(0., 0., 1.)], &mut Budget::new(&|| true)).is_err());
    }

    #[test]
    fn compensation_targets_outer_and_hole_independently() {
        let rings = [square(0., 0., 10.), square(4., 4., 2.)];
        for (target, expected) in [(0, [92.16, -4.]), (1, [100., -5.76]), (2, [92.16, -5.76])] {
            let cfg = Adhesion {
                compensation: 0.2,
                target,
                ..Adhesion::default()
            };
            let (fixed, paths) =
                first_layer(&rings, 0.5, cfg, &mut Budget::new(&|| false)).unwrap();
            assert!(paths.is_empty());
            for (r, a) in fixed.iter().zip(expected) {
                assert!((area(r) - a).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn brim_and_skirt_have_independent_analytic_lengths_and_gap() {
        let cfg = Adhesion {
            brim_width: 5.,
            brim_gap: 0.2,
            skirt_gap: 1.,
            ..Adhesion::default()
        };
        let (fixed, paths) = first_layer(
            &[square(0., 0., 10.)],
            0.5,
            cfg,
            &mut Budget::new(&|| false),
        )
        .unwrap();
        assert_eq!(fixed, [square(0., 0., 10.)]);
        assert_eq!(paths.len(), 11);
        assert_eq!(paths[0].0, 0);
        let length = |r: &Ring| edges(r).map(|(a, b)| norm(sub(b, a))).sum::<f64>();
        assert!((length(&paths[0].1) - 91.6).abs() < 1e-8);
        for (i, (rank, ring)) in paths[1..].iter().enumerate() {
            assert_eq!(*rank, 1);
            let distance = 0.2 + (i as f64 + 0.5) * 0.5;
            assert!((length(ring) - 4. * (10. + 2. * distance)).abs() < 1e-8);
        }
        assert!(
            first_layer(
                &[square(0., 0., 10.), square(12., 0., 10.)],
                0.5,
                cfg,
                &mut Budget::new(&|| false)
            )
            .is_err()
        );
    }

    #[test]
    fn sampling_keeps_concave_vertices() {
        let ring = vec![[0., 0.], [4., 0.], [4., 4.], [2., 1.], [0., 4.]];
        let sampled = sample(&ring, 1.3, &mut Budget::new(&|| false)).unwrap();
        assert!(ring.iter().all(|p| sampled.contains(p)));
        assert!((area(&sampled) - area(&ring)).abs() < 1e-8);
    }

    #[test]
    fn pattern_families_are_bounded_and_clipped_to_material() {
        let rings = [square(0., 0., 10.), square(3., 3., 4.)];
        for pattern in [
            FillPattern::Zigzag,
            FillPattern::Grid,
            FillPattern::Triangle,
        ] {
            for angle in [0., 30., 90., 150.] {
                let mut budget = Budget::new(&|| false);
                let lines = scan_pattern(&rings, 1., 0.5, pattern, angle, &mut budget).unwrap();
                assert!(!lines.is_empty());
                for (a, b) in lines {
                    for ring in &rings {
                        for (p, q) in edges(ring) {
                            assert!(separation(a, b, p, q) >= 0.25 - 1e-7);
                        }
                    }
                    for k in 0..=20 {
                        let t = f64::from(k) / 20.;
                        let p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                        assert!(super::super::point_in(&rings[0], p));
                        assert!(!super::super::point_in(&rings[1], p));
                    }
                }
            }
        }
        let mut budget = Budget::new(&|| true);
        assert!(scan_pattern(&rings, 1., 0.5, FillPattern::Grid, 0., &mut budget).is_err());
    }

    #[test]
    fn axis_aligned_patterns_match_analytic_length_and_default_scan() {
        let rings = [square(0., 0., 10.)];
        let mut budget = Budget::new(&|| false);
        let zigzag = scan_pattern(&rings, 0.5, 0.5, FillPattern::Zigzag, 0., &mut budget).unwrap();
        assert_eq!(zigzag, scan_lines(&rings, 0.5, 0.5, &mut budget).unwrap());
        let length = |lines: &[Segment]| lines.iter().map(|(a, b)| norm(sub(*a, *b))).sum::<f64>();
        assert!((length(&zigzag) - 19. * 9.5).abs() < 1e-8);
        let grid = scan_pattern(&rings, 0.5, 0.5, FillPattern::Grid, 0., &mut budget).unwrap();
        assert!((length(&grid) - 2. * 10. * 9.5).abs() < 1e-8);
        let triangle =
            scan_pattern(&rings, 0.5, 0.5, FillPattern::Triangle, 0., &mut budget).unwrap();
        // Independent slab intersection of the rotated rows with the
        // clearance square [0.25, 9.75]^2: 7 horizontal rows of 9.5 mm,
        // plus 9 clipped rows at each of 60 and 120 degrees.
        let expected = 187.005_553_499_465_15;
        assert!((length(&triangle) - expected).abs() < 1e-6);
    }

    #[test]
    fn scan_pitch_is_independent_of_bead_width_and_clips_holes() {
        let mut budget = Budget::new(&|| false);
        let outer = square(0., 0., 10.);
        let lines = scan_lines(std::slice::from_ref(&outer), 2.5, 0.5, &mut budget).unwrap();
        // Four rows, each 9.5 mm, from y=0.5 to y=8.0.
        assert_eq!(lines.len(), 4);
        let length = lines.iter().map(|(a, b)| norm(sub(*a, *b))).sum::<f64>();
        assert!((length - 38.).abs() < 1e-8);
        for pair in lines.windows(2) {
            assert!((pair[1].0[1] - pair[0].0[1] - 2.5).abs() < 1e-8);
        }
        let hole = square(3., 3., 4.);
        let lines = scan_lines(&[outer, hole], 0.5, 0.5, &mut budget).unwrap();
        for (a, b) in lines {
            if (3. ..7.).contains(&a[1]) {
                assert!((a[0].max(b[0]) <= 3.) || (a[0].min(b[0]) >= 7.));
            }
        }
    }
}
