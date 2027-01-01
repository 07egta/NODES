//! Shape-Up (Bouaziz et al., 2012, §§2.2, 3.1 and Eq. 12). Independent
//! implementation for indexed polygons. Smooth the displacement field so
//! regularization alone never shrinks the original mesh.
use crate::mesh_tools::{P, Stop, add, dot, len, mul, sub, tick};
use crate::physics::{MAX_ITERATIONS, MAX_PHYSICS_VERTICES};
use std::collections::BTreeSet;

const MAX_FACES: usize = 180_000;
const MAX_CORNERS: usize = 720_000;
const WORK_BUDGET: usize = 300_000_000;
const LIMIT: &str = "平面化の計算量が上限を超えました。面数や反復回数を減らしてください。";
const NUMERICAL: &str = "平面化の計算が不安定です。座標や重みの大きさを確認してください。";

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Energy weights, before taking square roots in the least-squares rows.
    pub planarity: f64,
    pub closeness: f64,
    pub smoothness: f64,
    pub iterations: usize,
    /// Maximum orthogonal distance in model units.
    pub tolerance: f64,
}

#[derive(Clone, Debug)]
pub struct Solution {
    pub points: Vec<P>,
    pub before: f64,
    pub after: f64,
    pub iterations: usize,
    pub converged: bool,
    /// Largest displacement from the input.
    pub moved: f64,
}

fn valid(p: P) -> bool {
    p.iter().all(|x| x.is_finite() && x.abs() <= 1e9)
}

fn validate(points: &[P], faces: &[Vec<u32>], stop: Stop) -> Result<usize, String> {
    if !(1..=MAX_PHYSICS_VERTICES).contains(&points.len())
        || !(1..=MAX_FACES).contains(&faces.len())
    {
        return Err("平面化には頂点 1〜6万個、面 1〜18万枚を指定してください。".into());
    }
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        if !valid(p) {
            return Err("平面化する頂点の座標が範囲外です。".into());
        }
    }
    let mut seen = vec![usize::MAX; points.len()];
    let mut corners = 0;
    for (j, face) in faces.iter().enumerate() {
        if face.len() < 3 || face.len() > MAX_CORNERS - corners {
            return Err(
                "各面は 3 頂点以上、全ての面の延べ頂点数は 72万以下にしてください。".into(),
            );
        }
        for &v in face {
            tick(corners, stop)?;
            corners += 1;
            let i = v as usize;
            if i >= points.len() || seen[i] == j {
                return Err(format!(
                    "{} 枚目の面の頂点番号が範囲外か重複しています。",
                    j + 1
                ));
            }
            seen[i] = j;
        }
    }
    Ok(corners)
}

// Symmetric Jacobi rotations. In a repeated eigenspace any minimizing
// direction is valid. Fixed pivot order also makes the tie deterministic.
fn normal(mut a: [P; 3]) -> P {
    let mut axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for _ in 0..12 {
        let mut changed = false;
        for (i, j, k) in [(0, 1, 2), (0, 2, 1), (1, 2, 0)] {
            let b = a[i][j];
            if b.abs() <= f64::EPSILON * (a[i][i].abs() + a[j][j].abs()) {
                continue;
            }
            changed = true;
            let d = 0.5 * (a[j][j] - a[i][i]);
            let t = b / (d + d.hypot(b).copysign(d));
            let c = (1. + t * t).sqrt().recip();
            let s = t * c;
            a[i][i] -= t * b;
            a[j][j] += t * b;
            a[i][j] = 0.;
            a[j][i] = 0.;
            let (x, y) = (a[i][k], a[j][k]);
            a[i][k] = c * x - s * y;
            a[j][k] = s * x + c * y;
            a[k][i] = a[i][k];
            a[k][j] = a[j][k];
            let (u, v) = (axes[i], axes[j]);
            axes[i] = sub(mul(u, c), mul(v, s));
            axes[j] = add(mul(v, c), mul(u, s));
        }
        if !changed {
            break;
        }
    }
    let mut least = 0;
    for i in [1, 2] {
        if a[i][i] < a[least][least] {
            least = i;
        }
    }
    mul(axes[least], len(axes[least]).recip())
}

// Accumulate the local projection minus the current position directly.
// Work relative to one corner to retain small offsets far from the origin.
fn project(
    points: &[P],
    faces: &[Vec<u32>],
    errors: &mut [f64],
    mut correction: Option<&mut [P]>,
    stop: Stop,
) -> Result<f64, String> {
    let mut peak = 0_f64;
    let mut offsets = Vec::new();
    for (j, face) in faces.iter().enumerate() {
        tick(j, stop)?;
        if face.len() == 3 {
            errors[j] = 0.;
            continue;
        }
        let origin = points[face[0] as usize];
        let mut mean = [0.; 3];
        offsets.clear();
        for (k, &v) in face.iter().enumerate() {
            if k > 0 {
                tick(k, stop)?;
            }
            let p = sub(points[v as usize], origin);
            offsets.push(p);
            mean = add(mean, p);
        }
        mean = mul(mean, 1. / face.len() as f64);
        let mut scale = 0_f64;
        for (k, p) in offsets.iter_mut().enumerate() {
            if k > 0 {
                tick(k, stop)?;
            }
            *p = sub(*p, mean);
            for x in *p {
                scale = scale.max(x.abs());
            }
        }
        errors[j] = 0.;
        if scale == 0. {
            continue;
        }
        let mut cov = [[0.; 3]; 3];
        for (k, &p) in offsets.iter().enumerate() {
            if k > 0 {
                tick(k, stop)?;
            }
            let q = p.map(|v| v / scale);
            for (row, x) in cov.iter_mut().zip(q) {
                *row = add(*row, mul(q, x));
            }
        }
        let n = normal(cov);
        for (k, (&v, &p)) in face.iter().zip(&offsets).enumerate() {
            if k > 0 {
                tick(k, stop)?;
            }
            let d = dot(n, p);
            if !d.is_finite() {
                return Err(NUMERICAL.into());
            }
            errors[j] = errors[j].max(d.abs());
            if let Some(rhs) = &mut correction {
                let i = v as usize;
                rhs[i] = sub(rhs[i], mul(n, d));
            }
        }
        peak = peak.max(errors[j]);
    }
    Ok(peak)
}

/// Largest absolute distance to each face's least-squares plane in input order.
pub fn planarity(points: &[P], faces: &[Vec<u32>], stop: Stop) -> Result<Vec<f64>, String> {
    validate(points, faces, stop)?;
    let mut errors = vec![0.; faces.len()];
    project(points, faces, &mut errors, None, stop)?;
    Ok(errors)
}

// Constant normal matrix: sum of face centering operators N (N²=N),
// plus closeness I and the uniform displacement Laplacian LᵀL.
struct System<'a> {
    faces: &'a [Vec<u32>],
    adjacent: Vec<Vec<usize>>,
    floating: Vec<Vec<usize>>,
    diagonal: Vec<f64>,
    shape: f64,
    close: f64,
    smooth: f64,
    cost: usize,
}

impl<'a> System<'a> {
    fn new(
        faces: &'a [Vec<u32>],
        fixed: &[bool],
        cfg: &Settings,
        corners: usize,
        stop: Stop,
    ) -> Result<Self, String> {
        let scale = cfg.planarity.max(cfg.closeness).max(cfg.smoothness);
        let shape = cfg.planarity / scale;
        let close = cfg.closeness / scale;
        let smooth = cfg.smoothness / scale;
        let mut diagonal = vec![close; fixed.len()];
        let mut adjacent = vec![Vec::new(); fixed.len()];
        let mut edges = BTreeSet::new();
        let mut count = 0;
        for face in faces {
            let weight = shape * (1. - 1. / face.len() as f64);
            let mut a = face[face.len() - 1] as usize;
            for &v in face {
                tick(count, stop)?;
                count += 1;
                let b = v as usize;
                diagonal[b] += weight;
                if edges.insert((a.min(b), a.max(b))) {
                    adjacent[a].push(b);
                    adjacent[b].push(a);
                }
                a = b;
            }
        }
        // Free components have a translation nullspace when closeness is
        // zero. Keeping their original centroid also minimizes closeness.
        let mut floating = Vec::new();
        let mut seen = vec![false; fixed.len()];
        for (i, neighbors) in adjacent.iter().enumerate() {
            tick(i, stop)?;
            if neighbors.is_empty() {
                continue;
            }
            diagonal[i] += smooth;
            let w = smooth / (neighbors.len() as f64).powi(2);
            for &j in neighbors {
                tick(count, stop)?;
                count += 1;
                diagonal[j] += w;
            }
            if seen[i] {
                continue;
            }
            seen[i] = true;
            let mut group = vec![i];
            let mut pinned = false;
            let mut k = 0;
            while k < group.len() {
                let u = group[k];
                pinned |= fixed[u];
                for &v in &adjacent[u] {
                    tick(count, stop)?;
                    count += 1;
                    if !seen[v] {
                        seen[v] = true;
                        group.push(v);
                    }
                }
                k += 1;
            }
            if !pinned {
                floating.push(group);
            }
        }
        for (i, d) in diagonal.iter_mut().enumerate() {
            tick(i, stop)?;
            if fixed[i] || adjacent[i].is_empty() {
                *d = 0.;
            } else if !d.is_normal() {
                return Err(NUMERICAL.into());
            }
        }
        let cost = fixed.len() + corners + if smooth == 0. { 0 } else { 2 * edges.len() };
        Ok(Self {
            faces,
            adjacent,
            floating,
            diagonal,
            shape,
            close,
            smooth,
            cost,
        })
    }

    fn center(&self, x: &mut [P], stop: Stop) -> Result<(), String> {
        let mut count = 0;
        for group in &self.floating {
            let mut mean = [0.; 3];
            for &i in group {
                tick(count, stop)?;
                count += 1;
                mean = add(mean, x[i]);
            }
            mean = mul(mean, 1. / group.len() as f64);
            for &i in group {
                tick(count, stop)?;
                count += 1;
                x[i] = sub(x[i], mean);
            }
        }
        Ok(())
    }

    // Scatter Lᵀ one row at a time, including rows centered on supports.
    fn regularize(&self, x: &[P], out: &mut [P], stop: Stop) -> Result<(), String> {
        let mut count = 0;
        for (i, neighbors) in self.adjacent.iter().enumerate() {
            tick(i, stop)?;
            out[i] = add(out[i], mul(x[i], self.close));
            if self.smooth == 0. || neighbors.is_empty() {
                continue;
            }
            let inv = 1. / neighbors.len() as f64;
            let mut sum = [0.; 3];
            for &j in neighbors {
                tick(count, stop)?;
                count += 1;
                sum = add(sum, sub(x[i], x[j]));
            }
            let v = mul(sum, self.smooth * inv);
            out[i] = add(out[i], v);
            let share = mul(v, inv);
            for &j in neighbors {
                tick(count, stop)?;
                count += 1;
                out[j] = sub(out[j], share);
            }
        }
        Ok(())
    }

    fn apply(&self, x: &[P], out: &mut [P], stop: Stop) -> Result<(), String> {
        out.fill([0.; 3]);
        let mut count = 0;
        for face in self.faces {
            let mut mean = [0.; 3];
            for &v in face {
                tick(count, stop)?;
                count += 1;
                mean = add(mean, x[v as usize]);
            }
            mean = mul(mean, 1. / face.len() as f64);
            for &v in face {
                tick(count, stop)?;
                count += 1;
                let i = v as usize;
                out[i] = add(out[i], mul(sub(x[i], mean), self.shape));
            }
        }
        self.regularize(x, out, stop)
    }

    // Jacobi-preconditioned CG as in cable_net::force_density, with all
    // three coordinate blocks stacked. Solve for a step from the current
    // iterate (warm start). Fixed entries never enter a search direction.
    fn solve(&self, r: &mut [P], budget: &mut usize, stop: Stop) -> Result<Vec<P>, String> {
        self.center(r, stop)?;
        // Normalize the right hand side before taking squared norms so a
        // tiny model does not look like an already solved system.
        let mut scale = 0_f64;
        for (i, &d) in self.diagonal.iter().enumerate() {
            tick(i, stop)?;
            if d != 0. {
                for x in r[i] {
                    scale = scale.max(x.abs());
                }
            }
        }
        let mut step = vec![[0.; 3]; r.len()];
        if scale == 0. {
            return Ok(step);
        }
        for (i, &d) in self.diagonal.iter().enumerate() {
            tick(i, stop)?;
            if d != 0. {
                r[i] = r[i].map(|x| x / scale);
            }
        }
        let mut p = step.clone();
        let mut ap = step.clone();
        let mut previous = 0.;
        let mut target = 0.;
        for iter in 0..=MAX_ITERATIONS {
            let mut rz = 0.;
            for (i, &d) in self.diagonal.iter().enumerate() {
                tick(i, stop)?;
                if d != 0. {
                    ap[i] = r[i].map(|v| v / d);
                    rz += dot(r[i], ap[i]);
                }
            }
            if !rz.is_finite() {
                return Err(NUMERICAL.into());
            }
            if iter == 0 {
                target = rz * 1e-20;
            }
            if rz <= target {
                self.center(&mut step, stop)?;
                for (i, v) in step.iter_mut().enumerate() {
                    tick(i, stop)?;
                    *v = mul(*v, scale);
                }
                return Ok(step);
            }
            if iter == MAX_ITERATIONS {
                break;
            }
            *budget = budget.checked_sub(self.cost).ok_or(LIMIT)?;
            let beta = if iter == 0 { 0. } else { rz / previous };
            for (i, &d) in self.diagonal.iter().enumerate() {
                tick(i, stop)?;
                if d != 0. {
                    p[i] = add(ap[i], mul(p[i], beta));
                }
            }
            self.apply(&p, &mut ap, stop)?;
            let mut curvature = 0.;
            for i in 0..p.len() {
                tick(i, stop)?;
                curvature += dot(p[i], ap[i]);
            }
            if !curvature.is_finite() || curvature <= 0. {
                return Err(NUMERICAL.into());
            }
            let alpha = rz / curvature;
            for (i, &d) in self.diagonal.iter().enumerate() {
                tick(i, stop)?;
                if d != 0. {
                    step[i] = add(step[i], mul(p[i], alpha));
                    r[i] = sub(r[i], mul(ap[i], alpha));
                }
            }
            previous = rz;
        }
        Err("平面化の連立方程式が反復上限までに収束しませんでした。".into())
    }
}

/// Alternate local plane projections and global least squares. The stopping
/// test always uses the actual returned geometry, including at the step limit.
pub fn planarize(
    points: &[P],
    faces: &[Vec<u32>],
    fixed: &[bool],
    settings: &Settings,
    stop: Stop,
) -> Result<Solution, String> {
    let cfg = settings;
    if fixed.len() != points.len() {
        return Err("頂点ごとに固定の有無を指定してください。".into());
    }
    if !(1..=MAX_ITERATIONS).contains(&cfg.iterations) {
        return Err("平面化の反復回数は 1〜5000 にしてください。".into());
    }
    if [cfg.planarity, cfg.closeness, cfg.smoothness, cfg.tolerance]
        .iter()
        .any(|&w| !w.is_finite() || w < 0.)
    {
        return Err("平面化の重みと許容差は 0 以上の有限値にしてください。".into());
    }
    let corners = validate(points, faces, stop)?;
    let mut current = points.to_vec();
    let mut correction = vec![[0.; 3]; points.len()];
    let mut errors = vec![0.; faces.len()];
    let before = project(points, faces, &mut errors, Some(&mut correction), stop)?;
    let mut after = before;
    let mut moved = 0_f64;
    let mut iterations = 0;
    if before > cfg.tolerance && cfg.planarity > 0. && fixed.contains(&false) {
        let system = System::new(faces, fixed, cfg, corners, stop)?;
        let mut budget = WORK_BUDGET;
        let mut backward = vec![[0.; 3]; points.len()];
        while iterations < cfg.iterations && after > cfg.tolerance {
            budget = budget.checked_sub(system.cost).ok_or(LIMIT)?;
            // Residual at the warm start: local corrections already
            // subtract the current centered face, so only subtract the
            // regularization of the displacement, not the shape term again.
            for (i, c) in correction.iter_mut().enumerate() {
                tick(i, stop)?;
                *c = mul(*c, system.shape);
                backward[i] = sub(points[i], current[i]);
            }
            system.regularize(&backward, &mut correction, stop)?;
            let step = system.solve(&mut correction, &mut budget, stop)?;
            let mut changed = false;
            moved = 0.;
            for (i, p) in current.iter_mut().enumerate() {
                tick(i, stop)?;
                if !fixed[i] {
                    let next = add(*p, step[i]);
                    if !valid(next) {
                        return Err(NUMERICAL.into());
                    }
                    changed |= next != *p;
                    *p = next;
                    let [dx, dy, dz] = sub(*p, points[i]);
                    moved = moved.max(dx.hypot(dy).hypot(dz));
                }
            }
            iterations += 1;
            if !changed {
                break;
            }
            correction.fill([0.; 3]);
            after = project(&current, faces, &mut errors, Some(&mut correction), stop)?;
        }
    }
    Ok(Solution {
        points: current,
        before,
        after,
        iterations,
        converged: after <= cfg.tolerance,
        moved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const LIFTED: [P; 4] = [[0., 0., 0.], [1., 0., 0.], [1., 1., 1.], [0., 1., 0.]];
    const FREE: [bool; 4] = [false; 4];
    fn quad() -> Vec<Vec<u32>> {
        vec![vec![0, 1, 2, 3]]
    }
    fn settings() -> Settings {
        Settings {
            planarity: 1.,
            closeness: 0.,
            smoothness: 0.,
            iterations: 300,
            tolerance: 1e-9,
        }
    }

    #[test]
    fn lifted_unit_square() {
        // h=1. By symmetry the normal is (-a,-a,1). The covariance
        // eigen-equation gives 4a²+a-2=0. Corner (0,0,0) is farthest.
        let a = (33_f64.sqrt() - 1.) / 8.;
        let expected = (a - 0.25) / (1. + 2. * a * a).sqrt();
        let errors = planarity(&LIFTED, &quad(), &|| false).unwrap();
        assert!((errors[0] - expected).abs() < 1e-14);
        let s = planarize(&LIFTED, &quad(), &FREE, &settings(), &|| false).unwrap();
        assert!(s.converged && s.iterations == 1);
        assert_eq!(s.before, errors[0]);
        assert!((s.moved - expected).abs() < 1e-14);
        let translated = LIFTED.map(|[x, y, z]| [z + 9e8, x - 8e8, y + 7e8]);
        assert!((planarity(&translated, &quad(), &|| false).unwrap()[0] - expected).abs() < 1e-14);
    }

    #[test]
    fn known_symmetric_projection_and_energy_weights() {
        let p = [
            [-1., -1., 0.1],
            [1., -1., -0.1],
            [1., 1., 0.1],
            [-1., 1., -0.1],
        ];
        let s = planarize(&p, &quad(), &FREE, &settings(), &|| false).unwrap();
        assert!(s.converged && s.iterations == 1);
        for (v, [x, y, _]) in s.points.iter().zip(p) {
            assert!(len(sub(*v, [x, y, 0.])) < 1e-14);
        }
        // Alternating signs give Lv=2v. The shape, closeness and
        // smoothness coefficients on this mode are 1, 1 and 4.
        let cfg = Settings {
            closeness: 1.,
            smoothness: 1.,
            iterations: 1,
            ..settings()
        };
        let s = planarize(&p, &quad(), &FREE, &cfg, &|| false).unwrap();
        assert!(!s.converged && s.iterations == 1);
        assert!((s.moved - 0.1 / 6.).abs() < 1e-14);
        assert!((s.after - 0.5 / 6.).abs() < 1e-14);
        assert_eq!(
            s.after,
            planarity(&s.points, &quad(), &|| false).unwrap()[0]
        );
    }

    #[test]
    fn flat_cube_and_triangles_are_unchanged() {
        let mut cube = Vec::new();
        for z in [0., 1.] {
            for [x, y, _] in LIFTED {
                cube.push([x, y, z]);
            }
        }
        let faces = vec![
            vec![0, 1, 2, 3],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        let cfg = Settings {
            smoothness: 2.,
            tolerance: 0.,
            ..settings()
        };
        let s = planarize(&cube, &faces, &[false; 8], &cfg, &|| false).unwrap();
        assert!(s.converged && s.moved == 0. && s.iterations == 0);
        assert_eq!(s.points, cube);
        assert_eq!(planarity(&cube, &faces, &|| false).unwrap(), [0.; 6]);
        assert_eq!(
            planarity(&LIFTED, &[vec![0, 1, 2], vec![2, 3, 0]], &|| false).unwrap(),
            [0.; 2]
        );
    }

    #[test]
    fn degenerate_faces_have_finite_distances() {
        for p in [
            [[0.; 3]; 4],
            [[0., 0., 0.], [1., 2., 3.], [2., 4., 6.], [3., 6., 9.]],
        ] {
            assert!(planarity(&p, &quad(), &|| false).unwrap()[0] < 1e-14);
        }
        let tetra = [[1., 1., 1.], [-1., -1., 1.], [1., -1., -1.], [-1., 1., -1.]];
        assert_eq!(planarity(&tetra, &quad(), &|| false).unwrap(), [1.]);
    }

    #[test]
    fn pins_are_exact_and_incompatible_pins_are_reported() {
        let mut p = LIFTED;
        p[2][2] = 0.2;
        let fixed = [true, true, false, true];
        let s = planarize(&p, &quad(), &fixed, &settings(), &|| false).unwrap();
        assert!(s.converged && s.points[2][2].abs() < 1e-8);
        for i in [0, 1, 3] {
            assert_eq!(s.points[i], p[i]);
        }
        let s = planarize(&p, &quad(), &[true; 4], &settings(), &|| false).unwrap();
        assert!(!s.converged && s.before == s.after && s.moved == 0.);
        assert_eq!(s.points, p);
    }

    fn saddle() -> (Vec<P>, Vec<Vec<u32>>) {
        let mut p = Vec::new();
        let mut f = Vec::new();
        for y in 0..6 {
            for x in 0..6 {
                let i = p.len() as u32;
                if x > 0 && y > 0 {
                    f.push(vec![i - 7, i - 6, i, i - 1]);
                }
                let (u, v) = (x as f64 - 2.5, y as f64 - 2.5);
                p.push([u, v, 0.03 * u * v]);
            }
        }
        (p, f)
    }

    #[test]
    fn saddle_grid_reaches_tolerance_without_collapse_and_is_deterministic() {
        let (p, f) = saddle();
        let cfg = Settings {
            closeness: 1e-5,
            smoothness: 1e-4,
            tolerance: 1e-4,
            iterations: 500,
            ..settings()
        };
        let run = || planarize(&p, &f, &[false; 36], &cfg, &|| false).unwrap();
        let s = run();
        assert!(
            s.before > 0.007 && s.converged && s.after <= cfg.tolerance,
            "{s:?}"
        );
        assert!(s.moved < 0.2);
        for face in &f {
            for pair in face.windows(2) {
                let d = len(sub(s.points[pair[0] as usize], s.points[pair[1] as usize]));
                assert!((0.98..1.02).contains(&d));
            }
        }
        assert_eq!(s.points, run().points);
    }

    #[test]
    fn disconnected_polygons_and_unused_vertex() {
        // The alternating height on a regular hexagon has zero mean
        // and no linear x or y term. Its best-fit plane is exactly z=2.
        let mut p = LIFTED.to_vec();
        for i in 0..6 {
            let a = i as f64 * std::f64::consts::FRAC_PI_3;
            p.push([10. + a.cos(), a.sin(), if i % 2 == 0 { 2.1 } else { 1.9 }]);
        }
        p.push([8., 7., 6.]);
        let faces = vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7, 8, 9]];
        let mut fixed = [false; 11];
        fixed[..4].fill(true);
        let cfg = Settings {
            iterations: 1,
            ..settings()
        };
        let s = planarize(&p, &faces, &fixed, &cfg, &|| false).unwrap();
        assert_eq!(s.points[..4], p[..4]);
        assert_eq!(s.points[10], p[10]);
        assert!(!s.converged && s.after == s.before);
        assert!((s.moved - 0.1).abs() < 1e-14);
        assert!(s.points[4..10].iter().all(|q| (q[2] - 2.).abs() < 1e-14));
        let errors = planarity(&s.points, &faces, &|| false).unwrap();
        assert_eq!(errors[0], s.after);
        assert!(errors[1] < 1e-14);
    }

    #[test]
    fn tiny_geometry_and_bounded_work() {
        let p = LIFTED.map(|v| mul(v, 1e-180));
        let cfg = Settings {
            tolerance: 1e-192,
            ..settings()
        };
        let s = planarize(&p, &quad(), &FREE, &cfg, &|| false).unwrap();
        assert!(s.before > 1e-181 && s.converged && s.moved > 1e-181);
        let faces = quad();
        let system = System::new(&faces, &FREE, &cfg, 4, &|| false).unwrap();
        let mut residual = LIFTED;
        assert_eq!(
            system.solve(&mut residual, &mut 0, &|| false).unwrap_err(),
            LIMIT
        );
        assert!(planarity(&LIFTED, &[vec![0; MAX_CORNERS + 1]], &|| false).is_err());
    }

    #[test]
    fn cancellation_during_measurement_and_solve() {
        let (p, f) = saddle();
        assert!(planarity(&p, &f, &|| true).is_err());
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 30
        };
        assert!(planarize(&p, &f, &[false; 36], &settings(), &stop).is_err());
        assert_eq!(calls.get(), 31);
    }

    #[test]
    fn invalid_input_and_disabled_constraints() {
        for f in [
            vec![],
            vec![vec![0, 1]],
            vec![vec![0, 1, u32::MAX]],
            vec![vec![0, 1, 2, 0]],
        ] {
            assert!(planarity(&LIFTED, &f, &|| false).is_err());
        }
        assert!(planarity(&[[f64::NAN; 3]; 4], &quad(), &|| false).is_err());
        assert!(planarize(&LIFTED, &quad(), &[], &settings(), &|| false).is_err());
        for cfg in [
            Settings {
                planarity: -1.,
                ..settings()
            },
            Settings {
                closeness: f64::NAN,
                ..settings()
            },
            Settings {
                smoothness: f64::INFINITY,
                ..settings()
            },
            Settings {
                tolerance: -1.,
                ..settings()
            },
            Settings {
                iterations: usize::MAX,
                ..settings()
            },
        ] {
            assert!(planarize(&LIFTED, &quad(), &FREE, &cfg, &|| false).is_err());
        }
        let cfg = Settings {
            planarity: 0.,
            ..settings()
        };
        let s = planarize(&LIFTED, &quad(), &FREE, &cfg, &|| false).unwrap();
        assert!(!s.converged && s.points == LIFTED);
    }
}
