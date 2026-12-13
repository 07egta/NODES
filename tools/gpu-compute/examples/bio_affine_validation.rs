//! Independent opt-in bio compute acceptance probe. No graph registration.
//! CPU gathers neighborhoods; the existing affine batch performs arithmetic.
//! Not a resident stencil kernel or a biological simulator.
use nodes_gpu_compute::{Backend, GpuEngine, MAX_COUNT, Operation, Packed, Tolerance, execute};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

type Fallible<T> = Result<T, String>;
const TOL: Tolerance = Tolerance {
    absolute: 2e-5,
    relative: 2e-5,
};
const EXACT: Tolerance = Tolerance {
    absolute: 0.0,
    relative: 0.0,
};
const MAX_CELL_STEPS: usize = 2_097_152;

#[derive(Clone, Copy, Debug)]
enum Boundary {
    Periodic,
    Reflect,
    FixedZero,
}

#[derive(Clone, Copy, Debug)]
struct Grid {
    dims: [usize; 3],
    len: usize,
}

impl Grid {
    fn new(dims: [usize; 3]) -> Fallible<Self> {
        if dims.iter().any(|n| !(1..=128).contains(n)) {
            return Err("each grid axis must be 1..=128".into());
        }
        let len = dims.iter().product();
        if len > MAX_COUNT {
            return Err("too many cells".into());
        }
        Ok(Self { dims, len })
    }

    fn degree(self) -> usize {
        if self.dims[2] == 1 { 4 } else { 6 }
    }

    fn offset(self, j: usize, delta: [i32; 3], boundary: Boundary) -> Option<usize> {
        let [nx, ny, _] = self.dims;
        let p = [j % nx, j / nx % ny, j / nx / ny];
        let mut q = [0; 3];
        for k in 0..3 {
            let n = self.dims[k] as i32;
            let x = p[k] as i32 + delta[k];
            q[k] = match boundary {
                Boundary::Periodic => x.rem_euclid(n),
                Boundary::Reflect => x.clamp(0, n - 1),
                Boundary::FixedZero if !(0..n).contains(&x) => return None,
                Boundary::FixedZero => x,
            } as usize;
        }
        Some((q[2] * ny + q[1]) * nx + q[0])
    }

    fn axial_sum(self, j: usize, boundary: Boundary, value: impl Fn(usize) -> f64) -> f64 {
        const AXIAL: [[i32; 3]; 6] = [
            [-1, 0, 0],
            [1, 0, 0],
            [0, -1, 0],
            [0, 1, 0],
            [0, 0, -1],
            [0, 0, 1],
        ];
        AXIAL[..self.degree()]
            .iter()
            .map(|&d| self.offset(j, d, boundary).map_or(0.0, &value))
            .sum()
    }

    fn budget(self, steps: usize) -> Fallible<()> {
        if steps > 256 || self.len.saturating_mul(steps) > MAX_CELL_STEPS {
            return Err("cell-step limit".into());
        }
        Ok(())
    }
}

fn check(cancel: &AtomicBool) -> Fallible<()> {
    if cancel.load(Ordering::Relaxed) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}

// Same integer sequence as the CPU reference draft #1148; seed zero is valid.
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn seeded(grid: Grid, mut seed: u64) -> Vec<[f64; 2]> {
    (0..grid.len)
        .map(|_| {
            if random(&mut seed).is_multiple_of(8) {
                [0.5, 0.25]
            } else {
                [1.0, 0.0]
            }
        })
        .collect()
}

#[derive(Default, Debug)]
struct Metrics {
    reference_wall: Duration,
    candidate_wall: Duration,
    dispatch_wall: Duration,
    validation_wall: Duration,
    max_error: f64,
    batches: usize,
    verified: usize,
    logical_gpu_bytes: u64,
    reference_hash: u64,
    candidate_hash: u64,
}

// Reproducibility fingerprint, not cryptographic or cross-adapter identity.
fn fingerprint(bits: impl Iterator<Item = u64>) -> u64 {
    bits.fold(0xcbf29ce484222325_u64, |hash, value| {
        (hash ^ value).wrapping_mul(0x100000001b3)
    })
}

fn compare(a: f64, b: f64, tol: Tolerance, metrics: &mut Metrics) -> Fallible<()> {
    let error = (a - b).abs();
    if !a.is_finite() || !b.is_finite() || error > tol.absolute + tol.relative * b.abs() {
        return Err(format!("trajectory mismatch: candidate={a}, reference={b}"));
    }
    metrics.max_error = metrics.max_error.max(error);
    Ok(())
}

// The public engine already validates affine output against its own f64
// reference on the packed inputs. Our separate check uses original f64 state.
fn affine(
    input: &[Packed],
    row: [f32; 4],
    tol: Tolerance,
    gpu: &mut Option<&mut GpuEngine>,
    metrics: &mut Metrics,
    cancel: &AtomicBool,
) -> Fallible<Vec<f64>> {
    check(cancel)?;
    let rhs = vec![[0.0; 4]; input.len()];
    let requested = gpu.is_some();
    let report = execute(
        Operation::Affine([row, [0.0; 4], [0.0; 4]]),
        input,
        &rhs,
        tol,
        gpu.as_deref_mut(),
        cancel,
    )
    .map_err(|e| format!("compute: {e:?}"))?;
    if requested && report.backend != Backend::GpuVerified {
        return Err(format!("GPU batch rejected: {:?}", report.backend));
    }
    metrics.batches += 1;
    metrics.verified += usize::from(report.backend == Backend::GpuVerified);
    metrics.dispatch_wall += report.gpu_wall.unwrap_or_default();
    metrics.validation_wall += report.validation_wall.unwrap_or_default();
    metrics.logical_gpu_bytes = metrics.logical_gpu_bytes.max(report.gpu_buffer_bytes);
    // CPU-only mode emulates f32 output conversion, not WGSL rounding/FMA.
    Ok(report.values.into_iter().map(|v| f64::from(v[0] as f32)).collect())
}

#[derive(Clone, Copy)]
struct Gray {
    da: f64,
    db: f64,
    feed: f64,
    kill: f64,
    dt: f64,
}

const GRAY: Gray = Gray {
    da: 0.16,
    db: 0.08,
    feed: 0.035,
    kill: 0.062,
    dt: 0.25,
};

impl Gray {
    fn validate(self, grid: Grid) -> Fallible<()> {
        if [self.da, self.db, self.feed, self.kill]
            .iter()
            .any(|x| !(0.0..=1.0).contains(x))
            || !(1e-8..=1.0).contains(&self.dt)
            || self.dt * (grid.degree() as f64 * self.da.max(self.db) + self.feed + self.kill)
                > 1.0
        {
            return Err("invalid coefficients or unstable diffusion step".into());
        }
        Ok(())
    }
}

fn gray_cpu(
    grid: Grid,
    state: &[[f64; 2]],
    cfg: Gray,
    boundary: Boundary,
    cancel: &AtomicBool,
) -> Fallible<Vec<[f64; 2]>> {
    cfg.validate(grid)?;
    if state.len() != grid.len
        || state.iter().flatten().any(|x| !(0.0..=10.0).contains(x))
    {
        return Err("invalid concentration field".into());
    }
    let degree = grid.degree() as f64;
    let mut next = Vec::with_capacity(grid.len);
    for (j, &[a, b]) in state.iter().enumerate() {
        if j.is_multiple_of(256) {
            check(cancel)?;
        }
        let la = grid.axial_sum(j, boundary, |k| state[k][0]) - degree * a;
        let lb = grid.axial_sum(j, boundary, |k| state[k][1]) - degree * b;
        // Sufficient local positivity guard, not global nonlinear stability.
        if cfg.dt * (degree * cfg.da + cfg.feed + b * b) > 1.0 {
            return Err("reaction step too large for current concentration".into());
        }
        let uvv = a * b * b;
        let value = [
            a + cfg.dt * (cfg.da * la - uvv + cfg.feed * (1.0 - a)),
            b + cfg.dt * (cfg.db * lb + uvv - (cfg.feed + cfg.kill) * b),
        ];
        if value.iter().any(|x| !(0.0..=10.0).contains(x)) {
            return Err("reaction diverged; reduce dt".into());
        }
        next.push(value);
    }
    check(cancel)?;
    Ok(next)
}

fn gray_candidate(
    grid: Grid,
    state: &[[f64; 2]],
    cfg: Gray,
    boundary: Boundary,
    gpu: &mut Option<&mut GpuEngine>,
    metrics: &mut Metrics,
    cancel: &AtomicBool,
) -> Fallible<Vec<[f64; 2]>> {
    let degree = grid.degree() as f64;
    let mut a = Vec::with_capacity(grid.len);
    let mut b = Vec::with_capacity(grid.len);
    for (j, &[u, v]) in state.iter().enumerate() {
        if j.is_multiple_of(256) {
            check(cancel)?;
        }
        if cfg.dt * (degree * cfg.da + cfg.feed + v * v) > 1.0 {
            return Err("candidate reaction step too large".into());
        }
        let uvv = (u * v * v) as f32;
        a.push([u as f32, grid.axial_sum(j, boundary, |k| state[k][0]) as f32, uvv, 0.0]);
        b.push([v as f32, grid.axial_sum(j, boundary, |k| state[k][1]) as f32, uvv, 0.0]);
    }
    let row_a = [
        (1.0 - cfg.dt * (degree * cfg.da + cfg.feed)) as f32,
        (cfg.dt * cfg.da) as f32,
        -cfg.dt as f32,
        (cfg.dt * cfg.feed) as f32,
    ];
    let row_b = [
        (1.0 - cfg.dt * (degree * cfg.db + cfg.feed + cfg.kill)) as f32,
        (cfg.dt * cfg.db) as f32,
        cfg.dt as f32,
        0.0,
    ];
    let na = affine(&a, row_a, TOL, gpu, metrics, cancel)?;
    let nb = affine(&b, row_b, TOL, gpu, metrics, cancel)?;
    let result: Vec<_> = na.into_iter().zip(nb).map(|(a, b)| [a, b]).collect();
    if result.iter().flatten().any(|x| !(0.0..=10.0).contains(x)) {
        return Err("candidate concentration outside domain".into());
    }
    Ok(result)
}

fn run_gray(
    grid: Grid,
    boundary: Boundary,
    steps: usize,
    seed: u64,
    mut gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
) -> Fallible<(Vec<[f64; 2]>, Metrics)> {
    check(cancel)?;
    grid.budget(steps)?;
    let mut reference = seeded(grid, seed);
    let mut candidate = reference.clone();
    let mut metrics = Metrics::default();
    for _ in 0..steps {
        let start = Instant::now();
        reference = gray_cpu(grid, &reference, GRAY, boundary, cancel)?;
        metrics.reference_wall += start.elapsed();
        let start = Instant::now();
        candidate = gray_candidate(grid, &candidate, GRAY, boundary, &mut gpu, &mut metrics, cancel)?;
        for (j, (actual, expected)) in candidate.iter().zip(&reference).enumerate() {
            if j.is_multiple_of(256) {
                check(cancel)?;
            }
            for (&a, &b) in actual.iter().zip(expected) {
                compare(a, b, TOL, &mut metrics)?;
            }
        }
        metrics.candidate_wall += start.elapsed();
    }
    metrics.reference_hash = fingerprint(reference.iter().flatten().map(|v| v.to_bits()));
    metrics.candidate_hash = fingerprint(candidate.iter().flatten().map(|v| v.to_bits()));
    check(cancel)?;
    Ok((reference, metrics))
}

// Moore neighborhoods: group by three rows (2D) or slices (3D).
// GPU adds three small integral partial counts exactly. Rules stay on CPU.
fn counts(grid: Grid, cells: &[u8], j: usize, boundary: Boundary) -> [u8; 3] {
    let radius = if grid.dims[2] == 1 { 0 } else { 1 };
    let mut result = [0; 3];
    for dz in -radius..=radius {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if [dx, dy, dz] == [0; 3] {
                    continue;
                }
                let group = if radius == 0 { dy } else { dz };
                if let Some(k) = grid.offset(j, [dx, dy, dz], boundary) {
                    result[(group + 1) as usize] += cells[k];
                }
            }
        }
    }
    result
}

fn ca_rule(alive: u8, count: u8, degree: usize) -> u8 {
    // Conway B3/S23 in 2D; illustrative B5/S45 in 3D.
    u8::from(if degree == 4 {
        count == 3 || (alive == 1 && count == 2)
    } else {
        (alive == 0 && count == 5) || (alive == 1 && (4..=5).contains(&count))
    })
}

fn ca_cpu(grid: Grid, cells: &[u8], boundary: Boundary, cancel: &AtomicBool) -> Fallible<Vec<u8>> {
    check(cancel)?;
    if cells.len() != grid.len || cells.iter().any(|&v| v > 1) {
        return Err("invalid CA state".into());
    }
    let mut next = Vec::with_capacity(grid.len);
    for (j, &alive) in cells.iter().enumerate() {
        if j.is_multiple_of(256) {
            check(cancel)?;
        }
        let count = counts(grid, cells, j, boundary).iter().sum();
        next.push(ca_rule(alive, count, grid.degree()));
    }
    check(cancel)?;
    Ok(next)
}

fn run_ca(
    grid: Grid,
    boundary: Boundary,
    steps: usize,
    mut seed: u64,
    mut gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
) -> Fallible<(Vec<u8>, Metrics)> {
    check(cancel)?;
    grid.budget(steps)?;
    let mut cells: Vec<u8> = (0..grid.len)
        .map(|_| u8::from(random(&mut seed).is_multiple_of(4)))
        .collect();
    let mut metrics = Metrics::default();
    for _ in 0..steps {
        let start = Instant::now();
        let expected = ca_cpu(grid, &cells, boundary, cancel)?;
        metrics.reference_wall += start.elapsed();
        let start = Instant::now();
        let mut input = Vec::with_capacity(grid.len);
        for j in 0..grid.len {
            if j.is_multiple_of(256) {
                check(cancel)?;
            }
            let [a, b, c] = counts(grid, &cells, j, boundary).map(f32::from);
            input.push([a, b, c, 0.0]);
        }
        let actual = affine(&input, [1.0, 1.0, 1.0, 0.0], EXACT, &mut gpu, &mut metrics, cancel)?;
        for (j, &count) in actual.iter().enumerate() {
            if j.is_multiple_of(256) {
                check(cancel)?;
            }
            let direct: u8 = counts(grid, &cells, j, boundary).iter().sum();
            compare(count, f64::from(direct), EXACT, &mut metrics)?;
            if ca_rule(cells[j], count as u8, grid.degree()) != expected[j] {
                return Err("CA rule mismatch".into());
            }
        }
        cells = expected;
        metrics.candidate_wall += start.elapsed();
    }
    metrics.reference_hash = fingerprint(cells.iter().map(|&v| u64::from(v)));
    metrics.candidate_hash = metrics.reference_hash; // exact per-cell check
    check(cancel)?;
    Ok((cells, metrics))
}

// Physarum's trail phase only: diffuse previous field, evaporate, then
// deposit synthetic impulses. The agent decisions remain in #1148.
fn run_trail(
    grid: Grid,
    boundary: Boundary,
    steps: usize,
    mut seed: u64,
    mut gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
) -> Fallible<(Vec<f64>, Metrics)> {
    check(cancel)?;
    grid.budget(steps)?;
    let diffusion = 0.125;
    let retention = 0.9;
    let center = 1.0 - grid.degree() as f64 * diffusion;
    let mut reference = vec![0.0; grid.len];
    let mut candidate = reference.clone();
    let mut metrics = Metrics::default();
    for _ in 0..steps {
        let deposit = (random(&mut seed) % grid.len as u64) as usize;
        let start = Instant::now();
        let mut next = Vec::with_capacity(grid.len);
        for (j, &value) in reference.iter().enumerate() {
            if j.is_multiple_of(256) {
                check(cancel)?;
            }
            let sum = grid.axial_sum(j, boundary, |k| reference[k]);
            next.push((center * value + diffusion * sum) * retention + if j == deposit { 0.25 } else { 0.0 });
        }
        reference = next;
        metrics.reference_wall += start.elapsed();
        let start = Instant::now();
        let mut input = Vec::with_capacity(grid.len);
        for (j, &value) in candidate.iter().enumerate() {
            if j.is_multiple_of(256) {
                check(cancel)?;
            }
            input.push([
                value as f32,
                grid.axial_sum(j, boundary, |k| candidate[k]) as f32,
                if j == deposit { 0.25 } else { 0.0 },
                0.0,
            ]);
        }
        candidate = affine(
            &input,
            [(center * retention) as f32, (diffusion * retention) as f32, 1.0, 0.0],
            TOL,
            &mut gpu,
            &mut metrics,
            cancel,
        )?;
        for (j, (&actual, &expected)) in candidate.iter().zip(&reference).enumerate() {
            if j.is_multiple_of(256) {
                check(cancel)?;
            }
            compare(actual, expected, TOL, &mut metrics)?;
        }
        metrics.candidate_wall += start.elapsed();
    }
    metrics.reference_hash = fingerprint(reference.iter().map(|v| v.to_bits()));
    metrics.candidate_hash = fingerprint(candidate.iter().map(|v| v.to_bits()));
    check(cancel)?;
    Ok((reference, metrics))
}

fn print_metrics(model: &str, grid: Grid, boundary: Boundary, repeat: usize, m: &Metrics) {
    println!(
        "model={model} dims={:?} boundary={boundary:?} repeat={repeat} seed=0 steps=8 cells={} reference_ms={:.6} candidate_ms={:.6} dispatch_readback_ms={:.6} engine_validation_ms={:.6} trajectory_max_abs={:.9} batches={} gpu_verified={} logical_gpu_buffer_bytes={} reference_hash={:016x} candidate_hash={:016x}",
        grid.dims,
        grid.len,
        m.reference_wall.as_secs_f64() * 1000.0,
        m.candidate_wall.as_secs_f64() * 1000.0,
        m.dispatch_wall.as_secs_f64() * 1000.0,
        m.validation_wall.as_secs_f64() * 1000.0,
        m.max_error,
        m.batches,
        m.verified,
        m.logical_gpu_bytes,
        m.reference_hash,
        m.candidate_hash,
    );
}

fn main() -> Fallible<()> {
    let backend = match std::env::args().nth(1).as_deref() {
        None | Some("--cpu") => None,
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        Some("--dx12") => Some(wgpu::Backends::DX12),
        _ => return Err("usage: bio_affine_validation [--cpu|--vulkan|--dx12]".into()),
    };
    let start = Instant::now();
    let mut gpu = match backend {
        Some(backend) => Some(
            GpuEngine::new(backend, 128 * 128, 2 * 1024 * 1024)
                .map_err(|e| format!("hardware GPU required: {e:?}"))?,
        ),
        None => None,
    };
    if let Some(gpu) = &gpu {
        println!("adapter={:?}", gpu.adapter_info());
    } else {
        println!("CPU packing emulation; NO hardware evidence");
    }
    println!("init_ms={:.6}", start.elapsed().as_secs_f64() * 1000.0);
    let cancel = AtomicBool::new(false);
    for (dims, boundary) in [
        ([32, 32, 1], Boundary::Periodic),
        ([64, 64, 1], Boundary::Reflect),
        ([128, 128, 1], Boundary::FixedZero),
        ([16, 16, 8], Boundary::Periodic),
    ] {
        let grid = Grid::new(dims)?;
        for repeat in 0..3 {
            let (_, m) = run_gray(grid, boundary, 8, 0, gpu.as_mut(), &cancel)?;
            print_metrics("gray_scott", grid, boundary, repeat, &m);
            let (_, m) = run_ca(grid, boundary, 8, 0, gpu.as_mut(), &cancel)?;
            print_metrics("ca", grid, boundary, repeat, &m);
            let (_, m) = run_trail(grid, boundary, 8, 0, gpu.as_mut(), &cancel)?;
            print_metrics("trail", grid, boundary, repeat, &m);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_index_and_degenerate_axes() {
        let grid = Grid::new([3, 3, 1]).unwrap();
        assert_eq!(grid.offset(0, [-1, 0, 0], Boundary::Periodic), Some(2));
        assert_eq!(grid.offset(0, [-1, 0, 0], Boundary::Reflect), Some(0));
        assert_eq!(grid.offset(0, [-1, 0, 0], Boundary::FixedZero), None);
        let one = Grid::new([1, 1, 1]).unwrap();
        assert_eq!(one.axial_sum(0, Boundary::Periodic, |_| 1.0), 4.0);
        assert_eq!(one.axial_sum(0, Boundary::FixedZero, |_| 1.0), 0.0);
    }

    #[test]
    fn pure_diffusion_impulse_and_unstable_step() {
        let grid = Grid::new([3, 3, 1]).unwrap();
        let cancel = AtomicBool::new(false);
        let mut state = vec![[0.0; 2]; 9];
        state[4][0] = 1.0;
        let cfg = Gray { da: 0.1, db: 0.0, feed: 0.0, kill: 0.0, dt: 0.25 };
        let expected = gray_cpu(grid, &state, cfg, Boundary::FixedZero, &cancel).unwrap();
        assert!((expected[4][0] - 0.9).abs() < 1e-12);
        for j in [1, 3, 5, 7] {
            assert!((expected[j][0] - 0.025).abs() < 1e-12);
        }
        assert!((expected.iter().map(|p| p[0]).sum::<f64>() - 1.0).abs() < 1e-12);
        let unstable = Gray { da: 1.0, dt: 1.0, ..cfg };
        assert!(gray_cpu(grid, &state, unstable, Boundary::FixedZero, &cancel).is_err());
        state[4] = [1.0, 2.0];
        let stiff = Gray { dt: 1.0, ..cfg };
        assert!(stiff.validate(grid).is_ok());
        assert!(gray_cpu(grid, &state, stiff, Boundary::FixedZero, &cancel).is_err());
    }

    #[test]
    fn seeded_gray_trajectory_all_boundaries() {
        let cancel = AtomicBool::new(false);
        for dims in [[9, 7, 1], [5, 4, 3]] {
            let grid = Grid::new(dims).unwrap();
            assert_ne!(seeded(grid, 0), seeded(grid, 1));
            for boundary in [Boundary::Periodic, Boundary::Reflect, Boundary::FixedZero] {
                for seed in [0, 1, 42] {
                    let (a, m) = run_gray(grid, boundary, 64, seed, None, &cancel).unwrap();
                    let (b, replay) = run_gray(grid, boundary, 64, seed, None, &cancel).unwrap();
                    assert_eq!(a, b);
                    assert_eq!(m.reference_hash, replay.reference_hash);
                    assert_eq!(m.candidate_hash, replay.candidate_hash);
                    assert_eq!(m.batches, 128);
                    assert_eq!(m.verified, 0);
                }
            }
        }
    }

    #[test]
    fn ca_blinker_and_volumetric_neighbors() {
        let cancel = AtomicBool::new(false);
        let grid = Grid::new([5, 5, 1]).unwrap();
        let mut horizontal = vec![0; 25];
        for j in [11, 12, 13] {
            horizontal[j] = 1;
        }
        let vertical = ca_cpu(grid, &horizontal, Boundary::FixedZero, &cancel).unwrap();
        assert_eq!(vertical.iter().enumerate().filter(|&(_, v)| *v == 1).map(|(j, _)| j).collect::<Vec<_>>(), vec![7, 12, 17]);
        assert_eq!(ca_cpu(grid, &vertical, Boundary::FixedZero, &cancel).unwrap(), horizontal);
        let grid = Grid::new([3, 3, 3]).unwrap();
        let all = vec![1; 27];
        assert_eq!(counts(grid, &all, 13, Boundary::FixedZero), [9, 8, 9]);
        assert_eq!(counts(grid, &all, 0, Boundary::FixedZero).iter().sum::<u8>(), 7);
        assert_eq!(counts(grid, &all, 0, Boundary::Periodic).iter().sum::<u8>(), 26);
        for dims in [[5, 5, 1], [3, 3, 3]] {
            let grid = Grid::new(dims).unwrap();
            for boundary in [Boundary::Periodic, Boundary::Reflect, Boundary::FixedZero] {
                let (a, m) = run_ca(grid, boundary, 16, 0, None, &cancel).unwrap();
                let (b, replay) = run_ca(grid, boundary, 16, 0, None, &cancel).unwrap();
                assert_eq!(a, b);
                assert_eq!(m.max_error, 0.0);
                assert_eq!(m.candidate_hash, replay.candidate_hash);
                assert_eq!(m.candidate_hash, m.reference_hash);
            }
        }
    }

    #[test]
    fn trail_mass_and_seed_replay() {
        let cancel = AtomicBool::new(false);
        let grid = Grid::new([7, 5, 3]).unwrap();
        let expected = (0..32).fold(0.0, |mass, _| 0.9 * mass + 0.25);
        for boundary in [Boundary::Periodic, Boundary::Reflect, Boundary::FixedZero] {
            let (a, m) = run_trail(grid, boundary, 32, 0, None, &cancel).unwrap();
            let (b, replay) = run_trail(grid, boundary, 32, 0, None, &cancel).unwrap();
            assert_eq!(a, b);
            assert_eq!(m.candidate_hash, replay.candidate_hash);
            let mass = a.iter().sum::<f64>();
            if matches!(boundary, Boundary::FixedZero) {
                assert!(mass < expected);
            } else {
                assert!((mass - expected).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn rejects_limits_and_cancellation() {
        assert!(Grid::new([0, 1, 1]).is_err());
        assert!(Grid::new([128, 128, 128]).is_err());
        let grid = Grid::new([128, 128, 1]).unwrap();
        assert!(grid.budget(256).is_err());
        let cancel = AtomicBool::new(true);
        assert!(run_gray(grid, Boundary::Periodic, 0, 0, None, &cancel).is_err());
        assert!(run_ca(grid, Boundary::Periodic, 1, 0, None, &cancel).is_err());
        assert!(run_trail(grid, Boundary::Periodic, 1, 0, None, &cancel).is_err());
    }
}
