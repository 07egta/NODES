//! Bounded drawing hatch and stroke preparation using the existing planar region
//! and paper scene contracts. Coordinates enter in view-plane model millimetres;
//! emitted items are in paper millimetres. No renderer, Boolean or writer changes.
use crate::drawing_view::ViewFrame;
use crate::paper::{Item, MAX_COORDINATE_MM, MAX_LINE_MM};
use crate::section::MAX_NUMBER;
use crate::{EPS, Loop2, Region2, Ring, Seg2, Vec2};
use serde::{Deserialize, Serialize};

pub const MAX_INPUT_SEGMENTS: usize = 4096;
pub const MAX_SAMPLED_EDGES: usize = 4096;
pub const MAX_OUTPUT_PIECES: usize = 25_000;
pub const MAX_OUTPUT_ITEMS: usize = 25_000;
const MAX_WORK: usize = 12_000_000;
const MAX_ROWS: usize = 100_000;
const MAX_FAMILIES: usize = 8;
const MAX_DASH_LENGTHS: usize = 32;
const MIN_PATTERN_MM: f64 = 1e-6;

type Result<T> = std::result::Result<T, String>;

/// The units of a repeated length, independent of the paper line width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternSpace {
    Model,
    Paper,
}

impl PatternSpace {
    fn factor(self, frame: &ViewFrame) -> f64 {
        match self {
            Self::Model => frame.scale().factor(),
            Self::Paper => 1.0,
        }
    }
}

/// Repeated alternating ink and gap lengths. A chain line uses a short ink
/// dash rather than a zero-length dot (paper strokes have butt caps).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinePattern {
    Continuous,
    Dashed,
    DashDot,
    Custom(Vec<f64>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeStyle {
    pub width_mm: f64,
    pub pattern: LinePattern,
    pub space: PatternSpace,
    pub scale: f64,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            width_mm: 0.25,
            pattern: LinePattern::Continuous,
            space: PatternSpace::Paper,
            scale: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HatchFamily {
    /// Angle counterclockwise from the view's x axis, in radians.
    pub angle: f64,
    pub spacing: f64,
    pub space: PatternSpace,
    pub stroke: StrokeStyle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum HatchStyle {
    Solid,
    Lines {
        /// The shared lattice and dash-phase anchor in model-plane coordinates.
        origin_model: Vec2,
        /// Multiplier for family spacing and the repeated stroke lengths.
        scale: f64,
        families: Vec<HatchFamily>,
    },
}

/// Counts items actually submitted to the sink. A curved boundary or dashed
/// curved path uses the existing bounded polyline approximation, not an exact
/// intersection or a certified chord-error result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preparation {
    pub items: usize,
    pub pieces: usize,
    pub sampled_curves: bool,
}

fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn paper_point(p: Vec2) -> bool {
    p.is_finite() && p.x.abs() <= MAX_COORDINATE_MM && p.y.abs() <= MAX_COORDINATE_MM
}

fn valid_tolerance(tol: f64) -> Result<()> {
    require((1e-5..=1.0).contains(&tol), "描画近似公差は紙面上 0.00001〜1 mm です。")
}

fn positive_scale(scale: f64) -> Result<()> {
    require(scale.is_finite() && scale > 0.0, "パターンスケールが無効です。")
}

struct Work<'a> {
    used: usize,
    stop: &'a dyn Fn() -> bool,
}

impl<'a> Work<'a> {
    fn new(stop: &'a dyn Fn() -> bool) -> Result<Self> {
        require(!stop(), "描画準備を停止しました。")?;
        Ok(Self { used: 0, stop })
    }

    fn charge(&mut self, n: usize) -> Result<()> {
        require(n <= MAX_WORK - self.used, "描画準備の計算量上限を超えました。")?;
        let old = self.used;
        self.used += n;
        if old / 512 != self.used / 512 {
            require(!(self.stop)(), "描画準備を停止しました。")?;
        }
        Ok(())
    }

    fn check(&self) -> Result<()> {
        require(!(self.stop)(), "描画準備を停止しました。")
    }
}

struct Output<'a> {
    sink: &'a mut dyn FnMut(Item) -> Result<()>,
    stats: Preparation,
}

impl Output<'_> {
    fn item(&mut self, item: Item, pieces: usize) -> Result<()> {
        require(
            self.stats.items < MAX_OUTPUT_ITEMS && pieces <= MAX_OUTPUT_PIECES - self.stats.pieces,
            "描画出力が上限を超えました。間隔やスケールを見直してください。",
        )?;
        (self.sink)(item)?;
        self.stats.items += 1;
        self.stats.pieces += pieces;
        Ok(())
    }

    fn stroke(&mut self, path: Vec<Seg2>, closed: bool, width_mm: f64) -> Result<()> {
        let count = path.len();
        for s in &path {
            s.check(MAX_COORDINATE_MM).map_err(str::to_owned)?;
        }
        self.item(Item::Stroke { path, closed, width_mm }, count)
    }
}

struct Dash {
    lengths: Vec<f64>,
    period: f64,
}

impl StrokeStyle {
    fn dash(&self, frame: &ViewFrame, multiplier: f64) -> Result<Dash> {
        require(
            self.width_mm.is_finite() && self.width_mm > 0.0 && self.width_mm <= MAX_LINE_MM,
            "線幅は紙面上 0 より大きく 10 mm 以下です。",
        )?;
        positive_scale(self.scale)?;
        let raw: &[f64] = match &self.pattern {
            LinePattern::Continuous => &[],
            LinePattern::Dashed => &[4.0, 2.0],
            LinePattern::DashDot => &[6.0, 2.0, 0.5, 2.0],
            LinePattern::Custom(v) => {
                require(
                    (2..=MAX_DASH_LENGTHS).contains(&v.len()) && v.len().is_multiple_of(2),
                    "線種は描画・空白の偶数個の長さを指定してください。",
                )?;
                v
            }
        };
        let factor = self.space.factor(frame) * self.scale * multiplier;
        positive_scale(factor)?;
        let lengths: Vec<f64> = raw.iter().map(|v| v * factor).collect();
        require(
            lengths.iter().all(|v| (MIN_PATTERN_MM..=MAX_COORDINATE_MM).contains(v)),
            "線種の紙面上の長さが範囲外です。",
        )?;
        let period = lengths.iter().sum();
        Ok(Dash { lengths, period })
    }
}

impl Dash {
    /// Walk ink intervals without allocating a list of repeated dash geometry.
    /// Phase is global: zero is the path or hatch lattice origin.
    fn walk(
        &self,
        start: f64,
        end: f64,
        work: &mut Work<'_>,
        mut ink: impl FnMut(f64, f64) -> Result<()>,
    ) -> Result<()> {
        if end - start <= EPS {
            return Ok(());
        }
        if self.lengths.is_empty() {
            work.charge(1)?;
            return ink(start, end);
        }
        let mut offset = start.rem_euclid(self.period);
        if offset >= self.period {
            offset = 0.0;
        }
        let mut index = 0;
        while index + 1 < self.lengths.len() && offset >= self.lengths[index] {
            offset -= self.lengths[index];
            index += 1;
        }
        let mut pos = start;
        while pos < end {
            work.charge(1)?;
            let remaining = self.lengths[index] - offset;
            let next = (pos + remaining).min(end);
            // At a rounded pattern boundary, advance the pattern, not the point.
            if next > pos {
                if index.is_multiple_of(2) && next - pos > EPS {
                    ink(pos, next)?;
                }
                pos = next;
            } else if offset == 0.0 {
                return Err("線種の間隔を数値精度で表せません。".into());
            }
            index = (index + 1) % self.lengths.len();
            offset = 0.0;
        }
        Ok(())
    }
}

fn map_path(path: &[Seg2], frame: &ViewFrame, closed: bool) -> Result<Vec<Seg2>> {
    require(!path.is_empty() && path.len() <= MAX_INPUT_SEGMENTS, "描画曲線数が範囲外です。")?;
    let mut mapped = Vec::with_capacity(path.len());
    for s in path {
        s.check(MAX_NUMBER).map_err(str::to_owned)?;
        let p = frame.seg_to_paper(s);
        p.check(MAX_COORDINATE_MM).map_err(str::to_owned)?;
        mapped.push(p);
    }
    require(
        mapped.windows(2).all(|w| w[0].end().dist(w[1].start()) <= EPS),
        "紙面上で曲線が連続していません。",
    )?;
    if closed {
        require(
            mapped.first().zip(mapped.last()).is_some_and(|(a, b)| a.start().dist(b.end()) <= EPS),
            "紙面上で輪郭が閉じていません。",
        )?;
    }
    Ok(mapped)
}

fn sample_count(path: &[Seg2], tol: f64, total: &mut usize) -> Result<()> {
    for s in path {
        let n = s.polyline_len(tol).saturating_sub(1);
        require(n <= MAX_SAMPLED_EDGES - *total, "描画近似の辺数上限を超えました。")?;
        *total += n;
    }
    Ok(())
}

fn has_curves(path: &[Seg2]) -> bool {
    path.iter().any(|s| !matches!(s, Seg2::Line { .. }))
}

#[derive(Clone, Copy)]
struct Edge {
    a: Vec2,
    b: Vec2,
    ring: usize,
    index: usize,
}

fn side(a: Vec2, b: Vec2, p: Vec2) -> i8 {
    let d = b - a;
    let v = d.cross(p - a);
    let threshold = EPS * d.len();
    if v > threshold {
        1
    } else if v < -threshold {
        -1
    } else {
        0
    }
}

fn within(a: Vec2, b: Vec2, p: Vec2) -> bool {
    p.x >= a.x.min(b.x) - EPS && p.x <= a.x.max(b.x) + EPS
        && p.y >= a.y.min(b.y) - EPS && p.y <= a.y.max(b.y) + EPS
}

fn contact(a: Edge, b: Edge) -> bool {
    let x = side(a.a, a.b, b.a);
    let y = side(a.a, a.b, b.b);
    let z = side(b.a, b.b, a.a);
    let w = side(b.a, b.b, a.b);
    (x * y < 0 && z * w < 0)
        || (x == 0 && within(a.a, a.b, b.a))
        || (y == 0 && within(a.a, a.b, b.b))
        || (z == 0 && within(b.a, b.b, a.a))
        || (w == 0 && within(b.a, b.b, a.b))
}

/// Check the sampled topology, not the exact curved topology. This does not
/// perform region construction, Boolean operations or repair.
fn checked_edges(rings: &[Ring<Vec2>], work: &mut Work<'_>) -> Result<Vec<Edge>> {
    let mut edges = Vec::new();
    for (r, ring) in rings.iter().enumerate() {
        require(
            ring.len() >= 3 && ring.signed_area().abs() > EPS * EPS,
            "描画輪郭が退化しています。",
        )?;
        for (prev, p, next) in ring.corners() {
            require(
                paper_point(*p) && p.dist(*next) > EPS,
                "描画輪郭の座標または辺が無効です。",
            )?;
            require(
                side(*prev, *p, *next) != 0 || (*prev - *p).dot(*next - *p) <= 0.0,
                "描画輪郭に折り返しがあります。",
            )?;
        }
        edges.extend(ring.edges().enumerate().map(|(i, (a, b))| Edge {
            a: *a,
            b: *b,
            ring: r,
            index: i,
        }));
    }
    for (i, a) in edges.iter().enumerate() {
        for b in &edges[i + 1..] {
            work.charge(1)?;
            if a.ring == b.ring {
                let n = rings[a.ring].len();
                if b.index == a.index + 1 || (a.index == 0 && b.index + 1 == n) {
                    continue;
                }
            }
            require(!contact(*a, *b), "描画輪郭が交差または接触しています。")?;
        }
    }
    let (outer, holes) = rings.split_first().ok_or("外周がありません。")?;
    for (i, h) in holes.iter().enumerate() {
        let p = *h.first().ok_or("穴が空です。")?;
        work.charge(outer.len())?;
        require(outer.contains(p), "穴が外周の内側にありません。")?;
        for (j, other) in holes.iter().enumerate() {
            if i != j {
                work.charge(other.len())?;
                require(!other.contains(p), "穴が重複または入れ子です。")?;
            }
        }
    }
    Ok(edges)
}

fn map_region(region: &Region2, frame: &ViewFrame, tol: f64, work: &mut Work<'_>) -> Result<(Region2, Vec<Edge>, bool)> {
    require(region.holes.len() < MAX_INPUT_SEGMENTS, "穴の数が上限を超えました。")?;
    let mut total = 0;
    let mut samples = 0;
    let mut loops = Vec::new();
    let mut curved = false;
    for l in region.loops() {
        work.check()?;
        require(l.segs.len() <= MAX_INPUT_SEGMENTS - total, "描画曲線数が上限を超えました。")?;
        total += l.segs.len();
        let segs = map_path(&l.segs, frame, true)?;
        sample_count(&segs, tol, &mut samples)?;
        curved |= has_curves(&segs);
        loops.push(Loop2 { segs });
    }
    let rings: Vec<_> = loops.iter().map(|l| l.polyline(tol)).collect();
    let edges = checked_edges(&rings, work)?;
    let mut loops = loops.into_iter();
    let outer = loops.next().ok_or("外周がありません。")?;
    Ok((Region2 { outer, holes: loops.collect() }, edges, curved))
}

fn hatch_family(
    edges: &[Edge],
    origin: Vec2,
    family: &HatchFamily,
    multiplier: f64,
    frame: &ViewFrame,
    work: &mut Work<'_>,
    out: &mut Output<'_>,
) -> Result<()> {
    require(family.angle.is_finite(), "ハッチ角度が無効です。")?;
    let spacing = family.spacing * family.space.factor(frame) * multiplier;
    require((MIN_PATTERN_MM..=MAX_COORDINATE_MM).contains(&spacing), "ハッチ間隔が範囲外です。")?;
    let dash = family.stroke.dash(frame, multiplier)?;
    let angle = family.angle.rem_euclid(std::f64::consts::TAU);
    let u = if angle == 0.0 {
        Vec2::X
    } else if angle == std::f64::consts::FRAC_PI_2 {
        Vec2::Y
    } else if angle == std::f64::consts::PI {
        -Vec2::X
    } else if angle == 3.0 * std::f64::consts::FRAC_PI_2 {
        -Vec2::Y
    } else {
        Vec2::from_angle(angle)
    };
    let v = u.perp();
    let project = |p: Vec2| Vec2::new((p - origin).dot(u), (p - origin).dot(v));
    let local: Vec<_> = edges.iter().map(|e| (project(e.a), project(e.b))).collect();
    let (lo, hi) = local.iter().flat_map(|(a, b)| [a.y, b.y]).fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(lo, hi), y| (lo.min(y), hi.max(y)),
    );
    let first = (lo / spacing).ceil() as i64;
    let last = (hi / spacing).floor() as i64;
    if first > last {
        return Ok(());
    }
    let rows = (last - first + 1) as usize;
    require(rows <= MAX_ROWS && rows <= (MAX_WORK - work.used) / edges.len(), "ハッチ密度が計算量上限を超えました。")?;
    let mut xs = Vec::with_capacity(edges.len());
    for row in first..=last {
        work.charge(edges.len())?;
        let y = row as f64 * spacing;
        xs.clear();
        for (a, b) in &local {
            // Half-open rule: vertices are counted once and horizontal edges
            // never contribute a crossing.
            if (a.y > y) != (b.y > y) {
                xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
            }
        }
        xs.sort_by(f64::total_cmp);
        require(xs.len().is_multiple_of(2), "ハッチの交差数が不正です。")?;
        for pair in xs.chunks_exact(2) {
            dash.walk(pair[0], pair[1], work, |a, b| {
                let p = origin + u * a + v * y;
                let q = origin + u * b + v * y;
                require(p.dist(q) > EPS, "ハッチ線が数値精度で退化しました。")?;
                out.stroke(vec![Seg2::Line { a: p, b: q }], false, family.stroke.width_mm)
            })?;
        }
    }
    Ok(())
}

/// Prepare a solid or patterned fill in paper coordinates. The caller owns
/// region construction and topology; curved topology is only sampled here.
/// Sink calls are incremental: discard their results if this function returns
/// an error (including cancellation). No output vector proportional to hatch
/// density is retained by this function.
pub fn emit_hatch(
    region: &Region2,
    frame: &ViewFrame,
    style: &HatchStyle,
    tolerance_mm: f64,
    stop: &dyn Fn() -> bool,
    sink: &mut dyn FnMut(Item) -> Result<()>,
) -> Result<Preparation> {
    valid_tolerance(tolerance_mm)?;
    let mut work = Work::new(stop)?;
    let (mapped, edges, curved) = map_region(region, frame, tolerance_mm, &mut work)?;
    let mut out = Output { sink, stats: Preparation::default() };
    match style {
        HatchStyle::Solid => {
            let count = mapped.loops().map(|l| l.segs.len()).sum();
            // Keep analytic boundaries for the existing even-odd paper fill.
            out.item(Item::Fill { region: mapped }, count)?;
        }
        HatchStyle::Lines { origin_model, scale, families } => {
            positive_scale(*scale)?;
            require((1..=MAX_FAMILIES).contains(&families.len()), "ハッチ方向数が範囲外です。")?;
            let origin = frame.paper_map().apply(*origin_model);
            require(paper_point(origin), "ハッチ基準点が範囲外です。")?;
            out.stats.sampled_curves = curved;
            for family in families {
                work.check()?;
                hatch_family(&edges, origin, family, *scale, frame, &mut work, &mut out)?;
            }
        }
    }
    work.check()?;
    Ok(out.stats)
}

/// Prepare a styled path. Continuous strokes preserve original curve pieces;
/// dash lengths on curved paths use sampled paper arc length. Phase carries
/// across vertices; closed dashed paths start at their explicit seam.
/// Incremental sink results must be discarded on error.
pub fn emit_stroke(
    path: &[Seg2],
    closed: bool,
    frame: &ViewFrame,
    style: &StrokeStyle,
    tolerance_mm: f64,
    stop: &dyn Fn() -> bool,
    sink: &mut dyn FnMut(Item) -> Result<()>,
) -> Result<Preparation> {
    valid_tolerance(tolerance_mm)?;
    let mut work = Work::new(stop)?;
    let dash = style.dash(frame, 1.0)?;
    let path = map_path(path, frame, closed)?;
    let mut out = Output { sink, stats: Preparation::default() };
    if dash.lengths.is_empty() {
        out.stroke(path, closed, style.width_mm)?;
        work.check()?;
        return Ok(out.stats);
    }
    let mut count = 0;
    sample_count(&path, tolerance_mm, &mut count)?;
    out.stats.sampled_curves = has_curves(&path);
    let mut run = Vec::<Seg2>::new();
    let mut distance = 0.0;
    let mut last_ink_end = f64::NEG_INFINITY;
    for s in &path {
        work.check()?;
        let points = s.polyline(tolerance_mm);
        for p in points.windows(2) {
            let a = p[0];
            let b = p[1];
            require(paper_point(a) && paper_point(b), "描画曲線の近似座標が範囲外です。")?;
            let len = a.dist(b);
            require(len > EPS, "描画曲線の近似辺が退化しています。")?;
            let end = distance + len;
            dash.walk(distance, end, &mut work, |lo, hi| {
                let x = a.lerp(b, ((lo - distance) / len).clamp(0.0, 1.0));
                let y = a.lerp(b, ((hi - distance) / len).clamp(0.0, 1.0));
                if !run.is_empty()
                    && ((lo - last_ink_end).abs() > EPS
                        || run.last().is_some_and(|s| s.end().dist(x) > EPS))
                {
                    out.stroke(std::mem::take(&mut run), false, style.width_mm)?;
                }
                require(x.dist(y) > EPS, "線種の線が数値精度で退化しました。")?;
                run.push(Seg2::Line { a: x, b: y });
                last_ink_end = hi;
                Ok(())
            })?;
            distance = end;
        }
    }
    if !run.is_empty() {
        out.stroke(run, false, style.width_mm)?;
    }
    work.check()?;
    Ok(out.stats)
}
