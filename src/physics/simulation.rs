//! Bounded deterministic CPU reference for design simulations, not certified CAE.
//! All grid arrays are x-fastest, then y, then z. Cancellation discards the result.
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_CELLS: usize = 262_144;
pub const MAX_WORK: usize = 100_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Periodic,
    Reflect,
    FixedZero,
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    dims: [usize; 3],
    len: usize,
}

impl Grid {
    pub fn new(dims: [usize; 3]) -> Result<Self, String> {
        if dims.iter().any(|&n| !(1..=128).contains(&n)) {
            return Err("格子の各辺は1〜128です。".into());
        }
        let len = dims.iter().product();
        if len > MAX_CELLS {
            return Err("格子のセル数が上限を超えています。".into());
        }
        Ok(Self { dims, len })
    }

    pub fn dims(self) -> [usize; 3] {
        self.dims
    }

    pub fn len(self) -> usize {
        self.len
    }

    pub fn is_empty(self) -> bool {
        false
    }

    pub fn coordinates(self, index: usize) -> [usize; 3] {
        let [nx, ny, _] = self.dims;
        [index % nx, index / nx % ny, index / nx / ny]
    }

    fn offset(self, p: [usize; 3], delta: [i32; 3], boundary: Boundary) -> Option<usize> {
        let mut q = [0; 3];
        for k in 0..3 {
            let n = self.dims[k] as i32;
            let v = p[k] as i32 + delta[k];
            q[k] = match boundary {
                Boundary::Periodic => v.rem_euclid(n),
                Boundary::Reflect => v.clamp(0, n - 1),
                Boundary::FixedZero if v < 0 || v >= n => return None,
                Boundary::FixedZero => v,
            } as usize;
        }
        Some((q[2] * self.dims[1] + q[1]) * self.dims[0] + q[0])
    }
}

pub(crate) fn stop(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("シミュレーションを停止しました。".into())
    } else {
        Ok(())
    }
}

pub(crate) fn budget(items: usize, steps: usize, cost: usize) -> Result<(), String> {
    if steps > 10_000 || items.saturating_mul(steps).saturating_mul(cost) > MAX_WORK {
        return Err("シミュレーションの計算量が上限を超えています。".into());
    }
    Ok(())
}

pub(crate) fn bounded(x: f64, low: f64, high: f64) -> bool {
    (low..=high).contains(&x)
}

/// Explicit SplitMix64 sequence; zero is a valid seed.
pub(crate) struct Random(pub u64);
impl Random {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

pub fn seeded_cells(
    grid: Grid,
    density: f64,
    seed: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    if !bounded(density, 0., 1.) {
        return Err("初期密度が範囲外です。".into());
    }
    let mut rng = Random(seed);
    let mut cells = Vec::with_capacity(grid.len());
    for j in 0..grid.len() {
        if j % 256 == 0 {
            stop(cancel)?;
        }
        cells.push(u8::from(rng.unit() < density));
    }
    stop(cancel)?;
    Ok(cells)
}

/// Moore neighborhood. z=1 is 2D; otherwise 26 neighbors. Bit k in each
/// rule denotes birth/survival at k live neighbors. Reflect repeats edge cells.
pub fn automaton(
    grid: Grid,
    initial: &[u8],
    birth: u32,
    survive: u32,
    boundary: Boundary,
    steps: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    stop(cancel)?;
    let radius = if grid.dims[2] > 1 { 1 } else { 0 };
    let neighbors = if radius == 0 { 8 } else { 26 };
    if initial.len() != grid.len()
        || initial.iter().any(|&v| v > 1)
        || (birth | survive) >> (neighbors + 1) != 0
    {
        return Err("セル状態または近傍ルールが無効です。".into());
    }
    budget(grid.len(), steps, neighbors + 1)?;
    let mut current = initial.to_vec();
    let mut next = vec![0; grid.len()];
    for _ in 0..steps {
        for (j, dst) in next.iter_mut().enumerate() {
            if j % 128 == 0 {
                stop(cancel)?;
            }
            let p = grid.coordinates(j);
            let mut count = 0;
            for z in -radius..=radius {
                for y in -1..=1 {
                    for x in -1..=1 {
                        if [x, y, z] != [0; 3]
                            && let Some(k) = grid.offset(p, [x, y, z], boundary)
                        {
                            count += current[k];
                        }
                    }
                }
            }
            let rule = if current[j] == 0 { birth } else { survive };
            *dst = ((rule >> count) & 1) as u8;
        }
        std::mem::swap(&mut current, &mut next);
    }
    stop(cancel)?;
    Ok(current)
}

fn laplacian(grid: Grid, values: &[f64], j: usize, boundary: Boundary) -> f64 {
    let p = grid.coordinates(j);
    let dimensions = if grid.dims[2] == 1 { 2 } else { 3 };
    let mut sum = 0.;
    for axis in 0..dimensions {
        for sign in [-1, 1] {
            let mut delta = [0; 3];
            delta[axis] = sign;
            sum += grid.offset(p, delta, boundary).map_or(0., |k| values[k]) - values[j];
        }
    }
    sum
}

#[derive(Clone, Copy, Debug)]
pub struct GrayScott {
    pub diffusion_a: f64,
    pub diffusion_b: f64,
    pub feed: f64,
    pub kill: f64,
    /// Explicit Euler step, unit lattice spacing.
    pub dt: f64,
    pub steps: usize,
    pub boundary: Boundary,
}

/// General concentration-field reference (different contract from the legacy
/// clamped, periodic point-output ReactionDiffusion node). No silent clipping.
/// Reject unstable explicit diffusion steps and nonphysical concentrations.
pub fn gray_scott(
    grid: Grid,
    initial_a: &[f64],
    initial_b: &[f64],
    cfg: GrayScott,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<f64>, Vec<f64>), String> {
    stop(cancel)?;
    if initial_a.len() != grid.len()
        || initial_b.len() != grid.len()
        || initial_a
            .iter()
            .chain(initial_b)
            .any(|&x| !bounded(x, 0., 1.))
        || !bounded(cfg.diffusion_a, 0., 1.)
        || !bounded(cfg.diffusion_b, 0., 1.)
        || !bounded(cfg.feed, 0., 1.)
        || !bounded(cfg.kill, 0., 1.)
        || !bounded(cfg.dt, 1e-8, 1.)
    {
        return Err("反応拡散の初期条件・係数が無効です。".into());
    }
    let degree = if grid.dims[2] == 1 { 4. } else { 6. };
    if cfg.dt * (degree * cfg.diffusion_a.max(cfg.diffusion_b) + cfg.feed + cfg.kill) > 1. {
        return Err("拡散の時間刻みが大きすぎます。".into());
    }
    budget(grid.len(), cfg.steps, 16)?;
    let mut a = initial_a.to_vec();
    let mut b = initial_b.to_vec();
    let mut na = a.clone();
    let mut nb = b.clone();
    for _ in 0..cfg.steps {
        for j in 0..grid.len() {
            if j % 128 == 0 {
                stop(cancel)?;
            }
            let uvv = a[j] * b[j] * b[j];
            na[j] = a[j]
                + cfg.dt
                    * (cfg.diffusion_a * laplacian(grid, &a, j, cfg.boundary) - uvv
                        + cfg.feed * (1. - a[j]));
            nb[j] = b[j]
                + cfg.dt
                    * (cfg.diffusion_b * laplacian(grid, &b, j, cfg.boundary) + uvv
                        - (cfg.feed + cfg.kill) * b[j]);
            if !bounded(na[j], 0., 10.) || !bounded(nb[j], 0., 10.) {
                return Err("反応拡散が発散しました。時間刻みを小さくしてください。".into());
            }
        }
        std::mem::swap(&mut a, &mut na);
        std::mem::swap(&mut b, &mut nb);
    }
    stop(cancel)?;
    Ok((a, b))
}

const DIRECTIONS: [[i32; 3]; 8] = [
    [1, 0, 0],
    [1, 1, 0],
    [0, 1, 0],
    [-1, 1, 0],
    [-1, 0, 0],
    [-1, -1, 0],
    [0, -1, 0],
    [1, -1, 0],
];

/// Preserve the historical 2D heading order and append the 18 out-of-plane
/// Moore directions for volumetric simulations.
fn directions(grid: Grid) -> Vec<[i32; 3]> {
    let mut dirs = DIRECTIONS.to_vec();
    if grid.dims[2] > 1 {
        for z in [-1, 1] {
            for y in -1..=1 {
                for x in -1..=1 {
                    dirs.push([x, y, z]);
                }
            }
        }
    }
    dirs
}

fn direction_dot(a: [i32; 3], b: [i32; 3]) -> i32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

/// 3D heading candidates are within a 45-degree cone, using exact integer
/// comparisons. In 2D keep the previous straight/left/right tie order.
fn sensor_directions(dirs: &[[i32; 3]], heading: usize) -> Vec<usize> {
    if dirs.len() == 8 {
        return vec![heading, (heading + 7) % 8, (heading + 1) % 8];
    }
    let forward = dirs[heading];
    dirs.iter()
        .enumerate()
        .filter_map(|(index, &candidate)| {
            let dot = direction_dot(forward, candidate);
            (dot > 0
                && 2 * dot * dot
                    >= direction_dot(forward, forward) * direction_dot(candidate, candidate))
            .then_some(index)
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub struct Physarum {
    pub agents: usize,
    pub steps: usize,
    pub seed: u64,
    pub diffusion: f64,
    pub evaporation: f64,
    pub deposit: f64,
    pub boundary: Boundary,
}

/// Grid-agent design model, not a biological prediction. One lattice offset
/// per tick (diagonal steps are longer). 2D uses eight headings; 3D uses 26.
/// Sensors read the previous field; deposits accumulate after all moves.
/// Reflect rejects an outside move and turns back; FixedZero absorbs trail
/// and agents stay at the edge. Diffusion has four or six axial neighbors.
pub fn physarum(
    grid: Grid,
    initial_trail: &[f64],
    cfg: Physarum,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    stop(cancel)?;
    let degree = if grid.dims[2] == 1 { 4 } else { 6 };
    if initial_trail.len() != grid.len()
        || initial_trail.iter().any(|&x| !bounded(x, 0., 1e9))
        || !(1..=16_384).contains(&cfg.agents)
        || !bounded(cfg.diffusion, 0., 1. / degree as f64)
        || !bounded(cfg.evaporation, 0., 1.)
        || !bounded(cfg.deposit, 0., 100.)
    {
        return Err("Physarum の初期条件が無効です。".into());
    }
    let directions = directions(grid);
    let sensors: Vec<_> = (0..directions.len())
        .map(|heading| sensor_directions(&directions, heading))
        .collect();
    let opposite: Vec<_> = directions
        .iter()
        .map(|d| {
            directions
                .iter()
                .position(|candidate| *candidate == d.map(|x| -x))
                .expect("every Moore direction has an opposite")
        })
        .collect();
    let max_sensors = sensors.iter().map(Vec::len).max().unwrap_or(0);
    budget(
        grid.len()
            .saturating_mul(degree + 2)
            .saturating_add(cfg.agents * (max_sensors + 3)),
        cfg.steps,
        1,
    )?;
    let mut rng = Random(cfg.seed);
    let mut agents = Vec::with_capacity(cfg.agents);
    for j in 0..cfg.agents {
        if j % 128 == 0 {
            stop(cancel)?;
        }
        agents.push((
            (rng.next() % grid.len() as u64) as usize,
            (rng.next() % directions.len() as u64) as usize,
        ));
    }
    let neighbors = [
        [-1, 0, 0],
        [1, 0, 0],
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, -1],
        [0, 0, 1],
    ];
    let mut trail = initial_trail.to_vec();
    let mut next = vec![0.; grid.len()];
    for _ in 0..cfg.steps {
        for (j, dst) in next.iter_mut().enumerate() {
            if j % 128 == 0 {
                stop(cancel)?;
            }
            let p = grid.coordinates(j);
            let sum: f64 = neighbors[..degree]
                .iter()
                .map(|&d| grid.offset(p, d, cfg.boundary).map_or(0., |k| trail[k]))
                .sum();
            *dst = ((1. - degree as f64 * cfg.diffusion) * trail[j] + cfg.diffusion * sum)
                * (1. - cfg.evaporation);
            if !bounded(*dst, 0., 1e12) {
                return Err("Physarum の濃度が上限を超えました。".into());
            }
        }
        for (j, (index, direction)) in agents.iter_mut().enumerate() {
            if j % 128 == 0 {
                stop(cancel)?;
            }
            let p = grid.coordinates(*index);
            let mut best = f64::NEG_INFINITY;
            let mut choices = [0; 26];
            let mut count = 0;
            for &d in &sensors[*direction] {
                let score = grid
                    .offset(p, directions[d], cfg.boundary)
                    .map_or(0., |k| trail[k]);
                if score > best {
                    best = score;
                    count = 0;
                }
                if score == best {
                    choices[count] = d;
                    count += 1;
                }
            }
            *direction = choices[(rng.next() % count as u64) as usize];
            let movement = if cfg.boundary == Boundary::Reflect {
                Boundary::FixedZero
            } else {
                cfg.boundary
            };
            if let Some(k) = grid.offset(p, directions[*direction], movement) {
                *index = k;
            } else {
                *direction = opposite[*direction];
            }
            next[*index] += cfg.deposit;
            if !bounded(next[*index], 0., 1e12) {
                return Err("Physarum の濃度が上限を超えました。".into());
            }
        }
        std::mem::swap(&mut trail, &mut next);
    }
    stop(cancel)?;
    Ok(trail)
}

#[derive(Clone, Copy, Debug)]
pub struct Growth {
    pub steps: usize,
    pub seed: u64,
    pub probability: f64,
    pub max_population: usize,
    pub boundary: Boundary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Birth {
    pub parent: usize,
    pub child: usize,
    /// One-based tick; all proposals read the preceding occupancy.
    pub step: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct GrowthResult {
    pub cells: Vec<u8>,
    pub births: Vec<Birth>,
}

/// Synchronous 2D/3D lattice division: each parent proposes at most one empty
/// Moore-neighbor site. First proposal in x-fastest order wins; no overlap.
/// Nutrient is an explicit static [0,1] field, not a biological reaction model.
/// The birth forest can be used as a stylized hypha network, not a fungal model.
pub fn cell_growth(
    grid: Grid,
    initial: &[u8],
    nutrient: &[f64],
    cfg: Growth,
    cancel: &dyn Fn() -> bool,
) -> Result<GrowthResult, String> {
    stop(cancel)?;
    if initial.len() != grid.len()
        || nutrient.len() != grid.len()
        || initial.iter().any(|&x| x > 1)
        || nutrient.iter().any(|&x| !bounded(x, 0., 1.))
        || !bounded(cfg.probability, 0., 1.)
        || cfg.max_population > grid.len()
    {
        return Err("細胞分裂の初期条件が無効です。".into());
    }
    budget(grid.len(), cfg.steps, 10)?;
    let mut current = initial.to_vec();
    let mut count = current.iter().map(|&x| usize::from(x)).sum::<usize>();
    if count > cfg.max_population {
        return Err("初期細胞数が上限を超えています。".into());
    }
    let mut next = current.clone();
    let mut rng = Random(cfg.seed);
    let mut births = Vec::with_capacity(cfg.max_population - count);
    let directions = directions(grid);
    for step in 1..=cfg.steps {
        stop(cancel)?;
        if count == cfg.max_population {
            break;
        }
        next.copy_from_slice(&current);
        for (j, &alive) in current.iter().enumerate() {
            if j % 128 == 0 {
                stop(cancel)?;
            }
            if alive == 0 {
                continue;
            }
            let p = grid.coordinates(j);
            let d = directions[(rng.next() % directions.len() as u64) as usize];
            if let Some(k) = grid.offset(p, d, cfg.boundary)
                && next[k] == 0
                && rng.unit() < cfg.probability * nutrient[k]
            {
                next[k] = 1;
                births.push(Birth {
                    parent: j,
                    child: k,
                    step,
                });
                count += 1;
                if count == cfg.max_population {
                    break;
                }
            }
        }
        std::mem::swap(&mut current, &mut next);
    }
    stop(cancel)?;
    Ok(GrowthResult {
        cells: current,
        births,
    })
}

pub fn cell_division(
    grid: Grid,
    initial: &[u8],
    nutrient: &[f64],
    cfg: Growth,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    Ok(cell_growth(grid, initial, nutrient, cfg, cancel)?.cells)
}

pub mod particles;
pub mod xpbd_monitor;

/// Verified approximate f32 velocity kick via the EXISTING accelerator.
/// The caller supplies an adapter and owns device scheduling. No GPU is
/// initialized here; this is not the authoritative f64 integrator.
pub fn preview_velocity_kick(
    velocities: &[crate::compute::Vector],
    accelerations: &[crate::compute::Vector],
    dt: f32,
    mode: crate::compute::ComputeMode,
    accelerator: Option<&mut dyn crate::compute::VectorAccelerator>,
    cancel: &AtomicBool,
) -> Result<crate::compute::VectorResult, crate::compute::ComputeError> {
    use crate::compute::{self, ComputeError};
    if cancel.load(Ordering::Relaxed) {
        return Err(ComputeError::Cancelled);
    }
    if velocities.len() != accelerations.len() {
        return Err(ComputeError::LengthMismatch);
    }
    if velocities.len() > compute::MAX_VECTOR_COUNT {
        return Err(ComputeError::LimitExceeded);
    }
    if !dt.is_finite() || dt <= 0. {
        return Err(ComputeError::NonFiniteInput);
    }
    let mut delta = Vec::with_capacity(accelerations.len());
    for (j, a) in accelerations.iter().enumerate() {
        if j % 256 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(ComputeError::Cancelled);
        }
        let dv = a.map(|x| x * dt);
        if dv.iter().any(|x| !x.is_finite()) {
            return Err(ComputeError::NonFiniteInput);
        }
        delta.push(dv);
    }
    compute::add_vectors(velocities, &delta, mode, accelerator, cancel)
}
