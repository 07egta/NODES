//! Bounded, font-backed planar text geometry. No font fallback, no font embedding,
//! no claim of OpenType shaping. The contours are chord-tolerance polylines.
//! Nonzero winding resolves intersecting strokes before topology classification.
use crate::kernel_bridge::{self, BrepValue, Stop};
use crate::model::Curve;
use serde::{Deserialize, Serialize};
use ttf_parser::{Face, OutlineBuilder};

type P = [f64; 2];
const BUNDLED: &[u8] = include_bytes!("../assets/MorphletJP.ttf");
pub const BUNDLED_FONT_LICENSE: &str = include_str!("../assets/FONT-LICENSE.txt");
const MAX_FONT_BYTES: usize = 32 * 1024 * 1024;
const MAX_CHARS: usize = 512;
const MAX_GLYPH_POINTS: usize = 4096;
const MAX_TOTAL_POINTS: usize = 100_000;
const MAX_PAIRS: usize = 8_000_000;
const EPS: f64 = 1e-6;

type R<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FontChoice {
    /// Existing, renamed Noto Sans JP, OFL-1.1.
    Bundled,
    /// The caller supplies the exact font bytes separately, with permission.
    /// A declaration is not proof of licensing or byte identity.
    Local {
        label: String,
        face_index: u32,
        license: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Horizontal,
    /// Upright cells, top to bottom; new columns go right to left.
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextSpec {
    pub text: String,
    pub font: FontChoice,
    pub em_mm: f64,
    pub chord_mm: f64,
    pub letter_spacing_mm: f64,
    /// Line/column separation in em units.
    pub line_spacing: f64,
    pub direction: Direction,
    /// Optional planar polyline baseline, horizontal single-line mode only.
    pub baseline: Vec<P>,
}

impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: String::new(),
            font: FontChoice::Bundled,
            em_mm: 10.,
            chord_mm: 0.02,
            letter_spacing_mm: 0.,
            line_spacing: 1.2,
            direction: Direction::Horizontal,
            baseline: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    outer: Vec<P>,
    holes: Vec<Vec<P>>,
}

impl Region {
    pub fn outer(&self) -> &[P] {
        &self.outer
    }

    pub fn holes(&self) -> &[Vec<P>] {
        &self.holes
    }

    /// Area of the polygonal approximation, in mm².
    pub fn area(&self) -> f64 {
        signed_area(&self.outer) + self.holes.iter().map(|h| signed_area(h)).sum::<f64>()
    }

    /// One closed outer curve followed by its closed inner curves.
    pub fn curves(&self) -> Vec<Curve> {
        std::iter::once(&self.outer)
            .chain(&self.holes)
            .map(|ring| Curve {
                points: ring.iter().map(|p| [p[0], p[1], 0.]).collect(),
                closed: true,
                geometry: None,
            })
            .collect()
    }

    /// Reuse NODES' existing B-rep extrusion, retaining holes.
    pub fn extrude(&self, height_mm: f64, stop: Stop) -> R<BrepValue> {
        let curves = self.curves();
        let holes: Vec<_> = curves[1..].iter().collect();
        kernel_bridge::extrude(&curves[0], &holes, height_mm, stop)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub character: char,
    pub anchor: P,
    pub advance_mm: f64,
    pub regions: Vec<Region>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLayout {
    pub glyphs: Vec<Glyph>,
    /// Number of cells using em advance because the font lacks vertical metrics.
    pub vertical_metric_fallbacks: usize,
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dist(a: P, b: P) -> f64 {
    let d = sub(a, b);
    d[0].hypot(d[1])
}

fn mid(a: P, b: P) -> P {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

fn segment_distance(p: P, a: P, b: P) -> f64 {
    let d = sub(b, a);
    let n = dot(d, d);
    if n == 0. {
        return dist(p, a);
    }
    let t = (dot(sub(p, a), d) / n).clamp(0., 1.);
    dist(p, [a[0] + t * d[0], a[1] + t * d[1]])
}

struct Builder {
    scale: f64,
    chord: f64,
    rings: Vec<Vec<P>>,
    current: Vec<P>,
    count: usize,
    failed: bool,
}

impl Builder {
    fn new(scale: f64, chord: f64) -> Self {
        Self {
            scale,
            chord,
            rings: Vec::new(),
            current: Vec::new(),
            count: 0,
            failed: false,
        }
    }

    fn point(&self, x: f32, y: f32) -> P {
        [f64::from(x) * self.scale, f64::from(y) * self.scale]
    }

    fn push(&mut self, p: P) {
        if self.failed {
            return;
        }
        if p.iter().any(|x| !x.is_finite() || x.abs() > 1e6) {
            self.failed = true;
            return;
        }
        if self.current.last() == Some(&p) {
            return;
        }
        self.count += 1;
        if self.count > MAX_GLYPH_POINTS {
            self.failed = true;
            return;
        }
        self.current.push(p);
    }

    fn quad(&mut self, a: P, b: P, c: P, depth: usize) {
        if self.failed {
            return;
        }
        if segment_distance(b, a, c) <= self.chord {
            self.push(c);
        } else if depth == 16 {
            self.failed = true;
        } else {
            let ab = mid(a, b);
            let bc = mid(b, c);
            let m = mid(ab, bc);
            self.quad(a, ab, m, depth + 1);
            self.quad(m, bc, c, depth + 1);
        }
    }

    fn cubic(&mut self, points: [P; 4], depth: usize) {
        if self.failed {
            return;
        }
        let [a, b, c, d] = points;
        if segment_distance(b, a, d).max(segment_distance(c, a, d)) <= self.chord {
            self.push(d);
        } else if depth == 16 {
            self.failed = true;
        } else {
            let ab = mid(a, b);
            let bc = mid(b, c);
            let cd = mid(c, d);
            let abc = mid(ab, bc);
            let bcd = mid(bc, cd);
            let m = mid(abc, bcd);
            self.cubic([a, ab, abc, m], depth + 1);
            self.cubic([m, bcd, cd, d], depth + 1);
        }
    }
}

impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.current.is_empty() {
            self.failed = true;
        }
        self.push(self.point(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if self.current.is_empty() {
            self.failed = true;
        }
        self.push(self.point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if let Some(&a) = self.current.last() {
            self.quad(a, self.point(x1, y1), self.point(x, y), 0);
        } else {
            self.failed = true;
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        if let Some(&a) = self.current.last() {
            self.cubic(
                [a, self.point(x1, y1), self.point(x2, y2), self.point(x, y)],
                0,
            );
        } else {
            self.failed = true;
        }
    }

    fn close(&mut self) {
        if self.current.len() > 1 && self.current.first() == self.current.last() {
            self.current.pop();
        }
        if self.current.len() < 3 {
            self.failed = true;
        }
        if !self.failed {
            self.rings.push(std::mem::take(&mut self.current));
        }
    }
}

fn edges(r: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    r.iter().copied().zip(r.iter().copied().cycle().skip(1))
}

fn signed_area(r: &[P]) -> f64 {
    let origin = r[0];
    edges(r)
        .map(|(a, b)| cross(sub(a, origin), sub(b, origin)))
        .sum::<f64>()
        * 0.5
}

fn inside(p: P, ring: &[P]) -> bool {
    let mut result = false;
    for (a, b) in edges(ring) {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            result = !result;
        }
    }
    result
}

fn intersects(a: P, b: P, c: P, d: P) -> bool {
    let opposite = |a: f64, b: f64| (a > 0. && b < 0.) || (a < 0. && b > 0.);
    let ab = sub(b, a);
    let cd = sub(d, c);
    (opposite(cross(ab, sub(c, a)), cross(ab, sub(d, a)))
        && opposite(cross(cd, sub(a, c)), cross(cd, sub(b, c))))
        || segment_distance(a, c, d) <= EPS
        || segment_distance(b, c, d) <= EPS
        || segment_distance(c, a, b) <= EPS
        || segment_distance(d, a, b) <= EPS
}

fn charge(budget: &mut usize, stop: Stop) -> R<()> {
    if *budget == 0 {
        return Err("文字輪郭の交差検査が上限を超えました。".into());
    }
    *budget -= 1;
    if (*budget).is_multiple_of(256) && stop() {
        return Err("計算を停止しました。".into());
    }
    Ok(())
}

fn classify(rings: Vec<Vec<P>>, budget: &mut usize, stop: Stop) -> R<Vec<Region>> {
    let areas: Vec<_> = rings.iter().map(|r| signed_area(r)).collect();
    for (i, ring) in rings.iter().enumerate() {
        if areas[i].abs() <= EPS * EPS {
            return Err("文字輪郭の面積が小さすぎます。".into());
        }
        for (j, (a, b)) in edges(ring).enumerate() {
            if dist(a, b) <= EPS {
                return Err("文字輪郭の辺が短すぎます。".into());
            }
            let c = ring[(j + 2) % ring.len()];
            if dot(sub(a, b), sub(c, b)) > 0.
                && (segment_distance(a, b, c) <= EPS || segment_distance(c, a, b) <= EPS)
            {
                return Err("隣接する文字輪郭の辺が重なっています。".into());
            }
            for (k, (c, d)) in edges(ring).enumerate().skip(j + 1) {
                charge(budget, stop)?;
                if k != j + 1 && !(j == 0 && k + 1 == ring.len()) && intersects(a, b, c, d) {
                    return Err("文字輪郭が自己交差または接触しています。".into());
                }
            }
            for other in rings.iter().skip(i + 1) {
                for (c, d) in edges(other) {
                    charge(budget, stop)?;
                    if intersects(a, b, c, d) {
                        return Err("文字輪郭同士が交差または接触しています。".into());
                    }
                }
            }
        }
    }

    // Only strictly nested, alternating winding contours have unambiguous hole
    // semantics here. Overlapping/non-alternating nonzero-fill outlines are rejected.
    let parents: Vec<_> = rings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            rings
                .iter()
                .enumerate()
                .filter(|(j, other)| areas[*j].abs() > areas[i].abs() && inside(r[0], other))
                .min_by(|(a, _), (b, _)| areas[*a].abs().total_cmp(&areas[*b].abs()))
                .map(|(j, _)| j)
        })
        .collect();
    let mut depths: Vec<usize> = Vec::with_capacity(rings.len());
    for (i, &parent) in parents.iter().enumerate() {
        if parent.is_some_and(|j| areas[j].signum() == areas[i].signum()) {
            return Err("同方向の入れ子輪郭は未対応です。".into());
        }
        let mut depth = 0;
        let mut next = parent;
        while let Some(j) = next {
            depth += 1;
            next = parents[j];
        }
        depths.push(depth);
    }
    let normalized = |i: usize| {
        let mut ring = rings[i].clone();
        if (areas[i] > 0.) != depths[i].is_multiple_of(2) {
            ring.reverse();
        }
        ring
    };
    Ok(depths
        .iter()
        .enumerate()
        .filter(|(_, depth)| depth.is_multiple_of(2))
        .map(|(i, _)| Region {
            outer: normalized(i),
            holes: parents
                .iter()
                .enumerate()
                .filter(|(_, parent)| **parent == Some(i))
                .map(|(j, _)| normalized(j))
                .collect(),
        })
        .collect())
}

// Nonzero fill: split intersecting stroke contours, retain only boundaries
// between filled and unfilled cells, and reject non-manifold arrangements.
type Edge = (P, P);

fn add_parameter(out: &mut Vec<f64>, t: f64, length: f64) {
    let margin = EPS / length;
    if (-margin..=1. + margin).contains(&t) {
        out.push(t.clamp(0., 1.));
    }
}

fn split_pair(a: Edge, b: Edge, sa: &mut Vec<f64>, sb: &mut Vec<f64>) {
    let d = sub(a.1, a.0);
    let e = sub(b.1, b.0);
    let w = sub(b.0, a.0);
    let la = dist(a.0, a.1);
    let lb = dist(b.0, b.1);
    let det = cross(d, e);
    if det.abs() > 1e-12 * la * lb {
        let t = cross(w, e) / det;
        let u = cross(w, d) / det;
        if (-EPS / la..=1. + EPS / la).contains(&t) && (-EPS / lb..=1. + EPS / lb).contains(&u) {
            add_parameter(sa, t, la);
            add_parameter(sb, u, lb);
        }
    } else if cross(d, w).abs() <= 1e-9 * la && cross(d, sub(b.1, a.0)).abs() <= 1e-9 * la {
        for p in [b.0, b.1] {
            add_parameter(sa, dot(sub(p, a.0), d) / dot(d, d), la);
        }
        for p in [a.0, a.1] {
            add_parameter(sb, dot(sub(p, b.0), e) / dot(e, e), lb);
        }
    }
}

fn lerp(a: P, b: P, t: f64) -> P {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}

fn winding_step(p: P, a: P, b: P) -> i32 {
    let side = cross(sub(b, a), sub(p, a));
    if a[1] <= p[1] && b[1] > p[1] && side > 0. {
        1
    } else if a[1] > p[1] && b[1] <= p[1] && side < 0. {
        -1
    } else {
        0
    }
}

fn boundary_direction(a: P, b: P, segments: &[Edge], budget: &mut usize, stop: Stop) -> R<i32> {
    let length = dist(a, b);
    let center = mid(a, b);
    let delta = sub(b, a);
    let mut offset = length * 0.125;
    for &(c, d) in segments {
        charge(budget, stop)?;
        let distance = segment_distance(center, c, d);
        if distance > 1e-9 {
            offset = offset.min(distance * 0.25);
        }
    }
    if offset <= EPS * 0.5 {
        return Err("文字輪郭の近接・交差が許容誤差内で曖昧です。".into());
    }
    let normal = [-delta[1] * offset / length, delta[0] * offset / length];
    let left = [center[0] + normal[0], center[1] + normal[1]];
    let right = sub(center, normal);
    let mut wl = 0;
    let mut wr = 0;
    for &(c, d) in segments {
        charge(budget, stop)?;
        wl += winding_step(left, c, d);
        wr += winding_step(right, c, d);
    }
    Ok(match (wl != 0, wr != 0) {
        (true, false) => 1,
        (false, true) => -1,
        _ => 0,
    })
}

fn vertex_id(
    point: P,
    points: &mut Vec<P>,
    cells: &mut std::collections::BTreeMap<(i64, i64), usize>,
) -> R<usize> {
    let cell = point.map(|v| (v / (EPS * 0.5)).floor() as i64);
    let mut found = None;
    for dx in -2..=2 {
        for dy in -2..=2 {
            if let Some(&i) = cells.get(&(cell[0] + dx, cell[1] + dy))
                && dist(points[i], point) <= EPS
            {
                if found.is_some() {
                    return Err("文字輪郭の接続点が曖昧です。".into());
                }
                found = Some(i);
            }
        }
    }
    if let Some(i) = found {
        return Ok(i);
    }
    if points.len() >= MAX_GLYPH_POINTS {
        return Err("整理後の字形の頂点数が上限を超えました。".into());
    }
    let i = points.len();
    points.push(point);
    cells.insert((cell[0], cell[1]), i);
    Ok(i)
}

fn remove_collinear(ring: &mut Vec<P>, budget: &mut usize, stop: Stop) -> R<()> {
    loop {
        let mut remove = None;
        for (i, &p) in ring.iter().enumerate() {
            charge(budget, stop)?;
            let a = ring[(i + ring.len() - 1) % ring.len()];
            let b = ring[(i + 1) % ring.len()];
            if dot(sub(a, p), sub(b, p)) < 0. && segment_distance(p, a, b) <= 1e-9 {
                remove = Some(i);
                break;
            }
        }
        match remove {
            Some(i) if ring.len() > 3 => {
                ring.remove(i);
            }
            _ => return Ok(()),
        }
    }
}

fn resolve_nonzero(rings: &[Vec<P>], budget: &mut usize, stop: Stop) -> R<Vec<Vec<P>>> {
    use std::collections::{BTreeMap, BTreeSet};

    if rings.is_empty() {
        return Ok(Vec::new());
    }
    let segments: Vec<_> = rings.iter().flat_map(|r| edges(r)).collect();
    if segments.iter().any(|&(a, b)| dist(a, b) <= EPS) {
        return Err("文字輪郭の辺が短すぎます。".into());
    }
    let mut cuts = vec![vec![0., 1.]; segments.len()];
    let mut count = 2 * segments.len();
    for (i, &a) in segments.iter().enumerate() {
        for (j, &b) in segments.iter().enumerate().skip(i + 1) {
            charge(budget, stop)?;
            let (left, right) = cuts.split_at_mut(j);
            let sa = &mut left[i];
            let sb = &mut right[0];
            let old = sa.len() + sb.len();
            split_pair(a, b, sa, sb);
            count += sa.len() + sb.len() - old;
            if count > 16 * MAX_GLYPH_POINTS {
                return Err("文字輪郭の交差点数が上限を超えました。".into());
            }
        }
    }
    let mut points = Vec::new();
    let mut cells = BTreeMap::new();
    let mut boundary = BTreeSet::new();
    for ((a, b), mut ts) in segments.iter().copied().zip(cuts) {
        let length = dist(a, b);
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() * length <= EPS);
        if let Some(last) = ts.last_mut() {
            *last = 1.;
        }
        for pair in ts.windows(2) {
            let p = lerp(a, b, pair[0]);
            let q = lerp(a, b, pair[1]);
            let direction = boundary_direction(p, q, &segments, budget, stop)?;
            if direction == 0 {
                continue;
            }
            let u = vertex_id(p, &mut points, &mut cells)?;
            let v = vertex_id(q, &mut points, &mut cells)?;
            if u == v {
                return Err("文字輪郭の微小境界を保全できません。".into());
            }
            let edge = if direction > 0 { (u, v) } else { (v, u) };
            if boundary.contains(&(edge.1, edge.0)) {
                return Err("文字輪郭の面方向が矛盾しています。".into());
            }
            boundary.insert(edge);
        }
    }
    let mut next = BTreeMap::new();
    let mut incoming = BTreeSet::new();
    for (a, b) in boundary {
        if next.insert(a, b).is_some() || !incoming.insert(b) {
            return Err("文字輪郭が一点接触するため閉曲線に分離できません。".into());
        }
    }
    if next.is_empty() || next.keys().any(|a| !incoming.contains(a)) {
        return Err("文字輪郭を閉じることができません。".into());
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = Vec::new();
        let mut current = start;
        loop {
            ring.push(points[current]);
            current = next
                .remove(&current)
                .ok_or("文字輪郭の接続が閉じていません。")?;
            if current == start {
                break;
            }
        }
        if ring.len() < 3 {
            return Err("文字輪郭の面積がありません。".into());
        }
        remove_collinear(&mut ring, budget, stop)?;
        loops.push(ring);
    }
    Ok(loops)
}

struct Baseline {
    points: Vec<P>,
    lengths: Vec<f64>,
}

impl Baseline {
    fn new(points: &[P]) -> R<Self> {
        if points.len() < 2 || points.len() > 4096 {
            return Err("基線は2〜4096点で指定してください。".into());
        }
        if points
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
        {
            return Err("基線の座標が無効です。".into());
        }
        let mut lengths = vec![0.];
        let mut total = 0.;
        for pair in points.windows(2) {
            let length = dist(pair[0], pair[1]);
            if length <= EPS {
                return Err("基線に短すぎる辺があります。".into());
            }
            total += length;
            lengths.push(total);
        }
        Ok(Self {
            points: points.to_vec(),
            lengths,
        })
    }

    fn total(&self) -> f64 {
        self.lengths[self.lengths.len() - 1]
    }

    fn at(&self, s: f64) -> R<(P, P)> {
        if s < 0. || s > self.total() {
            return Err("文字が基線の長さを超えています。".into());
        }
        let i = self
            .lengths
            .partition_point(|&v| v <= s)
            .saturating_sub(1)
            .min(self.points.len() - 2);
        let a = self.points[i];
        let b = self.points[i + 1];
        let length = self.lengths[i + 1] - self.lengths[i];
        let d = sub(b, a);
        let unit = [d[0] / length, d[1] / length];
        let offset = s - self.lengths[i];
        Ok(([a[0] + offset * unit[0], a[1] + offset * unit[1]], unit))
    }
}

fn supported(c: char) -> bool {
    matches!(
        c,
        ' '..='~'
            | '\u{3000}'..='\u{303f}'
            | '\u{3041}'..='\u{3096}'
            | '\u{309d}'..='\u{309f}'
            | '\u{30a0}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff01}'..='\u{ff60}'
            | '\u{20000}'..='\u{2fa1f}'
    )
}

fn transform(region: &mut Region, offset: P, anchor: P, direction: P) -> R<()> {
    for point in region
        .outer
        .iter_mut()
        .chain(region.holes.iter_mut().flatten())
    {
        let [x, y] = [point[0] + offset[0], point[1] + offset[1]];
        *point = [
            anchor[0] + x * direction[0] - y * direction[1],
            anchor[1] + x * direction[1] + y * direction[0],
        ];
        if point.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
            return Err("配置された文字の座標が上限を超えました。".into());
        }
    }
    Ok(())
}

/// Simple Japanese/Latin outline layout. Returns an error, not tofu or a
/// partial success, for missing glyphs and unsupported topology/shaping.
/// Local bytes must be provided again after loading a serialized recipe.
pub fn layout(spec: &TextSpec, local_bytes: Option<&[u8]>, stop: Stop) -> R<TextLayout> {
    if spec.text.len() > MAX_CHARS * 4
        || spec.text.chars().count() > MAX_CHARS
        || !(0.01..=10_000.).contains(&spec.em_mm)
        || !(EPS..=spec.em_mm * 0.1).contains(&spec.chord_mm)
        || !spec.letter_spacing_mm.is_finite()
        || spec.letter_spacing_mm.abs() > spec.em_mm * 10.
        || !(0.1..=10.).contains(&spec.line_spacing)
    {
        return Err("文字数、サイズ、間隔または輪郭許容誤差が無効です。".into());
    }
    let (bytes, face_index) = match &spec.font {
        FontChoice::Bundled if local_bytes.is_none() => (BUNDLED, 0),
        FontChoice::Local {
            label,
            face_index,
            license,
        } if !label.trim().is_empty()
            && label.len() <= 256
            && !license.trim().is_empty()
            && license.len() <= 1024 =>
        {
            (
                local_bytes.ok_or("選択したローカルフォントを指定してください。")?,
                *face_index,
            )
        }
        _ => return Err("フォント選択または利用許諾情報が無効です。".into()),
    };
    if bytes.len() > MAX_FONT_BYTES {
        return Err("フォントが32MiBの上限を超えました。".into());
    }
    let face = Face::parse(bytes, face_index).map_err(|_| "フォントを読み込めません。")?;
    let scale = spec.em_mm / f64::from(face.units_per_em());
    let normalized = spec.text.replace("\r\n", "\n");
    let path = if spec.baseline.is_empty() {
        None
    } else {
        if spec.direction != Direction::Horizontal || normalized.contains('\n') {
            return Err("曲線上配置は横書き1行のみ対応です。".into());
        }
        Some(Baseline::new(&spec.baseline)?)
    };
    let mut result = TextLayout {
        glyphs: Vec::new(),
        vertical_metric_fallbacks: 0,
    };
    let mut cursor = 0.;
    let mut line = 0.;
    let mut chars = normalized.chars().peekable();
    let mut budget = MAX_PAIRS;
    let mut total_points = 0;
    while let Some(c) = chars.next() {
        if stop() {
            return Err("計算を停止しました。".into());
        }
        if c == '\n' {
            cursor = 0.;
            line += spec.em_mm * spec.line_spacing;
            continue;
        }
        if !supported(c) {
            return Err(format!("未対応の文字・組版: U+{:04X}", u32::from(c)));
        }
        let id = face
            .glyph_index(c)
            .filter(|id| id.0 != 0)
            .ok_or_else(|| format!("フォントに字形がありません: U+{:04X}", u32::from(c)))?;
        let advance = match spec.direction {
            Direction::Horizontal => {
                f64::from(
                    face.glyph_hor_advance(id)
                        .ok_or("横方向の字幅がありません。")?,
                ) * scale
            }
            Direction::Vertical => match face.glyph_ver_advance(id) {
                Some(v) => f64::from(v) * scale,
                None => {
                    result.vertical_metric_fallbacks += 1;
                    spec.em_mm
                }
            },
        };
        let spacing = if chars.peek().is_some_and(|&next| next != '\n') {
            spec.letter_spacing_mm
        } else {
            0.
        };
        if advance <= 0. || advance + spacing <= EPS {
            return Err(format!("文字の送り幅が無効です: U+{:04X}", u32::from(c)));
        }
        let mut builder = Builder::new(scale, spec.chord_mm);
        let bounds = face.outline_glyph(id, &mut builder);
        if builder.failed
            || !builder.current.is_empty()
            || (bounds.is_none() && !builder.rings.is_empty())
        {
            return Err(format!("文字輪郭の変換に失敗: U+{:04X}", u32::from(c)));
        }
        if builder.rings.is_empty() && !matches!(c, ' ' | '\u{3000}') {
            return Err(format!("ベクトル輪郭がありません: U+{:04X}", u32::from(c)));
        }
        total_points += builder.count;
        if total_points > MAX_TOTAL_POINTS {
            return Err("文字輪郭の総頂点数が上限を超えました。".into());
        }
        let rings = resolve_nonzero(&builder.rings, &mut budget, stop)
            .map_err(|e| format!("U+{:04X}: {e}", u32::from(c)))?;
        let mut regions = classify(rings, &mut budget, stop)
            .map_err(|e| format!("U+{:04X}: {e}", u32::from(c)))?;
        let (anchor, direction, offset) = match spec.direction {
            Direction::Horizontal => {
                let (anchor, direction) = if let Some(path) = &path {
                    if cursor + advance > path.total() + EPS {
                        return Err("文字が基線の長さを超えています。".into());
                    }
                    path.at(cursor)?
                } else {
                    ([cursor, -line], [1., 0.])
                };
                (anchor, direction, [0., 0.])
            }
            Direction::Vertical => {
                let offset = bounds.map_or([0., 0.], |b| {
                    [
                        -(f64::from(b.x_min) + f64::from(b.x_max)) * scale * 0.5,
                        -f64::from(b.y_max) * scale,
                    ]
                });
                ([-line, -cursor], [1., 0.], offset)
            }
        };
        for region in &mut regions {
            transform(region, offset, anchor, direction)?;
        }
        result.glyphs.push(Glyph {
            character: c,
            anchor,
            advance_mm: advance,
            regions,
        });
        cursor += advance + spacing;
    }
    if stop() {
        return Err("計算を停止しました。".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(a: f64, b: f64, clockwise: bool) -> Vec<P> {
        let mut r = vec![[a, a], [b, a], [b, b], [a, b]];
        if clockwise {
            r.reverse();
        }
        r
    }

    #[test]
    fn nested_hole_and_island_have_literal_area_and_winding() {
        let mut budget = MAX_PAIRS;
        let regions = classify(
            vec![
                square(0., 10., true),
                square(2., 8., false),
                square(4., 6., true),
            ],
            &mut budget,
            &|| false,
        )
        .unwrap();
        assert_eq!(regions.len(), 2);
        assert_eq!(regions[0].holes().len(), 1);
        assert_eq!(regions[0].area(), 64.);
        assert_eq!(regions[1].area(), 4.);
        assert!(signed_area(regions[0].outer()) > 0.);
        assert!(signed_area(&regions[0].holes()[0]) < 0.);
        assert!(regions[0].curves().iter().all(|c| c.closed));
    }

    #[test]
    fn same_winding_crossing_and_touching_are_not_holes() {
        for rings in [
            vec![square(0., 10., false), square(2., 8., false)],
            vec![square(0., 10., false), square(8., 12., true)],
            vec![square(0., 10., false), square(10., 12., true)],
        ] {
            let mut budget = MAX_PAIRS;
            assert!(classify(rings, &mut budget, &|| false).is_err());
        }
    }

    #[test]
    fn nonzero_winding_unions_overlapping_strokes_and_does_not_invent_holes() {
        let mut budget = MAX_PAIRS;
        let rings = resolve_nonzero(
            &[square(0., 10., true), square(8., 12., true)],
            &mut budget,
            &|| false,
        )
        .unwrap();
        let regions = classify(rings, &mut budget, &|| false).unwrap();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].area(), 112.);
        assert!(regions[0].holes().is_empty());

        let rings = resolve_nonzero(
            &[square(0., 10., true), square(2., 8., true)],
            &mut budget,
            &|| false,
        )
        .unwrap();
        let regions = classify(rings, &mut budget, &|| false).unwrap();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].area(), 100.);
        assert!(regions[0].holes().is_empty());
    }

    #[test]
    fn quadratic_and_cubic_flattening_refine_with_tolerance() {
        let sample = |chord| {
            let mut b = Builder::new(1., chord);
            b.move_to(0., 0.);
            b.quad_to(5., 10., 10., 0.);
            b.curve_to(8., -8., 2., -8., 0., 0.);
            b.close();
            assert!(!b.failed);
            b.rings[0].clone()
        };
        let coarse = sample(0.2);
        let fine = sample(0.01);
        assert!(fine.len() > coarse.len());
        // Integral of the two Bezier arcs: 100/3 + 216/5 = 76.533...
        let exact = 100. / 3. + 216. / 5.;
        assert!((signed_area(&fine).abs() - exact).abs() < 0.5);
    }
}
