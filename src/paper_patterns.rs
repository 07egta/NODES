//! Rigid planar panel patterns (millimetres). No curved-surface or folding solver.
use solidcraft_geom::{Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

const EPS: f64 = 1e-7;
const MAX_PANELS: usize = 512;
const MAX_VERTICES: usize = 4096;
const MAX_CORNERS: usize = 32;
const MAX_TOTAL_CORNERS: usize = 4096;
const LIMIT: f64 = 100_000.0;

pub type Edge = [usize; 2];
type Result<T> = std::result::Result<T, String>;

/// Consistently wound convex planar faces; vertex identity is explicit, not welded by distance.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanelMesh {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<Vec<usize>>,
}

/// One counterclockwise polygon per source face, in exactly the original corner order.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    pub panels: Vec<Vec<Vec2>>,
    /// Interior edges that are slit/separated, using original vertex IDs.
    pub cuts: Vec<Edge>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Cut,
    Mountain,
    Valley,
    Flat,
    TabFold,
}

impl LineKind {
    fn layer(self) -> &'static str {
        match self {
            Self::Cut => "CUT",
            Self::Mountain => "MOUNTAIN",
            Self::Valley => "VALLEY",
            Self::Flat => "FLAT",
            Self::TabFold => "TAB_FOLD",
        }
    }

    fn color(self) -> &'static str {
        match self {
            Self::Cut => "#000000",
            Self::Mountain => "#c02020",
            Self::Valley => "#2050c0",
            Self::Flat => "#888888",
            Self::TabFold => "#008060",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub points: [Vec2; 2],
    pub kind: LineKind,
    pub seam: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hinge {
    pub edge: Edge,
    pub panels: [usize; 2],
    /// Positive is mountain for outward-oriented faces; zero is coplanar.
    pub angle_rad: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seam {
    pub number: usize,
    pub edge: Edge,
    pub panels: [usize; 2],
    /// None means a collision-free tab could not be placed or tabs were disabled.
    pub tab_panel: Option<usize>,
    /// True for a slit drawn once, which is not a glue-join instruction.
    pub coincident_slit: bool,
}

/// Geometric assembly guide, not a guaranteed collision-free physical folding sequence.
#[derive(Clone, Debug, PartialEq)]
pub enum AssemblyStep {
    StartPanel {
        panel: usize,
    },
    FoldPanel {
        parent: usize,
        panel: usize,
        edge: Edge,
        angle_rad: f64,
    },
    CheckHinge {
        edge: Edge,
        panels: [usize; 2],
    },
    CloseSeam {
        number: usize,
        panels: [usize; 2],
        tab_panel: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub seam: usize,
    pub panel: usize,
    pub polygon: Vec<Vec2>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub source_area_mm2: f64,
    pub flat_area_mm2: f64,
    pub max_distance_error_mm: f64,
    /// Error when each flat panel is rigidly mapped back into its source face frame.
    pub max_reconstruction_error_mm: f64,
    /// All edges have two oppositely directed uses; not a solid/self-intersection certificate.
    pub closed_edge_incidence: bool,
    /// Maximum reconstructed endpoint gap across all shared edges, including cut seams.
    pub max_seam_gap_mm: f64,
    /// Count of islands linked by retained hinges; each has its own root alignment.
    pub hinge_components: usize,
    /// Reconstruction from one root per island and relative signed dihedral angles.
    pub max_hinge_reconstruction_error_mm: f64,
    pub max_hinge_seam_gap_mm: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    layout: Layout,
    lines: Vec<Line>,
    hinges: Vec<Hinge>,
    seams: Vec<Seam>,
    tabs: Vec<Tab>,
    assembly: Vec<usize>,
    assembly_steps: Vec<AssemblyStep>,
    reconstructed: Vec<Vec<Vec3>>,
    metrics: Metrics,
    seam_labels: Vec<(Vec2, String)>,
}

#[derive(Clone, Copy)]
struct Frame {
    origin: Vec3,
    x: Vec3,
    y: Vec3,
    n: Vec3,
}

#[derive(Clone, Copy)]
struct Side {
    face: usize,
    corner: usize,
    a: usize,
    b: usize,
}

#[derive(Clone, Copy)]
struct FoldPose {
    origin2: Vec2,
    axis2: Vec2,
    origin3: Vec3,
    x3: Vec3,
    y3: Vec3,
}

impl FoldPose {
    fn map(self, p: Vec2) -> Vec3 {
        let v = p - self.origin2;
        self.origin3 + self.x3 * self.axis2.dot(v) + self.y3 * self.axis2.perp().dot(v)
    }

    fn across(self, edge: [Vec2; 2], child: [Vec2; 2], angle: f64) -> Result<Self> {
        let start = self.map(edge[0]);
        let end = self.map(edge[1]);
        let axis = unit(end - start)?;
        let normal = self.x3.cross(self.y3);
        let (sin, cos) = angle.sin_cos();
        // Rodrigues rotation: the child's normal turns about the parent's directed edge.
        let next_normal = unit(
            normal * cos + axis.cross(normal) * sin + axis * (axis.dot(normal) * (1.0 - cos)),
        )?;
        let x3 = -axis;
        Ok(Self {
            origin2: child[0],
            axis2: (child[1] - child[0]) / child[1].dist(child[0]),
            origin3: end,
            x3,
            y3: next_normal.cross(x3),
        })
    }
}

struct Prepared {
    frames: Vec<Frame>,
    local: Vec<Vec<Vec2>>,
    edges: BTreeMap<Edge, Vec<Side>>,
}

fn key(a: usize, b: usize) -> Edge {
    [a.min(b), a.max(b)]
}

fn area(p: &[Vec2]) -> f64 {
    // Translate before summing to avoid cancellation far from the origin.
    let o = p[0];
    p.iter()
        .zip(p.iter().cycle().skip(1))
        .map(|(&a, &b)| (a - o).cross(b - o))
        .sum::<f64>()
        * 0.5
}

fn sides(p: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    p.iter().copied().zip(p.iter().copied().cycle().skip(1))
}

fn convex(p: &[Vec2]) -> bool {
    p.len() >= 3
        && p.iter()
            .all(|v| v.is_finite() && v.x.abs() <= LIMIT && v.y.abs() <= LIMIT)
        && sides(p).enumerate().all(|(i, (a, b))| {
            let d = b - a;
            d.len() > EPS
                && p.iter().enumerate().all(|(j, &v)| {
                    j == i || j == (i + 1) % p.len() || d.cross(v - a) > EPS * d.len()
                })
        })
        && area(p) > EPS * EPS
}

/// Separating-axis test for strictly convex polygons. Boundary-only contact is allowed.
fn overlaps(a: &[Vec2], b: &[Vec2]) -> bool {
    for axis in [Vec2::X, Vec2::Y] {
        let bounds = |p: &[Vec2]| {
            p.iter()
                .map(|&v| axis.dot(v))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
                    (lo.min(t), hi.max(t))
                })
        };
        let (al, ah) = bounds(a);
        let (bl, bh) = bounds(b);
        if ah.min(bh) - al.max(bl) <= EPS {
            return false;
        }
    }
    let separated = sides(a).chain(sides(b)).any(|(p, q)| {
        let axis = (q - p).perp();
        let project = |poly: &[Vec2]| {
            poly.iter()
                .map(|&v| axis.dot(v - p))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
                    (lo.min(t), hi.max(t))
                })
        };
        let (al, ah) = project(a);
        let (bl, bh) = project(b);
        ah.min(bh) - al.max(bl) <= EPS * axis.len()
    });
    !separated
}

fn unit(v: Vec3) -> Result<Vec3> {
    v.normalized().ok_or_else(|| "退化したパネルです。".into())
}

fn prepare(mesh: &PanelMesh) -> Result<Prepared> {
    if mesh.faces.is_empty()
        || mesh.faces.len() > MAX_PANELS
        || mesh.vertices.len() > MAX_VERTICES
        || mesh
            .vertices
            .iter()
            .any(|v| !v.is_finite() || v.x.abs().max(v.y.abs()).max(v.z.abs()) > LIMIT)
    {
        return Err("パネル数・座標が範囲外です。".into());
    }
    let mut frames = Vec::new();
    let mut local = Vec::new();
    let mut edges: BTreeMap<Edge, Vec<Side>> = BTreeMap::new();
    let mut unique = BTreeSet::new();
    let mut corners = 0;
    for (face, ids) in mesh.faces.iter().enumerate() {
        if !(3..=MAX_CORNERS).contains(&ids.len())
            || ids.iter().any(|&id| id >= mesh.vertices.len())
        {
            return Err(format!("パネル {face}: 頂点数またはIDが不正です。"));
        }
        corners += ids.len();
        if corners > MAX_TOTAL_CORNERS {
            return Err("パネル頂点の合計は最大4096です。".into());
        }
        let sorted: BTreeSet<_> = ids.iter().copied().collect();
        if sorted.len() != ids.len() || !unique.insert(sorted) {
            return Err(format!("パネル {face}: 頂点または面が重複しています。"));
        }
        let o = mesh.vertices[ids[0]];
        let x = unit(mesh.vertices[ids[1]] - o)?;
        let n = unit(x.cross(mesh.vertices[ids[2]] - o))?;
        let y = n.cross(x);
        let mut points = Vec::new();
        for &id in ids {
            let v = mesh.vertices[id] - o;
            if n.dot(v).abs() > EPS {
                return Err(format!("パネル {face}: 非平面です。曲面近似は別処理です。"));
            }
            points.push(Vec2::new(x.dot(v), y.dot(v)));
        }
        if !convex(&points) {
            return Err(format!("パネル {face}: 厳密凸・非退化の面が必要です。"));
        }
        frames.push(Frame { origin: o, x, y, n });
        local.push(points);
        for (corner, (&a, &b)) in ids.iter().zip(ids.iter().cycle().skip(1)).enumerate() {
            let uses = edges.entry(key(a, b)).or_default();
            if uses.len() >= 2 || uses.first().is_some_and(|s| s.a != b || s.b != a) {
                return Err(format!("辺 {a}-{b}: 非多様体または面の向きが不整合です。"));
            }
            uses.push(Side { face, corner, a, b });
        }
    }
    Ok(Prepared {
        frames,
        local,
        edges,
    })
}

fn cut_set(p: &Prepared, cuts: &[Edge]) -> Result<BTreeSet<Edge>> {
    let mut set = BTreeSet::new();
    if cuts.len() > p.edges.len() {
        return Err("切断辺が多すぎます。".into());
    }
    for &[a, b] in cuts {
        let e = key(a, b);
        if !p.edges.get(&e).is_some_and(|s| s.len() == 2) || !set.insert(e) {
            return Err(format!("切断辺 {a}-{b} が不正または重複しています。"));
        }
    }
    Ok(set)
}

fn segment(poly: &[Vec2], s: Side) -> [Vec2; 2] {
    [poly[s.corner], poly[(s.corner + 1) % poly.len()]]
}

fn place(poly: &[Vec2], side: Side, target: [Vec2; 2]) -> Vec<Vec2> {
    let [a, b] = segment(poly, side);
    let u = (b - a) / a.dist(b);
    let v = (target[1] - target[0]) / target[0].dist(target[1]);
    poly.iter()
        .map(|&p| {
            let d = p - a;
            target[0] + v * u.dot(d) + v.perp() * u.perp().dot(d)
        })
        .collect()
}

fn neighbors(p: &Prepared, cuts: &BTreeSet<Edge>) -> Vec<Vec<(Side, Side)>> {
    let mut links = vec![Vec::new(); p.local.len()];
    for (edge, uses) in &p.edges {
        if let [a, b] = uses.as_slice()
            && !cuts.contains(edge)
        {
            links[a.face].push((*a, *b));
            links[b.face].push((*b, *a));
        }
    }
    links
}

// Contacts are allowed only at a point or on a whole shared source edge.
// Reject unrelated collinear cutter paths while another hinge can still be tried.
fn compatible_contact(
    mesh: &PanelMesh,
    face: usize,
    poly: &[Vec2],
    other_face: usize,
    other: &[Vec2],
) -> bool {
    let ids = &mesh.faces[face];
    let other_ids = &mesh.faces[other_face];
    sides(poly).enumerate().all(|(i, (a, b))| {
        sides(other).enumerate().all(|(j, (c, d))| {
            !shared_segment([a, b], [c, d])
                || (ids[i] == other_ids[(j + 1) % other_ids.len()]
                    && ids[(i + 1) % ids.len()] == other_ids[j]
                    && a.dist(d) <= EPS
                    && b.dist(c) <= EPS)
        })
    })
}

/// Deterministic greedy edge unfolding. Tries alternate hinges before opening another island.
/// Explicit cuts are never used as hinges. No guarantee of a globally minimum-cut net.
pub fn unfold(mesh: &PanelMesh, cuts: &[Edge], tab_width_mm: f64) -> Result<Pattern> {
    if !(0.0..=LIMIT).contains(&tab_width_mm) {
        return Err("のりしろ幅が不正です。".into());
    }
    let p = prepare(mesh)?;
    let mut cut = cut_set(&p, cuts)?;
    let links = neighbors(&p, &cut);
    let mut flat: Vec<Option<Vec<Vec2>>> = vec![None; p.local.len()];
    let mut kept = BTreeSet::new();
    let mut right = 0.0_f64;
    for root in 0..flat.len() {
        if flat[root].is_some() {
            continue;
        }
        let min_x = p.local[root]
            .iter()
            .map(|v| v.x)
            .fold(f64::INFINITY, f64::min);
        let start = p.local[root]
            .iter()
            .map(|&v| v + Vec2::new(right - min_x, 0.0))
            .collect::<Vec<_>>();
        // A new island can expand left of its seed; translate the whole island afterwards.
        flat[root] = Some(start);
        let mut island = vec![root];
        let mut queue = VecDeque::from([root]);
        while let Some(parent) = queue.pop_front() {
            for &(a, b) in &links[parent] {
                if flat[b.face].is_some() {
                    continue;
                }
                let source = flat[parent].as_ref().ok_or("missing parent panel")?;
                let [u, v] = segment(source, a);
                let candidate = place(&p.local[b.face], b, [v, u]);
                if !convex(&candidate)
                    || island.iter().any(|&id| {
                        flat[id].as_ref().is_some_and(|other| {
                            overlaps(other, &candidate)
                                || !compatible_contact(mesh, b.face, &candidate, id, other)
                        })
                    })
                {
                    continue;
                }
                flat[b.face] = Some(candidate);
                kept.insert(key(a.a, a.b));
                island.push(b.face);
                queue.push_back(b.face);
            }
        }
        let left = island
            .iter()
            .filter_map(|&id| flat[id].as_ref())
            .flatten()
            .map(|v| v.x)
            .fold(f64::INFINITY, f64::min);
        let shift = right - left;
        for id in island {
            if let Some(poly) = &mut flat[id] {
                for v in poly {
                    v.x += shift;
                    right = right.max(v.x);
                }
            }
        }
        // Leave room for tabs on both neighboring islands.
        right += 1.0 + 2.0 * tab_width_mm;
    }
    // A cycle need not be slit if its entire shared edge already meets in the flat layout.
    // In particular a flat tessellated sheet should remain a sheet.
    for (e, uses) in &p.edges {
        if let [a, b] = uses.as_slice()
            && !cut.contains(e)
            && !kept.contains(e)
        {
            let pa = flat[a.face].as_ref().ok_or("missing panel")?;
            let pb = flat[b.face].as_ref().ok_or("missing panel")?;
            let [u, v] = segment(pa, *a);
            let [x, y] = segment(pb, *b);
            if u.dist(y) <= EPS && v.dist(x) <= EPS {
                kept.insert(*e);
            }
        }
        if uses.len() == 2 && !kept.contains(e) {
            cut.insert(*e);
        }
    }
    let panels = flat
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("missing panel")?;
    from_layout(
        mesh,
        Layout {
            panels,
            cuts: cut.into_iter().collect(),
        },
        tab_width_mm,
    )
}

fn same_segment(a: [Vec2; 2], b: [Vec2; 2]) -> bool {
    (a[0].dist(b[0]) <= EPS && a[1].dist(b[1]) <= EPS)
        || (a[0].dist(b[1]) <= EPS && a[1].dist(b[0]) <= EPS)
}

// Positive-length collinear contact is ambiguous for a cutter, even if panel areas are disjoint.
fn shared_segment([a, b]: [Vec2; 2], [c, d]: [Vec2; 2]) -> bool {
    let u = (b - a) / a.dist(b);
    if u.cross(c - a).abs() > EPS || u.cross(d - a).abs() > EPS {
        return false;
    }
    let x = u.dot(c - a);
    let y = u.dot(d - a);
    a.dist(b).min(x.max(y)) - 0.0_f64.max(x.min(y)) > EPS
}

fn tab_polygon([a, b]: [Vec2; 2], width: f64) -> Vec<Vec2> {
    let d = b - a;
    let w = width.min(d.len() * 0.25);
    let out = d.perp() * (-w / d.len());
    vec![b, a, a + d * 0.2 + out, b - d * 0.2 + out]
}

fn add_line(lines: &mut Vec<Line>, points: [Vec2; 2], kind: LineKind, seam: Option<usize>) {
    lines.push(Line { points, kind, seam });
}

/// Validate an edited pattern against folded source geometry before emitting manufacturing lines.
/// Distance checks include every diagonal; no nonrigid scaling or mirrored faces are accepted.
pub fn from_layout(mesh: &PanelMesh, mut layout: Layout, tab_width_mm: f64) -> Result<Pattern> {
    let p = prepare(mesh)?;
    let cut = cut_set(&p, &layout.cuts)?;
    layout.cuts = cut.iter().copied().collect();
    if layout.panels.len() != p.local.len() || !(0.0..=LIMIT).contains(&tab_width_mm) {
        return Err("パネル数またはのりしろ幅が不正です。".into());
    }
    let mut metrics = Metrics {
        source_area_mm2: 0.0,
        flat_area_mm2: 0.0,
        max_distance_error_mm: 0.0,
        max_reconstruction_error_mm: 0.0,
        closed_edge_incidence: p.edges.values().all(|s| s.len() == 2),
        max_seam_gap_mm: 0.0,
        hinge_components: 0,
        max_hinge_reconstruction_error_mm: 0.0,
        max_hinge_seam_gap_mm: 0.0,
    };
    let mut restored = Vec::new();
    for (id, (poly, local)) in layout.panels.iter().zip(&p.local).enumerate() {
        if poly.len() != local.len() || !convex(poly) {
            return Err(format!("パネル {id}: 展開形状が不正です。"));
        }
        let frame = p.frames[id];
        let axis = (poly[1] - poly[0]) / poly[1].dist(poly[0]);
        let mut restored_face = Vec::new();
        for (i, &a) in poly.iter().enumerate() {
            for (j, &b) in poly.iter().enumerate().skip(i + 1) {
                let error = (a.dist(b) - local[i].dist(local[j])).abs();
                metrics.max_distance_error_mm = metrics.max_distance_error_mm.max(error);
            }
            let d = a - poly[0];
            let rebuilt = frame.origin + frame.x * axis.dot(d) + frame.y * axis.perp().dot(d);
            metrics.max_reconstruction_error_mm = metrics
                .max_reconstruction_error_mm
                .max(rebuilt.dist(mesh.vertices[mesh.faces[id][i]]));
            restored_face.push(rebuilt);
        }
        restored.push(restored_face);
        metrics.source_area_mm2 += area(local);
        metrics.flat_area_mm2 += area(poly);
        for (other, q) in layout.panels.iter().enumerate().take(id) {
            if overlaps(poly, q) {
                return Err(format!("展開パネル {other} と {id} が重なっています。"));
            }
        }
    }
    if metrics.max_distance_error_mm > EPS || metrics.max_reconstruction_error_mm > EPS {
        return Err("辺長・対角長または剛体復元の誤差が許容範囲外です。".into());
    }
    let mut lines = Vec::new();
    let mut hinges = Vec::new();
    let mut seams = Vec::new();
    let mut tabs: Vec<Tab> = Vec::new();
    let mut seam_labels = Vec::new();
    for (edge, uses) in &p.edges {
        let a = uses[0];
        let ab = segment(&layout.panels[a.face], a);
        let [_, b] = uses.as_slice() else {
            add_line(&mut lines, ab, LineKind::Cut, None);
            continue;
        };
        let ba = segment(&layout.panels[b.face], *b);
        let ra = &restored[a.face];
        let rb = &restored[b.face];
        let gap = ra[a.corner]
            .dist(rb[(b.corner + 1) % rb.len()])
            .max(ra[(a.corner + 1) % ra.len()].dist(rb[b.corner]));
        metrics.max_seam_gap_mm = metrics.max_seam_gap_mm.max(gap);
        if gap > EPS {
            return Err(format!("辺 {edge:?} の復元端点が一致しません。"));
        }
        if !cut.contains(edge) {
            if ab[0].dist(ba[1]) > EPS || ab[1].dist(ba[0]) > EPS {
                return Err(format!("折線 {edge:?} の端点が一致しません。"));
            }
            let axis = unit(mesh.vertices[a.b] - mesh.vertices[a.a])?;
            let n0 = p.frames[a.face].n;
            let n1 = p.frames[b.face].n;
            let angle = axis.dot(n0.cross(n1)).atan2(n0.dot(n1));
            if (angle.abs() - std::f64::consts::PI).abs() <= EPS {
                return Err("180度で面が重なる折線は未対応です。".into());
            }
            let kind = if angle > EPS {
                LineKind::Mountain
            } else if angle < -EPS {
                LineKind::Valley
            } else {
                LineKind::Flat
            };
            hinges.push(Hinge {
                edge: *edge,
                panels: [a.face, b.face],
                angle_rad: angle,
            });
            add_line(&mut lines, ab, kind, None);
            continue;
        }
        let number = seams.len() + 1;
        let mut tab_panel = None;
        // Coincident slit sides are one physical cut, not a glue flap.
        let coincident_slit = same_segment(ab, ba);
        if coincident_slit {
            add_line(&mut lines, ab, LineKind::Cut, Some(number));
            seam_labels.push(((ab[0] + ab[1]) * 0.5, format!("S{number}")));
        } else {
            if tab_width_mm > EPS {
                for (side, s) in [(a, ab), (*b, ba)] {
                    let poly = tab_polygon(s, tab_width_mm);
                    if convex(&poly)
                        && !layout.panels.iter().any(|q| overlaps(q, &poly))
                        && !tabs.iter().any(|t| overlaps(&t.polygon, &poly))
                        && !sides(&poly).skip(1).any(|(u, v)| {
                            layout
                                .panels
                                .iter()
                                .any(|q| sides(q).any(|(c, d)| shared_segment([u, v], [c, d])))
                                || tabs.iter().any(|t| {
                                    sides(&t.polygon).any(|(c, d)| shared_segment([u, v], [c, d]))
                                })
                        })
                    {
                        tab_panel = Some(side.face);
                        tabs.push(Tab {
                            seam: number,
                            panel: side.face,
                            polygon: poly,
                        });
                        break;
                    }
                }
            }
            for (side, s) in [(a, ab), (*b, ba)] {
                let kind = if tab_panel == Some(side.face) {
                    LineKind::TabFold
                } else {
                    LineKind::Cut
                };
                add_line(&mut lines, s, kind, Some(number));
                seam_labels.push(((s[0] + s[1]) * 0.5, format!("S{number}")));
            }
            if let Some(tab) = tabs.last().filter(|t| t.seam == number) {
                for (u, v) in sides(&tab.polygon).skip(1) {
                    add_line(&mut lines, [u, v], LineKind::Cut, Some(number));
                }
            }
        }
        seams.push(Seam {
            number,
            edge: *edge,
            panels: [a.face, b.face],
            tab_panel,
            coincident_slit,
        });
    }
    // Detect overlapping tool paths after hinges and paired slit sides have been deduplicated.
    for (i, line) in lines.iter().enumerate() {
        if lines[..i]
            .iter()
            .any(|other| shared_segment(line.points, other.points))
        {
            return Err(format!("加工線 {i} が別の加工線と重複しています。"));
        }
    }
    let links = neighbors(&p, &cut);
    let angles: BTreeMap<_, _> = hinges.iter().map(|h| (h.edge, h.angle_rad)).collect();
    let mut assembly = Vec::new();
    let mut assembly_steps = Vec::new();
    let mut poses = vec![None; p.local.len()];
    let mut tree_hinges = BTreeSet::new();
    for root in 0..poses.len() {
        if poses[root].is_some() {
            continue;
        }
        metrics.hinge_components += 1;
        let poly = &layout.panels[root];
        let frame = p.frames[root];
        poses[root] = Some(FoldPose {
            origin2: poly[0],
            axis2: (poly[1] - poly[0]) / poly[1].dist(poly[0]),
            origin3: frame.origin,
            x3: frame.x,
            y3: frame.y,
        });
        assembly_steps.push(AssemblyStep::StartPanel { panel: root });
        let mut queue = VecDeque::from([root]);
        while let Some(id) = queue.pop_front() {
            assembly.push(id);
            let pose = poses[id].ok_or("missing assembly pose")?;
            for &(a, b) in &links[id] {
                if poses[b.face].is_some() {
                    continue;
                }
                let edge = key(a.a, a.b);
                let angle = *angles.get(&edge).ok_or("missing hinge angle")?;
                // Reversing both the directed edge and the normal order preserves the sign.
                poses[b.face] = Some(pose.across(
                    segment(&layout.panels[id], a),
                    segment(&layout.panels[b.face], b),
                    angle,
                )?);
                tree_hinges.insert(edge);
                assembly_steps.push(AssemblyStep::FoldPanel {
                    parent: id,
                    panel: b.face,
                    edge,
                    angle_rad: angle,
                });
                queue.push_back(b.face);
            }
        }
    }
    let mut reconstructed = Vec::new();
    for (id, poly) in layout.panels.iter().enumerate() {
        let pose = poses[id].ok_or("missing assembly pose")?;
        let points: Vec<_> = poly.iter().map(|&v| pose.map(v)).collect();
        for (&v, &source) in points.iter().zip(&mesh.faces[id]) {
            let error = v.dist(mesh.vertices[source]);
            metrics.max_hinge_reconstruction_error_mm =
                metrics.max_hinge_reconstruction_error_mm.max(error);
        }
        reconstructed.push(points);
    }
    for (edge, uses) in &p.edges {
        if let [a, b] = uses.as_slice() {
            let ra = &reconstructed[a.face];
            let rb = &reconstructed[b.face];
            let gap = ra[a.corner]
                .dist(rb[(b.corner + 1) % rb.len()])
                .max(ra[(a.corner + 1) % ra.len()].dist(rb[b.corner]));
            metrics.max_hinge_seam_gap_mm = metrics.max_hinge_seam_gap_mm.max(gap);
            if gap > EPS {
                return Err(format!("折線伝播後の辺 {edge:?} が閉じません。"));
            }
        }
    }
    if metrics.max_hinge_reconstruction_error_mm > EPS {
        return Err("折線伝播による復元誤差が許容範囲外です。".into());
    }
    for hinge in &hinges {
        if !tree_hinges.contains(&hinge.edge) {
            assembly_steps.push(AssemblyStep::CheckHinge {
                edge: hinge.edge,
                panels: hinge.panels,
            });
        }
    }
    for seam in &seams {
        if !seam.coincident_slit {
            assembly_steps.push(AssemblyStep::CloseSeam {
                number: seam.number,
                panels: seam.panels,
                tab_panel: seam.tab_panel,
            });
        }
    }
    Ok(Pattern {
        layout,
        lines,
        hinges,
        seams,
        tabs,
        assembly,
        assembly_steps,
        reconstructed,
        metrics,
        seam_labels,
    })
}

/// Reuse the analytic Miura node's actual folded and flat vertex generator.
pub fn miura(values: [f64; 6], cuts: &[Edge], tab_width_mm: f64) -> Result<Pattern> {
    let (mesh, panels) = crate::origami::panel_layout(values)?;
    from_layout(
        &mesh,
        Layout {
            panels,
            cuts: cuts.to_vec(),
        },
        tab_width_mm,
    )
}

impl Pattern {
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn hinges(&self) -> &[Hinge] {
        &self.hinges
    }

    pub fn seams(&self) -> &[Seam] {
        &self.seams
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// Deterministic panel visitation order; seam numbers give pairing, not a collision-free path.
    pub fn assembly(&self) -> &[usize] {
        &self.assembly
    }

    pub fn assembly_steps(&self) -> &[AssemblyStep] {
        &self.assembly_steps
    }

    /// Panels rebuilt via retained hinges, using a single source root frame per island.
    pub fn reconstructed_panels(&self) -> &[Vec<Vec3>] {
        &self.reconstructed
    }

    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    fn labels(&self) -> Vec<(Vec2, String)> {
        let mut labels = Vec::new();
        for (step, &id) in self.assembly.iter().enumerate() {
            let poly = &self.layout.panels[id];
            let center = poly.iter().fold(Vec2::ZERO, |sum, &p| sum + p) / poly.len() as f64;
            labels.push((center, format!("P{}", step + 1)));
        }
        labels.extend(self.seam_labels.iter().cloned());
        labels
    }

    /// True-size SVG, y reflected for SVG's downwards axis. IDs are ASCII and generated internally.
    pub fn svg(&self) -> String {
        let mut lo = Vec2::new(f64::INFINITY, f64::INFINITY);
        let mut hi = Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in self.lines.iter().flat_map(|l| l.points) {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
        }
        let w = hi.x - lo.x + 10.0;
        let h = hi.y - lo.y + 10.0;
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"{} {} {w} {h}\">\n",
            lo.x - 5.0,
            -hi.y - 5.0
        );
        for l in &self.lines {
            let [a, b] = l.points;
            let dash = if l.kind == LineKind::Cut {
                ""
            } else {
                " stroke-dasharray=\"2 1\""
            };
            let _ = writeln!(
                out,
                "<line data-layer=\"{}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"0.2\"{dash}/>",
                l.kind.layer(),
                a.x,
                -a.y,
                b.x,
                -b.y,
                l.kind.color()
            );
        }
        for (p, label) in self.labels() {
            let _ = writeln!(
                out,
                "<text x=\"{}\" y=\"{}\" font-size=\"2\" text-anchor=\"middle\">{label}</text>",
                p.x, -p.y
            );
        }
        out.push_str("</svg>\n");
        out
    }

    /// Minimal ASCII DXF with millimetre units; classification is by layer, not line style.
    pub fn dxf(&self) -> String {
        let mut out = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        );
        out.push_str("0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n5\n1\n330\n0\n100\nAcDbSymbolTable\n70\n7\n");
        for (i, (layer, color)) in [
            ("0", 7),
            ("CUT", 7),
            ("MOUNTAIN", 1),
            ("VALLEY", 5),
            ("FLAT", 8),
            ("TAB_FOLD", 3),
            ("LABEL", 7),
        ]
        .into_iter()
        .enumerate()
        {
            let handle = i + 2;
            let _ = writeln!(
                out,
                "0\nLAYER\n5\n{handle:X}\n330\n1\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\n{layer}\n70\n0\n62\n{color}\n6\nCONTINUOUS"
            );
        }
        out.push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
        for l in &self.lines {
            let [a, b] = l.points;
            let _ = writeln!(
                out,
                "0\nLINE\n100\nAcDbEntity\n8\n{}\n100\nAcDbLine\n10\n{}\n20\n{}\n30\n0\n11\n{}\n21\n{}\n31\n0",
                l.kind.layer(),
                a.x,
                a.y,
                b.x,
                b.y
            );
        }
        for (p, label) in self.labels() {
            let _ = writeln!(
                out,
                "0\nTEXT\n100\nAcDbEntity\n8\nLABEL\n100\nAcDbText\n10\n{}\n20\n{}\n30\n0\n40\n2\n1\n{label}\n100\nAcDbText\n73\n0",
                p.x, p.y
            );
        }
        out.push_str("0\nENDSEC\n0\nEOF\n");
        out
    }
}
