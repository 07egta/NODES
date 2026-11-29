//! Bounded, deterministic XPBD particle dynamics. Independent of graph state.
pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug)]
pub struct Distance {
    pub a: usize,
    pub b: usize,
    pub rest: f64,
    pub compliance: f64,
}

/// A scalar XPBD goal. Angle uses the cosine of the angle at the pivot;
/// Volume uses the oriented volume of an individual tetrahedron.
#[derive(Clone, Copy, Debug)]
pub enum Goal {
    Distance(Distance),
    Cable(Distance),
    Angle {
        a: usize,
        pivot: usize,
        b: usize,
        cosine: f64,
        compliance: f64,
    },
    Area {
        vertices: [usize; 3],
        rest: f64,
        compliance: f64,
    },
    Volume {
        vertices: [usize; 4],
        rest: f64,
        compliance: f64,
    },
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Vec3, s: f64) -> Vec3 {
    a.map(|x| x * s)
}
fn dot(a: Vec3, b: Vec3) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

struct Projection {
    residual: f64,
    compliance: f64,
    gradients: [Vec3; 4],
    unilateral: bool,
}

fn projection<const N: usize>(
    residual: f64,
    compliance: f64,
    gradients: [Vec3; N],
    unilateral: bool,
) -> Projection {
    let mut padded = [[0.0; 3]; 4];
    padded[..N].copy_from_slice(&gradients);
    Projection {
        residual,
        compliance,
        gradients: padded,
        unilateral,
    }
}

impl Goal {
    fn indices(self) -> ([usize; 4], usize) {
        match self {
            Self::Distance(c) | Self::Cable(c) => ([c.a, c.b, 0, 0], 2),
            Self::Angle { a, pivot, b, .. } => ([a, pivot, b, 0], 3),
            Self::Area { vertices: [a, b, c], .. } => ([a, b, c, 0], 3),
            Self::Volume { vertices, .. } => (vertices, 4),
        }
    }

    fn valid(self, n: usize) -> bool {
        let (ids, count) = self.indices();
        let ids = &ids[..count];
        if ids
            .iter()
            .enumerate()
            .any(|(i, id)| *id >= n || ids[..i].contains(id))
        {
            return false;
        }
        let (rest, compliance, limit) = match self {
            Self::Distance(c) | Self::Cable(c) => (c.rest, c.compliance, (0.0..=1e9)),
            Self::Angle {
                cosine, compliance, ..
            } => (cosine, compliance, (-1.0..=1.0)),
            Self::Area {
                rest, compliance, ..
            } => (rest, compliance, (0.0..=1e19)),
            Self::Volume {
                rest, compliance, ..
            } => (rest, compliance, (-1e28..=1e28)),
        };
        limit.contains(&rest) && (0.0..=1e9).contains(&compliance)
    }

    fn project(self, p: &[Vec3]) -> Result<Option<Projection>, String> {
        match self {
            Self::Distance(c) | Self::Cable(c) => {
                let d = sub(p[c.a], p[c.b]);
                let length = norm(d);
                let cable = matches!(self, Self::Cable(_));
                if length <= 1e-12 {
                    if cable || c.rest <= 1e-12 {
                        return Ok(None);
                    }
                    return Err("Coincident distance constraint".into());
                }
                let g = scale(d, 1.0 / length);
                Ok(Some(projection(
                    length - c.rest,
                    c.compliance,
                    [g, scale(g, -1.0)],
                    cable,
                )))
            }
            Self::Angle {
                a,
                pivot,
                b,
                cosine,
                compliance,
            } => {
                let u = sub(p[a], p[pivot]);
                let v = sub(p[b], p[pivot]);
                let (lu, lv) = (norm(u), norm(v));
                if lu <= 1e-12 || lv <= 1e-12 {
                    return Err("Degenerate angle constraint".into());
                }
                let (u, v) = (scale(u, 1.0 / lu), scale(v, 1.0 / lv));
                let actual = dot(u, v).clamp(-1.0, 1.0);
                let ga = scale(sub(v, scale(u, actual)), 1.0 / lu);
                let gb = scale(sub(u, scale(v, actual)), 1.0 / lv);
                let gp = scale(add(ga, gb), -1.0);
                Ok(Some(projection(
                    actual - cosine,
                    compliance,
                    [ga, gp, gb],
                    false,
                )))
            }
            Self::Area {
                vertices: [a, b, c],
                rest,
                compliance,
            } => {
                let u = sub(p[b], p[a]);
                let v = sub(p[c], p[a]);
                let normal = cross(u, v);
                let twice_area = norm(normal);
                if twice_area <= 1e-18 {
                    if rest <= 1e-18 {
                        return Ok(None);
                    }
                    return Err("Degenerate area constraint".into());
                }
                let n = scale(normal, 1.0 / twice_area);
                let gb = scale(cross(v, n), 0.5);
                let gc = scale(cross(n, u), 0.5);
                let ga = scale(add(gb, gc), -1.0);
                Ok(Some(projection(
                    0.5 * twice_area - rest,
                    compliance,
                    [ga, gb, gc],
                    false,
                )))
            }
            Self::Volume {
                vertices: [a, b, c, d],
                rest,
                compliance,
            } => {
                let u = sub(p[b], p[a]);
                let v = sub(p[c], p[a]);
                let w = sub(p[d], p[a]);
                let gb = scale(cross(v, w), 1.0 / 6.0);
                let gc = scale(cross(w, u), 1.0 / 6.0);
                let gd = scale(cross(u, v), 1.0 / 6.0);
                let ga = scale(add(add(gb, gc), gd), -1.0);
                Ok(Some(projection(
                    dot(u, gb) - rest,
                    compliance,
                    [ga, gb, gc, gd],
                    false,
                )))
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub dt: f64,
    pub iterations: usize,
    pub gravity: Vec3,
    pub damping: f64,
    pub floor: Option<f64>,
    pub friction: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub frame: u32,
}

fn finite(v: Vec3) -> bool {
    v.iter().all(|x| x.is_finite() && x.abs() <= 1e9)
}

/// Advance one frame atomically. Inverse mass zero fixes a particle.
/// Compliance is nonnegative; zero represents a hard distance constraint.
pub fn step(
    state: &mut State,
    weights: &[f64],
    constraints: &[Distance],
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    if constraints.len() > 300_000 || stop() {
        return Err("Invalid or cancelled XPBD step".into());
    }
    let goals: Vec<_> = constraints.iter().copied().map(Goal::Distance).collect();
    step_goals(state, weights, &goals, cfg, stop)
}

/// Advance one atomic frame using distance, cable, angle, area or volume goals.
/// The caller owns simulation state; no state is committed on error or cancellation.
pub fn step_goals(
    state: &mut State,
    weights: &[f64],
    constraints: &[Goal],
    cfg: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let n = state.positions.len();
    if n > 60_000
        || state.velocities.len() != n
        || weights.len() != n
        || constraints.len() > 300_000
        || !(1e-5..=0.1).contains(&cfg.dt)
        || !(1..=128).contains(&cfg.iterations)
        || !(0.0..=1.0).contains(&cfg.damping)
        || !(0.0..=1.0).contains(&cfg.friction)
        || !finite(cfg.gravity)
        || cfg.floor.is_some_and(|z| !z.is_finite() || z.abs() > 1e9)
        || weights
            .iter()
            .any(|w| !w.is_finite() || !(0.0..=1e9).contains(w))
        || state
            .positions
            .iter()
            .chain(&state.velocities)
            .any(|p| !finite(*p))
        || constraints.iter().any(|c| !c.valid(n))
        || (n + constraints.len()).saturating_mul(cfg.iterations) > 30_000_000
    {
        return Err("Invalid XPBD state or settings".into());
    }
    let frame = state.frame.checked_add(1).ok_or("Frame overflow")?;
    let mut next = state.clone();
    let mut lambda = vec![0.0; constraints.len()];
    let dt = cfg.dt;
    for (i, &w) in weights.iter().enumerate() {
        if i % 1024 == 0 && stop() {
            return Err("Simulation cancelled".into());
        }
        if w == 0.0 {
            next.velocities[i] = [0.0; 3];
            continue;
        }
        for k in 0..3 {
            next.velocities[i][k] =
                state.velocities[i][k] * (1.0 - cfg.damping) + dt * cfg.gravity[k];
            next.positions[i][k] += dt * next.velocities[i][k];
        }
        if !finite(next.positions[i]) || !finite(next.velocities[i]) {
            return Err("XPBD prediction diverged".into());
        }
    }
    for _ in 0..cfg.iterations {
        for (j, c) in constraints.iter().enumerate() {
            if j % 1024 == 0 && stop() {
                return Err("Simulation cancelled".into());
            }
            let (ids, count) = c.indices();
            let ids = &ids[..count];
            if ids.iter().all(|&id| weights[id] == 0.0) {
                continue;
            }
            let Some(p) = c.project(&next.positions)? else {
                lambda[j] = 0.0;
                continue;
            };
            let effective_mass: f64 = ids
                .iter()
                .zip(p.gradients)
                .map(|(&id, g)| weights[id] * dot(g, g))
                .sum();
            let alpha = p.compliance / (dt * dt);
            let denominator = effective_mass + alpha;
            if !denominator.is_finite() || !p.residual.is_finite() {
                return Err("Non-finite XPBD projection".into());
            }
            if effective_mass <= f64::MIN_POSITIVE {
                if p.residual.abs() <= 1e-12 || (p.unilateral && p.residual <= 0.0) {
                    continue;
                }
                return Err("Singular XPBD constraint".into());
            }
            let dl = (-p.residual - alpha * lambda[j]) / denominator;
            let proposed = lambda[j] + dl;
            // A cable can pull but not push. Keep the accumulated multiplier nonpositive.
            let updated = if p.unilateral {
                proposed.min(0.0)
            } else {
                proposed
            };
            if !updated.is_finite() {
                return Err("Non-finite XPBD multiplier".into());
            }
            let delta = updated - lambda[j];
            lambda[j] = updated;
            for (&id, gradient) in ids.iter().zip(p.gradients) {
                if weights[id] > 0.0 {
                    next.positions[id] =
                        add(next.positions[id], scale(gradient, weights[id] * delta));
                    if !finite(next.positions[id]) {
                        return Err("XPBD diverged".into());
                    }
                }
            }
        }
        if stop() {
            return Err("Simulation cancelled".into());
        }
        if let Some(z) = cfg.floor {
            for (i, &w) in weights.iter().enumerate() {
                if i % 1024 == 0 && stop() {
                    return Err("Simulation cancelled".into());
                }
                if w > 0.0 {
                    next.positions[i][2] = next.positions[i][2].max(z);
                }
            }
        }
    }
    for (i, &w) in weights.iter().enumerate() {
        if i % 1024 == 0 && stop() {
            return Err("Simulation cancelled".into());
        }
        if w == 0.0 {
            continue;
        }
        for k in 0..3 {
            next.velocities[i][k] = (next.positions[i][k] - state.positions[i][k]) / dt;
        }
        if cfg.floor.is_some_and(|z| next.positions[i][2] <= z) {
            next.velocities[i][2] = next.velocities[i][2].max(0.0);
            next.velocities[i][0] *= 1.0 - cfg.friction;
            next.velocities[i][1] *= 1.0 - cfg.friction;
        }
    }
    if stop() {
        return Err("Simulation cancelled".into());
    }
    if next
        .positions
        .iter()
        .chain(&next.velocities)
        .any(|p| !finite(*p))
    {
        return Err("XPBD diverged".into());
    }
    next.frame = frame;
    *state = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            dt: 0.01,
            iterations: 8,
            gravity: [0.0, 0.0, -9.81],
            damping: 0.0,
            floor: None,
            friction: 0.0,
        }
    }

    fn initial() -> State {
        State {
            positions: vec![[0.0; 3], [2.0, 0.0, 0.0]],
            velocities: vec![[0.0; 3]; 2],
            frame: 0,
        }
    }

    #[test]
    fn hard_distance_and_pin() {
        let mut s = initial();
        let c = Distance {
            a: 0,
            b: 1,
            rest: 1.0,
            compliance: 0.0,
        };
        step(&mut s, &[0.0, 1.0], &[c], settings(), &|| false).unwrap();
        assert_eq!(s.positions[0], [0.0; 3]);
        let l = s.positions[1].iter().map(|x| x * x).sum::<f64>().sqrt();
        assert!((l - 1.0).abs() < 1e-10);
        assert_eq!(s.frame, 1);
    }

    #[test]
    fn cable_is_unilateral() {
        let mut s = initial();
        let mut cfg = settings();
        cfg.gravity = [0.0; 3];
        let c = Goal::Cable(Distance {
            a: 0,
            b: 1,
            rest: 1.0,
            compliance: 0.0,
        });
        s.positions[1] = [0.5, 0.0, 0.0];
        step_goals(&mut s, &[0.0, 1.0], &[c], cfg, &|| false).unwrap();
        assert_eq!(s.positions[1], [0.5, 0.0, 0.0]);
        s.positions[1] = [2.0, 0.0, 0.0];
        step_goals(&mut s, &[0.0, 1.0], &[c], cfg, &|| false).unwrap();
        assert!((norm(s.positions[1]) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn area_and_volume_restore_with_fixed_supports() {
        let mut cfg = settings();
        cfg.gravity = [0.0; 3];
        let mut s = State {
            positions: vec![
                [0.0; 3],
                [1.0, 0.0, 0.0],
                [0.0, 2.0, 0.0],
                [0.0, 0.0, 2.0],
            ],
            velocities: vec![[0.0; 3]; 4],
            frame: 0,
        };
        step_goals(
            &mut s,
            &[0.0, 0.0, 1.0, 0.0],
            &[Goal::Area {
                vertices: [0, 1, 2],
                rest: 0.5,
                compliance: 0.0,
            }],
            cfg,
            &|| false,
        )
        .unwrap();
        assert!((s.positions[2][1] - 1.0).abs() < 1e-10);
        step_goals(
            &mut s,
            &[0.0, 0.0, 0.0, 1.0],
            &[Goal::Volume {
                vertices: [0, 1, 2, 3],
                rest: 1.0 / 6.0,
                compliance: 0.0,
            }],
            cfg,
            &|| false,
        )
        .unwrap();
        assert!((s.positions[3][2] - 1.0).abs() < 1e-10);
    }

    #[test]
    fn angle_goal_and_bad_indices() {
        let mut cfg = settings();
        cfg.gravity = [0.0; 3];
        cfg.iterations = 32;
        let mut s = State {
            positions: vec![[1.0, 0.0, 0.0], [0.0; 3], [1.0, 1.0, 0.0]],
            velocities: vec![[0.0; 3]; 3],
            frame: 0,
        };
        let goal = Goal::Angle {
            a: 0,
            pivot: 1,
            b: 2,
            cosine: 0.0,
            compliance: 0.0,
        };
        step_goals(&mut s, &[0.0, 0.0, 1.0], &[goal], cfg, &|| false).unwrap();
        assert!(s.positions[2][0].abs() < 1e-9);
        let before = s.clone();
        let bad = Goal::Area {
            vertices: [0, 1, 1],
            rest: 1.0,
            compliance: 0.0,
        };
        assert!(step_goals(&mut s, &[1.0; 3], &[bad], cfg, &|| false).is_err());
        assert_eq!(s, before);
    }

    #[test]
    fn cancellation_is_atomic() {
        let mut s = initial();
        let before = s.clone();
        assert!(step(&mut s, &[1.0; 2], &[], settings(), &|| true).is_err());
        assert_eq!(s, before);
    }

    #[test]
    fn replay_is_deterministic_and_floor_holds() {
        let mut a = initial();
        let mut b = a.clone();
        let mut cfg = settings();
        cfg.floor = Some(-0.1);
        for _ in 0..100 {
            step(&mut a, &[1.0; 2], &[], cfg, &|| false).unwrap();
            step(&mut b, &[1.0; 2], &[], cfg, &|| false).unwrap();
        }
        assert_eq!(a, b);
        assert!(a.positions.iter().all(|p| p[2] >= -0.1));
    }
}
