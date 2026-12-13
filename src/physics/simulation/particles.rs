//! Small, bounded particle references. Units must be consistent; these are
//! design models, not structural, CFD or electromagnetic certification.
use super::{bounded, budget, stop};
use std::collections::BTreeMap;
use std::f64::consts::PI;

pub type Vec3 = [f64; 3];

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] + b[k])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn scale(a: Vec3, s: f64) -> Vec3 {
    a.map(|x| x * s)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: Vec3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn valid(a: Vec3) -> bool {
    a.iter().all(|&x| bounded(x, -1e12, 1e12))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
}

fn valid_particle(p: Particle) -> bool {
    valid(p.position) && valid(p.velocity)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxMode {
    Periodic,
    Reflect,
}

fn box_step(mut p: Particle, side: f64, mode: BoxMode, dims: usize) -> Particle {
    for k in 0..dims {
        if mode == BoxMode::Periodic {
            p.position[k] = p.position[k].rem_euclid(side);
        } else {
            let q = p.position[k].rem_euclid(2. * side);
            if q > side {
                p.position[k] = 2. * side - q;
                p.velocity[k] = -p.velocity[k];
            } else {
                p.position[k] = q;
            }
            if p.position[k] == 0. {
                p.velocity[k] = p.velocity[k].abs();
            } else if p.position[k] == side {
                p.velocity[k] = -p.velocity[k].abs();
            }
        }
    }
    p
}

fn in_box(p: Particle, side: f64, dims: usize) -> bool {
    valid_particle(p) && p.position[..dims].iter().all(|&x| bounded(x, 0., side))
}

/// Exact samples for constant uniform acceleration in unbounded space.
pub fn ballistic(
    start: Particle,
    acceleration: Vec3,
    dt: f64,
    steps: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Vec3>, String> {
    stop(cancel)?;
    if !valid_particle(start) || !valid(acceleration) || !bounded(dt, 1e-8, 10.) {
        return Err("粒子の初期条件が無効です。".into());
    }
    budget(1, steps, 1)?;
    let mut result = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        if i % 128 == 0 {
            stop(cancel)?;
        }
        let t = i as f64 * dt;
        let p = add(
            add(start.position, scale(start.velocity, t)),
            scale(acceleration, 0.5 * t * t),
        );
        if !valid(p) {
            return Err("粒子の位置が上限を超えました。".into());
        }
        result.push(p);
    }
    stop(cancel)?;
    Ok(result)
}

/// Exact uniform, time-independent B field trajectory, with q/m and no
/// electric field, relativistic effects or boundaries. For a positive charge,
/// initial +X velocity and +Z B, the trajectory bends toward -Y.
pub fn magnetic_trajectory(
    start: Particle,
    field: Vec3,
    charge_to_mass: f64,
    dt: f64,
    steps: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Vec3>, String> {
    stop(cancel)?;
    if !valid_particle(start)
        || !valid(field)
        || !bounded(charge_to_mass, -1e6, 1e6)
        || !bounded(dt, 1e-8, 10.)
    {
        return Err("磁場の初期条件が無効です。".into());
    }
    budget(1, steps, 1)?;
    let norm = length(field);
    let omega = norm * charge_to_mass;
    if omega == 0. {
        return ballistic(start, [0.; 3], dt, steps, cancel);
    }
    if omega.abs() * dt * steps as f64 > 1e9 {
        return Err("磁場の累積回転角が上限を超えました。".into());
    }
    let axis = field.map(|x| x / norm);
    let parallel = scale(axis, dot(start.velocity, axis));
    let perpendicular = sub(start.velocity, parallel);
    let tangent = cross(perpendicular, axis);
    let mut result = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        if i % 128 == 0 {
            stop(cancel)?;
        }
        let t = i as f64 * dt;
        let angle = omega * t;
        let (sinc, cosc) = if angle.abs() < 1e-4 {
            let a2 = angle * angle;
            (1. - a2 / 6., angle * (0.5 - a2 / 24.))
        } else {
            (
                angle.sin() / angle,
                2. * (0.5 * angle).sin().powi(2) / angle,
            )
        };
        let p = add(
            start.position,
            add(
                scale(parallel, t),
                add(scale(perpendicular, t * sinc), scale(tangent, t * cosc)),
            ),
        );
        if !valid(p) {
            return Err("磁場内の位置が上限を超えました。".into());
        }
        result.push(p);
    }
    stop(cancel)?;
    Ok(result)
}

#[derive(Clone, Copy, Debug)]
pub struct Flock {
    pub side: f64,
    pub radius: f64,
    pub alignment: f64,
    pub cohesion: f64,
    pub separation: f64,
    pub max_speed: f64,
    pub dt: f64,
    pub steps: usize,
}

// Periodic neighbor IDs are a Cartesian product. Sort each axis once, not
// the 27 triples per particle. A one- or two-bin axis aliases both sides.
// Iterating x, then y, then z preserves the old [x, y, z] lexicographic
// order, so steering sums and neighbor-visit cancellation stay identical.
fn flock_neighbor_keys(k: [i32; 3], bins: i32) -> ([[i32; 3]; 27], usize) {
    let [xs, ys, zs] = k.map(|v| {
        if bins <= 3 {
            [0, 1, 2]
        } else if v == 0 {
            [0, 1, bins - 1]
        } else if v == bins - 1 {
            [0, v - 1, v]
        } else {
            [v - 1, v, v + 1]
        }
    });
    let n = bins.min(3) as usize;
    let mut keys = [[0; 3]; 27];
    let mut len = 0;
    for &x in &xs[..n] {
        for &y in &ys[..n] {
            for &z in &zs[..n] {
                keys[len] = [x, y, z];
                len += 1;
            }
        }
    }
    (keys, len)
}

/// Synchronous 3D periodic boids, stable iteration order, spatial buckets,
/// minimum-image displacement and a hard neighbor-visit budget. The rules
/// are artistic steering, not an animal movement model.
pub fn flock(
    initial: &[Particle],
    cfg: Flock,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Particle>, String> {
    stop(cancel)?;
    // Particle IDs fit below the reserved end-of-list marker.
    const MAX_PARTICLES: usize = 16_384;
    const END: u16 = u16::MAX;
    const _: () = assert!(MAX_PARTICLES <= END as usize);
    if initial.len() > MAX_PARTICLES
        || !bounded(cfg.side, 0.01, 1e6)
        || !bounded(cfg.radius, cfg.side / 1e6, cfg.side / 2.)
        || !bounded(cfg.alignment, 0., 100.)
        || !bounded(cfg.cohesion, 0., 100.)
        || !bounded(cfg.separation, 0., 100.)
        || !bounded(cfg.max_speed, 1e-6, 1e6)
        || !bounded(cfg.dt, 1e-6, 1.)
        || cfg.dt * cfg.max_speed > cfg.radius
        || initial.iter().any(|&p| !in_box(p, cfg.side, 3))
    {
        return Err("群体の設定または時間刻みが無効です。".into());
    }
    budget(initial.len(), cfg.steps, 27)?;
    let bins = (cfg.side / cfg.radius).floor() as i32;
    let width = cfg.side / f64::from(bins);
    let key = |p: Vec3| p.map(|x| ((x / width).floor() as i32).rem_euclid(bins));
    let mut current: Vec<_> = initial
        .iter()
        .map(|&p| box_step(p, cfg.side, BoxMode::Periodic, 3))
        .collect();
    let mut next = current.clone();
    let mut visits = 0_usize;
    // Use the hash table only for direct lookup, never iteration. The key
    // list is ordered, and particle indices in a cell remain in input order.
    // Store (head, tail) per occupied cell and one link per particle,
    // instead of separately allocating a Vec for every singleton cell.
    let mut buckets = std::collections::HashMap::<[i32; 3], (u16, u16)>::new();
    let mut next_member = vec![END; current.len()];
    for _ in 0..cfg.steps {
        stop(cancel)?;
        buckets.clear();
        for (i, p) in current.iter().enumerate() {
            if i % 128 == 0 {
                stop(cancel)?;
            }
            let index = i as u16;
            next_member[i] = END;
            buckets
                .entry(key(p.position))
                .and_modify(|(_, tail)| {
                    next_member[usize::from(*tail)] = index;
                    *tail = index;
                })
                .or_insert((index, index));
        }
        for (i, p) in current.iter().enumerate() {
            if i % 128 == 0 {
                stop(cancel)?;
            }
            let (keys, len) = flock_neighbor_keys(key(p.position), bins);
            let mut velocity = [0.; 3];
            let mut center = [0.; 3];
            let mut away = [0.; 3];
            let mut count = 0_u32;
            for key in &keys[..len] {
                if let Some(&(first, _)) = buckets.get(key) {
                    let mut member = first;
                    while member != END {
                        let other = usize::from(member);
                        member = next_member[other];
                        visits += 1;
                        if visits > super::MAX_WORK {
                            return Err("群体の近傍探索が上限を超えました。".into());
                        }
                        if visits.is_multiple_of(256) {
                            stop(cancel)?;
                        }
                        if i == other {
                            continue;
                        }
                        let q = current[other];
                        let d = sub(q.position, p.position)
                            .map(|x| x - cfg.side * (x / cfg.side).round());
                        let r = length(d);
                        if r > cfg.radius {
                            continue;
                        }
                        velocity = add(velocity, q.velocity);
                        center = add(center, d);
                        if r > 0. {
                            away = sub(away, scale(d, (1. - r / cfg.radius) / r));
                        }
                        count += 1;
                    }
                }
            }
            let mut v = p.velocity;
            if count > 0 {
                let inv = 1. / f64::from(count);
                let steering = add(
                    scale(sub(scale(velocity, inv), v), cfg.alignment),
                    add(
                        scale(center, inv * cfg.cohesion),
                        scale(away, inv * cfg.separation),
                    ),
                );
                v = add(v, scale(steering, cfg.dt));
            }
            let speed = length(v);
            if speed > cfg.max_speed {
                v = scale(v, cfg.max_speed / speed);
            }
            let candidate = Particle {
                position: add(p.position, scale(v, cfg.dt)),
                velocity: v,
            };
            if !valid_particle(candidate) {
                return Err("群体が発散しました。".into());
            }
            next[i] = box_step(candidate, cfg.side, BoxMode::Periodic, 3);
        }
        std::mem::swap(&mut current, &mut next);
    }
    stop(cancel)?;
    Ok(current)
}

#[derive(Clone, Copy, Debug)]
pub struct Sph {
    pub side: f64,
    pub smoothing: f64,
    pub particle_mass: f64,
    pub rest_density: f64,
    pub sound_speed: f64,
    /// Kinematic viscosity, length squared/time.
    pub viscosity: f64,
    pub gravity: [f64; 2],
    pub dt: f64,
    pub steps: usize,
    pub boundary: BoxMode,
}

#[derive(Debug)]
pub struct FluidResult {
    pub particles: Vec<Particle>,
    pub density: Vec<f64>,
    pub pressure: Vec<f64>,
}

fn separation(a: Vec3, b: Vec3, cfg: Sph) -> Vec3 {
    let d = sub(a, b);
    if cfg.boundary == BoxMode::Periodic {
        d.map(|x| x - cfg.side * (x / cfg.side).round())
    } else {
        d
    }
}

/// Sparse deterministic broad phase for the finite-support 2D kernel.
/// Buckets are roughly twice the kernel radius to leave ample rounding
/// margin. No dense allocation proportional to the domain size.
struct SphNeighbors {
    bins: i32,
    width: f64,
    periodic: bool,
    count: usize,
    buckets: BTreeMap<[i32; 2], Vec<usize>>,
}

impl SphNeighbors {
    fn new(particles: &[Particle], cfg: Sph, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        let bins = (cfg.side / (2. * cfg.smoothing)).floor().max(1.) as i32;
        let mut result = Self {
            bins,
            width: cfg.side / f64::from(bins),
            periodic: cfg.boundary == BoxMode::Periodic,
            count: particles.len(),
            buckets: BTreeMap::new(),
        };
        for (i, p) in particles.iter().enumerate() {
            if i % 128 == 0 {
                stop(cancel)?;
            }
            let key = result.key(p.position);
            result.buckets.entry(key).or_default().push(i);
        }
        stop(cancel)?;
        Ok(result)
    }

    fn key(&self, position: Vec3) -> [i32; 2] {
        std::array::from_fn(|k| {
            let i = (position[k] / self.width).floor() as i32;
            if self.periodic {
                i.rem_euclid(self.bins)
            } else {
                i.clamp(0, self.bins - 1)
            }
        })
    }

    /// Each possible pair is visited once in ascending (i,j) order, as
    /// in the original all-pairs reference. Periodic duplicate buckets
    /// (one or two bins per axis) are eliminated. Dense neighborhoods
    /// use the original full scan instead of sorting a long candidate list.
    fn candidates(
        &self,
        i: usize,
        position: Vec3,
        out: &mut Vec<usize>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        out.clear();
        let center = self.key(position);
        let mut keys = [[0; 2]; 9];
        let mut len = 0;
        for y in -1..=1 {
            for x in -1..=1 {
                let mut key = [center[0] + x, center[1] + y];
                if self.periodic {
                    key = key.map(|v| v.rem_euclid(self.bins));
                } else if key.iter().any(|&v| v < 0 || v >= self.bins) {
                    continue;
                }
                keys[len] = key;
                len += 1;
            }
        }
        keys[..len].sort_unstable();
        for (k, key) in keys[..len].iter().enumerate() {
            stop(cancel)?;
            if k > 0 && keys[k - 1] == *key {
                continue;
            }
            if let Some(indices) = self.buckets.get(key) {
                out.extend(indices.iter().copied().filter(|&j| j > i));
            }
        }
        // Dense inputs still have the original O(N²) cost and budget.
        if out.len() > (self.count - i - 1) / 2 {
            out.clear();
            out.extend(i + 1..self.count);
        } else {
            out.sort_unstable();
        }
        Ok(())
    }
}

fn density(
    particles: &[Particle],
    neighbors: &SphNeighbors,
    cfg: Sph,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let h = cfg.smoothing;
    let w0 = 4. / (PI * h * h);
    let mut rho = vec![cfg.particle_mass * w0; particles.len()];
    let mut candidates = Vec::with_capacity(particles.len());
    for (i, a) in particles.iter().enumerate() {
        stop(cancel)?;
        neighbors.candidates(i, a.position, &mut candidates, cancel)?;
        for &j in &candidates {
            if j % 128 == 0 {
                stop(cancel)?;
            }
            let q = length(separation(a.position, particles[j].position, cfg)) / h;
            if q < 1. {
                let contribution = cfg.particle_mass * w0 * (1. - q * q).powi(3);
                rho[i] += contribution;
                rho[j] += contribution;
            }
        }
    }
    if rho.iter().any(|&x| !bounded(x, 1e-15, 1e15)) {
        return Err("SPH の密度が範囲外です。".into());
    }
    Ok(rho)
}

fn pressure(rho: &[f64], cfg: Sph) -> Vec<f64> {
    rho.iter()
        .map(|&r| cfg.sound_speed.powi(2) * (r - cfg.rest_density).max(0.))
        .collect()
}

/// Limited equal-mass, weakly-compressible 2D SPH; normalized poly6 kernel,
/// symmetric pressure and viscosity forces, semi-implicit Euler and a
/// deterministic sparse broad phase. The density
/// near reflecting walls is uncorrected; no incompressibility, free-surface
/// reconstruction, turbulence, or engineering accuracy claim.
pub fn sph(
    initial: &[Particle],
    cfg: Sph,
    cancel: &dyn Fn() -> bool,
) -> Result<FluidResult, String> {
    stop(cancel)?;
    if initial.len() > 1024
        || !bounded(cfg.side, 0.01, 1e6)
        || !bounded(cfg.smoothing, 0.001, cfg.side / 2.)
        || !bounded(cfg.particle_mass, 1e-9, 1e6)
        || !bounded(cfg.rest_density, 1e-9, 1e9)
        || !bounded(cfg.sound_speed, 1e-6, 1e4)
        || !bounded(cfg.viscosity, 0., 1e4)
        || !bounded(cfg.dt, 1e-8, 1.)
        || cfg.gravity.iter().any(|&x| !bounded(x, -1e6, 1e6))
        || initial
            .iter()
            .any(|&p| !in_box(p, cfg.side, 2) || p.position[2] != 0. || p.velocity[2] != 0.)
        || cfg.dt * cfg.viscosity / cfg.smoothing.powi(2) > 0.1
        || cfg.dt * cfg.sound_speed / cfg.smoothing > 0.2
    {
        return Err("SPH の初期条件または時間刻みが無効です。".into());
    }
    budget(
        initial.len().saturating_mul(initial.len()),
        cfg.steps.saturating_add(1),
        3,
    )?;
    let mut current: Vec<_> = initial
        .iter()
        .map(|&p| box_step(p, cfg.side, cfg.boundary, 2))
        .collect();
    let h = cfg.smoothing;
    for _ in 0..cfg.steps {
        stop(cancel)?;
        let vmax = current
            .iter()
            .map(|p| length(p.velocity))
            .fold(0., f64::max);
        if cfg.dt * (cfg.sound_speed + vmax) / h > 0.2 {
            return Err("SPH の CFL 制限を超えました。時間刻みを小さくしてください。".into());
        }
        let neighbors = SphNeighbors::new(&current, cfg, cancel)?;
        let rho = density(&current, &neighbors, cfg, cancel)?;
        let pressure = pressure(&rho, cfg);
        let mut acceleration = vec![[cfg.gravity[0], cfg.gravity[1], 0.]; current.len()];
        let mut candidates = Vec::with_capacity(current.len());
        for (i, a) in current.iter().enumerate() {
            stop(cancel)?;
            neighbors.candidates(i, a.position, &mut candidates, cancel)?;
            for &j in &candidates {
                if j % 128 == 0 {
                    stop(cancel)?;
                }
                let b = &current[j];
                let d = separation(a.position, b.position, cfg);
                let q = length(d) / h;
                if q >= 1. {
                    continue;
                }
                let u = 1. - q * q;
                let grad = scale(d, -24. * u * u / (PI * h.powi(4)));
                let press = scale(
                    grad,
                    -cfg.particle_mass
                        * (pressure[i] / rho[i].powi(2) + pressure[j] / rho[j].powi(2)),
                );
                let w = 4. * u.powi(3) / (PI * h * h);
                let visc = scale(
                    sub(b.velocity, a.velocity),
                    cfg.viscosity * cfg.particle_mass * w / (0.5 * (rho[i] + rho[j]) * h * h),
                );
                let pair = add(press, visc);
                acceleration[i] = add(acceleration[i], pair);
                acceleration[j] = sub(acceleration[j], pair);
            }
        }
        for (i, (p, a)) in current.iter_mut().zip(acceleration).enumerate() {
            if i % 128 == 0 {
                stop(cancel)?;
            }
            if !valid(a) || cfg.dt.powi(2) * length(a) / h > 0.2 {
                return Err("SPH の加速度が大きすぎます。時間刻みを小さくしてください。".into());
            }
            p.velocity = add(p.velocity, scale(a, cfg.dt));
            p.position = add(p.position, scale(p.velocity, cfg.dt));
            if !valid_particle(*p) {
                return Err("SPH が発散しました。".into());
            }
            *p = box_step(*p, cfg.side, cfg.boundary, 2);
        }
    }
    let neighbors = SphNeighbors::new(&current, cfg, cancel)?;
    let rho = density(&current, &neighbors, cfg, cancel)?;
    let pressure = pressure(&rho, cfg);
    stop(cancel)?;
    Ok(FluidResult {
        particles: current,
        density: rho,
        pressure,
    })
}

#[cfg(test)]
mod neighbor_tests {
    use super::*;

    #[test]
    fn flock_neighbors_match_sorted_periodic_triples_including_aliases() {
        for bins in [1i32, 2, 3, 4, 5, 6, 7, 16, 175, 1_000_000] {
            let mut samples = vec![0, 1, bins / 2, bins - 2, bins - 1];
            samples.retain(|v| (0..bins).contains(v));
            samples.sort_unstable();
            samples.dedup();
            for &x in &samples {
                for &y in &samples {
                    for &z in &samples {
                        let mut expected = Vec::new();
                        for dz in -1..=1 {
                            for dy in -1..=1 {
                                for dx in -1..=1 {
                                    expected.push([
                                        (x + dx).rem_euclid(bins),
                                        (y + dy).rem_euclid(bins),
                                        (z + dz).rem_euclid(bins),
                                    ]);
                                }
                            }
                        }
                        expected.sort_unstable();
                        expected.dedup();
                        let (keys, len) = flock_neighbor_keys([x, y, z], bins);
                        assert_eq!(&keys[..len], expected.as_slice());
                    }
                }
            }
        }
    }

    #[test]
    fn flock_accumulates_in_cell_then_input_order_and_counts_self_visits() {
        // With two bins, left and right alias. A tiny term before the
        // cancelling pair is lost; both terms must survive in the old order.
        let large = 1_073_741_824.0;
        let tiny = 1. / large;
        let mut initial = [Particle {
            position: [1.5, 0., 0.],
            velocity: [0.; 3],
        }; 16];
        for p in &mut initial[1..=3] {
            p.position[0] = 0.;
        }
        initial[1].velocity[0] = large;
        initial[2].velocity[0] = -large;
        initial[3].velocity[0] = tiny;
        initial[4].velocity[0] = tiny;
        let cfg = Flock {
            side: 2.,
            radius: 1.,
            alignment: 1.,
            cohesion: 0.,
            separation: 0.,
            max_speed: 1.,
            dt: 1.,
            steps: 1,
        };
        let polls = std::cell::Cell::new(0);
        let result = flock(&initial, cfg, &|| {
            polls.set(polls.get() + 1);
            false
        })
        .unwrap();
        assert_eq!(
            result[0].velocity[0].to_bits(),
            (2. * tiny * (1. / 15.)).to_bits()
        );
        // Start, step, insertion, query, visit 256 (including self), finish.
        assert_eq!(polls.get(), 6);
    }

    #[test]
    fn sparse_sph_candidate_count_and_dense_fallback() {
        let particles: Vec<_> = (0..1024)
            .map(|i| Particle {
                position: [2. + 3. * f64::from(i % 32), 2. + 3. * f64::from(i / 32), 0.],
                velocity: [0.; 3],
            })
            .collect();
        let cfg = Sph {
            side: 100.,
            smoothing: 1.,
            particle_mass: 1.,
            rest_density: 1.,
            sound_speed: 1.,
            viscosity: 0.,
            gravity: [0.; 2],
            dt: 0.01,
            steps: 0,
            boundary: BoxMode::Periodic,
        };
        let neighbors = SphNeighbors::new(&particles, cfg, &|| false).unwrap();
        let mut candidates = Vec::new();
        let mut visits = 0;
        for (i, p) in particles.iter().enumerate() {
            neighbors
                .candidates(i, p.position, &mut candidates, &|| false)
                .unwrap();
            assert!(candidates.windows(2).all(|w| w[0] < w[1]));
            assert!(candidates.iter().all(|&j| j > i));
            visits += candidates.len();
        }
        let all_pairs = particles.len() * (particles.len() - 1) / 2;
        assert!(visits < all_pairs / 8, "{visits} of {all_pairs}");

        let dense = vec![particles[0]; 32];
        let neighbors = SphNeighbors::new(&dense, cfg, &|| false).unwrap();
        neighbors
            .candidates(0, dense[0].position, &mut candidates, &|| false)
            .unwrap();
        assert_eq!(candidates, (1..32).collect::<Vec<_>>());
        assert!(
            neighbors
                .candidates(0, dense[0].position, &mut candidates, &|| true)
                .is_err()
        );
    }
}
