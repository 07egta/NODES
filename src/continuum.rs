//! Bounded CPU linear static elasticity for connected 2D triangle meshes.
//! SI units only. Not a structural safety or general CFD solver.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const MAX_VERTICES: usize = 20_000;
const MAX_TRIANGLES: usize = 40_000;
const MAX_ELEMENT_VISITS: usize = 10_000_000;
const MIN_QUALITY: f64 = 1e-10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    PlaneStress,
    PlaneStrain,
    ThreeDimensional,
    Nonlinear,
    Fluid,
    Magnetic,
}

#[derive(Clone, Copy, Debug)]
pub struct Material {
    /// Young's modulus [Pa].
    pub young: f64,
    pub poisson: f64,
    /// Thickness [m]; for plane strain this scales force and energy.
    pub thickness: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Constraint {
    pub vertex: usize,
    /// 0 = x, 1 = y.
    pub axis: usize,
    /// Prescribed displacement [m], including zero.
    pub displacement: f64,
}

pub struct Problem<'a> {
    pub vertices: &'a [[f64; 2]],
    pub triangles: &'a [[usize; 3]],
    /// Assembled nodal force [N], in vertex order (not a pressure).
    pub forces: &'a [[f64; 2]],
    pub constraints: &'a [Constraint],
    pub material: Material,
    pub mode: Mode,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub max_iterations: usize,
    pub relative_tolerance: f64,
    /// Absolute free-DOF residual tolerance [N].
    pub absolute_tolerance: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_iterations: 2_000,
            relative_tolerance: 1e-10,
            absolute_tolerance: 1e-10,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Unsupported(Mode),
    Invalid(&'static str),
    Unrestrained,
    Numerical,
    WorkLimit,
    Cancelled,
    NonConverged {
        iterations: usize,
        residual: f64,
        target: f64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(mode) => write!(f, "連続体解析の未対応条件: {mode:?}"),
            Self::Invalid(reason) => write!(f, "連続体解析の入力エラー: {reason}"),
            Self::Unrestrained => write!(f, "剛体運動を拘束できていません（特異系）"),
            Self::Numerical => write!(f, "数値異常または特異・悪条件系"),
            Self::WorkLimit => write!(f, "連続体解析の計算量上限"),
            Self::Cancelled => write!(f, "連続体解析を中止しました"),
            Self::NonConverged {
                iterations,
                residual,
                target,
            } => write!(
                f,
                "未収束: {iterations} 回、残差 {residual:e} N、目標 {target:e} N"
            ),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
pub struct Solution {
    /// [ux, uy] [m], in input vertex order.
    pub displacement: Vec<[f64; 2]>,
    /// [Rx, Ry] [N]; unconstrained components are zero.
    pub reaction: Vec<[f64; 2]>,
    /// [exx, eyy, engineering gamma_xy], in input triangle order.
    pub strain: Vec<[f64; 3]>,
    /// [sxx, syy, txy] [Pa], in input triangle order.
    pub stress: Vec<[f64; 3]>,
    pub iterations: usize,
    /// Recomputed norm of K*u - f on free DOFs [N], not discretization error.
    pub residual: f64,
    /// Residual divided by initial free residual; None for zero initial residual.
    pub relative_residual: Option<f64>,
    pub residual_target: f64,
    /// Minimum normalized triangle quality (1 = equilateral).
    pub minimum_quality: f64,
    pub strain_energy: f64,
}

struct Element {
    dofs: [usize; 6],
    b: [[f64; 6]; 3],
    k: [[f64; 6]; 6],
    volume: f64,
    quality: f64,
    ccw: bool,
}

fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), Error> {
    if stop() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: &[f64]) -> f64 {
    a.iter().fold(0.0_f64, |n, &v| n.hypot(v))
}

fn multiply<const N: usize, const M: usize>(a: &[[f64; M]; N], x: &[f64; M]) -> [f64; N] {
    std::array::from_fn(|i| dot(&a[i], x))
}

/// Isotropic stress-strain matrix for [exx, eyy, gamma_xy].
pub fn constitutive(material: Material, mode: Mode) -> Result<[[f64; 3]; 3], Error> {
    let Material {
        young: e,
        poisson: v,
        thickness,
    } = material;
    if !matches!(mode, Mode::PlaneStress | Mode::PlaneStrain) {
        return Err(Error::Unsupported(mode));
    }
    if !e.is_finite()
        || e <= 0.0
        || !v.is_finite()
        || v <= -1.0
        || v >= 0.5
        || !thickness.is_finite()
        || thickness <= 0.0
    {
        return Err(Error::Invalid("材料: E > 0, -1 < ν < 0.5, 厚さ > 0"));
    }
    let (a, b) = if mode == Mode::PlaneStress {
        let a = e / (1.0 - v * v);
        (a, a * v)
    } else {
        let c = e / ((1.0 + v) * (1.0 - 2.0 * v));
        (c * (1.0 - v), c * v)
    };
    let shear = e / (2.0 * (1.0 + v));
    if !a.is_finite() || !b.is_finite() || !shear.is_finite() || shear <= 0.0 || a <= b.abs() {
        return Err(Error::Numerical);
    }
    Ok([[a, b, 0.0], [b, a, 0.0], [0.0, 0.0, shear]])
}

fn element(
    ids: [usize; 3],
    points: &[[f64; 2]],
    d: &[[f64; 3]; 3],
    thickness: f64,
) -> Result<Element, Error> {
    let [a, b, c] = ids.map(|i| points[i]);
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ac = [c[0] - a[0], c[1] - a[1]];
    let bc = [c[0] - b[0], c[1] - b[1]];
    let length = ab[0]
        .hypot(ab[1])
        .max(ac[0].hypot(ac[1]))
        .max(bc[0].hypot(bc[1]));
    if !length.is_finite() || length <= 0.0 {
        return Err(Error::Invalid("ゼロ長または非有限の辺"));
    }
    let [x1, y1] = ab.map(|x| x / length);
    let [x2, y2] = ac.map(|x| x / length);
    let cross = x1 * y2 - y1 * x2;
    let sum: f64 = [x1, y1, x2, y2, x1 - x2, y1 - y2]
        .iter()
        .map(|x| x * x)
        .sum();
    let quality = 2.0 * 3.0_f64.sqrt() * cross.abs() / sum;
    if !quality.is_finite() || quality < MIN_QUALITY {
        return Err(Error::Invalid("退化または極端に細い三角形"));
    }
    let denominator = cross * length;
    let dx = [(y1 - y2) / denominator, y2 / denominator, -y1 / denominator];
    let dy = [(x2 - x1) / denominator, -x2 / denominator, x1 / denominator];
    let volume = 0.5 * cross.abs() * length * length * thickness;
    if !volume.is_finite() || volume <= 0.0 {
        return Err(Error::Numerical);
    }
    let b = [
        [dx[0], 0.0, dx[1], 0.0, dx[2], 0.0],
        [0.0, dy[0], 0.0, dy[1], 0.0, dy[2]],
        [dy[0], dx[0], dy[1], dx[1], dy[2], dx[2]],
    ];
    let columns: [[f64; 3]; 6] = std::array::from_fn(|j| std::array::from_fn(|i| b[i][j]));
    let db = columns.map(|column| multiply(d, &column));
    // Explicitly symmetric local matrix. The operator is sparse, element-wise;
    // no global dense allocation is required.
    let mut k = [[0.0; 6]; 6];
    for (i, column) in columns.iter().enumerate() {
        for (j, other) in db.iter().enumerate().skip(i) {
            let value = volume * dot(column, other);
            if !value.is_finite() {
                return Err(Error::Numerical);
            }
            k[i][j] = value;
            k[j][i] = value;
        }
    }
    Ok(Element {
        dofs: [
            ids[0] * 2,
            ids[0] * 2 + 1,
            ids[1] * 2,
            ids[1] * 2 + 1,
            ids[2] * 2,
            ids[2] * 2 + 1,
        ],
        b,
        k,
        volume,
        quality: quality.min(1.0),
        ccw: cross > 0.0,
    })
}

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

fn build_elements(
    problem: &Problem<'_>,
    d: &[[f64; 3]; 3],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Element>, Error> {
    let mut elements = Vec::with_capacity(problem.triangles.len());
    let mut parents: Vec<usize> = (0..problem.triangles.len()).collect();
    let mut used = vec![false; problem.vertices.len()];
    let mut edges = BTreeMap::<(usize, usize), (usize, bool, bool)>::new();
    let mut faces = BTreeSet::new();
    for (i, &ids) in problem.triangles.iter().enumerate() {
        if i & 255 == 0 {
            check_stop(stop)?;
        }
        let mut sorted = ids;
        sorted.sort_unstable();
        if sorted[2] >= used.len() || sorted[0] == sorted[1] || sorted[1] == sorted[2] {
            return Err(Error::Invalid("三角形の頂点番号"));
        }
        if !faces.insert(sorted) {
            return Err(Error::Invalid("重複三角形"));
        }
        for id in ids {
            used[id] = true;
        }
        let e = element(ids, problem.vertices, d, problem.material.thickness)?;
        for (a, b) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[2], ids[0])] {
            let key = (a.min(b), a.max(b));
            let side = (a < b) == e.ccw;
            if let Some((first, paired, first_side)) = edges.get_mut(&key) {
                if *paired {
                    return Err(Error::Invalid("非多様体辺"));
                }
                if *first_side == side {
                    return Err(Error::Invalid("共有辺の同じ側にある重複要素"));
                }
                *paired = true;
                let x = root(&mut parents, i);
                let y = root(&mut parents, *first);
                parents[x] = y;
            } else {
                edges.insert(key, (i, false, side));
            }
        }
        elements.push(e);
    }
    let first = root(&mut parents, 0);
    if used.contains(&false) || (1..parents.len()).any(|i| root(&mut parents, i) != first) {
        return Err(Error::Invalid("未使用頂点または辺で連結されないメッシュ"));
    }
    Ok(elements)
}

fn prescribed(problem: &Problem<'_>) -> Result<Vec<Option<f64>>, Error> {
    let mut fixed = vec![None; 2 * problem.vertices.len()];
    let mut ranges = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for &Constraint {
        vertex,
        axis,
        displacement,
    } in problem.constraints
    {
        if vertex >= problem.vertices.len() || axis >= 2 || !displacement.is_finite() {
            return Err(Error::Invalid("拘束の番号または変位"));
        }
        if fixed[2 * vertex + axis].replace(displacement).is_some() {
            return Err(Error::Invalid("同一自由度への重複拘束"));
        }
        let transverse = problem.vertices[vertex][1 - axis];
        ranges[axis][0] = ranges[axis][0].min(transverse);
        ranges[axis][1] = ranges[axis][1].max(transverse);
    }
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for p in problem.vertices {
        for (axis, range) in bounds.iter_mut().enumerate() {
            range[0] = range[0].min(p[axis]);
            range[1] = range[1].max(p[axis]);
        }
    }
    let span = (bounds[0][1] - bounds[0][0]).max(bounds[1][1] - bounds[1][0]);
    // Both translations must be fixed; a pair of parallel constraints at
    // distinct transverse positions removes the remaining rigid rotation.
    if !span.is_finite()
        || ranges.iter().any(|r| !r[0].is_finite())
        || !ranges.iter().any(|r| r[1] - r[0] > 1e-10 * span)
    {
        return Err(Error::Unrestrained);
    }
    Ok(fixed)
}

struct Operator<'a> {
    elements: &'a [Element],
    visits: usize,
    stop: &'a dyn Fn() -> bool,
}

impl Operator<'_> {
    fn apply(&mut self, x: &[f64]) -> Result<Vec<f64>, Error> {
        check_stop(self.stop)?;
        self.visits += self.elements.len();
        if self.visits > MAX_ELEMENT_VISITS {
            return Err(Error::WorkLimit);
        }
        let mut y = vec![0.0; x.len()];
        for (i, e) in self.elements.iter().enumerate() {
            if i & 255 == 0 {
                check_stop(self.stop)?;
            }
            let local = e.dofs.map(|j| x[j]);
            for (j, value) in e.dofs.into_iter().zip(multiply(&e.k, &local)) {
                y[j] += value;
            }
        }
        if y.iter().any(|v| !v.is_finite()) {
            return Err(Error::Numerical);
        }
        Ok(y)
    }
}

fn free_residual(force: &[f64], ku: &[f64], fixed: &[Option<f64>]) -> Vec<f64> {
    force
        .iter()
        .zip(ku)
        .zip(fixed)
        .map(|((&f, &k), bc)| if bc.is_none() { f - k } else { 0.0 })
        .collect()
}

fn precondition(r: &[f64], diagonal: &[f64]) -> Vec<f64> {
    r.iter().zip(diagonal).map(|(r, d)| r / d).collect()
}

struct Iteration {
    u: Vec<f64>,
    ku: Vec<f64>,
    count: usize,
    residual: f64,
    initial: f64,
    target: f64,
}

fn pcg(
    op: &mut Operator<'_>,
    force: &[f64],
    fixed: &[Option<f64>],
    diagonal: &[f64],
    options: Options,
) -> Result<Iteration, Error> {
    let mut u: Vec<f64> = fixed.iter().map(|bc| bc.unwrap_or(0.0)).collect();
    let mut ku = op.apply(&u)?;
    let mut r = free_residual(force, &ku, fixed);
    let initial = norm(&r);
    let target = options.absolute_tolerance + options.relative_tolerance * initial;
    if !initial.is_finite() || !target.is_finite() {
        return Err(Error::Numerical);
    }
    if initial <= target {
        return Ok(Iteration {
            u,
            ku,
            count: 0,
            residual: initial,
            initial,
            target,
        });
    }
    let mut direction = precondition(&r, diagonal);
    let mut rz = dot(&r, &direction);
    for count in 1..=options.max_iterations {
        let mut kd = op.apply(&direction)?;
        for (k, bc) in kd.iter_mut().zip(fixed) {
            if bc.is_some() {
                *k = 0.0;
            }
        }
        let curvature = dot(&direction, &kd);
        if !curvature.is_finite() || curvature <= 0.0 || !rz.is_finite() || rz <= 0.0 {
            return Err(Error::Numerical);
        }
        let alpha = rz / curvature;
        if !alpha.is_finite() || alpha <= 0.0 {
            return Err(Error::Numerical);
        }
        for ((u, &p), (r, &k)) in u.iter_mut().zip(&direction).zip(r.iter_mut().zip(&kd)) {
            *u += alpha * p;
            *r -= alpha * k;
        }
        // Recompute from the actual displacement at apparent convergence and
        // periodically; restart if recursive residual drift is significant.
        let restart =
            count.is_multiple_of(50) || norm(&r) <= target || count == options.max_iterations;
        if restart {
            ku = op.apply(&u)?;
            r = free_residual(force, &ku, fixed);
            let residual = norm(&r);
            if !residual.is_finite() {
                return Err(Error::Numerical);
            }
            if residual <= target {
                return Ok(Iteration {
                    u,
                    ku,
                    count,
                    residual,
                    initial,
                    target,
                });
            }
            if count == options.max_iterations {
                return Err(Error::NonConverged {
                    iterations: count,
                    residual,
                    target,
                });
            }
        }
        let z = precondition(&r, diagonal);
        let next = dot(&r, &z);
        if !next.is_finite() || next <= 0.0 {
            return Err(Error::Numerical);
        }
        let beta = if restart { 0.0 } else { next / rz };
        if !beta.is_finite() {
            return Err(Error::Numerical);
        }
        for (p, z) in direction.iter_mut().zip(z) {
            *p = z + beta * *p;
        }
        rz = next;
    }
    Err(Error::Numerical)
}

/// Solve small-strain, homogeneous isotropic static elasticity on an
/// edge-connected conforming 2D mesh. No contact or geometric nonlinearity.
/// Input coordinates are meters, not the CAD model's default millimeters.
/// Non-convergence, cancellation and unsupported modes never return a Solution.
pub fn solve(
    problem: &Problem<'_>,
    options: Options,
    stop: &dyn Fn() -> bool,
) -> Result<Solution, Error> {
    check_stop(stop)?;
    let d = constitutive(problem.material, problem.mode)?;
    if !(3..=MAX_VERTICES).contains(&problem.vertices.len())
        || !(1..=MAX_TRIANGLES).contains(&problem.triangles.len())
        || problem.forces.len() != problem.vertices.len()
        || problem.constraints.len() > 2 * problem.vertices.len()
        || problem.vertices.iter().flatten().any(|v| !v.is_finite())
        || problem.forces.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(Error::Invalid("メッシュ・荷重の件数または非有限値"));
    }
    if !(1..=10_000).contains(&options.max_iterations)
        || !(1e-14..=1e-2).contains(&options.relative_tolerance)
        || !options.absolute_tolerance.is_finite()
        || options.absolute_tolerance < 0.0
    {
        return Err(Error::Invalid("反復・残差許容値"));
    }
    let elements = build_elements(problem, &d, stop)?;
    let fixed = prescribed(problem)?;
    let mut diagonal = vec![0.0; 2 * problem.vertices.len()];
    let mut minimum_quality = 1.0_f64;
    for e in &elements {
        minimum_quality = minimum_quality.min(e.quality);
        for (i, &j) in e.dofs.iter().enumerate() {
            diagonal[j] += e.k[i][i];
        }
    }
    if diagonal.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return Err(Error::Numerical);
    }
    let force: Vec<f64> = problem.forces.iter().flatten().copied().collect();
    let mut op = Operator {
        elements: &elements,
        visits: 0,
        stop,
    };
    let it = pcg(&mut op, &force, &fixed, &diagonal, options)?;
    let displacement =
        it.u.as_chunks::<2>()
            .0
            .iter()
            .map(|v| [v[0], v[1]])
            .collect();
    let reaction_flat: Vec<f64> = it
        .ku
        .iter()
        .zip(&force)
        .zip(&fixed)
        .map(|((&k, &f), bc)| if bc.is_some() { k - f } else { 0.0 })
        .collect();
    if reaction_flat.iter().any(|v| !v.is_finite()) {
        return Err(Error::Numerical);
    }
    let reaction = reaction_flat
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| [v[0], v[1]])
        .collect();
    let mut strain = Vec::with_capacity(elements.len());
    let mut stress = Vec::with_capacity(elements.len());
    let mut strain_energy = 0.0;
    for (i, e) in elements.iter().enumerate() {
        if i & 255 == 0 {
            check_stop(stop)?;
        }
        let local = e.dofs.map(|j| it.u[j]);
        let epsilon = multiply(&e.b, &local);
        let sigma = multiply(&d, &epsilon);
        if epsilon.iter().chain(&sigma).any(|v| !v.is_finite()) {
            return Err(Error::Numerical);
        }
        strain_energy += 0.5 * e.volume * dot(&epsilon, &sigma);
        strain.push(epsilon);
        stress.push(sigma);
    }
    if !strain_energy.is_finite() || strain_energy < 0.0 {
        return Err(Error::Numerical);
    }
    check_stop(stop)?;
    Ok(Solution {
        displacement,
        reaction,
        strain,
        stress,
        iterations: it.count,
        residual: it.residual,
        relative_residual: if it.initial > 0.0 {
            Some(it.residual / it.initial)
        } else {
            None
        },
        residual_target: it.target,
        minimum_quality,
        strain_energy,
    })
}

#[derive(Debug)]
pub struct ReferenceError {
    /// Maximum Euclidean nodal displacement error [m].
    pub maximum: f64,
    /// RMS Euclidean nodal displacement error [m].
    pub rms: f64,
    /// Discrete nodal L2 error divided by reference L2; absent for zero reference.
    pub relative_l2: Option<f64>,
}

/// Compare displacements in the same vertex order to independent reference
/// values. This is a nodal error metric, not a certified continuum error bound.
pub fn displacement_error(
    solution: &Solution,
    reference: &[[f64; 2]],
) -> Result<ReferenceError, Error> {
    if reference.len() != solution.displacement.len() || reference.is_empty() {
        return Err(Error::Invalid("参照変位の件数"));
    }
    let mut maximum = 0.0_f64;
    let mut total = 0.0_f64;
    let mut reference_norm = 0.0_f64;
    for (actual, expected) in solution.displacement.iter().zip(reference) {
        let error = (actual[0] - expected[0]).hypot(actual[1] - expected[1]);
        if !error.is_finite() || expected.iter().any(|v| !v.is_finite()) {
            return Err(Error::Invalid("参照変位の非有限値または数値異常"));
        }
        maximum = maximum.max(error);
        total = total.hypot(error);
        reference_norm = reference_norm.hypot(expected[0]).hypot(expected[1]);
    }
    if !total.is_finite() || !reference_norm.is_finite() {
        return Err(Error::Numerical);
    }
    let relative_l2 = if reference_norm > 0.0 {
        let relative = total / reference_norm;
        if !relative.is_finite() {
            return Err(Error::Numerical);
        }
        Some(relative)
    } else {
        None
    };
    Ok(ReferenceError {
        maximum,
        rms: total / (reference.len() as f64).sqrt(),
        relative_l2,
    })
}
