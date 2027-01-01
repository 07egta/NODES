//! Static local/global goal solver. Based on Shape-Up (2012) and Projective
//! Dynamics (2014). The global solve is for increments, with hard pins eliminated.
mod project;
mod sparse;

use crate::engine::cancelled;
use crate::mesh_tools::{P, Stop, add, cross, dot, len, mul, sub, tick, unit};
use crate::model::{Curve, MAX_ITEMS, Mesh, Plane};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

const LIMIT: &str = "ソルバーの計算量・容量が上限を超えました。点・接続・反復を減らしてください。";
const NUMERIC: &str = "ソルバーが不安定です。座標、固定点、荷重と強さを確認してください。";
const INVALID: &str = "ゴールの点数、形状または設定値が無効です。";
const MAX_REFERENCES: usize = 160_000;
const MAX_WORK: usize = 150_000_000;

#[derive(Clone, Debug)]
pub enum Rule {
    Anchor { hard: bool, offset: P },
    Length { min: f64, max: f64, elastic: bool },
    Angle(f64),
    Hinge(f64),
    Coplanar,
    Cocircular,
    EqualLength,
    OnCurve(Arc<Curve>),
    OnPlane(Plane),
    OnMesh(Arc<Mesh>),
    Load(P),
    Pressure(f64),
    Smooth,
    Spheres(f64),
    Floor(f64),
    Box { min: P, max: P },
    PlanarQuad,
    Developable,
}

#[derive(Clone, Debug)]
pub struct Goal {
    pub rule: Rule,
    pub strength: f64,
    pub points: Vec<P>,
    /// Local indices. A closed path repeats its first index.
    pub paths: Vec<Vec<usize>>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub iterations: usize,
    pub tolerance: f64,
    pub weld: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            iterations: 500,
            tolerance: 1e-5,
            weld: 1e-6,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Solution {
    pub points: Vec<P>,
    pub paths: Vec<Vec<usize>>,
    pub meshes: Vec<Mesh>,
    pub residuals: Vec<f64>,
    pub iterations: usize,
    pub converged: bool,
    pub imbalance: f64,
    pub warning: Option<String>,
}

impl Rule {
    fn label(&self) -> &'static str {
        match self {
            Self::Anchor { .. } => "固定点",
            Self::Length { .. } => "長さ・ばね",
            Self::Angle(_) => "角度",
            Self::Hinge(_) => "折り角",
            Self::Coplanar => "同一平面",
            Self::Cocircular => "同一円",
            Self::EqualLength => "等長",
            Self::OnCurve(_) => "曲線上",
            Self::OnPlane(_) => "平面上",
            Self::OnMesh(_) => "メッシュ上",
            Self::Load(_) => "荷重",
            Self::Pressure(_) => "圧力",
            Self::Smooth => "平滑化",
            Self::Spheres(_) => "球の衝突",
            Self::Floor(_) => "床",
            Self::Box { .. } => "箱の内側",
            Self::PlanarQuad => "四角形の平面化",
            Self::Developable => "可展頂点",
        }
    }
    fn force(&self) -> bool {
        matches!(self, Self::Pressure(_) | Self::Load(_))
    }
}

fn valid(p: P) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= 1e9)
}

impl Goal {
    pub fn validate(&self, stop: Stop) -> Result<(), String> {
        if self.points.is_empty() || !(1e-8..=1e9).contains(&self.strength) {
            return Err(INVALID.into());
        }
        for (i, &p) in self.points.iter().enumerate() {
            tick(i, stop)?;
            if !valid(p) {
                return Err(INVALID.into());
            }
        }
        for (i, path) in self.paths.iter().enumerate() {
            tick(i, stop)?;
            if path.len() < 2 || path.iter().any(|&v| v >= self.points.len()) {
                return Err(INVALID.into());
            }
        }
        if self
            .triangles
            .iter()
            .flatten()
            .any(|&i| i as usize >= self.points.len())
        {
            return Err(INVALID.into());
        }
        let ok = match &self.rule {
            Rule::Length { min, max, .. } => {
                (*min == -1. && *max == -1.) || (0. <= *min && *min <= *max && *max <= 1e9)
            }
            Rule::Angle(a) => (0.0..=180.).contains(a),
            Rule::Hinge(a) => (-180.0..=180.).contains(a),
            Rule::Spheres(r) => (1e-9..=1e9).contains(r),
            Rule::Anchor { offset, .. } | Rule::Load(offset) => valid(*offset),
            Rule::Pressure(p) => !self.triangles.is_empty() && p.abs() <= 1e9,
            Rule::Floor(z) => z.abs() <= 1e9,
            Rule::Box { min, max } => {
                valid(*min) && valid(*max) && (0..3).all(|k| min[k] <= max[k])
            }
            Rule::OnPlane(p) => {
                valid(p.origin)
                    && valid(p.x_axis)
                    && valid(p.y_axis)
                    && len(cross(p.x_axis, p.y_axis)) > 1e-12
            }
            Rule::OnCurve(c) => c.points.len() >= 2 && c.points.iter().copied().all(valid),
            Rule::OnMesh(m) => {
                crate::mesh_tools::raw_check(m, stop)?;
                !m.triangles.is_empty()
                    && m.triangles.iter().all(|t| {
                        let [a, b, c] = t.map(|i| m.vertices[i as usize]);
                        len(cross(sub(b, a), sub(c, a))) > 0.
                    })
            }
            _ => true,
        };
        if !ok {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

// Like cable_net::weld, but also admits isolated points and triangle vertices.
#[derive(Default)]
struct Weld {
    points: Vec<P>,
    grid: HashMap<[i64; 3], Vec<usize>>,
}
impl Weld {
    fn insert(&mut self, p: P, eps: f64) -> Result<usize, String> {
        let key = p.map(|v| {
            if eps == 0. {
                if v == 0. { 0 } else { v.to_bits() as i64 }
            } else {
                (v / eps).floor() as i64
            }
        });
        let span = |i: i64| {
            let r = i64::from(eps > 0.);
            i.saturating_sub(r)..=i.saturating_add(r)
        };
        let mut best = (eps, usize::MAX);
        for x in span(key[0]) {
            for y in span(key[1]) {
                for z in span(key[2]) {
                    if let Some(bucket) = self.grid.get(&[x, y, z]) {
                        for &i in bucket {
                            let [a, b, c] = sub(self.points[i], p);
                            let candidate = (a.hypot(b).hypot(c), i);
                            if candidate < best {
                                best = candidate;
                            }
                        }
                    }
                }
            }
        }
        if best.1 != usize::MAX {
            return Ok(best.1);
        }
        if self.points.len() >= MAX_ITEMS {
            return Err(LIMIT.into());
        }
        let i = self.points.len();
        self.points.push(p);
        self.grid.entry(key).or_default().push(i);
        Ok(i)
    }
}

struct Group<'a> {
    goal: &'a Goal,
    map: Vec<usize>,
    ids: Vec<usize>,
    paths: Vec<Vec<usize>>,
    edges: Vec<(usize, usize, f64)>,
    faces: Vec<[usize; 3]>,
}

impl<'a> Group<'a> {
    fn new(goal: &'a Goal, weld: &mut Weld, eps: f64, stop: Stop) -> Result<Self, String> {
        goal.validate(stop)?;
        let mut map = Vec::new();
        let mut ids = Vec::new();
        let mut seen = BTreeSet::new();
        for (j, &p) in goal.points.iter().enumerate() {
            tick(j, stop)?;
            let i = weld.insert(p, eps)?;
            if seen.insert(i) {
                ids.push(i);
            }
            map.push(i);
        }
        let mut paths: Vec<Vec<usize>> = goal
            .paths
            .iter()
            .map(|v| v.iter().map(|&i| map[i]).collect())
            .collect();
        let faces: Vec<_> = goal
            .triangles
            .iter()
            .map(|t| t.map(|i| map[i as usize]))
            .collect();
        if paths.is_empty()
            && faces.is_empty()
            && matches!(
                goal.rule,
                Rule::Angle(_)
                    | Rule::Hinge(_)
                    | Rule::Length { .. }
                    | Rule::EqualLength
                    | Rule::Smooth
                    | Rule::PlanarQuad
                    | Rule::Developable
                    | Rule::Coplanar
                    | Rule::Cocircular
            )
        {
            paths.push(map.clone());
        }
        if faces.iter().any(|&[a, b, c]| {
            a == b
                || b == c
                || c == a
                || len(cross(
                    sub(weld.points[b], weld.points[a]),
                    sub(weld.points[c], weld.points[a]),
                )) == 0.
        }) {
            return Err("結合後に面がつぶれます。点の結合距離を小さくしてください。".into());
        }
        for path in &paths {
            let n = open(path).len();
            if path.windows(2).any(|p| p[0] == p[1])
                || !match goal.rule {
                    Rule::Angle(_) => n == 3,
                    Rule::Hinge(_) | Rule::PlanarQuad => n == 4,
                    Rule::Developable => n >= 4,
                    Rule::Coplanar | Rule::Cocircular | Rule::Smooth => n >= 3,
                    _ => n >= 2,
                }
            {
                return Err(INVALID.into());
            }
        }
        if paths.is_empty()
            && matches!(
                goal.rule,
                Rule::Angle(_)
                    | Rule::Hinge(_)
                    | Rule::PlanarQuad
                    | Rule::Developable
                    | Rule::Coplanar
                    | Rule::Cocircular
                    | Rule::Smooth
            )
        {
            return Err("このゴールには点列または折れ線を接続してください。".into());
        }
        let mut edges = Vec::new();
        if matches!(goal.rule, Rule::Length { .. } | Rule::EqualLength) {
            let mut pairs = BTreeSet::new();
            for p in paths.iter().flat_map(|p| p.windows(2)) {
                pairs.insert((p[0].min(p[1]), p[0].max(p[1])));
            }
            for &[a, b, c] in &faces {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    pairs.insert((i.min(j), i.max(j)));
                }
            }
            for (i, j) in pairs {
                edges.push((i, j, len(sub(weld.points[i], weld.points[j]))));
            }
            if edges.is_empty() || (matches!(goal.rule, Rule::EqualLength) && edges.len() < 2) {
                return Err(INVALID.into());
            }
        }
        if matches!(goal.rule, Rule::Spheres(_)) && (ids.len() < 2 || ids.len() != map.len()) {
            return Err("球の中心は結合距離より離して2点以上置いてください。".into());
        }
        Ok(Self {
            goal,
            map,
            ids,
            paths,
            edges,
            faces,
        })
    }
}

fn open(p: &[usize]) -> &[usize] {
    if p.len() > 1 && p.first() == p.last() {
        &p[..p.len() - 1]
    } else {
        p
    }
}

fn spend(budget: &mut usize, n: usize) -> Result<(), String> {
    *budget = budget.checked_sub(n).ok_or(LIMIT)?;
    Ok(())
}

pub fn solve(goals: &[Goal], settings: Settings, stop: Stop) -> Result<Solution, String> {
    cancelled(stop)?;
    if goals.is_empty()
        || !(1..=5000).contains(&settings.iterations)
        || !(1e-10..=1e3).contains(&settings.tolerance)
        || !(settings.weld == 0. || (1e-9..=1e6).contains(&settings.weld))
    {
        return Err(INVALID.into());
    }
    let mut budget = MAX_REFERENCES;
    let mut weld = Weld::default();
    let mut groups = Vec::new();
    for (k, g) in goals.iter().enumerate() {
        tick(k, stop)?;
        spend(&mut budget, 1 + g.points.len() + g.triangles.len() * 3)?;
        for path in &g.paths {
            spend(&mut budget, path.len() + 1)?;
        }
        groups.push(
            Group::new(g, &mut weld, settings.weld, stop)
                .map_err(|e| format!("{}番 {}：{e}", k + 1, g.rule.label()))?,
        );
    }
    let mut x = weld.points;
    let n = x.len();
    let mut fixed = vec![false; n];
    for group in &groups {
        if let Rule::Anchor { hard: true, offset } = group.goal.rule {
            for (&i, &p) in group.map.iter().zip(&group.goal.points) {
                if !fixed[i] {
                    x[i] = add(p, offset);
                    fixed[i] = true;
                }
            }
        }
    }
    let mut matrix = sparse::Matrix::new(fixed.clone());
    for group in &groups {
        group.assemble(&mut matrix, stop)?;
    }
    let factor = matrix.factor(stop)?;
    let mut work = MAX_WORK;
    let cost = factor.cost * 2 + MAX_REFERENCES - budget;
    let mut rhs = vec![[0.; 3]; n];
    let mut residuals = vec![0.; groups.len()];
    let mut iterations = 0;
    let mut imbalance;
    let mut converged;
    'iteration: loop {
        cancelled(stop)?;
        spend(&mut work, cost)?;
        rhs.fill([0.; 3]);
        for (g, r) in groups.iter().zip(&mut residuals) {
            *r = g.project(&x, &mut rhs, &mut work, stop)?;
            if !r.is_finite() {
                return Err(NUMERIC.into());
            }
        }
        imbalance = 0_f64;
        for (i, v) in rhs.iter_mut().enumerate() {
            if fixed[i] {
                *v = [0.; 3];
            }
            if !len(*v).is_finite() || !valid(x[i]) {
                return Err(NUMERIC.into());
            }
            imbalance = imbalance.max(len(*v));
        }
        converged = imbalance <= settings.tolerance;
        for (g, r) in groups.iter().zip(&mut residuals) {
            if g.goal.rule.force() {
                *r = g.ids.iter().map(|&i| len(rhs[i])).fold(0., f64::max);
            }
            if !matches!(g.goal.rule, Rule::Length { elastic: true, .. }) && *r > settings.tolerance
            {
                converged = false;
            }
        }
        if converged || iterations == settings.iterations || imbalance == 0. {
            break;
        }
        factor.solve(&mut rhs, stop)?;
        // An unsupported network can have a net translation load. Preserve
        // the last bounded iterate and its diagnostics instead of publishing
        // half an update or losing the names of the incompatible goals.
        let mut moved = false;
        for (&p, d) in x.iter().zip(&mut rhs) {
            *d = add(p, *d);
            if !valid(*d) {
                break 'iteration;
            }
            moved |= *d != p;
        }
        if !moved {
            break;
        }
        std::mem::swap(&mut x, &mut rhs);
        iterations += 1;
    }
    let warning = (!converged).then(|| {
        let mut worst: Vec<_> = residuals.iter().enumerate().collect();
        // An intentionally elastic extension is not a failed constraint.
        worst.sort_by(|&(i, a), &(j, b)| {
            let elastic = |k: usize| matches!(goals[k].rule, Rule::Length { elastic: true, .. });
            elastic(i).cmp(&elastic(j)).then_with(|| b.total_cmp(a))
        });
        let labels = worst.iter().take(3)
            .map(|&(i, r)| format!("{}番 {} {:.3e}", i + 1, goals[i].rule.label(), r))
            .collect::<Vec<_>>()
            .join("、");
        format!(
            "未収束（{iterations}回、力の不釣り合い {imbalance:.3e}）。残差の大きいゴール：{labels}。固定点と条件の矛盾、許容差を確認してください。"
        )
    });
    let mut paths = Vec::new();
    let mut meshes = Vec::new();
    let mut unique = BTreeSet::new();
    let mut mesh_keys = BTreeSet::new();
    for g in groups {
        cancelled(stop)?;
        for p in g.paths {
            if unique.insert(p.clone()) {
                paths.push(p);
            }
        }
        if !g.faces.is_empty() && mesh_keys.insert((g.map.clone(), &g.goal.triangles)) {
            let mesh = Mesh {
                vertices: g.map.iter().map(|&i| x[i]).collect(),
                triangles: g.goal.triangles.clone(),
            };
            meshes.push(mesh);
        }
    }
    Ok(Solution {
        points: x,
        paths,
        meshes,
        residuals,
        iterations,
        converged,
        imbalance,
        warning,
    })
}
