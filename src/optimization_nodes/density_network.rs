//! Bounded density-based topology optimization for a scalar conductance grid.
//! A normalized graph diffusion model with fixed left/right potentials; not
//! vector elasticity, FEM stress, a structural safety check or a CAD solid.
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MIN_CONDUCTANCE: f64 = 0.05;
const MAX_SIDE: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct DensityConfig {
    pub width: usize,
    pub height: usize,
    /// Sum of edge densities divided by edge count, enforced as equality.
    pub volume_fraction: f64,
    /// SIMP exponent (1 is linear interpolation).
    pub penalty: f64,
    pub iterations: usize,
    pub time_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    ProjectedStationary,
    Stalled,
    IterationLimit,
}

#[derive(Debug)]
pub struct DensityResult {
    pub width: usize,
    pub height: usize,
    /// Undirected edge endpoints, row-major grid node IDs. Same order as density.
    pub edges: Vec<[usize; 2]>,
    pub density: Vec<f64>,
    pub potential: Vec<f64>,
    /// Effective conductance at unit potential difference; larger is better.
    pub conductance: f64,
    /// Initial and each accepted objective value.
    pub history: Vec<f64>,
    pub termination: Termination,
}

struct Budget<'a> {
    stop: &'a AtomicBool,
    deadline: Instant,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) {
            return Err("密度探索を中断しました。".into());
        }
        if Instant::now() >= self.deadline {
            return Err("密度探索の時間上限を超えました。".into());
        }
        Ok(())
    }
}

struct Grid {
    width: usize,
    height: usize,
    edges: Vec<[usize; 2]>,
}

impl Grid {
    fn new(config: DensityConfig) -> Result<Self, String> {
        if !(2..=MAX_SIDE).contains(&config.width)
            || !(2..=MAX_SIDE).contains(&config.height)
            || !(0. ..=1.).contains(&config.volume_fraction)
            || !(1. ..=3.).contains(&config.penalty)
            || !(1..=200).contains(&config.iterations)
            || !(1..=30_000).contains(&config.time_ms)
        {
            return Err("密度探索の格子・体積率・反復・時間設定が範囲外です。".into());
        }
        let mut edges = Vec::new();
        for y in 0..config.height {
            for x in 0..config.width {
                let a = y * config.width + x;
                if x + 1 < config.width {
                    edges.push([a, a + 1]);
                }
                if y + 1 < config.height {
                    edges.push([a, a + config.width]);
                }
            }
        }
        Ok(Self {
            width: config.width,
            height: config.height,
            edges,
        })
    }

    fn free(&self, node: usize) -> bool {
        let x = node % self.width;
        x != 0 && x + 1 != self.width
    }

    // Apply the weighted graph Laplacian on free rows. With zero boundary
    // direction entries this is the symmetric positive definite CG matrix.
    fn laplace(&self, weights: &[f64], x: &[f64], out: &mut [f64]) {
        out.fill(0.);
        for (&[a, b], &k) in self.edges.iter().zip(weights) {
            let flux = k * (x[a] - x[b]);
            if self.free(a) {
                out[a] += flux;
            }
            if self.free(b) {
                out[b] -= flux;
            }
        }
    }

    fn solve(&self, weights: &[f64], budget: &Budget<'_>) -> Result<Vec<f64>, String> {
        let count = self.width * self.height;
        let mut u: Vec<_> = (0..count)
            .map(|i| 1. - (i % self.width) as f64 / (self.width - 1) as f64)
            .collect();
        let mut r = vec![0.; count];
        self.laplace(weights, &u, &mut r);
        r.iter_mut().for_each(|v| *v = -*v);
        let mut rr = dot(&r, &r);
        let tolerance = 1e-10 * rr.sqrt().max(1.);
        let mut direction = r.clone();
        let mut applied = vec![0.; count];
        for _ in 0..4096 {
            budget.check()?;
            if rr.sqrt() <= tolerance {
                // Recheck the actual residual instead of trusting only the
                // recursively updated CG residual.
                self.laplace(weights, &u, &mut applied);
                if dot(&applied, &applied).sqrt() <= 1e-8 {
                    return Ok(u);
                }
                return Err("密度モデルの連立方程式の残差が大きすぎます。".into());
            }
            self.laplace(weights, &direction, &mut applied);
            let denominator = dot(&direction, &applied);
            if !denominator.is_finite() || denominator <= 0. {
                return Err("密度モデルの連立方程式が不安定です。".into());
            }
            let alpha = rr / denominator;
            for i in 0..count {
                u[i] += alpha * direction[i];
                r[i] -= alpha * applied[i];
            }
            let next = dot(&r, &r);
            if !next.is_finite() {
                return Err("密度モデルの連立方程式が有限ではありません。".into());
            }
            let beta = next / rr;
            for i in 0..count {
                direction[i] = r[i] + beta * direction[i];
            }
            rr = next;
        }
        Err("密度モデルの連立方程式が反復上限で未収束です。".into())
    }

    fn evaluate(
        &self,
        density: &[f64],
        penalty: f64,
        budget: &Budget<'_>,
    ) -> Result<State, String> {
        budget.check()?;
        if density.len() != self.edges.len() || density.iter().any(|v| !(0. ..=1.).contains(v)) {
            return Err("密度は辺ごとに0〜1の有限値が必要です。".into());
        }
        let weights: Vec<_> = density
            .iter()
            .map(|v| MIN_CONDUCTANCE + (1. - MIN_CONDUCTANCE) * v.powf(penalty))
            .collect();
        let potential = self.solve(&weights, budget)?;
        let mut conductance = 0.;
        let mut gradient = Vec::with_capacity(density.len());
        for ((&[a, b], &k), &rho) in self.edges.iter().zip(&weights).zip(density) {
            let square = (potential[a] - potential[b]).powi(2);
            conductance += k * square;
            // Envelope theorem: the minimizing potential is stationary, so
            // its derivative does not appear in d(min energy)/d(rho).
            gradient.push(penalty * (1. - MIN_CONDUCTANCE) * rho.powf(penalty - 1.) * square);
        }
        if !conductance.is_finite() || gradient.iter().any(|v| !v.is_finite()) {
            return Err("密度モデルの目的値または感度が有限ではありません。".into());
        }
        budget.check()?;
        Ok(State {
            conductance,
            potential,
            gradient,
        })
    }
}

struct State {
    conductance: f64,
    potential: Vec<f64>,
    gradient: Vec<f64>,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Euclidean projection onto the capped simplex. Bisection is deterministic,
/// and both all-empty/all-full constraints are exact.
fn project(values: &[f64], total: f64, budget: &Budget<'_>) -> Result<Vec<f64>, String> {
    budget.check()?;
    if total == 0. {
        return Ok(vec![0.; values.len()]);
    }
    if total == values.len() as f64 {
        return Ok(vec![1.; values.len()]);
    }
    let mut lo = values.iter().copied().fold(f64::INFINITY, f64::min) - 1.;
    let mut hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    for _ in 0..60 {
        budget.check()?;
        let mid = (lo + hi) * 0.5;
        let sum: f64 = values.iter().map(|v| (v - mid).clamp(0., 1.)).sum();
        if sum > total {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let shift = (lo + hi) * 0.5;
    let result: Vec<_> = values.iter().map(|v| (v - shift).clamp(0., 1.)).collect();
    if (result.iter().sum::<f64>() - total).abs() > 1e-8 {
        return Err("密度の体積制約への射影に失敗しました。".into());
    }
    Ok(result)
}

/// Optimize a scalar grid network from a uniform density. Fixed material floor
/// keeps the discrete state problem well posed. Backtracking accepts only
/// increasing conductance; no global-optimum or structural adequacy claim.
pub fn optimize_density(config: DensityConfig, stop: &AtomicBool) -> Result<DensityResult, String> {
    let grid = Grid::new(config)?;
    let budget = Budget {
        stop,
        deadline: Instant::now() + Duration::from_millis(config.time_ms),
    };
    let mut density = vec![config.volume_fraction; grid.edges.len()];
    let total = config.volume_fraction * density.len() as f64;
    let mut state = grid.evaluate(&density, config.penalty, &budget)?;
    let mut history = vec![state.conductance];
    let mut termination = Termination::IterationLimit;
    'outer: for _ in 0..config.iterations {
        budget.check()?;
        let scale = state.gradient.iter().copied().fold(0., f64::max);
        if scale == 0. {
            termination = Termination::ProjectedStationary;
            break;
        }
        let mut step = 1.;
        let mut accepted = false;
        for attempt in 0..16 {
            budget.check()?;
            let proposal: Vec<_> = density
                .iter()
                .zip(&state.gradient)
                .map(|(r, g)| r + step * (g / scale))
                .collect();
            let trial_density = project(&proposal, total, &budget)?;
            let change = trial_density
                .iter()
                .zip(&density)
                .map(|(a, b)| (a - b).abs())
                .fold(0., f64::max);
            if change <= 1e-8 {
                termination = if attempt == 0 {
                    Termination::ProjectedStationary
                } else {
                    Termination::Stalled
                };
                break 'outer;
            }
            let trial = grid.evaluate(&trial_density, config.penalty, &budget)?;
            if trial.conductance > state.conductance + 1e-12 {
                density = trial_density;
                state = trial;
                history.push(state.conductance);
                accepted = true;
                break;
            }
            step *= 0.5;
        }
        if !accepted {
            termination = Termination::Stalled;
            break;
        }
    }
    budget.check()?;
    Ok(DensityResult {
        width: grid.width,
        height: grid.height,
        edges: grid.edges,
        density,
        potential: state.potential,
        conductance: state.conductance,
        history,
        termination,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(width: usize, height: usize) -> DensityConfig {
        DensityConfig {
            width,
            height,
            volume_fraction: 0.5,
            penalty: 1.,
            iterations: 40,
            time_ms: 30_000,
        }
    }

    fn budget(stop: &AtomicBool) -> Budget<'_> {
        Budget {
            stop,
            deadline: Instant::now() + Duration::from_secs(30),
        }
    }

    #[test]
    fn uniform_grid_matches_series_parallel_analytic_conductance() {
        let grid = Grid::new(config(5, 4)).unwrap();
        let stop = AtomicBool::new(false);
        let state = grid
            .evaluate(&vec![0.5; grid.edges.len()], 2., &budget(&stop))
            .unwrap();
        let expected = 4. * (0.05 + 0.95 * 0.25) / 4.;
        assert!((state.conductance - expected).abs() < 1e-12);
        for (i, &u) in state.potential.iter().enumerate() {
            assert!((u - (1. - (i % 5) as f64 / 4.)).abs() < 1e-12);
        }
    }

    #[test]
    fn nonuniform_analytic_sensitivity_matches_independent_central_difference() {
        let grid = Grid::new(config(4, 3)).unwrap();
        let stop = AtomicBool::new(false);
        let budget = budget(&stop);
        let density: Vec<_> = (0..grid.edges.len())
            .map(|i| 0.2 + 0.05 * (i % 9) as f64)
            .collect();
        let exact = grid.evaluate(&density, 2., &budget).unwrap();
        for i in 0..density.len() {
            let mut plus = density.clone();
            let mut minus = density.clone();
            plus[i] += 1e-5;
            minus[i] -= 1e-5;
            let fd = (grid.evaluate(&plus, 2., &budget).unwrap().conductance
                - grid.evaluate(&minus, 2., &budget).unwrap().conductance)
                / 2e-5;
            assert!(
                (fd - exact.gradient[i]).abs() < 1e-7,
                "edge {i}: {fd} vs {}",
                exact.gradient[i]
            );
        }
    }

    #[test]
    fn two_by_two_grid_reaches_known_linear_volume_constrained_optimum() {
        let result = optimize_density(config(2, 2), &AtomicBool::new(false)).unwrap();
        assert!((result.conductance - 2.).abs() < 1e-10);
        assert!((result.density.iter().sum::<f64>() - 2.).abs() < 1e-10);
        for (&[a, b], &rho) in result.edges.iter().zip(&result.density) {
            let expected = if a / 2 == b / 2 { 1. } else { 0. };
            assert!((rho - expected).abs() < 1e-10);
        }
        assert!(result.history.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn volume_is_preserved_and_repeat_is_deterministic() {
        let config = DensityConfig {
            penalty: 3.,
            ..config(8, 5)
        };
        let stop = AtomicBool::new(false);
        let a = optimize_density(config, &stop).unwrap();
        let b = optimize_density(config, &stop).unwrap();
        assert_eq!(a.density, b.density);
        assert_eq!(a.history, b.history);
        assert!((a.density.iter().sum::<f64>() - 0.5 * a.edges.len() as f64).abs() < 1e-8);
        assert!(a.density.iter().all(|v| (0. ..=1.).contains(v)));
        assert!(a.history.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn rejects_invalid_configuration_and_honors_cancellation() {
        let stop = AtomicBool::new(false);
        assert!(optimize_density(config(33, 2), &stop).is_err());
        assert!(
            optimize_density(
                DensityConfig {
                    volume_fraction: f64::NAN,
                    ..config(2, 2)
                },
                &stop
            )
            .is_err()
        );
        stop.store(true, Ordering::Relaxed);
        assert!(optimize_density(config(2, 2), &stop).is_err());
    }

    #[test]
    #[ignore = "manual release-mode wall-clock benchmark"]
    fn density_grid_benchmark() {
        for side in [8, 16, 32] {
            let config = DensityConfig {
                iterations: 20,
                penalty: 3.,
                ..config(side, side)
            };
            for sample in 0..6 {
                let start = Instant::now();
                let result = optimize_density(config, &AtomicBool::new(false)).unwrap();
                eprintln!(
                    "side={side} sample={sample} edges={} accepted={} conductance={} wall_us={} termination={:?}",
                    result.edges.len(),
                    result.history.len() - 1,
                    result.conductance,
                    start.elapsed().as_micros(),
                    result.termination
                );
            }
        }
    }
}
