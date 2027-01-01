//! Local projections and the corresponding constant quadratic forms.
use super::*;
use std::f64::consts::{PI, TAU};

fn delta(rhs: &mut [P], i: usize, d: P, w: f64) {
    rhs[i] = add(rhs[i], mul(d, w));
}

fn stencils(path: &[usize], mut f: impl FnMut([(usize, f64); 3])) {
    let p = open(path);
    for j in 0..p.len() {
        if p.len() == path.len() && (j == 0 || j + 1 == p.len()) {
            continue;
        }
        f([
            (p[(j + p.len() - 1) % p.len()], -0.5),
            (p[j], 1.),
            (p[(j + 1) % p.len()], -0.5),
        ]);
    }
}

impl Group<'_> {
    pub(super) fn assemble(&self, m: &mut sparse::Matrix, stop: Stop) -> Result<(), String> {
        let w = self.goal.strength;
        match self.goal.rule {
            Rule::Length { .. } | Rule::EqualLength => {
                for (k, &(i, j, _)) in self.edges.iter().enumerate() {
                    tick(k, stop)?;
                    m.row(&[(i, 1.), (j, -1.)], w);
                }
            }
            Rule::Smooth => {
                for path in &self.paths {
                    stencils(path, |row| m.row(&row, w));
                }
            }
            Rule::Coplanar
            | Rule::PlanarQuad
            | Rule::Cocircular
            | Rule::Angle(_)
            | Rule::Hinge(_)
            | Rule::Developable => {
                for path in &self.paths {
                    for &i in open(path) {
                        m.row(&[(i, 1.)], w);
                    }
                }
            }
            Rule::Anchor { .. } => {
                for &i in &self.map {
                    m.row(&[(i, 1.)], w);
                }
            }
            Rule::Pressure(_) | Rule::Load(_) => {}
            _ => {
                for &i in &self.ids {
                    m.row(&[(i, 1.)], w);
                }
            }
        }
        Ok(())
    }

    pub(super) fn project(
        &self,
        x: &[P],
        rhs: &mut [P],
        budget: &mut usize,
        stop: Stop,
    ) -> Result<f64, String> {
        cancelled(stop)?;
        let w = self.goal.strength;
        let mut peak = 0_f64;
        match &self.goal.rule {
            Rule::Anchor { offset, .. } => {
                for (&i, &p) in self.map.iter().zip(&self.goal.points) {
                    let d = sub(add(p, *offset), x[i]);
                    delta(rhs, i, d, w);
                    peak = peak.max(len(d));
                }
            }
            Rule::Length { .. } | Rule::EqualLength => {
                let mean = self
                    .edges
                    .iter()
                    .map(|&(i, j, _)| len(sub(x[j], x[i])))
                    .sum::<f64>()
                    / self.edges.len() as f64;
                for (k, &(i, j, rest)) in self.edges.iter().enumerate() {
                    tick(k, stop)?;
                    let v = sub(x[j], x[i]);
                    let l = len(v);
                    let target = match self.goal.rule {
                        Rule::Length { min, max, .. } if min >= 0. => l.clamp(min, max),
                        Rule::Length { .. } => rest,
                        _ => mean,
                    };
                    let d = mul(unit(v).unwrap_or([1., 0., 0.]), l - target);
                    peak = peak.max((l - target).abs());
                    delta(rhs, i, d, w);
                    delta(rhs, j, d, -w);
                }
            }
            Rule::Load(f) => {
                for &i in &self.ids {
                    delta(rhs, i, *f, w);
                }
            }
            Rule::Pressure(p) => {
                for (k, &[i, j, l]) in self.faces.iter().enumerate() {
                    tick(k, stop)?;
                    let normal = cross(sub(x[j], x[i]), sub(x[l], x[i]));
                    if len(normal) == 0. {
                        return Err("圧力を受ける面がつぶれました。".into());
                    }
                    for a in [i, j, l] {
                        delta(rhs, a, normal, w * p / 6.);
                    }
                }
            }
            Rule::Smooth => {
                for path in &self.paths {
                    stencils(path, |row| {
                        let d = row.iter().fold([0.; 3], |v, &(i, a)| sub(v, mul(x[i], a)));
                        for (i, a) in row {
                            delta(rhs, i, d, w * a);
                        }
                        peak = peak.max(len(d));
                    });
                }
            }
            Rule::Spheres(radius) => {
                return contacts(&self.ids, x, rhs, 2. * radius, w, budget, stop);
            }
            Rule::Coplanar
            | Rule::PlanarQuad
            | Rule::Cocircular
            | Rule::Angle(_)
            | Rule::Hinge(_)
            | Rule::Developable => {
                for (k, path) in self.paths.iter().enumerate() {
                    tick(k, stop)?;
                    let ids = open(path);
                    let r = match self.goal.rule {
                        Rule::Angle(_) | Rule::Hinge(_) | Rule::Developable => {
                            angular(&self.goal.rule, ids, x, rhs, w)?
                        }
                        _ => panel(
                            ids,
                            x,
                            rhs,
                            w,
                            matches!(self.goal.rule, Rule::Cocircular),
                            stop,
                        )?,
                    };
                    peak = peak.max(r);
                }
            }
            rule => {
                for (k, &i) in self.ids.iter().enumerate() {
                    tick(k, stop)?;
                    let p = x[i];
                    let q = match rule {
                        Rule::Floor(z) => [p[0], p[1], p[2].max(*z)],
                        Rule::Box { min, max } => {
                            std::array::from_fn(|j| p[j].clamp(min[j], max[j]))
                        }
                        Rule::OnPlane(pl) => {
                            let n = unit(cross(pl.x_axis, pl.y_axis)).ok_or(INVALID)?;
                            sub(p, mul(n, dot(sub(p, pl.origin), n)))
                        }
                        Rule::OnMesh(mesh) => {
                            spend(budget, mesh.triangles.len() + mesh.vertices.len())?;
                            crate::mesh_fabrication::closest_point(mesh, p, stop)?
                        }
                        Rule::OnCurve(c) => {
                            spend(
                                budget,
                                c.points.len() + c.geometry.as_ref().map_or(0, |g| g.weight() * 64),
                            )?;
                            if let Some(g) = &c.geometry {
                                g.point(g.closest_parameter(p, stop)?)?
                            } else {
                                let mut best = (f64::INFINITY, p);
                                for (j, &a) in c.points.iter().enumerate() {
                                    tick(j, stop)?;
                                    if j + 1 == c.points.len() && !c.closed {
                                        break;
                                    }
                                    let v = sub(c.points[(j + 1) % c.points.len()], a);
                                    if dot(v, v) == 0. {
                                        continue;
                                    }
                                    let q = add(
                                        a,
                                        mul(v, (dot(sub(p, a), v) / dot(v, v)).clamp(0., 1.)),
                                    );
                                    let d = len(sub(q, p));
                                    if d < best.0 {
                                        best = (d, q);
                                    }
                                }
                                if !best.0.is_finite() {
                                    return Err(INVALID.into());
                                }
                                best.1
                            }
                        }
                        _ => return Err(INVALID.into()),
                    };
                    let d = sub(q, p);
                    peak = peak.max(len(d));
                    delta(rhs, i, d, w);
                }
            }
        }
        Ok(peak)
    }
}

fn panel(
    ids: &[usize],
    x: &[P],
    rhs: &mut [P],
    w: f64,
    circle: bool,
    stop: Stop,
) -> Result<f64, String> {
    let points: Vec<_> = ids.iter().map(|&i| x[i]).collect();
    let plane = crate::point_cloud::fit_plane(&points, stop)?;
    let n = plane.normal;
    let mut center = plane.origin;
    let project = |v: P| sub(v, mul(n, dot(v, n)));
    let mut radius = 0.;
    if circle {
        // Algebraic circle fit in a centered 2D frame on the PCA plane.
        let u = points
            .iter()
            .find_map(|&p| unit(project(sub(p, center))))
            .ok_or(INVALID)?;
        let v = cross(n, u);
        let (mut aa, mut ab, mut bb, mut ac, mut bc) = (0., 0., 0., 0., 0.);
        for &p in &points {
            let d = sub(p, center);
            let (a, b) = (dot(d, u), dot(d, v));
            let c = 0.5 * (a * a + b * b);
            aa += a * a;
            ab += a * b;
            bb += b * b;
            ac += a * c;
            bc += b * c;
        }
        let det = aa * bb - ab * ab;
        if det <= 0. {
            return Err(INVALID.into());
        }
        center = add(
            center,
            add(
                mul(u, (bb * ac - ab * bc) / det),
                mul(v, (aa * bc - ab * ac) / det),
            ),
        );
        radius = points
            .iter()
            .map(|&p| len(project(sub(p, center))))
            .sum::<f64>()
            / points.len() as f64;
    }
    let mut peak = 0_f64;
    for &i in ids {
        let d = sub(x[i], center);
        let flat = project(d);
        let target = if circle {
            mul(unit(flat).ok_or(INVALID)?, radius)
        } else {
            flat
        };
        let correction = sub(target, d);
        peak = peak.max(len(correction));
        delta(rhs, i, correction, w);
    }
    Ok(peak)
}

// First-order orthogonal projection onto a scalar angle constraint. Signed
// hinge: A→B is the axis, C and D are the two wings. A developable vertex
// has total incident angle 2π; its neighbors must be in cyclic order.
fn angular(rule: &Rule, ids: &[usize], x: &[P], rhs: &mut [P], w: f64) -> Result<f64, String> {
    let mut grad = vec![[0.; 3]; ids.len()];
    let p = |i: usize| x[ids[i]];
    let error = if let Rule::Hinge(degrees) = rule {
        let ab = sub(p(1), p(0));
        let axis = unit(ab).ok_or(INVALID)?;
        let mut vectors = [[0.; 3]; 2];
        for j in [2, 3] {
            let arm = sub(p(j), p(0));
            let t = dot(arm, ab) / dot(ab, ab);
            let v = sub(arm, mul(ab, t));
            if len(v) < 1e-12 {
                return Err("折り角の点が軸上にあります。".into());
            }
            vectors[j - 2] = v;
            let sign = if j == 2 { -1. } else { 1. };
            let g = mul(cross(axis, v), sign / dot(v, v));
            grad[j] = g;
            grad[0] = sub(grad[0], mul(g, 1. - t));
            grad[1] = sub(grad[1], mul(g, t));
        }
        let [a, b] = vectors;
        let angle = dot(axis, cross(a, b)).atan2(dot(a, b));
        (angle - degrees.to_radians() + PI).rem_euclid(TAU) - PI
    } else {
        let mut angle = 0.;
        let mut corner = |a: usize, b: usize, c: usize| -> Result<(), String> {
            let (u, v) = (sub(p(a), p(b)), sub(p(c), p(b)));
            let normal = cross(u, v);
            if len(u) < 1e-12 || len(v) < 1e-12 {
                return Err("角度の辺が短すぎます。".into());
            }
            // A straight angle is a valid target. When the plane is not
            // unique choose a reproducible bend direction perpendicular to u.
            let n = unit(normal)
                .or_else(|| unit(cross(u, [0., 0., 1.])))
                .or_else(|| unit(cross(u, [1., 0., 0.])))
                .ok_or(INVALID)?;
            angle += len(normal).atan2(dot(u, v));
            let ga = mul(cross(u, n), 1. / dot(u, u));
            let gc = mul(cross(n, v), 1. / dot(v, v));
            grad[a] = add(grad[a], ga);
            grad[c] = add(grad[c], gc);
            grad[b] = sub(grad[b], add(ga, gc));
            Ok(())
        };
        if let Rule::Angle(degrees) = rule {
            corner(0, 1, 2)?;
            angle - degrees.to_radians()
        } else {
            for j in 1..ids.len() {
                corner(j, 0, if j + 1 == ids.len() { 1 } else { j + 1 })?;
            }
            angle - TAU
        }
    };
    let denom = grad.iter().map(|&v| dot(v, v)).sum::<f64>();
    if denom > 1e-24 {
        for (&i, g) in ids.iter().zip(grad) {
            delta(rhs, i, g, -w * error / denom);
        }
    }
    Ok(error.abs())
}

fn contacts(
    ids: &[usize],
    x: &[P],
    rhs: &mut [P],
    diameter: f64,
    w: f64,
    budget: &mut usize,
    stop: Stop,
) -> Result<f64, String> {
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut sums = vec![[0.; 3]; ids.len()];
    let mut count = vec![0usize; ids.len()];
    let mut peak = 0_f64;
    for (a, &i) in ids.iter().enumerate() {
        tick(a, stop)?;
        spend(budget, 27)?;
        let key = x[i].map(|v| (v / diameter).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cell) = grid.get(&[key[0] + dx, key[1] + dy, key[2] + dz]) {
                        spend(budget, cell.len())?;
                        for &b in cell {
                            let v = sub(x[i], x[ids[b]]);
                            let depth = diameter - len(v);
                            if depth > 0. {
                                let d = mul(unit(v).unwrap_or([1., 0., 0.]), depth * 0.5);
                                sums[a] = add(sums[a], d);
                                sums[b] = sub(sums[b], d);
                                count[a] += 1;
                                count[b] += 1;
                                peak = peak.max(depth);
                            }
                        }
                    }
                }
            }
        }
        grid.entry(key).or_default().push(a);
    }
    for (j, &i) in ids.iter().enumerate() {
        delta(rhs, i, sums[j], w / count[j].max(1) as f64);
    }
    Ok(peak)
}
