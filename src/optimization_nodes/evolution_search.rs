//! Bounded CPU evolutionary search, independent of the legacy expression nodes.
//! Uses differential mutation and constrained nondominated environmental selection.
//! No global-optimum guarantee; the returned front is the bounded survivor front.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

mod graph;
pub use graph::{GraphProblem, apply_graph_candidate, optimize_graph, optimize_graph_observed};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound {
    pub lower: f64,
    pub upper: f64,
}

impl Bound {
    fn sample(self, unit: f64) -> f64 {
        if unit <= 0. {
            self.lower
        } else if unit >= 1. {
            self.upper
        } else {
            (self.lower + (self.upper - self.lower) * unit).clamp(self.lower, self.upper)
        }
    }

    fn unit(self, value: f64) -> f64 {
        if self.lower == self.upper {
            0.
        } else {
            ((value - self.lower) / (self.upper - self.lower)).clamp(0., 1.)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Minimize,
    Maximize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    AtMost,
    AtLeast,
    Equal,
}

/// Constraint violation is the positive distance outside the tolerance band,
/// divided by scale. Choose a scale in the same units as the measured value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraint {
    pub relation: Relation,
    pub target: f64,
    pub tolerance: f64,
    pub scale: f64,
}

impl Constraint {
    fn violation(self, value: f64) -> f64 {
        let delta = match self.relation {
            Relation::AtMost => value - self.target,
            Relation::AtLeast => self.target - value,
            Relation::Equal => (value - self.target).abs(),
        };
        let excess = (delta - self.tolerance).max(0.);
        let scaled = excess / self.scale;
        // A positive violation must not become feasible by underflow.
        if excess > 0. && scaled == 0. {
            f64::from_bits(1)
        } else {
            scaled
        }
    }
}

/// Optional heuristic stopping: the feasible survivor front must stay within
/// absolute per-objective tolerances in both directions for this many rounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Convergence {
    pub patience: usize,
    pub tolerances: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchConfig {
    pub bounds: Vec<Bound>,
    pub objectives: Vec<Direction>,
    pub constraints: Vec<Constraint>,
    pub population: usize,
    /// Maximum number of evaluation batches, including initialization.
    pub generations: usize,
    /// Number of attempted callback evaluations, including failures.
    pub evaluation_budget: usize,
    pub seed: u64,
    pub time_limit: Option<Duration>,
    pub convergence: Option<Convergence>,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            bounds: vec![Bound {
                lower: -10.,
                upper: 10.,
            }],
            objectives: vec![Direction::Minimize],
            constraints: Vec::new(),
            population: 32,
            generations: 80,
            evaluation_budget: 2560,
            seed: 1,
            time_limit: None,
            convergence: None,
        }
    }
}

impl SearchConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=32).contains(&self.bounds.len())
            || !(1..=8).contains(&self.objectives.len())
            || self.constraints.len() > 16
            || !(4..=128).contains(&self.population)
            || !(1..=2048).contains(&self.generations)
            || !(1..=100_000).contains(&self.evaluation_budget)
            || self
                .time_limit
                .is_some_and(|d| d > Duration::from_secs(3600))
        {
            return Err("探索の次元・個体数・世代数・評価予算が範囲外です。".into());
        }
        if self.bounds.iter().any(|b| {
            !b.lower.is_finite()
                || !b.upper.is_finite()
                || b.lower > b.upper
                || !(b.upper - b.lower).is_finite()
        }) {
            return Err("遺伝子の範囲が不正です。".into());
        }
        if self.constraints.iter().any(|c| {
            !c.target.is_finite()
                || !c.tolerance.is_finite()
                || c.tolerance < 0.
                || !c.scale.is_finite()
                || c.scale <= 0.
        }) {
            return Err("制約の目標・許容差・尺度が不正です。".into());
        }
        if let Some(c) = &self.convergence
            && (c.patience == 0
                || c.patience > self.generations
                || c.tolerances.len() != self.objectives.len()
                || c.tolerances.iter().any(|v| !v.is_finite() || *v < 0.))
        {
            return Err("収束判定の設定が不正です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub objectives: Vec<f64>,
    pub constraints: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// Stable, zero-based attempted evaluation index.
    pub id: usize,
    pub genes: Vec<f64>,
    /// Original objective values, not sign-transformed scores.
    pub objectives: Vec<f64>,
    pub constraints: Vec<f64>,
    /// Sum of normalized violations. Exactly zero means feasible.
    pub violation: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    EvaluationBudget,
    GenerationLimit,
    Converged,
    Cancelled,
    TimeLimit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenerationSummary {
    pub evaluations: usize,
    pub failed: usize,
    pub survivors: usize,
    pub feasible: usize,
    /// Best value independently for each objective among feasible survivors.
    /// These values need not correspond to a single design.
    pub ideal: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchReport {
    pub reason: StopReason,
    pub evaluations: usize,
    pub failed: usize,
    /// Includes attempted evaluations interrupted by cancellation or timeout.
    pub interrupted: usize,
    pub completed_generations: usize,
    pub population: Vec<Candidate>,
    /// Feasible, mutually nondominated survivors only; empty if none feasible.
    /// A bounded approximation, not every nondominated candidate ever observed.
    pub pareto_front: Vec<Candidate>,
    pub history: Vec<GenerationSummary>,
    pub last_failure: Option<String>,
}

struct Control<'a> {
    start: Instant,
    limit: Option<Duration>,
    cancel: &'a (dyn Fn() -> bool + Sync),
    cancelled: AtomicBool,
}

impl Control<'_> {
    fn reason(&self) -> Option<StopReason> {
        if self.cancelled.load(Ordering::Relaxed) || (self.cancel)() {
            self.cancelled.store(true, Ordering::Relaxed);
            Some(StopReason::Cancelled)
        } else if self.limit.is_some_and(|d| self.start.elapsed() >= d) {
            Some(StopReason::TimeLimit)
        } else {
            None
        }
    }
}

// SplitMix64, with a fixed algorithm and conversion to 53-bit uniform samples.
// The zero seed is valid. Nothing depends on process-global random state.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * (1. / 9007199254740992.)
    }

    fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn trial(
    config: &SearchConfig,
    parents: &[Candidate],
    rng: &mut Rng,
    initial_index: Option<usize>,
) -> Vec<f64> {
    // Include center and both corners, then independent samples. A small
    // fraction of later immigrants prevents a collapsed population from
    // permanently losing global exploration.
    if let Some(i @ 0..=2) = initial_index {
        let t = [0.5, 0., 1.][i];
        return config.bounds.iter().map(|b| b.sample(t)).collect();
    }
    if parents.len() < 4 || rng.unit() < 0.125 {
        return config.bounds.iter().map(|b| b.sample(rng.unit())).collect();
    }
    let n = parents.len();
    // Sample three distinct donors without rejection loops.
    let a = rng.index(n);
    let mut b = rng.index(n - 1);
    if b >= a {
        b += 1;
    }
    let mut c = rng.index(n - 2);
    if c >= a.min(b) {
        c += 1;
    }
    if c >= a.max(b) {
        c += 1;
    }
    let target = rng.index(n);
    let forced = rng.index(config.bounds.len());
    config
        .bounds
        .iter()
        .enumerate()
        .map(|(d, bound)| {
            let unit = if d == forced || rng.unit() < 0.9 {
                bound.unit(parents[a].genes[d])
                    + 0.8 * (bound.unit(parents[b].genes[d]) - bound.unit(parents[c].genes[d]))
            } else {
                bound.unit(parents[target].genes[d])
            };
            bound.sample(unit)
        })
        .collect()
}

fn observed(
    config: &SearchConfig,
    id: usize,
    genes: Vec<f64>,
    observation: Observation,
) -> Result<Candidate, String> {
    if observation.objectives.len() != config.objectives.len()
        || observation.constraints.len() != config.constraints.len()
        || observation
            .objectives
            .iter()
            .chain(&observation.constraints)
            .any(|x| !x.is_finite())
    {
        return Err("評価値の個数または有限性が不正です。".into());
    }
    let violation: f64 = config
        .constraints
        .iter()
        .zip(&observation.constraints)
        .map(|(c, &v)| c.violation(v))
        .sum();
    if !violation.is_finite() {
        return Err("制約違反量が表現可能な範囲を超えました。".into());
    }
    Ok(Candidate {
        id,
        genes,
        objectives: observation.objectives,
        constraints: observation.constraints,
        violation,
    })
}

fn dominates(a: &Candidate, b: &Candidate, directions: &[Direction]) -> bool {
    // Feasibility first, then smaller total violation for infeasible designs.
    if a.violation != b.violation {
        return a.violation < b.violation;
    }
    if a.violation != 0. {
        return false;
    }
    let mut strict = false;
    for ((x, y), direction) in a.objectives.iter().zip(&b.objectives).zip(directions) {
        let (x, y) = match direction {
            Direction::Minimize => (x, y),
            Direction::Maximize => (y, x),
        };
        if x > y {
            return false;
        }
        strict |= x < y;
    }
    strict
}

// NSGA-II-style nondominated fronts with stable tie-breaking by attempt ID.
// At most 2 * population candidates enter this routine.
fn ranks(pop: &[Candidate], directions: &[Direction]) -> Vec<Vec<usize>> {
    let mut counts = vec![0; pop.len()];
    let mut edges = vec![Vec::new(); pop.len()];
    for (i, a) in pop.iter().enumerate() {
        for (j, b) in pop.iter().enumerate().skip(i + 1) {
            if dominates(a, b, directions) {
                edges[i].push(j);
                counts[j] += 1;
            } else if dominates(b, a, directions) {
                edges[j].push(i);
                counts[i] += 1;
            }
        }
    }
    let mut front: Vec<_> = counts
        .iter()
        .enumerate()
        .filter_map(|(i, &count)| (count == 0).then_some(i))
        .collect();
    let mut result = Vec::new();
    while !front.is_empty() {
        let mut next = Vec::new();
        for &i in &front {
            for &j in &edges[i] {
                counts[j] -= 1;
                if counts[j] == 0 {
                    next.push(j);
                }
            }
        }
        result.push(front);
        front = next;
    }
    result
}

#[allow(clippy::needless_range_loop)] // objective and gene dimension indexing
fn add_spread(
    pop: &[Candidate],
    front: &[usize],
    distance: &mut [f64],
    order: &mut Vec<usize>,
    value: impl Fn(&Candidate) -> f64,
) -> bool {
    order.clear();
    order.extend_from_slice(front);
    order.sort_by(|&a, &b| {
        value(&pop[a])
            .total_cmp(&value(&pop[b]))
            .then(pop[a].id.cmp(&pop[b].id))
    });
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else {
        return false;
    };
    let low = value(&pop[first]);
    let high = value(&pop[last]);
    let scale = low.abs().max(high.abs());
    if low == high || scale == 0. {
        return false;
    }
    // Scale before subtracting, avoiding overflow on extreme finite values.
    let range = high / scale - low / scale;
    if range <= 0. {
        return false;
    }
    distance[first] = f64::INFINITY;
    distance[last] = f64::INFINITY;
    for window in order.windows(3) {
        let span = value(&pop[window[2]]) / scale - value(&pop[window[0]]) / scale;
        distance[window[1]] += span / range;
    }
    true
}

fn crowding(pop: &[Candidate], front: &[usize], dimensions: usize, distance: &mut [f64]) {
    let mut order = Vec::with_capacity(front.len());
    for d in 0..dimensions {
        add_spread(pop, front, distance, &mut order, |c| c.objectives[d]);
    }
    // Zero crowding identifies duplicate-objective interiors (including a front
    // whose objectives are all identical). Add normalized gene-space spread
    // only to those candidates so survivors are not chosen by attempt ID alone,
    // while leaving crowding of distinct-objective candidates unchanged.
    if front.is_empty() || front.iter().all(|&i| distance[i] != 0.) {
        return;
    }
    let mut gene_distance = vec![0.; distance.len()];
    let gene_dimensions = pop[front[0]].genes.len();
    for d in 0..gene_dimensions {
        add_spread(pop, front, &mut gene_distance, &mut order, |c| c.genes[d]);
    }
    for &i in front {
        if distance[i] == 0. {
            distance[i] = gene_distance[i];
        }
    }
}

fn select(pop: Vec<Candidate>, limit: usize, directions: &[Direction]) -> Vec<Candidate> {
    let fronts = ranks(&pop, directions);
    let mut rank = vec![0; pop.len()];
    let mut distance = vec![0.; pop.len()];
    for (r, front) in fronts.iter().enumerate() {
        for &i in front {
            rank[i] = r;
        }
        crowding(&pop, front, directions.len(), &mut distance);
    }
    let mut ordered: Vec<_> = pop.into_iter().enumerate().collect();
    ordered.sort_by(|(i, a), (j, b)| {
        rank[*i]
            .cmp(&rank[*j])
            .then_with(|| distance[*j].total_cmp(&distance[*i]))
            .then(a.id.cmp(&b.id))
    });
    ordered.truncate(limit);
    ordered
        .into_iter()
        .map(|(_, candidate)| candidate)
        .collect()
}

fn front(pop: &[Candidate], directions: &[Direction]) -> Vec<Candidate> {
    let mut front: Vec<_> = pop
        .iter()
        .filter(|a| a.violation == 0. && !pop.iter().any(|b| dominates(b, a, directions)))
        .cloned()
        .collect();
    front.sort_by_key(|a| a.id);
    front
}

fn stable(previous: &[Candidate], current: &[Candidate], tolerances: &[f64]) -> bool {
    let covered = |a: &[Candidate], b: &[Candidate]| {
        a.iter().all(|x| {
            b.iter().any(|y| {
                x.objectives
                    .iter()
                    .zip(&y.objectives)
                    .zip(tolerances)
                    .all(|((&x, &y), &tol)| (x - y).abs() <= tol)
            })
        })
    };
    !previous.is_empty()
        && !current.is_empty()
        && covered(previous, current)
        && covered(current, previous)
}

fn summary(report: &SearchReport, directions: &[Direction]) -> GenerationSummary {
    let feasible = report
        .population
        .iter()
        .filter(|a| a.violation == 0.)
        .count();
    let ideal = report.pareto_front.first().map(|a| {
        let mut values = a.objectives.clone();
        for candidate in &report.pareto_front {
            for ((best, &value), direction) in
                values.iter_mut().zip(&candidate.objectives).zip(directions)
            {
                *best = match direction {
                    Direction::Minimize => best.min(value),
                    Direction::Maximize => best.max(value),
                };
            }
        }
        values
    });
    GenerationSummary {
        evaluations: report.evaluations,
        failed: report.failed,
        survivors: report.population.len(),
        feasible,
        ideal,
    }
}

/// Run a synchronous search. The callback receives a combined cooperative
/// cancellation/deadline predicate and must honor it during expensive work.
/// Callback errors and invalid numeric observations count against the budget;
/// no sentinel score is assigned to a failed evaluation.
/// A cancelled in-flight result is discarded. Panics are not caught.
/// Deterministic for a deterministic callback with the same config and no
/// wall-clock/cancellation interruption.
pub fn search(
    config: &SearchConfig,
    cancel: &(dyn Fn() -> bool + Sync),
    evaluate: impl FnMut(&[f64], &(dyn Fn() -> bool + Sync)) -> Result<Observation, String>,
) -> Result<SearchReport, String> {
    search_observed(config, cancel, evaluate, |_| {})
}

/// Same search and random stream as `search`, with ordered progress summaries.
/// The observer runs after selection, including the final partial batch. It may
/// request cancellation through the caller's token. It must not block or panic.
pub fn search_observed(
    config: &SearchConfig,
    cancel: &(dyn Fn() -> bool + Sync),
    mut evaluate: impl FnMut(&[f64], &(dyn Fn() -> bool + Sync)) -> Result<Observation, String>,
    mut observe: impl FnMut(&GenerationSummary),
) -> Result<SearchReport, String> {
    config.validate()?;
    let control = Control {
        start: Instant::now(),
        limit: config.time_limit,
        cancel,
        cancelled: AtomicBool::new(false),
    };
    let stop = || control.reason().is_some();
    let mut rng = Rng(config.seed);
    let mut report = SearchReport {
        reason: StopReason::GenerationLimit,
        evaluations: 0,
        failed: 0,
        interrupted: 0,
        completed_generations: 0,
        population: Vec::new(),
        pareto_front: Vec::new(),
        history: Vec::new(),
        last_failure: None,
    };
    let mut unchanged = 0;
    for generation in 0..config.generations {
        if let Some(reason) = control.reason() {
            report.reason = reason;
            break;
        }
        let mut children = Vec::with_capacity(config.population);
        let mut attempted = 0;
        let mut halted = None;
        for i in 0..config.population {
            if let Some(reason) = control.reason() {
                halted = Some(reason);
                break;
            }
            if report.evaluations == config.evaluation_budget {
                halted = Some(StopReason::EvaluationBudget);
                break;
            }
            let genes = trial(
                config,
                &report.population,
                &mut rng,
                (generation == 0).then_some(i),
            );
            let id = report.evaluations;
            report.evaluations += 1;
            attempted += 1;
            let result = evaluate(&genes, &stop);
            if let Some(reason) = control.reason() {
                report.interrupted += 1;
                halted = Some(reason);
                break;
            }
            match result.and_then(|obs| observed(config, id, genes, obs)) {
                Ok(candidate) => children.push(candidate),
                Err(message) => {
                    report.failed += 1;
                    report.last_failure = Some(message.chars().take(512).collect());
                }
            }
        }
        if attempted != 0 {
            let previous = std::mem::take(&mut report.pareto_front);
            let mut combined = std::mem::take(&mut report.population);
            combined.append(&mut children);
            report.population = select(combined, config.population, &config.objectives);
            report.pareto_front = front(&report.population, &config.objectives);
            if let Some(c) = &config.convergence {
                unchanged = if stable(&previous, &report.pareto_front, &c.tolerances) {
                    unchanged + 1
                } else {
                    0
                };
            }
            if attempted == config.population && halted.is_none() {
                report.completed_generations += 1;
            }
            let progress = summary(&report, &config.objectives);
            observe(&progress);
            report.history.push(progress);
        }
        if let Some(reason) = halted.or_else(|| control.reason()) {
            report.reason = reason;
            break;
        }
        if report.evaluations == config.evaluation_budget {
            report.reason = StopReason::EvaluationBudget;
            break;
        }
        if config
            .convergence
            .as_ref()
            .is_some_and(|c| unchanged >= c.patience)
        {
            report.reason = StopReason::Converged;
            break;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
