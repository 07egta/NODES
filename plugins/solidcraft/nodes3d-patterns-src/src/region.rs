//! 線から「抜く（盛る）部分」を求める 2D 演算。座標は 1 mm = 10^5 の整数に丸めて計算する。

use crate::{
    pattern::Role,
    shape::{Polyline, Pt, bounds, distance},
};
use clipper2_rust::{
    ClipType, EndType, FillRule, JoinType, Path64, Paths64, Point64, PolyTree64,
    boolean_op_tree_64, difference_64, inflate_paths_64, intersect_64, poly_tree_to_faces64,
    simplify_paths, union_subjects_64,
};

const SCALE: f64 = 1e5;
/// 線の丸い端を折れ線にする精度 (mm)。
const ROUND: f64 = 0.004;
/// これより短いがたつきは消す (mm)。
const NOISE: f64 = 2e-4;

/// 穴を持てる 1 つの領域。`outer` は反時計回り、`holes` は時計回り。
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub outer: Vec<Pt>,
    pub holes: Vec<Vec<Pt>>,
}

impl Face {
    pub fn area(&self) -> f64 {
        let holes: f64 = self.holes.iter().map(|h| crate::shape::area(h).abs()).sum();
        crate::shape::area(&self.outer).abs() - holes
    }
}

fn path(points: &[Pt]) -> Path64 {
    points
        .iter()
        .map(|p| Point64::new((p[0] * SCALE).round() as i64, (p[1] * SCALE).round() as i64))
        .collect()
}

fn points(path: &Path64) -> Vec<Pt> {
    path.iter()
        .map(|p| [p.x as f64 / SCALE, p.y as f64 / SCALE])
        .collect()
}

fn area(paths: &Paths64) -> f64 {
    paths.iter().map(clipper2_rust::area).sum::<f64>() / (SCALE * SCALE)
}

fn inset(paths: &Paths64, by: f64) -> Paths64 {
    let arc = ROUND * SCALE;
    inflate_paths_64(
        paths,
        -by * SCALE,
        JoinType::Round,
        EndType::Polygon,
        2.,
        arc,
    )
}

/// 模様を置ける範囲（面の輪郭から余白を引いたもの）。
#[derive(Clone, Debug)]
pub struct Field {
    paths: Paths64,
    bounds: [Pt; 2],
}

impl Field {
    pub fn new(outline: &Face, margin: f64) -> Option<Self> {
        let mut paths = vec![oriented(&outline.outer, true)];
        paths.extend(outline.holes.iter().map(|h| oriented(h, false)));
        let paths = inset(&paths, margin);
        let all: Vec<Pt> = paths.iter().flat_map(points).collect();
        let bounds = bounds(&all)?;
        (area(&paths) > 0.01).then_some(Self { paths, bounds })
    }

    pub fn bounds(&self) -> [Pt; 2] {
        self.bounds
    }

    pub fn area(&self) -> f64 {
        area(&self.paths)
    }

    /// `face` が範囲からはみ出していない。
    fn holds(&self, face: &Paths64) -> bool {
        let [lo, hi] = self.bounds.map(|p| path(&[p])[0]);
        let e = extent(&face[0]);
        if e[0] < lo.x || e[1] < lo.y || e[2] > hi.x || e[3] > hi.y {
            return false;
        }
        // 辺が軸に沿った長方形なら、これで確定する。
        if self.paths.len() == 1 && self.paths[0].len() == 4 {
            let [w, h] = [0, 1].map(|i| self.bounds[1][i] - self.bounds[0][i]);
            if (self.area() - w * h).abs() < 1e-6 {
                return true;
            }
        }
        let out = difference_64(face, &self.paths, FillRule::NonZero);
        area(&out).abs() < 1e-4 * area(face).abs() + 1e-6
    }
}

fn oriented(points: &[Pt], positive: bool) -> Path64 {
    let mut out = path(points);
    if (crate::shape::area(points) > 0.) != positive {
        out.reverse();
    }
    out
}

/// 模様の作り方。
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub role: Role,
    /// 線の太さ (mm)。`Role::Shapes` では使わない。
    pub web: f64,
    /// 線の側を使う（ますではなく）。
    pub invert: bool,
    /// はみ出すますを切らずに省く。
    pub whole: bool,
    /// 線で囲まれていない外側を捨てる（範囲を覆うとは限らない利用者のグラフ用）。
    pub enclosed: bool,
    /// 幅がこれより狭い切れ端を捨てる (mm)。
    pub least: f64,
}

/// 模様になる領域を求める。
pub fn faces(lines: &[Polyline], field: &Field, cut: &Cut) -> Result<Vec<Face>, String> {
    let found = match cut.role {
        Role::Lines => {
            let ribbons = ribbons(lines, cut.web)?;
            if cut.invert && !cut.whole {
                let kept = tree(
                    &intersect_64(&ribbons, &field.paths, FillRule::NonZero),
                    &Paths64::new(),
                );
                return Ok(kept.iter().filter_map(|f| finish(f, cut.least)).collect());
            }
            cells(&ribbons, field, cut.enclosed)
        }
        Role::Shapes => shapes(lines),
    };
    // 範囲に収まるますはそのまま使い、縁にかかるますだけを切る。
    let mut kept = Vec::with_capacity(found.len());
    for face in found {
        if field.holds(&face) {
            kept.push(face);
        } else if !cut.whole {
            kept.extend(tree(
                &intersect_64(&face, &field.paths, FillRule::NonZero),
                &Paths64::new(),
            ));
        }
    }
    if cut.invert {
        kept = tree(&field.paths, &kept.concat());
    }
    Ok(kept.iter().filter_map(|f| finish(f, cut.least)).collect())
}

/// 線を太さ `web` の帯にして 1 つにまとめる。
fn ribbons(lines: &[Polyline], web: f64) -> Result<Paths64, String> {
    let (mut closed, mut open) = (Paths64::new(), Paths64::new());
    for line in lines {
        let p = path(&line.points);
        match (line.closed && p.len() > 2, p.len()) {
            (_, 0 | 1) => {}
            (true, _) => closed.push(p),
            (false, _) => open.push(p),
        }
    }
    if closed.is_empty() && open.is_empty() {
        return Err("模様の線がありません。".into());
    }
    let (delta, arc) = (web * 0.5 * SCALE, ROUND * SCALE);
    // 丸い継ぎ目は、ますの角より必ず内側に収まる。とがらせると隣のますへ突き出してしまう。
    let mut all = inflate_paths_64(&closed, delta, JoinType::Round, EndType::Joined, 2., arc);
    all.extend(inflate_paths_64(
        &open,
        delta,
        JoinType::Round,
        EndType::Round,
        2.,
        arc,
    ));
    Ok(union_subjects_64(&all, FillRule::NonZero))
}

/// 帯で区切られた領域。1 要素が 1 つのます（外周と穴）。
fn cells(ribbons: &Paths64, field: &Field, enclosed: bool) -> Vec<Paths64> {
    let all: Vec<Pt> = ribbons
        .iter()
        .flat_map(points)
        .chain(field.bounds)
        .collect();
    let Some([lo, hi]) = bounds(&all) else {
        return Vec::new();
    };
    let pad = 1.;
    let sheet = path(&[
        [lo[0] - pad, lo[1] - pad],
        [hi[0] + pad, lo[1] - pad],
        [hi[0] + pad, hi[1] + pad],
        [lo[0] - pad, hi[1] + pad],
    ]);
    let edge = sheet[0].x;
    let mut out = tree(&vec![sheet], ribbons);
    if enclosed {
        out.retain(|face| face[0].iter().all(|p| p.x != edge));
    }
    out
}

fn tree(subject: &Paths64, clip: &Paths64) -> Vec<Paths64> {
    let mut tree = PolyTree64::new();
    let op = if clip.is_empty() {
        ClipType::Union
    } else {
        ClipType::Difference
    };
    boolean_op_tree_64(op, FillRule::NonZero, subject, clip, &mut tree);
    poly_tree_to_faces64(&tree)
        .into_iter()
        .map(|f| std::iter::once(f.outer).chain(f.holes).collect())
        .collect()
}

/// 閉じた線の内側。重なりはまとめ、入れ子は「穴の中の島」として扱う。
fn shapes(lines: &[Polyline]) -> Vec<Paths64> {
    let mut rings: Vec<(Path64, [i64; 4])> = lines
        .iter()
        .filter(|l| l.closed && l.points.len() > 2)
        .map(|l| oriented(&l.points, true))
        .map(|p| {
            let e = extent(&p);
            (p, e)
        })
        .collect();
    // 左から順に見て、外接の長方形がほかと重ならない輪は、まとめる計算を省く。
    rings.sort_by_key(|r| r.1[0]);
    let mut touches = vec![false; rings.len()];
    for i in 0..rings.len() {
        let a = rings[i].1;
        for j in i + 1..rings.len() {
            let b = rings[j].1;
            if b[0] > a[2] {
                break;
            }
            if b[1] <= a[3] && b[3] >= a[1] {
                (touches[i], touches[j]) = (true, true);
            }
        }
    }
    let mut alone = Vec::new();
    let mut crowd = Vec::new();
    for ((ring, _), touches) in rings.into_iter().zip(touches) {
        if touches {
            crowd.push(ring)
        } else {
            alone.push(vec![ring])
        }
    }
    alone.extend(merge(crowd));
    alone
}

fn merge(rings: Paths64) -> Vec<Paths64> {
    if rings.is_empty() {
        return Vec::new();
    }
    let mut rings: Vec<(Path64, f64)> = rings
        .into_iter()
        .map(|p| {
            let size = clipper2_rust::area(&p).abs();
            (p, size)
        })
        .collect();
    // 大きい輪から順に、完全に中へ入っている輪だけを裏返す。
    rings.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut depth: Vec<usize> = Vec::with_capacity(rings.len());
    for i in 0..rings.len() {
        let inner = &rings[i];
        let level = rings[..i]
            .iter()
            .filter(|outer| outer.1 > inner.1 && contains(&outer.0, &inner.0))
            .count();
        depth.push(level);
    }
    let mut result = Paths64::new();
    for level in 0..=depth.iter().copied().max().unwrap_or(0) {
        let layer: Paths64 = rings
            .iter()
            .zip(&depth)
            .filter(|(_, d)| **d == level)
            .map(|(r, _)| r.0.clone())
            .collect();
        if level % 2 == 0 {
            result.extend(layer);
            result = union_subjects_64(&result, FillRule::NonZero);
        } else {
            result = difference_64(&result, &layer, FillRule::NonZero);
        }
    }
    tree(&result, &Paths64::new())
}

fn contains(outer: &Path64, inner: &Path64) -> bool {
    let (o, i) = (extent(outer), extent(inner));
    if o[0] > i[0] || o[1] > i[1] || o[2] < i[2] || o[3] < i[3] {
        return false;
    }
    let out = difference_64(
        &vec![inner.clone()],
        &vec![outer.clone()],
        FillRule::NonZero,
    );
    area(&out).abs() < 1e-6
}

fn extent(path: &Path64) -> [i64; 4] {
    path.iter()
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |e, p| {
            [e[0].min(p.x), e[1].min(p.y), e[2].max(p.x), e[3].max(p.y)]
        })
}

/// 細かいがたつきを取って mm へ戻す。狭すぎる切れ端なら `None`。
fn finish(face: &Paths64, least: f64) -> Option<Face> {
    let clean = simplify_paths(face, NOISE * SCALE, true);
    let half = least * 0.5 * SCALE;
    let core = inflate_paths_64(&clean, -half, JoinType::Miter, EndType::Polygon, 2., 0.);
    if core.is_empty() || clean[0].len() < 3 {
        return None;
    }
    let holes = clean[1..].iter().filter(|h| h.len() > 2);
    Some(Face {
        outer: points(&clean[0]),
        holes: holes.map(points).collect(),
    })
}

/// 前に置いた丸と重なる・近すぎる丸を省く。戻り値は省いた数。
pub fn drop_conflicts(lines: &mut Vec<Polyline>, gap: f64) -> usize {
    let before = lines.len();
    let mut kept: Vec<(Pt, f64)> = Vec::with_capacity(before);
    lines.retain(|line| {
        let Some(range) = bounds(&line.points) else {
            return false;
        };
        let (c, r) = (
            crate::shape::center(range),
            (range[1][0] - range[0][0]) * 0.5,
        );
        let free = kept.iter().all(|(d, s)| distance(c, *d) >= r + s + gap);
        if free {
            kept.push((c, r));
        }
        free
    });
    before - lines.len()
}
