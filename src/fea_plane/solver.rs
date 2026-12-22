//! Linear elastostatics of 2D six-node triangles (T6, straight sides).
//! Units are whatever is consistent: the node uses mm, N and MPa.
//! Standard library only, so the maths can also be measured stand-alone.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Local node order: corners 0, 1, 2 then the midpoints of 01, 12 and 20.
//! Degrees of freedom: `2 * node` is x, `2 * node + 1` is y.

use std::collections::{BTreeMap, BTreeSet};

/// Upper bound on triangles handed to the solver (after subdivision).
pub const MAX_ELEMENTS: usize = 20_000;
const MAX_ITERATIONS: usize = 20_000;
/// 2*sqrt(3)*|cross| / (sum of squared sides): 1 is equilateral.
const MIN_QUALITY: f64 = 1e-6;
const MAX_COORDINATE: f64 = 1e9;

type Stop<'a> = &'a dyn Fn() -> bool;
type M3 = [[f64; 3]; 3];
type V3 = [f64; 3];

/// Barycentric points of the 3-point rule (exact for degree 2), weight area/3.
const GAUSS3: [V3; 3] = [
    [2. / 3., 1. / 6., 1. / 6.],
    [1. / 6., 2. / 3., 1. / 6.],
    [1. / 6., 1. / 6., 2. / 3.],
];

fn check(stop: Stop<'_>) -> Result<(), String> {
    if stop() {
        Err("有限要素解析を中止しました。".into())
    } else {
        Ok(())
    }
}

#[derive(Debug)]
pub struct Mesh6 {
    /// Corner nodes (input order), then the shared mid-edge nodes.
    pub points: Vec<[f64; 2]>,
    /// Counter-clockwise elements.
    pub elements: Vec<[usize; 6]>,
    /// Outline edges as (end, mid, end).
    pub boundary: Vec<[usize; 3]>,
}

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Check the triangles and orient them all counter-clockwise. A mesh whose
/// triangles disagree in orientation has inverted or folded elements.
fn orient(
    points: &[[f64; 2]],
    triangles: &[[usize; 3]],
    stop: Stop<'_>,
) -> Result<Vec<[usize; 3]>, String> {
    if points.len() < 3 || triangles.is_empty() {
        return Err("解析するメッシュが空です。".into());
    }
    if triangles.len() > MAX_ELEMENTS || points.len() > 3 * MAX_ELEMENTS {
        return Err(format!(
            "要素数が上限（三角形 {MAX_ELEMENTS}）を超えました。分割を減らしてください。"
        ));
    }
    if points
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
    {
        return Err("メッシュの座標が非有限値か、大きすぎます。".into());
    }
    let mut out = Vec::with_capacity(triangles.len());
    let mut clockwise = 0;
    for (e, &[a, b, c]) in triangles.iter().enumerate() {
        if e & 511 == 0 {
            check(stop)?;
        }
        if a >= points.len() || b >= points.len() || c >= points.len() {
            return Err("三角形の頂点番号が範囲外です。".into());
        }
        let [p, q, r] = [points[a], points[b], points[c]];
        let twice = cross(p, q, r);
        let sides: f64 = [(p, q), (q, r), (r, p)]
            .iter()
            .map(|(u, v)| (u[0] - v[0]).powi(2) + (u[1] - v[1]).powi(2))
            .sum();
        let quality = 2. * 3f64.sqrt() * twice.abs() / sides;
        if !quality.is_finite() || quality < MIN_QUALITY {
            return Err(format!("三角形 {e} がつぶれているか、極端に細長いです。"));
        }
        if twice < 0. {
            clockwise += 1;
            out.push([a, c, b]);
        } else {
            out.push([a, b, c]);
        }
    }
    if clockwise != 0 && clockwise != triangles.len() {
        return Err("裏返った（向きが混在する）三角形があります。".into());
    }
    Ok(out)
}

/// Split every triangle into four, `levels` times, sharing edge midpoints.
pub fn subdivide(
    points: &mut Vec<[f64; 2]>,
    triangles: &mut Vec<[usize; 3]>,
    levels: u32,
    stop: Stop<'_>,
) -> Result<(), String> {
    for _ in 0..levels {
        check(stop)?;
        if triangles.len() > MAX_ELEMENTS / 4 {
            return Err(format!(
                "細分割すると要素数が上限（三角形 {MAX_ELEMENTS}）を超えます。"
            ));
        }
        let mut mids = BTreeMap::new();
        let mut next = Vec::with_capacity(4 * triangles.len());
        for &[a, b, c] in triangles.iter() {
            if a >= points.len() || b >= points.len() || c >= points.len() {
                return Err("三角形の頂点番号が範囲外です。".into());
            }
            let [ab, bc, ca] =
                [(a, b), (b, c), (c, a)].map(|(u, v)| midpoint(points, &mut mids, u, v));
            next.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        *triangles = next;
    }
    Ok(())
}

fn midpoint(
    points: &mut Vec<[f64; 2]>,
    mids: &mut BTreeMap<(usize, usize), usize>,
    a: usize,
    b: usize,
) -> usize {
    *mids.entry((a.min(b), a.max(b))).or_insert_with(|| {
        let (p, q) = (points[a], points[b]);
        points.push([0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1])]);
        points.len() - 1
    })
}

/// Build the T6 mesh: one mid-edge node per edge, shared by its neighbours.
pub fn build(
    points: &[[f64; 2]],
    triangles: &[[usize; 3]],
    stop: Stop<'_>,
) -> Result<Mesh6, String> {
    let triangles = orient(points, triangles, stop)?;
    let mut used = vec![false; points.len()];
    triangles.iter().flatten().for_each(|&i| used[i] = true);
    if used.contains(&false) {
        return Err("どの三角形にも使われていない頂点があります。".into());
    }
    let mut all = points.to_vec();
    let mut mids = BTreeMap::new();
    // Directed edges seen so far: a second use must run the other way round.
    let mut directed = BTreeMap::<(usize, usize), bool>::new();
    let mut shared = BTreeSet::new();
    let mut elements = Vec::with_capacity(triangles.len());
    for (e, &[a, b, c]) in triangles.iter().enumerate() {
        if e & 511 == 0 {
            check(stop)?;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = (u.min(v), u.max(v));
            let forward = u < v;
            match directed.get(&key) {
                None => {
                    directed.insert(key, forward);
                }
                Some(&first) if first != forward && shared.insert(key) => {}
                Some(_) => {
                    return Err("重なった三角形か、3枚以上が共有する辺があります。".into());
                }
            }
        }
        let [ab, bc, ca] =
            [(a, b), (b, c), (c, a)].map(|(u, v)| midpoint(&mut all, &mut mids, u, v));
        elements.push([a, b, c, ab, bc, ca]);
    }
    let mut boundary = Vec::new();
    for el in &elements {
        for k in 0..3 {
            let (a, b) = (el[k], el[(k + 1) % 3]);
            if !shared.contains(&(a.min(b), a.max(b))) {
                boundary.push([a, el[3 + k], b]);
            }
        }
    }
    Ok(Mesh6 {
        points: all,
        elements,
        boundary,
    })
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Component number of every node, joining elements through shared edges.
/// Parts that touch in a single vertex form a hinge and are rejected.
fn components(mesh: &Mesh6) -> Result<Vec<usize>, String> {
    let n = mesh.elements.len();
    let mut parent: Vec<usize> = (0..n).collect();
    // A mid-edge node belongs to exactly the elements that share that edge.
    let mut owner = vec![usize::MAX; mesh.points.len()];
    for (e, el) in mesh.elements.iter().enumerate() {
        for &m in &el[3..] {
            if owner[m] == usize::MAX {
                owner[m] = e;
            } else {
                let a = find(&mut parent, e);
                let b = find(&mut parent, owner[m]);
                parent[a] = b;
            }
        }
    }
    let mut node = vec![usize::MAX; mesh.points.len()];
    for (e, el) in mesh.elements.iter().enumerate() {
        let root = find(&mut parent, e);
        for &i in el {
            if node[i] != usize::MAX && node[i] != root {
                return Err(
                    "頂点1点だけでつながる部分があり、そこで回転できてしまいます。辺でつないでください。"
                        .into(),
                );
            }
            node[i] = root;
        }
    }
    Ok(node)
}

/// The constrained degrees of freedom of each component must stop both
/// translations and the rotation: the 3 rigid modes restricted to those
/// degrees of freedom must be linearly independent.
fn check_supports(mesh: &Mesh6, fixed: &[Option<f64>], stop: Stop<'_>) -> Result<(), String> {
    let component = components(mesh)?;
    // Per component: bounding box, then the Gram matrix of the rigid modes.
    let mut boxes = BTreeMap::<usize, [f64; 4]>::new();
    for (p, &c) in mesh.points.iter().zip(&component) {
        let b = boxes.entry(c).or_insert([p[0], p[1], p[0], p[1]]);
        *b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    let mut grams: BTreeMap<usize, M3> = boxes.keys().map(|&c| (c, [[0.; 3]; 3])).collect();
    check(stop)?;
    for (i, (p, c)) in mesh.points.iter().zip(&component).enumerate() {
        let (Some(b), Some(g)) = (boxes.get(c), grams.get_mut(c)) else {
            continue;
        };
        let size = (b[2] - b[0]).max(b[3] - b[1]);
        let x = (p[0] - 0.5 * (b[0] + b[2])) / size;
        let y = (p[1] - 0.5 * (b[1] + b[3])) / size;
        for (axis, row) in [[1., 0., -y], [0., 1., x]].into_iter().enumerate() {
            if fixed[2 * i + axis].is_some() {
                for (out, a) in g.iter_mut().zip(row) {
                    for (value, b) in out.iter_mut().zip(row) {
                        *value += a * b;
                    }
                }
            }
        }
    }
    let parts = grams.len();
    for (number, mut g) in grams.into_values().enumerate() {
        for k in 0..3 {
            let pivot = g[k][k];
            if pivot.is_nan() || pivot <= 1e-12 {
                let which = if parts > 1 {
                    format!("{}番目の部品（全{parts}部品）の", number + 1)
                } else {
                    String::new()
                };
                return Err(format!(
                    "{which}拘束が足りません。部品が平行移動か回転で自由に動けます。固定する線を追加してください。"
                ));
            }
            let pivot_row = g[k];
            for row in g.iter_mut().skip(k + 1) {
                let factor = row[k] / pivot;
                for (value, p) in row.iter_mut().zip(pivot_row).skip(k + 1) {
                    *value -= factor * p;
                }
            }
        }
    }
    Ok(())
}

/// Area and barycentric gradients of a counter-clockwise straight triangle.
fn geometry(mesh: &Mesh6, el: &[usize; 6]) -> (f64, [[f64; 2]; 3]) {
    let [a, b, c] = [mesh.points[el[0]], mesh.points[el[1]], mesh.points[el[2]]];
    let twice = cross(a, b, c);
    let gradient = |p: [f64; 2], q: [f64; 2]| [(p[1] - q[1]) / twice, (q[0] - p[0]) / twice];
    (
        0.5 * twice,
        [gradient(b, c), gradient(c, a), gradient(a, b)],
    )
}

/// Strain-displacement matrix (3 x 12) at barycentric point `l`.
fn b_matrix(g: &[[f64; 2]; 3], l: V3) -> [[f64; 12]; 3] {
    let mut b = [[0.; 12]; 3];
    for node in 0..6 {
        let [dx, dy] = std::array::from_fn(|k| {
            if node < 3 {
                (4. * l[node] - 1.) * g[node][k]
            } else {
                let (i, j) = (node - 3, (node - 2) % 3);
                4. * (l[j] * g[i][k] + l[i] * g[j][k])
            }
        });
        b[0][2 * node] = dx;
        b[1][2 * node + 1] = dy;
        b[2][2 * node] = dy;
        b[2][2 * node + 1] = dx;
    }
    b
}

fn product(d: &M3, v: V3) -> V3 {
    std::array::from_fn(|i| d[i][0] * v[0] + d[i][1] * v[1] + d[i][2] * v[2])
}

fn stiffness(mesh: &Mesh6, el: &[usize; 6], d: &M3, thickness: f64) -> [[f64; 12]; 12] {
    let (area, g) = geometry(mesh, el);
    let weight = area * thickness / 3.;
    let mut k = [[0.; 12]; 12];
    for l in GAUSS3 {
        let b = b_matrix(&g, l);
        let db: [V3; 12] = std::array::from_fn(|j| product(d, [b[0][j], b[1][j], b[2][j]]));
        for (i, row) in k.iter_mut().enumerate() {
            for (value, column) in row.iter_mut().zip(&db).skip(i) {
                *value +=
                    weight * (b[0][i] * column[0] + b[1][i] * column[1] + b[2][i] * column[2]);
            }
        }
    }
    // Mirror the upper triangle.
    let upper = k;
    for (i, row) in k.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate().take(i) {
            *value = upper[j][i];
        }
    }
    k
}

fn element_dofs(el: &[usize; 6]) -> [usize; 12] {
    std::array::from_fn(|i| 2 * el[i / 2] + i % 2)
}

/// Symmetric matrix in compressed sparse rows (both triangles stored).
struct Csr {
    start: Vec<usize>,
    column: Vec<u32>,
    value: Vec<f64>,
}

impl Csr {
    fn multiply(&self, x: &[f64], y: &mut [f64]) {
        for (row, out) in y.iter_mut().enumerate() {
            let range = self.start[row]..self.start[row + 1];
            *out = self.column[range.clone()]
                .iter()
                .zip(&self.value[range])
                .map(|(&c, &v)| v * x[c as usize])
                .sum();
        }
    }
}

/// Reverse Cuthill-McKee node order: neighbours get nearby numbers, which
/// makes the incomplete factorisation far more effective.
fn ordering(mesh: &Mesh6) -> Vec<usize> {
    let mut near = vec![Vec::new(); mesh.points.len()];
    for el in &mesh.elements {
        for &i in el {
            near[i].extend(el.iter().copied().filter(|&j| j != i));
        }
    }
    for list in &mut near {
        list.sort_unstable();
        list.dedup();
    }
    let mut seeds: Vec<usize> = (0..near.len()).collect();
    seeds.sort_by_key(|&i| near[i].len());
    let mut seen = vec![false; near.len()];
    let mut order = Vec::with_capacity(near.len());
    for seed in seeds {
        if std::mem::replace(&mut seen[seed], true) {
            continue;
        }
        let mut head = order.len();
        order.push(seed);
        while head < order.len() {
            let mut next: Vec<usize> = near[order[head]]
                .iter()
                .copied()
                .filter(|&j| !std::mem::replace(&mut seen[j], true))
                .collect();
            next.sort_by_key(|&j| near[j].len());
            order.append(&mut next);
            head += 1;
        }
    }
    order.reverse();
    order
}

/// Assemble the free-free block; prescribed values move to the right side,
/// which keeps the reduced matrix symmetric.
fn assemble(
    mesh: &Mesh6,
    d: &M3,
    thickness: f64,
    fixed: &[Option<f64>],
    force: &[f64],
    stop: Stop<'_>,
) -> Result<(Csr, Vec<f64>, Vec<usize>), String> {
    let mut free = vec![usize::MAX; fixed.len()];
    let mut rhs = Vec::new();
    for dof in ordering(mesh).into_iter().flat_map(|i| [2 * i, 2 * i + 1]) {
        if fixed[dof].is_none() {
            free[dof] = rhs.len();
            rhs.push(force[dof]);
        }
    }
    let mut rows = vec![Vec::<u32>::new(); rhs.len()];
    for (e, el) in mesh.elements.iter().enumerate() {
        if e & 511 == 0 {
            check(stop)?;
        }
        let map = element_dofs(el).map(|dof| free[dof]);
        for &r in map.iter().filter(|&&r| r != usize::MAX) {
            rows[r].extend(map.iter().filter(|&&c| c != usize::MAX).map(|&c| c as u32));
        }
    }
    let mut start = Vec::with_capacity(rows.len() + 1);
    let mut column = Vec::new();
    start.push(0);
    for row in &mut rows {
        row.sort_unstable();
        row.dedup();
        column.append(row);
        start.push(column.len());
    }
    let mut value = vec![0.; column.len()];
    for (e, el) in mesh.elements.iter().enumerate() {
        if e & 511 == 0 {
            check(stop)?;
        }
        let k = stiffness(mesh, el, d, thickness);
        let dofs = element_dofs(el);
        for (i, &dof_i) in dofs.iter().enumerate() {
            let r = free[dof_i];
            if r == usize::MAX {
                continue;
            }
            for (j, &dof_j) in dofs.iter().enumerate() {
                if let Some(u) = fixed[dof_j] {
                    rhs[r] -= k[i][j] * u;
                } else if let Ok(at) =
                    column[start[r]..start[r + 1]].binary_search(&(free[dof_j] as u32))
                {
                    value[start[r] + at] += k[i][j];
                }
            }
        }
    }
    if value.iter().chain(&rhs).any(|v| !v.is_finite()) {
        return Err("剛性行列が桁あふれしました。材料・寸法・単位を確認してください。".into());
    }
    Ok((
        Csr {
            start,
            column,
            value,
        },
        rhs,
        free,
    ))
}

/// Incomplete Cholesky with no fill. Rows hold the strict lower part.
struct Cholesky {
    start: Vec<usize>,
    column: Vec<u32>,
    value: Vec<f64>,
    diagonal: Vec<f64>,
}

impl Cholesky {
    /// `None` when a pivot is not positive with this diagonal shift.
    fn new(a: &Csr, shift: f64, stop: Stop<'_>) -> Result<Option<Self>, String> {
        let n = a.start.len() - 1;
        let mut l = Self {
            start: vec![0],
            column: Vec::new(),
            value: Vec::new(),
            diagonal: Vec::with_capacity(n),
        };
        for i in 0..n {
            if i & 511 == 0 {
                check(stop)?;
            }
            let begin = l.column.len();
            let mut diagonal = 0.;
            for at in a.start[i]..a.start[i + 1] {
                let j = a.column[at] as usize;
                if j == i {
                    diagonal = a.value[at] * (1. + shift);
                }
                if j >= i {
                    continue;
                }
                let mut sum = a.value[at];
                // Both rows are sorted: merge the entries left of column j.
                let (mut p, mut q) = (begin, l.start[j]);
                while p < l.column.len() && q < l.start[j + 1] {
                    match l.column[p].cmp(&l.column[q]) {
                        std::cmp::Ordering::Less => p += 1,
                        std::cmp::Ordering::Greater => q += 1,
                        std::cmp::Ordering::Equal => {
                            sum -= l.value[p] * l.value[q];
                            p += 1;
                            q += 1;
                        }
                    }
                }
                l.column.push(j as u32);
                l.value.push(sum / l.diagonal[j]);
            }
            let pivot = diagonal - l.value[begin..].iter().map(|v| v * v).sum::<f64>();
            if !pivot.is_finite() || pivot <= 1e-12 * diagonal {
                return Ok(None);
            }
            l.diagonal.push(pivot.sqrt());
            l.start.push(l.column.len());
        }
        Ok(Some(l))
    }

    fn solve(&self, r: &[f64], z: &mut [f64]) {
        z.copy_from_slice(r);
        for (i, &pivot) in self.diagonal.iter().enumerate() {
            let mut sum = z[i];
            for at in self.start[i]..self.start[i + 1] {
                sum -= self.value[at] * z[self.column[at] as usize];
            }
            z[i] = sum / pivot;
        }
        for (i, &pivot) in self.diagonal.iter().enumerate().rev() {
            z[i] /= pivot;
            let zi = z[i];
            for at in self.start[i]..self.start[i + 1] {
                z[self.column[at] as usize] -= self.value[at] * zi;
            }
        }
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Preconditioned conjugate gradients: IC(0), falling back to Jacobi.
/// Returns the solution, the iteration count and the true relative residual.
fn solve_pcg(a: &Csr, b: &[f64], stop: Stop<'_>) -> Result<(Vec<f64>, usize, f64), String> {
    let n = b.len();
    let mut x = vec![0.; n];
    let scale = dot(b, b).sqrt();
    if scale == 0. {
        return Ok((x, 0, 0.));
    }
    let mut cholesky = None;
    for shift in [0., 1e-3, 1e-2, 1e-1] {
        cholesky = Cholesky::new(a, shift, stop)?;
        if cholesky.is_some() {
            break;
        }
    }
    let mut diagonal = vec![1.; n];
    for (i, d) in diagonal.iter_mut().enumerate() {
        for at in a.start[i]..a.start[i + 1] {
            if a.column[at] as usize == i && a.value[at] > 0. {
                *d = a.value[at];
            }
        }
    }
    let precondition = |r: &[f64], z: &mut [f64]| match &cholesky {
        Some(l) => l.solve(r, z),
        None => z
            .iter_mut()
            .zip(r)
            .zip(&diagonal)
            .for_each(|((z, r), d)| *z = r / d),
    };
    let (mut r, mut z, mut ap) = (b.to_vec(), vec![0.; n], vec![0.; n]);
    precondition(&r, &mut z);
    let mut p = z.clone();
    let mut rz = dot(&r, &z);
    let mut iterations = 0;
    let mut restarts = 0;
    let residual = loop {
        check(stop)?;
        if dot(&r, &r).sqrt() <= 1e-12 * scale || iterations == MAX_ITERATIONS {
            // The recursive residual drifts, so measure the real one.
            a.multiply(&x, &mut ap);
            for ((r, b), ax) in r.iter_mut().zip(b).zip(&ap) {
                *r = b - ax;
            }
            let residual = dot(&r, &r).sqrt() / scale;
            if residual <= 1e-12 || restarts == 8 || iterations == MAX_ITERATIONS {
                break residual;
            }
            restarts += 1;
            precondition(&r, &mut z);
            p.copy_from_slice(&z);
            rz = dot(&r, &z);
        }
        a.multiply(&p, &mut ap);
        let curvature = dot(&p, &ap);
        if !curvature.is_finite() || curvature <= 0. || !rz.is_finite() || rz <= 0. {
            return Err("剛性行列が正定値ではありません。拘束と形状を確認してください。".into());
        }
        let alpha = rz / curvature;
        x.iter_mut().zip(&p).for_each(|(x, p)| *x += alpha * p);
        r.iter_mut().zip(&ap).for_each(|(r, ap)| *r -= alpha * ap);
        precondition(&r, &mut z);
        let next = dot(&r, &z);
        let beta = next / rz;
        rz = next;
        for (p, z) in p.iter_mut().zip(&z) {
            *p = z + beta * *p;
        }
        iterations += 1;
    };
    if !residual.is_finite() || residual > 1e-6 || x.iter().any(|v| !v.is_finite()) {
        return Err(format!(
            "連立方程式が収束しませんでした（相対残差 {residual:.1e}）。形状が細長すぎないか確認してください。"
        ));
    }
    Ok((x, iterations, residual))
}

#[derive(Debug)]
pub struct Model<'a> {
    pub mesh: &'a Mesh6,
    /// Stress = d * [exx, eyy, gamma_xy].
    pub d: M3,
    /// sigma_z / (sigma_x + sigma_y): 0 in plane stress, nu in plane strain.
    pub sigma_z: f64,
    pub thickness: f64,
    /// Prescribed displacement per degree of freedom.
    pub fixed: &'a [Option<f64>],
    /// Nodal force per degree of freedom.
    pub force: &'a [f64],
}

#[derive(Debug)]
pub struct Solution {
    pub displacement: Vec<[f64; 2]>,
    /// K u - f on the constrained degrees of freedom, zero elsewhere.
    pub reaction: Vec<f64>,
    /// [sxx, syy, txy] at the 3 Gauss points of each element.
    pub gauss_stress: Vec<[V3; 3]>,
    /// Extrapolated from the Gauss points and averaged at each node.
    pub stress: Vec<V3>,
    pub von_mises: Vec<f64>,
    /// Zienkiewicz-Zhu estimate of the relative energy-norm error, percent.
    pub error_percent: f64,
    pub iterations: usize,
    pub residual: f64,
}

pub fn von_mises(s: V3, sigma_z: f64) -> f64 {
    let [x, y, t] = s;
    let z = sigma_z * (x + y);
    (0.5 * ((x - y).powi(2) + (y - z).powi(2) + (z - x).powi(2)) + 3. * t * t).sqrt()
}

/// Inverse of a symmetric positive definite 3x3 matrix.
fn inverse(m: &M3) -> Option<M3> {
    let cofactor = |i: usize, j: usize| {
        let (a, b) = ((i + 1) % 3, (i + 2) % 3);
        let (c, d) = ((j + 1) % 3, (j + 2) % 3);
        m[a][c] * m[b][d] - m[a][d] * m[b][c]
    };
    let det: f64 = (0..3).map(|j| m[0][j] * cofactor(0, j)).sum();
    (det.is_finite() && det > 0.)
        .then(|| std::array::from_fn(|i| std::array::from_fn(|j| cofactor(j, i) / det)))
}

pub fn solve(model: &Model<'_>, stop: Stop<'_>) -> Result<Solution, String> {
    check(stop)?;
    let Model {
        mesh,
        d,
        sigma_z,
        thickness,
        fixed,
        force,
    } = *model;
    let dofs = 2 * mesh.points.len();
    let compliance = inverse(&d).ok_or("材料の剛性行列が不正です。")?;
    if !thickness.is_finite() || thickness <= 0. || !sigma_z.is_finite() {
        return Err("厚さは0より大きい値にしてください。".into());
    }
    if fixed.len() != dofs
        || force.len() != dofs
        || force.iter().any(|v| !v.is_finite())
        || fixed.iter().flatten().any(|v| !v.is_finite())
    {
        return Err("荷重または拘束の値が不正です。".into());
    }
    check_supports(mesh, fixed, stop)?;
    let (matrix, rhs, free) = assemble(mesh, &d, thickness, fixed, force, stop)?;
    let (x, iterations, residual) = solve_pcg(&matrix, &rhs, stop)?;
    let u: Vec<f64> = (0..dofs)
        .map(|i| fixed[i].unwrap_or_else(|| x[free[i]]))
        .collect();
    let mut reaction: Vec<f64> = fixed
        .iter()
        .zip(force)
        .map(|(c, f)| if c.is_some() { -f } else { 0. })
        .collect();
    let mut gauss_stress = Vec::with_capacity(mesh.elements.len());
    let mut stress = vec![[0.; 3]; mesh.points.len()];
    let mut count = vec![0u32; mesh.points.len()];
    for (e, el) in mesh.elements.iter().enumerate() {
        if e & 511 == 0 {
            check(stop)?;
        }
        let map = element_dofs(el);
        let local = map.map(|i| u[i]);
        if map.iter().any(|&i| fixed[i].is_some()) {
            let k = stiffness(mesh, el, &d, thickness);
            for (row, &i) in k.iter().zip(&map) {
                if fixed[i].is_some() {
                    reaction[i] += dot(row, &local);
                }
            }
        }
        let (_, g) = geometry(mesh, el);
        let at_gauss: [V3; 3] = GAUSS3.map(|l| {
            let b = b_matrix(&g, l);
            product(&d, std::array::from_fn(|r| dot(&b[r], &local)))
        });
        // Linear field through the 3 points, evaluated at corners and mid-edges.
        let corner: [V3; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|c| {
                let sum = at_gauss[0][c] + at_gauss[1][c] + at_gauss[2][c];
                2. * at_gauss[i][c] - sum / 3.
            })
        });
        for (slot, &node) in el.iter().enumerate() {
            let value: V3 = if slot < 3 {
                corner[slot]
            } else {
                let (i, j) = (slot - 3, (slot - 2) % 3);
                std::array::from_fn(|c| 0.5 * (corner[i][c] + corner[j][c]))
            };
            stress[node]
                .iter_mut()
                .zip(value)
                .for_each(|(s, v)| *s += v);
            count[node] += 1;
        }
        gauss_stress.push(at_gauss);
    }
    for (s, n) in stress.iter_mut().zip(count) {
        *s = s.map(|v| v / f64::from(n.max(1)));
    }
    let von_mises: Vec<f64> = stress.iter().map(|&s| von_mises(s, sigma_z)).collect();
    // ||s* - s_h||^2 and ||s_h||^2 in the complementary energy norm. s* is the
    // linear field through the recovered corner stresses; both fields are
    // linear in an element, so the 3-point rule is exact.
    let energy = |s: V3| {
        let e = product(&compliance, s);
        s[0] * e[0] + s[1] * e[1] + s[2] * e[2]
    };
    let (mut error, mut norm) = (0., 0.);
    for (e, (el, at_gauss)) in mesh.elements.iter().zip(&gauss_stress).enumerate() {
        if e & 511 == 0 {
            check(stop)?;
        }
        let w = geometry(mesh, el).0 * thickness / 3.;
        for (l, &raw) in GAUSS3.iter().zip(at_gauss) {
            let recovered: V3 =
                std::array::from_fn(|c| (0..3).map(|i| l[i] * stress[el[i]][c]).sum());
            error += w * energy(std::array::from_fn(|c| recovered[c] - raw[c]));
            norm += w * energy(raw);
        }
    }
    let total: f64 = norm + error;
    let error_percent = if total > 0. {
        100. * (error / total).max(0.).sqrt()
    } else {
        0.
    };
    let displacement: Vec<[f64; 2]> = (0..mesh.points.len())
        .map(|i| [u[2 * i], u[2 * i + 1]])
        .collect();
    if !error_percent.is_finite()
        || von_mises.iter().any(|v| !v.is_finite())
        || reaction.iter().any(|v| !v.is_finite())
    {
        return Err("解析結果が桁あふれしました。材料・荷重・単位を確認してください。".into());
    }
    check(stop)?;
    Ok(Solution {
        displacement,
        reaction,
        gauss_stress,
        stress,
        von_mises,
        error_percent,
        iterations,
        residual,
    })
}

/// Consistent nodal forces of a constant traction on a straight 3-node edge:
/// `total` force times 1/6, 4/6, 1/6.
pub fn add_edge_load(force: &mut [f64], edge: [usize; 3], total: [f64; 2]) {
    for (node, weight) in edge.into_iter().zip([1. / 6., 4. / 6., 1. / 6.]) {
        for (axis, value) in total.into_iter().enumerate() {
            force[2 * node + axis] += weight * value;
        }
    }
}
