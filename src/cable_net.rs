//! Line networks without implicit triangulation. Elastic dynamic relaxation and
//! the linear force-density method use the same support and topology checks.
use crate::mesh_tools::{P, Stop, add, dot, len, mul, sub, tick};
use crate::physics::{MAX_ITERATIONS, MAX_PHYSICS_VERTICES};
use std::collections::HashMap;

const MAX_MEMBERS: usize = 180_000;
const WORK_BUDGET: usize = 300_000_000;
const NUMERICAL: &str =
    "線材ネットの計算が不安定です。座標・荷重・剛性の大きさを確認してください。";
type Edge = (usize, usize);
type Welded = (Vec<P>, Vec<Edge>);

#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub a: usize,
    pub b: usize,
    /// EA (force per unit strain).
    pub stiffness: f64,
    pub rest: f64,
}

#[derive(Clone, Debug)]
pub struct Net {
    pub points: Vec<P>,
    pub members: Vec<Member>,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Force applied to each free node.
    pub load: P,
    pub tension_only: bool,
    pub iterations: usize,
    pub tolerance: f64,
}

#[derive(Clone, Debug)]
pub struct Solution {
    pub points: Vec<P>,
    /// Signed axial forces in input order, positive in tension.
    pub forces: Vec<f64>,
    pub iterations: usize,
    /// Largest free-node imbalance divided by the largest axial or applied force.
    pub residual: f64,
    pub converged: bool,
}

fn valid_point(p: P) -> bool {
    p.iter().all(|x| x.is_finite() && x.abs() <= 1e9)
}

fn check_count(count: usize) -> Result<(), String> {
    if !(1..=MAX_MEMBERS).contains(&count) {
        return Err("線材の本数は 1〜18万本にしてください。".into());
    }
    Ok(())
}

/// Keep the first representative of each cluster. Among several candidates
/// within the inclusive radius, choose the nearest, breaking ties by input order.
pub fn weld(lines: &[(P, P)], tolerance: f64, stop: Stop) -> Result<Welded, String> {
    check_count(lines.len())?;
    if !tolerance.is_finite() || tolerance < 0. {
        return Err("端点結合の許容差は 0 以上の有限値にしてください。".into());
    }
    let mut points: Vec<P> = Vec::new();
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut work = 0;
    let mut index = |p: P| -> Result<usize, String> {
        if !valid_point(p) {
            return Err("線材の端点の座標が範囲外です。".into());
        }
        // Exact mode uses the float bits, canonicalizing signed zero.
        let key = p.map(|v| {
            if tolerance == 0. {
                if v == 0. { 0 } else { v.to_bits() as i64 }
            } else {
                (v / tolerance).floor() as i64
            }
        });
        let range = |i: i64| {
            let r = i64::from(tolerance > 0.);
            i.saturating_sub(r)..=i.saturating_add(r)
        };
        let mut best = (tolerance, usize::MAX);
        for x in range(key[0]) {
            for y in range(key[1]) {
                for z in range(key[2]) {
                    if let Some(bucket) = grid.get(&[x, y, z]) {
                        for &i in bucket {
                            // Extreme coordinate/tolerance ratios may saturate a cell.
                            work += 1;
                            tick(work, stop)?;
                            if work > WORK_BUDGET {
                                return Err("端点結合の計算量が上限を超えました。許容差を見直してください。".into());
                            }
                            let [dx, dy, dz] = sub(points[i], p);
                            let d = dx.hypot(dy).hypot(dz);
                            if (d, i) < best {
                                best = (d, i);
                            }
                        }
                    }
                }
            }
        }
        if best.1 != usize::MAX {
            return Ok(best.1);
        }
        if points.len() >= MAX_PHYSICS_VERTICES {
            return Err("線材ネットの頂点数が上限（6万）を超えています。".into());
        }
        let i = points.len();
        points.push(p);
        grid.entry(key).or_default().push(i);
        Ok(i)
    };
    let mut edges = Vec::with_capacity(lines.len());
    for (i, &(a, b)) in lines.iter().enumerate() {
        tick(i, stop)?;
        let edge = (index(a)?, index(b)?);
        if edge.0 == edge.1 {
            return Err(format!(
                "{} 本目の線材の長さが端点結合後に 0 になります。",
                i + 1
            ));
        }
        edges.push(edge);
    }
    Ok((points, edges))
}

fn validate(
    points: &[P],
    edges: impl ExactSizeIterator<Item = Edge>,
    fixed: &[bool],
    load: P,
    stop: Stop,
) -> Result<(), String> {
    check_count(edges.len())?;
    if points.is_empty() || points.len() > MAX_PHYSICS_VERTICES || fixed.len() != points.len() {
        return Err("頂点数は 1〜6万とし、各頂点の固定の有無を指定してください。".into());
    }
    if !len(load).is_finite() || (load != [0.; 3] && len(load) == 0.) {
        return Err("荷重が計算範囲外です。".into());
    }
    let mut stack = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        if !valid_point(p) {
            return Err("線材ネットの頂点座標が範囲外です。".into());
        }
        if fixed[i] {
            stack.push(i);
        }
    }
    let mut adjacent = vec![Vec::new(); points.len()];
    for (j, (a, b)) in edges.enumerate() {
        tick(j, stop)?;
        if a >= points.len() || b >= points.len() || len(sub(points[a], points[b])) == 0. {
            return Err(format!(
                "{} 本目の線材の頂点番号が無効か、長さが 0 です。",
                j + 1
            ));
        }
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    let mut reached = fixed.to_vec();
    let mut visited = 0;
    while let Some(i) = stack.pop() {
        tick(visited, stop)?;
        visited += 1;
        for (j, &other) in adjacent[i].iter().enumerate() {
            if j > 0 {
                tick(j, stop)?;
            }
            if !reached[other] {
                reached[other] = true;
                stack.push(other);
            }
        }
    }
    if reached.contains(&false) {
        return Err(
            "固定点につながっていない頂点があります。各部分に固定点を指定してください。".into(),
        );
    }
    Ok(())
}

/// Central differences with kinetic damping. Store the velocity times dt.
/// Each tensile tangent stiffness is bounded by EA/rest, so the sum at each
/// node gives a fictitious mass with maximum squared frequency at most two.
pub fn solve(
    net: &Net,
    fixed: &[bool],
    settings: &Settings,
    stop: Stop,
) -> Result<Solution, String> {
    const DT: f64 = 0.9;
    let cfg = settings;
    validate(
        &net.points,
        net.members.iter().map(|m| (m.a, m.b)),
        fixed,
        cfg.load,
        stop,
    )?;
    if !(1..=MAX_ITERATIONS).contains(&cfg.iterations)
        || cfg
            .iterations
            .saturating_mul(net.points.len() + net.members.len())
            > WORK_BUDGET
    {
        return Err(
            "反復回数は 1〜5000 にし、計算量が多い場合は線材や反復を減らしてください。".into(),
        );
    }
    if !cfg.tolerance.is_finite() || cfg.tolerance <= 0. {
        return Err("収束の許容差は正の有限値にしてください。".into());
    }
    let mut points = net.points.clone();
    let n = points.len();
    let mut mass = vec![0.; n];
    let mut stiffness = Vec::with_capacity(net.members.len());
    for (j, m) in net.members.iter().enumerate() {
        tick(j, stop)?;
        let k = m.stiffness / m.rest;
        if !m.rest.is_finite() || m.rest <= 0. || !k.is_normal() || k <= 0. {
            return Err(format!(
                "{} 本目の剛性と自然長は正の有限値にしてください。",
                j + 1
            ));
        }
        stiffness.push(k);
        for i in [m.a, m.b] {
            mass[i] += k;
            if !mass[i].is_finite() {
                return Err(NUMERICAL.into());
            }
        }
    }
    let mut velocity = vec![[0.; 3]; n];
    let mut balance = vec![[0.; 3]; n];
    let mut forces = vec![0.; net.members.len()];
    let mut previous_energy = 0.;
    let mut iterations = 0;
    loop {
        // Always evaluate the returned coordinates, including the last allowed step.
        balance.fill(cfg.load);
        let mut scale = len(cfg.load);
        for (j, m) in net.members.iter().enumerate() {
            tick(j, stop)?;
            let d = sub(points[m.b], points[m.a]);
            let length = len(d);
            let extension = length - m.rest;
            if cfg.tension_only && extension <= 0. {
                forces[j] = 0.;
                continue;
            }
            if length == 0. {
                return Err(format!(
                    "計算中に {} 本目の線材の長さが 0 になりました。",
                    j + 1
                ));
            }
            let axial = stiffness[j] * extension;
            if !axial.is_finite() {
                return Err(NUMERICAL.into());
            }
            forces[j] = axial;
            scale = scale.max(axial.abs());
            let f = mul(mul(d, 1. / length), axial);
            balance[m.a] = add(balance[m.a], f);
            balance[m.b] = sub(balance[m.b], f);
        }
        let mut peak = 0_f64;
        for i in 0..n {
            tick(i, stop)?;
            if !fixed[i] {
                let [x, y, z] = balance[i];
                let r = x.hypot(y).hypot(z);
                if !r.is_finite() {
                    return Err(NUMERICAL.into());
                }
                peak = peak.max(r);
            }
        }
        let residual = if scale == 0. { 0. } else { peak / scale };
        let converged = residual <= cfg.tolerance;
        if converged || iterations == cfg.iterations {
            return Ok(Solution {
                points,
                forces,
                iterations,
                residual,
                converged,
            });
        }
        let mut energy = 0.;
        for i in 0..n {
            tick(i, stop)?;
            if !fixed[i] {
                velocity[i] = add(velocity[i], mul(balance[i], DT * DT / mass[i]));
                energy += mass[i] * dot(velocity[i], velocity[i]);
            }
        }
        if !energy.is_finite() {
            return Err(NUMERICAL.into());
        }
        if energy < previous_energy {
            // Discard the trial velocity just beyond a kinetic-energy peak.
            velocity.fill([0.; 3]);
            previous_energy = 0.;
        } else {
            previous_energy = energy;
            for i in 0..n {
                tick(i, stop)?;
                if !fixed[i] {
                    points[i] = add(points[i], velocity[i]);
                    if !valid_point(points[i]) {
                        return Err(NUMERICAL.into());
                    }
                }
            }
        }
        iterations += 1;
    }
}

/// Schek's force-density method (1974). Positive q = tension / length and a
/// support in each component make the free-node Laplacian positive definite.
/// Jacobi-preconditioned CG uses only edge differences, separately for each axis.
pub fn force_density(
    net_points: &[P],
    members: &[Edge],
    q: &[f64],
    fixed: &[bool],
    load: P,
    stop: Stop,
) -> Result<Vec<P>, String> {
    validate(net_points, members.iter().copied(), fixed, load, stop)?;
    if q.len() != members.len() {
        return Err("線材ごとに力密度を 1 つずつ指定してください。".into());
    }
    let n = net_points.len();
    let mut diagonal = vec![0.; n];
    for (j, &(a, b)) in members.iter().enumerate() {
        tick(j, stop)?;
        if !q[j].is_finite() || q[j] <= 0. {
            return Err(format!(
                "{} 本目の力密度は正の有限値にしてください。",
                j + 1
            ));
        }
        for i in [a, b] {
            diagonal[i] += q[j];
            if !diagonal[i].is_finite() {
                return Err(NUMERICAL.into());
            }
        }
    }
    let mut budget = WORK_BUDGET;
    // Solve for displacements. Add the original edge differences only when
    // evaluating equilibrium, so a large world origin cannot hide small steps.
    let mut apply = |x: &[f64], out: &mut [f64], axis: Option<usize>| -> Result<f64, String> {
        budget = budget
            .checked_sub(n + members.len())
            .ok_or("力密度法の計算量が上限を超えました。線材を減らしてください。")?;
        out.fill(0.);
        let mut scale = 0_f64;
        for (j, &(a, b)) in members.iter().enumerate() {
            tick(j, stop)?;
            let base = axis.map_or(0., |k| net_points[a][k] - net_points[b][k]);
            let f = q[j] * (base + (x[a] - x[b]));
            if !fixed[a] || !fixed[b] {
                scale = scale.max(f.abs());
            }
            out[a] += f;
            out[b] -= f;
        }
        Ok(scale)
    };

    let mut points = net_points.to_vec();
    let mut r = vec![0.; n];
    let mut p = vec![0.; n];
    let mut ap = vec![0.; n];
    for axis in 0..3 {
        let mut x = vec![0.; n];
        let mut target = 0_f64;
        let mut initial = 0_f64;
        let mut previous = 0.;
        let mut refresh = true;
        for step in 0..=MAX_ITERATIONS {
            // Displacement and search direction stay zero on the supports.
            if refresh {
                let scale = apply(&x, &mut ap, Some(axis))?;
                target = scale.max(load[axis].abs()) * 1e-10;
                previous = 0.;
            }
            let mut peak = 0_f64;
            let mut rz = 0.;
            for i in 0..n {
                tick(i, stop)?;
                if fixed[i] {
                    continue;
                }
                if refresh {
                    r[i] = load[axis] - ap[i];
                }
                peak = peak.max(r[i].abs());
                rz += r[i] * (r[i] / diagonal[i]);
            }
            if !rz.is_finite() {
                return Err(NUMERICAL.into());
            }
            if step == 0 {
                initial = peak;
            }
            if refresh {
                target = target.max(initial * 1e-12);
            }
            if peak <= target && refresh {
                for i in 0..n {
                    tick(i, stop)?;
                    if !fixed[i] {
                        points[i][axis] += x[i];
                        if !valid_point(points[i]) {
                            return Err(NUMERICAL.into());
                        }
                    }
                }
                break;
            }
            if step == MAX_ITERATIONS {
                return Err("力密度法が反復上限までに収束しませんでした。".into());
            }
            let beta = if previous == 0. { 0. } else { rz / previous };
            let mut curvature = 0.;
            for i in 0..n {
                tick(i, stop)?;
                if !fixed[i] {
                    p[i] = r[i] / diagonal[i] + beta * p[i];
                }
            }
            apply(&p, &mut ap, None)?;
            for i in 0..n {
                tick(i, stop)?;
                if !fixed[i] {
                    curvature += p[i] * ap[i];
                }
            }
            if !curvature.is_finite() || curvature <= 0. || rz <= 0. {
                return Err(NUMERICAL.into());
            }
            let alpha = rz / curvature;
            let mut estimate = 0_f64;
            for i in 0..n {
                tick(i, stop)?;
                if !fixed[i] {
                    x[i] += alpha * p[i];
                    r[i] -= alpha * ap[i];
                    estimate = estimate.max(r[i].abs());
                }
            }
            previous = rz;
            // Verify apparent convergence on actual positions. Restart on drift.
            refresh = estimate <= target || step + 1 == MAX_ITERATIONS;
        }
    }
    Ok(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const SUPPORTS: [bool; 3] = [true, false, true];
    const EDGES: [Edge; 2] = [(0, 1), (1, 2)];

    fn span() -> Net {
        Net {
            points: vec![[-4., 0., 0.], [0.; 3], [4., 0., 0.]],
            members: EDGES
                .iter()
                .map(|&(a, b)| Member {
                    a,
                    b,
                    stiffness: 80.,
                    rest: 4.,
                })
                .collect(),
        }
    }

    fn settings() -> Settings {
        Settings {
            load: [0., 0., -24.],
            tension_only: true,
            iterations: 2000,
            tolerance: 1e-9,
        }
    }

    #[test]
    fn symmetric_hanging_weight() {
        // 2 EA (L / 4 - 1) h / L = 24, L² = 16 + h². Hence h = 3, L = 5.
        let net = span();
        let s = solve(&net, &SUPPORTS, &settings(), &|| false).unwrap();
        assert!(s.converged && s.residual <= settings().tolerance);
        assert_eq!(s.points[0], net.points[0]);
        assert_eq!(s.points[2], net.points[2]);
        assert!(len(sub(s.points[1], [0., 0., -3.])) < 1e-7);
        assert!(s.forces.iter().all(|t| (t - 20.).abs() < 1e-6));
    }

    #[test]
    fn iteration_limit_reports_last_geometry_and_forces() {
        let cfg = Settings {
            iterations: 1,
            ..settings()
        };
        let s = solve(&span(), &SUPPORTS, &cfg, &|| false).unwrap();
        assert!(!s.converged);
        assert_eq!(s.iterations, 1);
        let h = -s.points[1][2];
        let length = h.hypot(4.);
        let t = 80. * (length / 4. - 1.);
        assert!(t > 0. && (s.forces[0] - t).abs() < 1e-12);
        assert!((s.residual - (24. - 2. * t * h / length).abs() / t.max(24.)).abs() < 1e-12);
    }

    #[test]
    fn no_load_prestress_with_unequal_stiffness() {
        let mut net = span();
        net.members[0].rest = 2.;
        net.members[1].rest = 4.;
        net.members[1].stiffness = 160.;
        // Both k = 40, hence one unit of extension each.
        let cfg = Settings {
            load: [0.; 3],
            ..settings()
        };
        let s = solve(&net, &SUPPORTS, &cfg, &|| false).unwrap();
        assert!(s.converged && (s.points[1][0] + 1.).abs() < 1e-8);
        assert!(s.forces.iter().all(|f| (f - 40.).abs() < 1e-7));
    }

    #[test]
    fn slack_and_compression() {
        let mut net = span();
        for m in &mut net.members {
            m.rest = 5.;
        }
        let mut cfg = Settings {
            load: [0.; 3],
            ..settings()
        };
        let s = solve(&net, &SUPPORTS, &cfg, &|| false).unwrap();
        assert!(s.converged && s.iterations == 0 && s.residual == 0.);
        assert_eq!(s.points, net.points);
        assert_eq!(s.forces, [0., 0.]);
        cfg.tension_only = false;
        let s = solve(&net, &SUPPORTS, &cfg, &|| false).unwrap();
        assert_eq!(s.forces, [-16., -16.]);
        // Under load the initially slack cables can take tension again.
        let s = solve(&net, &SUPPORTS, &settings(), &|| false).unwrap();
        assert!(s.converged && s.forces.iter().all(|&f| f > 0.));
    }

    #[test]
    fn grid_balances_at_every_free_node() {
        let side = 7;
        let mut net = Net {
            points: Vec::new(),
            members: Vec::new(),
        };
        let mut fixed = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let i = net.points.len();
                net.points.push([x as f64, y as f64, 0.]);
                fixed.push((x == 0 || x == side - 1) && (y == 0 || y == side - 1));
                for (has_edge, offset) in [(x > 0, 1), (y > 0, side)] {
                    if has_edge {
                        net.members.push(Member {
                            a: i - offset,
                            b: i,
                            stiffness: 100.,
                            rest: 0.95,
                        });
                    }
                }
            }
        }
        let cfg = Settings {
            load: [0.1, -0.2, -1.],
            ..settings()
        };
        let s = solve(&net, &fixed, &cfg, &|| false).unwrap();
        assert!(s.converged, "residual = {}", s.residual);
        let mut balance = vec![cfg.load; fixed.len()];
        for (m, &force) in net.members.iter().zip(&s.forces) {
            let d = sub(s.points[m.b], s.points[m.a]);
            let l = len(d);
            let t = (100. * (l / 0.95 - 1.)).max(0.);
            assert!((force - t).abs() < 1e-10);
            let f = mul(d, t / l);
            balance[m.a] = add(balance[m.a], f);
            balance[m.b] = sub(balance[m.b], f);
        }
        for (i, &pinned) in fixed.iter().enumerate() {
            if pinned {
                assert_eq!(s.points[i], net.points[i]);
            } else {
                assert!(len(balance[i]) < 1e-7, "node {i}: {:?}", balance[i]);
            }
        }
    }

    #[test]
    fn uniform_force_density_chain_is_parabolic() {
        let n = 20;
        let points: Vec<_> = (0..=n)
            .map(|i| [(i * i) as f64 / n as f64, 3., 10.])
            .collect();
        let members: Vec<_> = (0..n).map(|i| (i, i + 1)).collect();
        let fixed: Vec<_> = (0..=n).map(|i| i == 0 || i == n).collect();
        let result = force_density(
            &points,
            &members,
            &vec![2.; n],
            &fixed,
            [0., 0., -3.],
            &|| false,
        )
        .unwrap();
        for (i, &p) in result.iter().enumerate() {
            // z_i = z_0 + load_z i(n-i) / (2 q).
            let z = 10. - 0.75 * (i * (n - i)) as f64;
            assert!(len(sub(p, [i as f64, 3., z])) < 1e-8);
        }
    }

    #[test]
    fn force_density_far_from_origin() {
        let z = 1e8;
        let nodes = [[0., 0., z], [1., 0., z], [2., 0., z]];
        let p = force_density(&nodes, &EDGES, &[3.; 2], &SUPPORTS, [0., 0., -2.], &|| {
            false
        })
        .unwrap();
        assert_eq!(p[1][2], z - 1. / 3.);
    }

    #[test]
    fn unequal_densities_and_no_load() {
        let points = force_density(
            &span().points,
            &EDGES,
            &[1., 3.],
            &SUPPORTS,
            [0.; 3],
            &|| false,
        )
        .unwrap();
        assert_eq!(points[1], [2., 0., 0.]);
    }

    #[test]
    fn weld_preserves_order_and_rejects_collapsed_lines() {
        let a = [-1., 0., 0.];
        let b = [-0.125, 0., 0.];
        let c = [1., 0., 0.];
        let (points, edges) = weld(&[(a, b), (c, [0.; 3]), (b, a)], 0.125, &|| false).unwrap();
        assert_eq!(points, [a, b, c]);
        assert_eq!(edges, [(0, 1), (2, 1), (1, 0)]);
        assert!(weld(&[(b, [0.; 3])], 0.125, &|| false).is_err());
        assert!(weld(&[(a, a)], 0., &|| false).is_err());
        assert!(weld(&[(a, b)], -1., &|| false).is_err());
        assert!(weld(&[(a, c)], f64::MIN_POSITIVE, &|| false).is_ok());
        let (_, edges) = weld(&[(a, [-0.; 3]), ([0.; 3], c)], 0., &|| false).unwrap();
        assert_eq!(edges, EDGES);
    }

    #[test]
    fn cancellation_during_calculation() {
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 6
        };
        let net = span();
        let cancelled = weld(&[(net.points[0], net.points[1])], 0., &|| true).unwrap_err();
        assert_eq!(
            solve(&net, &SUPPORTS, &settings(), &stop).unwrap_err(),
            cancelled
        );
        calls.set(0);
        assert_eq!(
            force_density(
                &net.points,
                &EDGES,
                &[2.; 2],
                &SUPPORTS,
                settings().load,
                &stop
            )
            .unwrap_err(),
            cancelled
        );
    }

    #[test]
    fn rejects_unsupported_components_and_bad_inputs() {
        let mut net = span();
        let invalid = |net: &Net| solve(net, &SUPPORTS, &settings(), &|| false).is_err();
        let density =
            |q: &[f64]| force_density(&net.points, &EDGES, q, &SUPPORTS, [0.; 3], &|| false);
        assert!(density(&[1.]).is_err());
        assert!(density(&[0., 1.]).is_err());
        assert!(density(&[f64::NAN, 1.]).is_err());
        assert!(solve(&net, &[true], &settings(), &|| false).is_err());
        assert!(solve(&net, &[false; 3], &settings(), &|| false).is_err());
        for cfg in [
            Settings {
                iterations: usize::MAX,
                ..settings()
            },
            Settings {
                tolerance: 0.,
                ..settings()
            },
            Settings {
                load: [f64::NAN; 3],
                ..settings()
            },
        ] {
            assert!(solve(&net, &SUPPORTS, &cfg, &|| false).is_err());
        }
        net.members[0].rest = 0.;
        assert!(invalid(&net));
        net.members[0].rest = 4.;
        net.members[0].stiffness = -1.;
        assert!(invalid(&net));
        net.members[0].a = usize::MAX;
        assert!(invalid(&net));
        let mut net = span();
        net.points[1] = net.points[0];
        assert!(invalid(&net));
        let mut net = span();
        net.points.extend([[8., 0., 0.], [9., 0., 0.]]);
        net.members.push(Member {
            a: 3,
            b: 4,
            ..net.members[0]
        });
        let fixed = [true, false, true, false, false];
        assert!(solve(&net, &fixed, &settings(), &|| false).is_err());
        assert!(
            force_density(
                &net.points,
                &[(0, 1), (1, 2), (3, 4)],
                &[1.; 3],
                &fixed,
                [0.; 3],
                &|| false
            )
            .is_err()
        );
    }
}
