//! Bounded, independent scalar optimization and iteration. No new dependencies.
//! A loop is local to one node; graph edges remain acyclic and evaluations are pure.
pub mod candidate_targets;
pub mod density_network;
pub mod evolution_search;
pub mod evolution_session;

use crate::engine::cancelled;
use crate::expr;
use crate::model::{DataType, MAX_ITEMS, Node, NodeKind as K, NodeSpec, Tree, Value, g, i, n};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const TIMEOUT_ERROR: &str = "最適化・反復の時間制限を超えました。";
const MAX_STEPS: usize = 4096;
const LIMIT: crate::model::InputSpec = i("time_ms", "時間上限(ms)", 250., 1., 2000.);
const STEPS: crate::model::InputSpec = i("steps", "最大反復数", 128., 1., 4096.);
const LOWER: crate::model::InputSpec = n("lower", "下限", -10., -1e6, 1e6, 0.1);
const UPPER: crate::model::InputSpec = n("upper", "上限", 10., -1e6, 1e6, 0.1);
const START: crate::model::InputSpec = n("start", "初期値", 0., -1e6, 1e6, 0.1);
const TOL: crate::model::InputSpec = n("tolerance", "収束許容差", 1e-7, 1e-12, 1., 1e-7);
const SEED: crate::model::InputSpec = i("seed", "乱数シード", 1., 0., 4294967295.);
const RATE: crate::model::InputSpec = n("rate", "初期ステップ", 0.1, 1e-9, 1e3, 0.01);
const TEMP: crate::model::InputSpec = n("temperature", "初期温度", 1., 1e-9, 1e9, 0.1);
const POPULATION: crate::model::InputSpec = i("population", "個体数", 24., 2., 64.);
const GENERATIONS: crate::model::InputSpec = i("generations", "世代数", 40., 1., 200.);
const MAXIMIZE: crate::model::InputSpec = i("maximize", "最大化=1 / 最小化=0", 0., 0., 1.);
/// Appended after `time_ms` so existing saved port indexes and keys stay valid.
const METHOD: crate::model::InputSpec =
    i("method", "解法 (0:遺伝的 1:CMA-ES 2:NSGA-II)", 0., 0., 2.);
/// The expression reads at most four variables (x, y, z, w), one per gene.
const MAX_GENES: usize = 4;

pub const KINDS: &[K] = &[
    K::OptGridSearch,
    K::OptGradientDescent,
    K::OptAnnealing,
    K::OptParetoIndices,
    K::IterationRepeat,
    K::IterationUntil,
    K::IterationHistory,
    K::OptEvolution,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}

pub fn default_expression(kind: K) -> Option<&'static str> {
    match kind {
        K::OptGridSearch | K::OptGradientDescent | K::OptAnnealing => Some("(x - 3)^2"),
        K::IterationRepeat | K::IterationHistory => Some("x + 1"),
        K::IterationUntil => Some("(x + 2) / 2"),
        K::OptEvolution => Some("(x - 3)^2 + (y + 1)^2"),
        _ => None,
    }
}

macro_rules! spec {
    ($label:literal, $description:literal, $keywords:literal, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "数値",
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: DataType::Number,
        };
        &SPEC
    }};
}

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::OptGridSearch => spec!(
            "区間探索",
            "式 f(x) を指定区間の等間隔の点で評価し、最小値を得た x を返します。",
            "optimization grid search parameter sweep 最適化 探索",
            [LOWER, UPPER, STEPS, LIMIT]
        ),
        K::OptGradientDescent => spec!(
            "勾配降下法",
            "式 f(x) を数値微分し、区間内で減少するステップを探索します。非収束はエラーです。",
            "gradient descent constrained optimization 勾配 最適化",
            [LOWER, UPPER, START, RATE, TOL, STEPS, LIMIT]
        ),
        K::OptAnnealing => spec!(
            "焼きなまし探索",
            "式 f(x) の最小化を決定的な乱数シードで近似し、探索中の最良 x を返します。",
            "simulated annealing optimization 焼きなまし",
            [LOWER, UPPER, START, TEMP, SEED, STEPS, LIMIT]
        ),
        K::OptParetoIndices => spec!(
            "Pareto 最適候補",
            "同じ枝の2目的値をともに最小化し、支配されない候補の元の0始まりインデックスを返します。",
            "pareto front multiobjective nondominated 多目的 最適化",
            [
                g("a", "目的 A", DataType::Number),
                g("b", "目的 B", DataType::Number),
                LIMIT
            ]
        ),
        K::IterationRepeat => spec!(
            "有限回反復",
            "式の x に前回値、y に0始まり反復番号を入れ、指定回数だけ計算して最終値を返します。",
            "loop repeat feedback iteration ループ 反復",
            [START, STEPS, LIMIT]
        ),
        K::IterationUntil => spec!(
            "収束反復",
            "式の x を更新し、隣接する値の差が許容差以下なら終了。上限で未収束ならエラーです。",
            "loop iteration break convergence feedback 収束 反復",
            [START, TOL, STEPS, LIMIT]
        ),
        K::IterationHistory => spec!(
            "反復履歴",
            "式の x に前回値、y に0始まり反復番号を入れ、初期値を含む全ての値を一覧で返します。",
            "loop history list feedback iteration ループ 反復 履歴 一覧",
            [START, STEPS, LIMIT]
        ),
        K::OptEvolution => spec!(
            "進化ソルバー",
            "下限・上限（遺伝子ごと1〜4個）を探索し、最良の遺伝子を一覧で返します。解法 0 は遺伝的アルゴリズム、1 は CMA-ES、2 は NSGA-II です。NSGA-II は式を改行で区切った複数の目的を同時に最適化し、パレート前線の各解を枝ごとに返します。乱数シードで再現できます。",
            "evolution solver genetic algorithm galapagos cma-es nsga-ii optimization pareto 進化 遺伝的 最適化 多目的",
            [
                g("lower", "下限（遺伝子ごと）", DataType::Number),
                g("upper", "上限（遺伝子ごと）", DataType::Number),
                POPULATION,
                GENERATIONS,
                SEED,
                MAXIMIZE,
                LIMIT,
                METHOD
            ]
        ),
        _ => unreachable!("not an optimization node"),
    }
}

struct Budget<'a> {
    deadline: Instant,
    cancel: &'a dyn Fn() -> bool,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), String> {
        cancelled(self.cancel)?;
        if Instant::now() >= self.deadline {
            return Err(TIMEOUT_ERROR.into());
        }
        Ok(())
    }

    fn eval(&self, f: &expr::Expr, x: f64, iteration: f64) -> Result<f64, String> {
        self.check()?;
        let value = f.eval([x, iteration, 0., 0.])?;
        self.check()?;
        Ok(value)
    }
}

fn scalar(inputs: &[Tree], index: usize) -> Result<f64, String> {
    let tree = inputs.get(index).ok_or("入力がありません。")?;
    if tree.branches.len() != 1 || tree.item_count() != 1 {
        return Err("設定には1個の数値を接続してください。".into());
    }
    tree.branches
        .values()
        .flatten()
        .next()
        .ok_or_else(|| "設定値がありません。".to_string())?
        .number()
}

fn steps(inputs: &[Tree], index: usize) -> Result<usize, String> {
    let count = scalar(inputs, index)?;
    if count.fract() != 0. || !(1. ..=MAX_STEPS as f64).contains(&count) {
        return Err("反復数が上限を超えています。".into());
    }
    Ok(count as usize)
}

fn bounds(inputs: &[Tree]) -> Result<(f64, f64), String> {
    let lo = scalar(inputs, 0)?;
    let hi = scalar(inputs, 1)?;
    if lo > hi {
        return Err("探索区間の下限が上限を超えています。".into());
    }
    Ok((lo, hi))
}

fn grid(
    f: &expr::Expr,
    budget: &Budget<'_>,
    lo: f64,
    hi: f64,
    count: usize,
) -> Result<f64, String> {
    let mut best = lo;
    let mut score = budget.eval(f, lo, 0.)?;
    for step in 1..count {
        let x = if step == count - 1 {
            hi
        } else {
            lo + (hi - lo) * (step as f64 / (count - 1) as f64)
        };
        let value = budget.eval(f, x, 0.)?;
        if value < score {
            best = x;
            score = value;
        }
    }
    Ok(best)
}

fn gradient(
    f: &expr::Expr,
    budget: &Budget<'_>,
    interval: (f64, f64),
    start: f64,
    rate: f64,
    tolerance: f64,
    count: usize,
) -> Result<f64, String> {
    let (lo, hi) = interval;
    let mut x = start.clamp(lo, hi);
    let mut fx = budget.eval(f, x, 0.)?;
    for _ in 0..count {
        budget.check()?;
        if lo == hi {
            return Ok(x);
        }
        let h = f64::EPSILON.cbrt() * (1. + x.abs());
        let a = (x - h).max(lo);
        let b = (x + h).min(hi);
        if b <= a {
            return Err("数値微分の区間が小さすぎます。".into());
        }
        let slope = (budget.eval(f, b, 0.)? - budget.eval(f, a, 0.)?) / (b - a);
        if !slope.is_finite() {
            return Err("数値微分が有限ではありません。".into());
        }
        // Projected stationary condition, including a minimum on a bound.
        if slope.abs() <= tolerance || (x == lo && slope > 0.) || (x == hi && slope < 0.) {
            return Ok(x);
        }
        let mut alpha = rate;
        let mut accepted = false;
        for _ in 0..40 {
            budget.check()?;
            let next = (x - alpha * slope).clamp(lo, hi);
            if next == x {
                break;
            }
            let value = budget.eval(f, next, 0.)?;
            if value < fx {
                x = next;
                fx = value;
                accepted = true;
                break;
            }
            alpha *= 0.5;
        }
        if !accepted {
            return Err("勾配法が進めません。初期値や許容差を変更してください。".into());
        }
    }
    Err("勾配法が反復上限内に収束しませんでした。".into())
}

// SplitMix64; independent of platform RNG, with the high 53 bits used for f64.
fn random(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 11) as f64 * (1. / 9007199254740992.)
}

fn anneal(
    f: &expr::Expr,
    budget: &Budget<'_>,
    interval: (f64, f64),
    start: f64,
    temperature: f64,
    mut seed: u64,
    count: usize,
) -> Result<f64, String> {
    let (lo, hi) = interval;
    let mut x = start.clamp(lo, hi);
    let mut fx = budget.eval(f, x, 0.)?;
    let (mut best, mut best_score) = (x, fx);
    for step in 0..count {
        budget.check()?;
        let progress = step as f64 / count as f64;
        let cooling = 0.001_f64.powf(progress);
        let radius = (hi - lo) * cooling;
        let next = (x + (2. * random(&mut seed) - 1.) * radius).clamp(lo, hi);
        let value = budget.eval(f, next, 0.)?;
        if value < best_score {
            best = next;
            best_score = value;
        }
        if value <= fx || random(&mut seed) < (-(value - fx) / (temperature * cooling)).exp() {
            x = next;
            fx = value;
        }
    }
    Ok(best)
}

fn repeat(
    f: &expr::Expr,
    budget: &Budget<'_>,
    mut x: f64,
    count: usize,
    tolerance: Option<f64>,
) -> Result<f64, String> {
    for step in 0..count {
        let next = budget.eval(f, x, step as f64)?;
        if tolerance.is_some_and(|tol| (next - x).abs() <= tol) {
            return Ok(next);
        }
        x = next;
    }
    if tolerance.is_some() {
        Err("反復上限内に収束しませんでした。".into())
    } else {
        Ok(x)
    }
}

/// Initial value plus one value per iteration, so `count + 1` items in total.
fn history(
    f: &expr::Expr,
    budget: &Budget<'_>,
    start: f64,
    count: usize,
) -> Result<Vec<f64>, String> {
    let mut values = Vec::with_capacity(count + 1);
    let mut x = start;
    values.push(x);
    for step in 0..count {
        x = budget.eval(f, x, step as f64)?;
        values.push(x);
    }
    Ok(values)
}

fn list_tree(values: Vec<f64>) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.into_iter().map(Value::Number).collect())]),
    }
}

/// Numbers of one single-branch list input (used for gene bounds).
fn numbers(inputs: &[Tree], index: usize) -> Result<Vec<f64>, String> {
    let tree = inputs.get(index).ok_or("入力がありません。")?;
    if tree.branches.len() != 1 {
        return Err("遺伝子の範囲は単一の枝のリストで接続してください。".into());
    }
    tree.branches
        .values()
        .flatten()
        .map(Value::number)
        .collect()
}

/// Integer setting in `min..=max`, with a message when it is out of range.
fn whole(value: f64, min: f64, max: f64) -> Result<usize, String> {
    if value.fract() != 0. || value < min || value > max {
        return Err("個体数・世代数・シードの値が範囲外です。".into());
    }
    Ok(value as usize)
}

fn tournament(scores: &[f64], state: &mut u64) -> usize {
    let n = scores.len();
    let mut pick = || ((random(state) * n as f64) as usize).min(n - 1);
    let (i, j) = (pick(), pick());
    if scores[i] <= scores[j] { i } else { j }
}

/// Seeded genetic search over 1 to 4 genes. Lower scores are better internally;
/// `maximize` negates the expression. Returns the best genes found.
fn evolve(inputs: &[Tree], f: &expr::Expr, budget: &Budget<'_>) -> Result<Vec<f64>, String> {
    evolve_observed(inputs, f, budget, 1, None, &mut |_| {})
}

fn evolve_observed(
    inputs: &[Tree],
    f: &expr::Expr,
    budget: &Budget<'_>,
    workers: usize,
    stop: Option<&std::sync::atomic::AtomicBool>,
    observe: &mut dyn FnMut(evolution_session::GenerationProgress),
) -> Result<Vec<f64>, String> {
    let lower = numbers(inputs, 0)?;
    let upper = numbers(inputs, 1)?;
    let dims = lower.len();
    if dims == 0 || dims > MAX_GENES || dims != upper.len() {
        return Err("遺伝子は1〜4個で、下限と上限の個数を揃えてください。".into());
    }
    let bounds: Vec<(f64, f64)> = lower.into_iter().zip(upper).collect();
    if bounds
        .iter()
        .any(|&(lo, hi)| !lo.is_finite() || !hi.is_finite() || lo > hi || !(hi - lo).is_finite())
    {
        return Err("遺伝子の下限は上限以下の有限値にしてください。".into());
    }
    let population = whole(scalar(inputs, 2)?, 2., 64.)?;
    let generations = whole(scalar(inputs, 3)?, 1., 200.)?;
    let seed = whole(scalar(inputs, 4)?, 0., 4294967295.)? as u64;
    let maximize = match scalar(inputs, 5)? {
        0. => false,
        1. => true,
        _ => return Err("最大化の設定は 0 か 1 にしてください。".into()),
    };
    let mut state = seed;
    let mut pop: Vec<Vec<f64>> = Vec::with_capacity(population);
    for _ in 0..population {
        let mut genes = Vec::with_capacity(dims);
        for &(lo, hi) in &bounds {
            genes.push(lo + (hi - lo) * random(&mut state));
        }
        pop.push(genes);
    }

    let mut best = f64::INFINITY;
    let mut best_genes = pop.first().cloned().ok_or("個体がありません。")?;
    for generation in 0..=generations {
        let scores = evolution_session::score_batch(f, &pop, maximize, budget, workers, stop)?;
        for (genes, &score) in pop.iter().zip(&scores) {
            if score < best {
                best = score;
                best_genes = genes.clone();
            }
        }
        if best.is_finite() {
            observe(evolution_session::GenerationProgress {
                generation,
                generations,
                evaluations: (generation + 1) * population,
                best_score: if maximize { -best } else { best },
                genes: best_genes.clone(),
            });
        }
        budget.check()?;
        if generation == generations {
            break;
        }
        let progress = generation as f64 / generations as f64;
        let mut order: Vec<usize> = (0..population).collect();
        order.sort_by(|&a, &b| scores[a].total_cmp(&scores[b]).then(a.cmp(&b)));
        // Elitism: the best individual survives unchanged.
        let mut next = Vec::with_capacity(population);
        if let Some(&top) = order.first() {
            next.push(pop[top].clone());
        }
        while next.len() < population {
            budget.check()?;
            let a = tournament(&scores, &mut state);
            let b = tournament(&scores, &mut state);
            let mut child = Vec::with_capacity(dims);
            for (d, &(lo, hi)) in bounds.iter().enumerate() {
                let parent = if random(&mut state) < 0.5 {
                    &pop[a]
                } else {
                    &pop[b]
                };
                let mut v = parent[d];
                if random(&mut state) < 0.3 {
                    let step = (2. * random(&mut state) - 1.) * (hi - lo) * 0.2;
                    v += step * (1. - 0.9 * progress);
                }
                child.push(v.clamp(lo, hi));
            }
            next.push(child);
        }
        pop = next;
    }
    if !best.is_finite() {
        return Err("評価値が有限の解が見つかりませんでした。".into());
    }
    Ok(best_genes)
}

/// Shared settings of the evolution node. `method` is deliberately separate so
/// the legacy input indexes (`time_ms` is still index 6) keep working.
struct EvolutionSetup {
    bounds: Vec<(f64, f64)>,
    population: usize,
    generations: usize,
    seed: u64,
    maximize: bool,
}

fn evolution_setup(inputs: &[Tree]) -> Result<EvolutionSetup, String> {
    let lower = numbers(inputs, 0)?;
    let upper = numbers(inputs, 1)?;
    let dims = lower.len();
    if dims == 0 || dims > MAX_GENES || dims != upper.len() {
        return Err("遺伝子は1〜4個で、下限と上限の個数を揃えてください。".into());
    }
    let bounds: Vec<(f64, f64)> = lower.into_iter().zip(upper).collect();
    if bounds
        .iter()
        .any(|&(lo, hi)| !lo.is_finite() || !hi.is_finite() || lo > hi || !(hi - lo).is_finite())
    {
        return Err("遺伝子の下限は上限以下の有限値にしてください。".into());
    }
    let population = whole(scalar(inputs, 2)?, 2., 64.)?;
    let generations = whole(scalar(inputs, 3)?, 1., 200.)?;
    let seed = whole(scalar(inputs, 4)?, 0., 4294967295.)? as u64;
    let maximize = match scalar(inputs, 5)? {
        0. => false,
        1. => true,
        _ => return Err("最大化の設定は 0 か 1 にしてください。".into()),
    };
    Ok(EvolutionSetup {
        bounds,
        population,
        generations,
        seed,
        maximize,
    })
}

fn evolution_method(inputs: &[Tree]) -> Result<usize, String> {
    match scalar(inputs, 7)? {
        0. => Ok(0),
        1. => Ok(1),
        2. => Ok(2),
        _ => Err("解法は 0（遺伝的）、1（CMA-ES）、2（NSGA-II）から選んでください。".into()),
    }
}

/// Effective method for the inspector. A wired `method` value wins over the
/// saved parameter, while a missing/stale evaluation falls back to the same
/// default used by graph evaluation.
pub fn evolution_editor_method(node: &Node, evaluation: Option<&crate::engine::Evaluation>) -> f64 {
    if node.kind != K::OptEvolution {
        return 0.;
    }
    if let Some(source) = node.inputs.get("method")
        && let Some(Ok(tree)) = evaluation.and_then(|evaluation| evaluation.outputs.get(source))
        && tree.branches.len() == 1
        && tree.item_count() == 1
        && let Some(value) = tree
            .branches
            .values()
            .flatten()
            .next()
            .and_then(|value| value.number().ok())
    {
        return value;
    }
    node.params.get("method").copied().unwrap_or(0.)
}

/// Validate an NSGA-II objective script for the inspector. Empty lines are
/// ignored; each remaining line is one objective (1–8 lines).
pub fn validate_evolution_objectives(script: &str) -> Result<(), String> {
    objective_lines(script).map(|_| ())
}

/// Score to minimize. Invalid or non-finite values rank last instead of aborting.
fn evolution_score(
    f: &expr::Expr,
    genes: &[f64],
    maximize: bool,
    budget: &Budget<'_>,
) -> Result<f64, String> {
    budget.check()?;
    let mut vars = [0.; 4];
    for (slot, &gene) in vars.iter_mut().zip(genes) {
        *slot = gene;
    }
    let raw = f.eval(vars);
    budget.check()?;
    let raw = match raw {
        Ok(value) if value.is_finite() => value,
        _ => return Ok(f64::INFINITY),
    };
    Ok(if maximize { -raw } else { raw })
}

fn box_muller(state: &mut u64) -> f64 {
    let u1 = random(state).max(f64::MIN_POSITIVE);
    let u2 = random(state);
    (-2. * u1.ln()).sqrt() * (2. * std::f64::consts::PI * u2).cos()
}

fn off_diagonal_energy(matrix: &[Vec<f64>]) -> f64 {
    let n = matrix.len();
    (0..n)
        .flat_map(|p| (0..n).filter(move |&q| q != p).map(move |q| (p, q)))
        .map(|(p, q)| matrix[p][q] * matrix[p][q])
        .sum()
}

/// Jacobi eigendecomposition of a symmetric matrix: (eigenvalues, eigenvectors
/// as columns, whether the off-diagonal energy actually converged).
#[allow(clippy::needless_range_loop)] // dense matrix and vector index arithmetic
fn jacobi_eigen_symmetric(matrix: &[Vec<f64>]) -> (Vec<f64>, Vec<Vec<f64>>, bool) {
    let n = matrix.len();
    let mut a = matrix.to_vec();
    let mut v: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..n).map(|j| f64::from(u8::from(i == j))).collect())
        .collect();
    let mut converged = false;
    for _ in 0..100 {
        if off_diagonal_energy(&a) < 1e-30 {
            converged = true;
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2. * a[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.).sqrt());
                let c = 1. / (t * t + 1.).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (akp, akq) = (a[k][p], a[k][q]);
                    a[k][p] = c * akp - s * akq;
                    a[k][q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let (apk, aqk) = (a[p][k], a[q][k]);
                    a[p][k] = c * apk - s * aqk;
                    a[q][k] = s * apk + c * aqk;
                }
                for row in v.iter_mut() {
                    let (vkp, vkq) = (row[p], row[q]);
                    row[p] = c * vkp - s * vkq;
                    row[q] = s * vkp + c * vkq;
                }
            }
        }
    }
    if !converged {
        converged = off_diagonal_energy(&a) < 1e-30;
    }
    ((0..n).map(|i| a[i][i]).collect(), v, converged)
}

fn eigen_symmetric(matrix: &[Vec<f64>]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let (values, basis, _) = jacobi_eigen_symmetric(matrix);
    (values, basis)
}

const COVARIANCE_FLOOR: f64 = 1e-12;

fn reset_covariance(cov: &mut [Vec<f64>]) {
    for (i, row) in cov.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value = f64::from(u8::from(i == j));
        }
    }
}

/// Verify a finite symmetric matrix with a Cholesky factorization whose
/// squared pivots stay above half the requested eigenvalue floor.
#[allow(clippy::needless_range_loop)] // dense symmetric matrix index arithmetic
fn covariance_is_spd(cov: &[Vec<f64>], floor: f64) -> bool {
    let n = cov.len();
    if !floor.is_finite()
        || floor <= 0.
        || cov.iter().any(|row| row.len() != n)
        || cov.iter().any(|row| row.iter().any(|v| !v.is_finite()))
    {
        return false;
    }
    for i in 0..n {
        for j in 0..n {
            if cov[i][j] != cov[j][i] {
                return false;
            }
        }
    }
    let mut chol: Vec<Vec<f64>> = vec![vec![0.; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let mut sum = cov[i][j];
            for k in 0..j {
                sum -= chol[i][k] * chol[j][k];
            }
            if !sum.is_finite() {
                return false;
            }
            if i == j {
                if sum < floor * 0.5 {
                    return false;
                }
                chol[i][i] = sum.sqrt();
            } else {
                if chol[j][j] <= 0. || !chol[j][j].is_finite() {
                    return false;
                }
                chol[i][j] = sum / chol[j][j];
                if !chol[i][j].is_finite() {
                    return false;
                }
            }
        }
    }
    true
}

/// Symmetrize and project a covariance matrix onto finite symmetric positive
/// definite matrices whose eigenvalues are at least `floor`. Non-finite input,
/// a failed or non-converged Jacobi decomposition, or a reconstructed matrix
/// that fails the SPD verification resets the matrix to identity. Returns
/// whether the matrix stayed usable without a reset.
#[allow(clippy::needless_range_loop)] // dense symmetric matrix index arithmetic
fn repair_covariance(cov: &mut [Vec<f64>], floor: f64) -> bool {
    let n = cov.len();
    if !floor.is_finite() || floor <= 0. || cov.iter().any(|row| row.iter().any(|v| !v.is_finite()))
    {
        reset_covariance(cov);
        return false;
    }
    for i in 0..n {
        for j in i + 1..n {
            let value = 0.5 * cov[i][j] + 0.5 * cov[j][i];
            cov[i][j] = value;
            cov[j][i] = value;
        }
    }
    let (values, basis, converged) = jacobi_eigen_symmetric(cov);
    if !converged
        || values.iter().any(|v| !v.is_finite())
        || basis.iter().any(|row| row.iter().any(|v| !v.is_finite()))
    {
        reset_covariance(cov);
        return false;
    }
    let clamped: Vec<f64> = values.iter().map(|&value| value.max(floor)).collect();
    for i in 0..n {
        for j in i..n {
            let value: f64 = (0..n).map(|k| basis[i][k] * clamped[k] * basis[j][k]).sum();
            if !value.is_finite() {
                reset_covariance(cov);
                return false;
            }
            cov[i][j] = value;
            cov[j][i] = value;
        }
    }
    if !covariance_is_spd(cov, floor) {
        reset_covariance(cov);
        return false;
    }
    true
}

fn finite_elite_indices(samples: &[(f64, Vec<f64>, Vec<f64>)], mu: usize) -> Vec<usize> {
    let mut indices = Vec::with_capacity(mu.min(samples.len()));
    for (index, sample) in samples.iter().enumerate() {
        if sample.0.is_finite() {
            indices.push(index);
            if indices.len() == mu {
                break;
            }
        }
    }
    indices
}

fn normalized_elite_weights(weights: &[f64], count: usize) -> Vec<f64> {
    let active = &weights[..count.min(weights.len())];
    if active.len() == weights.len() {
        return active.to_vec();
    }
    let total: f64 = active.iter().sum();
    active.iter().map(|weight| weight / total).collect()
}

#[allow(clippy::needless_range_loop)] // dense matrix and vector index arithmetic
fn recombine_cma_elites(
    samples: &[(f64, Vec<f64>, Vec<f64>)],
    elite_indices: &[usize],
    active_weights: &[f64],
    n: usize,
) -> (Vec<f64>, Vec<f64>) {
    let mut mean = vec![0.; n];
    let mut y_w = vec![0.; n];
    for (weight, &index) in active_weights.iter().zip(elite_indices) {
        let (_, genes, y) = &samples[index];
        for i in 0..n {
            mean[i] += weight * genes[i];
            y_w[i] += weight * y[i];
        }
    }
    (mean, y_w)
}

#[allow(clippy::needless_range_loop)] // dense matrix index arithmetic
#[allow(clippy::too_many_arguments)]
fn update_cma_covariance(
    cov: &mut [Vec<f64>],
    samples: &[(f64, Vec<f64>, Vec<f64>)],
    elite_indices: &[usize],
    active_weights: &[f64],
    p_c: &[f64],
    keep: f64,
    c_1: f64,
    c_mu: f64,
) {
    let n = cov.len();
    for i in 0..n {
        for j in 0..n {
            let mut value = keep * cov[i][j] + c_1 * p_c[i] * p_c[j];
            for (weight, &index) in active_weights.iter().zip(elite_indices) {
                let y = &samples[index].2;
                value += c_mu * weight * y[i] * y[j];
            }
            cov[i][j] = value;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_cma_generation(
    cov: &mut [Vec<f64>],
    p_c: &mut [f64],
    p_s: &mut [f64],
    p_s_norm: &mut f64,
    sigma: &mut f64,
    c_s: f64,
    d_s: f64,
    chi: f64,
    floor: f64,
    previous_max_root: f64,
) -> bool {
    let repaired = repair_covariance(cov, floor);
    if !repaired {
        p_c.fill(0.);
        p_s.fill(0.);
        *p_s_norm = 0.;
    }
    *sigma *= ((c_s / d_s) * (*p_s_norm / chi - 1.)).exp();
    let max_root = if repaired { previous_max_root } else { 1. };
    (*sigma).is_finite() && *sigma * max_root >= 1e-12
}

/// Standard (mu/mu_w, lambda)-CMA-ES. Samples are clamped to the bounds before
/// evaluation; the update uses the clamped steps.
#[allow(clippy::needless_range_loop)] // dense matrix and vector index arithmetic
fn cma_es(setup: &EvolutionSetup, f: &expr::Expr, budget: &Budget<'_>) -> Result<Vec<f64>, String> {
    budget.check()?;
    let n = setup.bounds.len();
    let nf = n as f64;
    let lambda = setup.population;
    let mu = (lambda / 2).max(1);
    let mut weights: Vec<f64> = (1..=mu)
        .map(|i| (mu as f64 + 0.5).ln() - (i as f64).ln())
        .collect();
    let total: f64 = weights.iter().sum();
    for w in &mut weights {
        *w /= total;
    }
    let mu_eff = 1. / weights.iter().map(|w| w * w).sum::<f64>();
    let c_s = (mu_eff + 2.) / (nf + mu_eff + 5.);
    let d_s = 1. + 2. * (((mu_eff - 1.) / (nf + 1.)).sqrt() - 1.).max(0.) + c_s;
    let c_c = (4. + mu_eff / nf) / (nf + 4. + 2. * mu_eff / nf);
    let c_1 = 2. / ((nf + 1.3) * (nf + 1.3) + mu_eff);
    let c_mu = (1. - c_1).min(2. * (mu_eff - 2. + 1. / mu_eff) / ((nf + 2.) * (nf + 2.) + mu_eff));
    let chi = nf.sqrt() * (1. - 1. / (4. * nf) + 1. / (21. * nf * nf));

    let mut mean: Vec<f64> = setup
        .bounds
        .iter()
        .map(|&(lo, hi)| 0.5 * (lo + hi))
        .collect();
    let spread = setup.bounds.iter().map(|&(lo, hi)| hi - lo).sum::<f64>() / nf;
    let mut sigma = 0.3 * spread;
    let mut cov: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..n).map(|j| f64::from(u8::from(i == j))).collect())
        .collect();
    let mut p_s = vec![0.; n];
    let mut p_c = vec![0.; n];
    let mut state = setup.seed;
    let mut best = f64::INFINITY;
    let mut best_genes: Option<Vec<f64>> = None;

    for generation in 0..setup.generations {
        budget.check()?;
        let (eigenvalues, basis) = eigen_symmetric(&cov);
        let roots: Vec<f64> = eigenvalues
            .iter()
            .map(|&e| e.max(COVARIANCE_FLOOR).sqrt())
            .collect();
        let mut samples: Vec<(f64, Vec<f64>, Vec<f64>)> = Vec::with_capacity(lambda);
        for _ in 0..lambda {
            budget.check()?;
            let z: Vec<f64> = (0..n).map(|_| box_muller(&mut state)).collect();
            // y = B * D * z
            let y: Vec<f64> = (0..n)
                .map(|i| (0..n).map(|j| basis[i][j] * roots[j] * z[j]).sum())
                .collect();
            let genes: Vec<f64> = (0..n)
                .map(|i| {
                    let (lo, hi) = setup.bounds[i];
                    (mean[i] + sigma * y[i]).clamp(lo, hi)
                })
                .collect();
            let y_clamped: Vec<f64> = if sigma > 0. {
                (0..n).map(|i| (genes[i] - mean[i]) / sigma).collect()
            } else {
                vec![0.; n]
            };
            let score = evolution_score(f, &genes, setup.maximize, budget)?;
            if score < best || best_genes.is_none() {
                best = score;
                best_genes = Some(genes.clone());
            }
            samples.push((score, genes, y_clamped));
        }
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Invalid candidates are punished with +INF. Select only finite elites so
        // they never enter the recombination mean, covariance, or evolution paths.
        let elite_indices = finite_elite_indices(&samples, mu);
        if elite_indices.is_empty() {
            break;
        }
        let active_weights = normalized_elite_weights(&weights, elite_indices.len());
        let (new_mean, y_w) = recombine_cma_elites(&samples, &elite_indices, &active_weights, n);
        mean = new_mean;

        // C^(-1/2) y_w = B D^-1 B^T y_w
        let projected: Vec<f64> = {
            let bt_y: Vec<f64> = (0..n)
                .map(|j| (0..n).map(|i| basis[i][j] * y_w[i]).sum::<f64>() / roots[j])
                .collect();
            (0..n)
                .map(|i| (0..n).map(|j| basis[i][j] * bt_y[j]).sum())
                .collect()
        };
        let cs_factor = (c_s * (2. - c_s) * mu_eff).sqrt();
        for i in 0..n {
            p_s[i] = (1. - c_s) * p_s[i] + cs_factor * projected[i];
        }
        let mut p_s_norm = p_s.iter().map(|v| v * v).sum::<f64>().sqrt();
        let decay = (1. - (1. - c_s).powi(2 * (generation as i32 + 1))).sqrt();
        let h_sig = if p_s_norm / decay / chi < 1.4 + 2. / (nf + 1.) {
            1.
        } else {
            0.
        };
        let cc_factor = h_sig * (c_c * (2. - c_c) * mu_eff).sqrt();
        for i in 0..n {
            p_c[i] = (1. - c_c) * p_c[i] + cc_factor * y_w[i];
        }
        let keep = 1. - c_1 - c_mu + (1. - h_sig) * c_1 * c_c * (2. - c_c);
        update_cma_covariance(
            &mut cov,
            &samples,
            &elite_indices,
            &active_weights,
            &p_c,
            keep,
            c_1,
            c_mu,
        );
        let max_root = roots.iter().cloned().fold(0., f64::max);
        if !finalize_cma_generation(
            &mut cov,
            &mut p_c,
            &mut p_s,
            &mut p_s_norm,
            &mut sigma,
            c_s,
            d_s,
            chi,
            COVARIANCE_FLOOR,
            max_root,
        ) {
            break;
        }
    }
    if !best.is_finite() {
        return Err("評価値が有限の解が見つかりませんでした。".into());
    }
    best_genes.ok_or_else(|| "個体がありません。".to_string())
}

/// NSGA-II-style search over the node's expression lines as objectives. Returns
/// the front as gene lists; the caller maps each member to its own branch.
fn nsga2(
    setup: &EvolutionSetup,
    objectives: &[expr::Expr],
    budget: &Budget<'_>,
) -> Result<Vec<Vec<f64>>, String> {
    if setup.population < 4 {
        return Err("NSGA-II は個体数を4以上にしてください。".into());
    }
    budget.check()?;
    let config = evolution_search::SearchConfig {
        bounds: setup
            .bounds
            .iter()
            .map(|&(lower, upper)| evolution_search::Bound { lower, upper })
            .collect(),
        objectives: vec![
            if setup.maximize {
                evolution_search::Direction::Maximize
            } else {
                evolution_search::Direction::Minimize
            };
            objectives.len()
        ],
        // Mark candidates with an invalid or non-finite objective as infeasible so
        // they rank behind finite candidates, matching the GA/CMA-ES rank-last rule.
        constraints: vec![evolution_search::Constraint {
            relation: evolution_search::Relation::AtMost,
            target: 0.,
            tolerance: 0.,
            scale: 1.,
        }],
        population: setup.population,
        generations: setup.generations,
        evaluation_budget: setup.population * setup.generations,
        seed: setup.seed,
        time_limit: None,
        convergence: None,
    };
    let halt = std::sync::atomic::AtomicBool::new(false);
    let report = evolution_search::search(
        &config,
        &|| halt.load(std::sync::atomic::Ordering::Relaxed),
        |genes, _stop| {
            if budget.check().is_err() {
                halt.store(true, std::sync::atomic::Ordering::Relaxed);
                return Err("評価を停止しました。".into());
            }
            let mut vars = [0.; 4];
            for (slot, &gene) in vars.iter_mut().zip(genes) {
                *slot = gene;
            }
            let mut values = Vec::with_capacity(objectives.len());
            let mut invalid = false;
            for f in objectives {
                match f.eval(vars) {
                    Ok(value) if value.is_finite() => values.push(value),
                    _ => {
                        invalid = true;
                        values.push(0.);
                    }
                }
            }
            if budget.check().is_err() {
                halt.store(true, std::sync::atomic::Ordering::Relaxed);
                return Err("評価を停止しました。".into());
            }
            Ok(evolution_search::Observation {
                objectives: values,
                constraints: vec![if invalid { 1. } else { 0. }],
            })
        },
    )?;
    budget.check()?;
    if report.pareto_front.is_empty() {
        return Err("評価値が有限の解が見つかりませんでした。".into());
    }
    Ok(report.pareto_front.into_iter().map(|c| c.genes).collect())
}

/// Expression lines of the evolution node: one objective per non-empty line.
fn objective_lines(script: &str) -> Result<Vec<expr::Expr>, String> {
    let lines: Vec<&str> = script
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() || lines.len() > 8 {
        return Err("NSGA-II の目的式は1〜8行で入力してください。".into());
    }
    lines.into_iter().map(expr::parse).collect()
}

fn pareto(inputs: &[Tree], budget: &Budget<'_>) -> Result<Tree, String> {
    let a = inputs.first().ok_or("目的 A がありません。")?;
    let b = inputs.get(1).ok_or("目的 B がありません。")?;
    if a.branches.len() != 1 || b.branches.len() != 1 {
        return Err("Pareto 探索は同じ単一枝の2リストを必要とします。".into());
    }
    let (path, av) = a.branches.iter().next().ok_or("目的 A がありません。")?;
    let (bp, bv) = b.branches.iter().next().ok_or("目的 B がありません。")?;
    if path != bp || av.len() != bv.len() || av.len() > MAX_ITEMS {
        return Err("2つの目的リストの枝と個数を揃えてください。".into());
    }
    let mut pairs = Vec::with_capacity(av.len());
    for (index, (a, b)) in av.iter().zip(bv).enumerate() {
        budget.check()?;
        let x = a.number()?;
        let y = b.number()?;
        pairs.push((
            if x == 0. { 0. } else { x },
            if y == 0. { 0. } else { y },
            index,
        ));
    }
    // O(n log n) sweep. Equal objective vectors are all retained.
    pairs.sort_unstable_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    budget.check()?;
    let mut keep = Vec::new();
    let mut best_y = f64::INFINITY;
    let mut pos = 0;
    while pos < pairs.len() {
        budget.check()?;
        let (x, y, _) = pairs[pos];
        let mut end = pos;
        while end < pairs.len() && pairs[end].0 == x {
            budget.check()?;
            if y < best_y && pairs[end].1 == y {
                keep.push(pairs[end].2);
            }
            end += 1;
        }
        best_y = best_y.min(y);
        pos = end;
    }
    keep.sort_unstable();
    budget.check()?;
    Ok(Tree {
        branches: BTreeMap::from([(
            path.clone(),
            keep.into_iter().map(|v| Value::Number(v as f64)).collect(),
        )]),
    })
}

pub(crate) fn run(node: &Node, inputs: &[Tree], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let limit_index = if node.kind == K::OptEvolution {
        // `method` was appended after `time_ms`; keep the legacy limit index.
        6
    } else {
        inputs.len().checked_sub(1).ok_or("入力なし")?
    };
    let limit = scalar(inputs, limit_index)?;
    if !(1. ..=2000.).contains(&limit) || limit.fract() != 0. {
        return Err("時間上限が無効です。".into());
    }
    let budget = Budget {
        deadline: Instant::now() + Duration::from_millis(limit as u64),
        cancel,
    };
    budget.check()?;
    if node.kind == K::OptParetoIndices {
        return pareto(inputs, &budget);
    }
    if node.kind == K::OptEvolution {
        let method = evolution_method(inputs)?;
        if method == 2 {
            let objectives = objective_lines(&node.script)?;
            let setup = evolution_setup(inputs)?;
            let front = nsga2(&setup, &objectives, &budget)?;
            budget.check()?;
            let branches = front
                .into_iter()
                .enumerate()
                .map(|(index, genes)| {
                    (
                        vec![index as u32],
                        genes.into_iter().map(Value::Number).collect(),
                    )
                })
                .collect();
            return Ok(Tree { branches });
        }
        let f = expr::parse(&node.script)?;
        let genes = match method {
            1 => cma_es(&evolution_setup(inputs)?, &f, &budget)?,
            _ => evolve(inputs, &f, &budget)?,
        };
        budget.check()?;
        return Ok(list_tree(genes));
    }
    let f = expr::parse(&node.script)?;
    if node.kind == K::IterationHistory {
        let values = history(&f, &budget, scalar(inputs, 0)?, steps(inputs, 1)?)?;
        budget.check()?;
        return Ok(list_tree(values));
    }
    let value = match node.kind {
        K::OptGridSearch => {
            let (lo, hi) = bounds(inputs)?;
            grid(&f, &budget, lo, hi, steps(inputs, 2)?)?
        }
        K::OptGradientDescent => gradient(
            &f,
            &budget,
            bounds(inputs)?,
            scalar(inputs, 2)?,
            scalar(inputs, 3)?,
            scalar(inputs, 4)?,
            steps(inputs, 5)?,
        )?,
        K::OptAnnealing => anneal(
            &f,
            &budget,
            bounds(inputs)?,
            scalar(inputs, 2)?,
            scalar(inputs, 3)?,
            scalar(inputs, 4)? as u64,
            steps(inputs, 5)?,
        )?,
        K::IterationRepeat => repeat(&f, &budget, scalar(inputs, 0)?, steps(inputs, 1)?, None)?,
        K::IterationUntil => repeat(
            &f,
            &budget,
            scalar(inputs, 0)?,
            steps(inputs, 2)?,
            Some(scalar(inputs, 1)?),
        )?,
        _ => return Err("最適化ノードではありません。".into()),
    };
    budget.check()?;
    Ok(Tree::single(Value::Number(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_and_cancelled_budgets_fail() {
        let expired = Budget {
            deadline: Instant::now(),
            cancel: &|| false,
        };
        assert_eq!(expired.check().unwrap_err(), TIMEOUT_ERROR);
        let cancelled = Budget {
            deadline: Instant::now() + Duration::from_secs(1),
            cancel: &|| true,
        };
        assert!(cancelled.check().is_err());
    }

    fn open_budget() -> Budget<'static> {
        Budget {
            deadline: Instant::now() + Duration::from_secs(30),
            cancel: &|| false,
        }
    }

    #[test]
    fn history_lists_the_start_and_every_step() {
        let f = expr::parse("x + 1").unwrap();
        assert_eq!(
            history(&f, &open_budget(), 0., 3).unwrap(),
            vec![0., 1., 2., 3.]
        );
    }

    #[test]
    fn evolution_is_reproducible_for_a_seed_and_reaches_the_minimum() {
        let f = expr::parse("(x - 3)^2 + (y + 1)^2").unwrap();
        let list = |v: &[f64]| Tree {
            branches: BTreeMap::from([(vec![0], v.iter().map(|&x| Value::Number(x)).collect())]),
        };
        let inputs = vec![
            list(&[-10., -10.]),
            list(&[10., 10.]),
            Tree::single(Value::Number(24.)),
            Tree::single(Value::Number(60.)),
            Tree::single(Value::Number(7.)),
            Tree::single(Value::Number(0.)),
            Tree::single(Value::Number(250.)),
        ];
        let first = evolve(&inputs, &f, &open_budget()).unwrap();
        let second = evolve(&inputs, &f, &open_budget()).unwrap();
        assert_eq!(first, second);
        assert!((first[0] - 3.).abs() < 1., "{first:?}");
        assert!((first[1] + 1.).abs() < 1., "{first:?}");
    }

    #[test]
    fn evolution_rejects_too_many_genes() {
        let f = expr::parse("x").unwrap();
        let list = |n: usize| Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Number(0.); n])]),
        };
        let mut inputs = vec![list(5), list(5)];
        inputs.extend((0..5).map(|_| Tree::single(Value::Number(1.))));
        assert!(evolve(&inputs, &f, &open_budget()).is_err());
    }

    fn list(values: &[f64]) -> Tree {
        Tree {
            branches: BTreeMap::from([(
                vec![0],
                values.iter().map(|&x| Value::Number(x)).collect(),
            )]),
        }
    }

    fn evolution_run_inputs(method: f64, limit: f64) -> Vec<Tree> {
        vec![
            list(&[-10., -10.]),
            list(&[10., 10.]),
            Tree::single(Value::Number(24.)),
            Tree::single(Value::Number(40.)),
            Tree::single(Value::Number(7.)),
            Tree::single(Value::Number(0.)),
            Tree::single(Value::Number(limit)),
            Tree::single(Value::Number(method)),
        ]
    }

    fn evolution_node(script: &str) -> (crate::model::Graph, crate::model::NodeId) {
        let mut graph = crate::model::Graph::default();
        let id = graph.add(K::OptEvolution, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = script.into();
        (graph, id)
    }

    #[test]
    fn run_reads_legacy_limit_before_the_appended_method_port() {
        let (graph, id) = evolution_node("(x - 3)^2 + (y + 1)^2");
        let out = run(
            graph.node(id).unwrap(),
            &evolution_run_inputs(0., 2000.),
            &|| false,
        )
        .unwrap();
        assert_eq!(out.item_count(), 2);
        assert_eq!(out.branches.len(), 1);
    }

    #[test]
    fn run_dispatches_cma_es_and_nsga2_without_changing_legacy_limit_wiring() {
        let (graph, id) = evolution_node("(x - 3)^2 + (y + 1)^2");
        let cma = run(
            graph.node(id).unwrap(),
            &evolution_run_inputs(1., 2000.),
            &|| false,
        )
        .unwrap();
        assert_eq!(cma.item_count(), 2);

        let (graph, id) = evolution_node("(x - 1)^2 + y^2\n(x - 3)^2 + y^2");
        let nsga = run(
            graph.node(id).unwrap(),
            &evolution_run_inputs(2., 2000.),
            &|| false,
        )
        .unwrap();
        assert!(!nsga.branches.is_empty());
        assert!(nsga.item_count() >= 1);
    }

    #[test]
    fn invalid_evolution_method_is_rejected() {
        let (graph, id) = evolution_node("(x - 3)^2 + (y + 1)^2");
        assert!(
            run(
                graph.node(id).unwrap(),
                &evolution_run_inputs(3., 2000.),
                &|| false,
            )
            .is_err()
        );
    }

    fn setup(lower: &[f64], upper: &[f64], population: usize, seed: u64) -> EvolutionSetup {
        EvolutionSetup {
            bounds: lower.iter().zip(upper).map(|(&lo, &hi)| (lo, hi)).collect(),
            population,
            generations: 200,
            seed,
            maximize: false,
        }
    }

    #[test]
    fn cma_es_converges_on_sphere_and_rosenbrock() {
        let sphere = expr::parse("(x - 3)^2 + (y + 1)^2").unwrap();
        let genes = cma_es(
            &setup(&[-10., -10.], &[10., 10.], 24, 7),
            &sphere,
            &open_budget(),
        )
        .unwrap();
        assert!((genes[0] - 3.).abs() < 1e-3, "{genes:?}");
        assert!((genes[1] + 1.).abs() < 1e-3, "{genes:?}");

        let rosenbrock = expr::parse("(1 - x)^2 + 100 * (y - x^2)^2").unwrap();
        let genes = cma_es(
            &setup(&[-2., -2.], &[2., 2.], 24, 7),
            &rosenbrock,
            &open_budget(),
        )
        .unwrap();
        assert!((genes[0] - 1.).abs() < 0.05, "{genes:?}");
        assert!((genes[1] - 1.).abs() < 0.1, "{genes:?}");
    }

    #[test]
    fn covariance_repair_keeps_symmetry_spd_and_recovers_nonfinite() {
        let mut asymmetric_indefinite = vec![vec![4., 10.], vec![0., 4.]];
        assert!(repair_covariance(
            &mut asymmetric_indefinite,
            COVARIANCE_FLOOR
        ));
        assert_eq!(asymmetric_indefinite[0][1], asymmetric_indefinite[1][0]);
        assert!(
            asymmetric_indefinite
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        let (values, _) = eigen_symmetric(&asymmetric_indefinite);
        assert!(
            values.iter().all(|&value| value >= COVARIANCE_FLOOR * 0.5),
            "{values:?}"
        );

        let mut broken = vec![vec![f64::NAN, 1.], vec![1., f64::INFINITY]];
        assert!(!repair_covariance(&mut broken, COVARIANCE_FLOOR));
        let (values, _) = eigen_symmetric(&broken);
        assert!(
            values.iter().all(|&value| (value - 1.).abs() < 1e-12),
            "{values:?}"
        );
        assert_eq!(broken[0][1], 0.);
        assert_eq!(broken[1][0], 0.);
    }

    #[test]
    fn covariance_repair_resets_when_high_condition_rounding_loses_the_floor() {
        let mut singular_high_condition = vec![vec![1e8, 1e8], vec![1e8, 1e8]];
        assert!(!repair_covariance(
            &mut singular_high_condition,
            COVARIANCE_FLOOR
        ));
        assert_eq!(singular_high_condition, vec![vec![1., 0.], vec![0., 1.]]);

        let mut jacobi_nonconvergent = vec![vec![1e200, 1e150], vec![1e150, 1e100]];
        assert!(!repair_covariance(
            &mut jacobi_nonconvergent,
            COVARIANCE_FLOOR
        ));
        assert_eq!(jacobi_nonconvergent, vec![vec![1., 0.], vec![0., 1.]]);
    }

    #[test]
    fn cma_es_covariance_reset_clears_path_state_and_uses_zero_p_s_norm_for_sigma() {
        let mut cov = vec![vec![f64::NAN, 0.], vec![0., 1.]];
        let mut p_c = vec![1., -2.];
        let mut p_s = vec![3., -4.];
        let mut p_s_norm = f64::NAN;
        let mut sigma = 2.;
        let (c_s, d_s, chi) = (0.5, 1.5, 1.0);
        assert!(finalize_cma_generation(
            &mut cov,
            &mut p_c,
            &mut p_s,
            &mut p_s_norm,
            &mut sigma,
            c_s,
            d_s,
            chi,
            COVARIANCE_FLOOR,
            4.,
        ));
        assert_eq!(cov, vec![vec![1., 0.], vec![0., 1.]]);
        assert_eq!(p_c, vec![0., 0.]);
        assert_eq!(p_s, vec![0., 0.]);
        assert_eq!(p_s_norm, 0.);
        let expected = 2. * (-c_s / d_s).exp();
        assert!(sigma.is_finite());
        assert!(
            (sigma - expected).abs() <= expected * 1e-12,
            "{sigma} vs {expected}"
        );
    }

    #[test]
    fn cma_es_fewer_finite_elites_than_mu_exclude_invalid_samples() {
        let samples = vec![
            (0.0, vec![1.0, -1.0], vec![1.0, 2.0]),
            (f64::INFINITY, vec![1e6, -1e6], vec![1e6, -1e6]),
            (f64::INFINITY, vec![-1e6, 1e6], vec![-1e6, 1e6]),
        ];
        let elite_indices = finite_elite_indices(&samples, 3);
        assert_eq!(elite_indices, vec![0]);
        let active_weights = normalized_elite_weights(&[0.5, 0.3, 0.2], elite_indices.len());
        assert_eq!(active_weights, vec![1.0]);
        let (mean, y_w) = recombine_cma_elites(&samples, &elite_indices, &active_weights, 2);
        assert_eq!(mean, vec![1.0, -1.0]);
        assert_eq!(y_w, vec![1.0, 2.0]);
        let mut cov = vec![vec![0.0, 0.0], vec![0.0, 0.0]];
        update_cma_covariance(
            &mut cov,
            &samples,
            &elite_indices,
            &active_weights,
            &[0.0, 0.0],
            1.0,
            0.0,
            0.5,
        );
        assert_eq!(cov, vec![vec![0.5, 1.0], vec![1.0, 2.0]]);
    }

    #[test]
    fn invalid_objective_candidates_rank_last_across_evolution_methods() {
        let f = expr::parse("sqrt(x)").unwrap();
        let s = EvolutionSetup {
            bounds: vec![(-4., 4.)],
            population: 16,
            generations: 12,
            seed: 7,
            maximize: false,
        };
        let inputs = vec![
            list(&[-4.]),
            list(&[4.]),
            Tree::single(Value::Number(16.)),
            Tree::single(Value::Number(12.)),
            Tree::single(Value::Number(7.)),
            Tree::single(Value::Number(0.)),
            Tree::single(Value::Number(250.)),
        ];
        let ga = evolve(&inputs, &f, &open_budget()).unwrap();
        let cma = cma_es(&s, &f, &open_budget()).unwrap();
        let objectives = objective_lines("sqrt(x)").unwrap();
        let nsga = nsga2(&s, &objectives, &open_budget()).unwrap();
        assert_eq!(ga.len(), 1);
        assert_eq!(cma.len(), 1);
        assert!(!nsga.is_empty());
        for genes in [&ga, &cma].into_iter().chain(nsga.iter()) {
            assert!(genes.iter().all(|value| value.is_finite()), "{genes:?}");
            assert!(genes[0] >= 0., "{genes:?}");
        }
    }

    #[test]
    fn all_invalid_evaluations_fail_consistently_across_evolution_methods() {
        let f = expr::parse("sqrt(x)").unwrap();
        let s = EvolutionSetup {
            bounds: vec![(-4., -1.)],
            population: 8,
            generations: 4,
            seed: 3,
            maximize: false,
        };
        let inputs = vec![
            list(&[-4.]),
            list(&[-1.]),
            Tree::single(Value::Number(8.)),
            Tree::single(Value::Number(4.)),
            Tree::single(Value::Number(3.)),
            Tree::single(Value::Number(0.)),
            Tree::single(Value::Number(250.)),
        ];
        let message = "評価値が有限の解が見つかりませんでした。";
        assert_eq!(evolve(&inputs, &f, &open_budget()).unwrap_err(), message);
        assert_eq!(cma_es(&s, &f, &open_budget()).unwrap_err(), message);
        let objectives = objective_lines("sqrt(x)").unwrap();
        assert_eq!(nsga2(&s, &objectives, &open_budget()).unwrap_err(), message);
    }

    #[test]
    fn cma_es_and_nsga2_are_reproducible_for_a_seed() {
        let f = expr::parse("(x - 0.5)^2 + y^2").unwrap();
        let s = setup(&[-4., -4.], &[4., 4.], 16, 11);
        assert_eq!(
            cma_es(&s, &f, &open_budget()).unwrap(),
            cma_es(&s, &f, &open_budget()).unwrap()
        );
        let objectives = objective_lines("(x - 1)^2 + y^2\n(x - 3)^2 + y^2").unwrap();
        let a = nsga2(&s, &objectives, &open_budget()).unwrap();
        let b = nsga2(&s, &objectives, &open_budget()).unwrap();
        assert_eq!(a, b);
        let other = nsga2(
            &setup(&[-4., -4.], &[4., 4.], 16, 12),
            &objectives,
            &open_budget(),
        )
        .unwrap();
        assert_ne!(a, other);
    }

    #[test]
    fn nsga2_front_spans_the_trade_off_between_two_objectives() {
        let objectives = objective_lines("(x - 1)^2 + y^2\n(x - 3)^2 + y^2").unwrap();
        let front = nsga2(
            &setup(&[-4., -4.], &[4., 4.], 32, 5),
            &objectives,
            &open_budget(),
        )
        .unwrap();
        assert!(front.len() >= 2, "{front:?}");
        let xs: Vec<f64> = front.iter().map(|g| g[0]).collect();
        let (lo, hi) = xs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &x| {
                (l.min(x), h.max(x))
            });
        assert!(lo < 1.5 && hi > 2.5, "{front:?}");
    }

    #[test]
    fn expired_budget_stops_cma_es_and_nsga2_without_partial_success() {
        let expired = Budget {
            deadline: Instant::now(),
            cancel: &|| false,
        };
        let f = expr::parse("(x - 1)^2 + y^2 + z^2 + w^2").unwrap();
        let cma = cma_es(&setup(&[-4.; 4], &[4.; 4], 64, 7), &f, &expired);
        assert_eq!(cma.unwrap_err(), TIMEOUT_ERROR);

        let objectives = objective_lines("x\ny\nz\nw\nx+y\nx+z\ny+w\nz+w").unwrap();
        let nsga = nsga2(&setup(&[-4.; 4], &[4.; 4], 64, 7), &objectives, &expired);
        assert_eq!(nsga.unwrap_err(), TIMEOUT_ERROR);
    }

    #[test]
    fn counter_cancellation_stops_max_setting_cma_es_and_nsga2_without_partial_success() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let cma_checks = AtomicUsize::new(0);
        let cma_cancel = || cma_checks.fetch_add(1, Ordering::Relaxed) >= 30;
        let cma_budget = Budget {
            deadline: Instant::now() + Duration::from_secs(30),
            cancel: &cma_cancel,
        };
        let f = expr::parse("(x - 1)^2 + y^2 + z^2 + w^2").unwrap();
        assert!(cma_es(&setup(&[-4.; 4], &[4.; 4], 64, 7), &f, &cma_budget).is_err());
        assert!(cma_checks.load(Ordering::Relaxed) >= 30);

        let nsga_checks = AtomicUsize::new(0);
        let nsga_cancel = || nsga_checks.fetch_add(1, Ordering::Relaxed) >= 30;
        let nsga_budget = Budget {
            deadline: Instant::now() + Duration::from_secs(30),
            cancel: &nsga_cancel,
        };
        let objectives = objective_lines("x\ny\nz\nw\nx+y\nx+z\ny+w\nz+w").unwrap();
        assert!(
            nsga2(
                &setup(&[-4.; 4], &[4.; 4], 64, 7),
                &objectives,
                &nsga_budget
            )
            .is_err()
        );
        assert!(nsga_checks.load(Ordering::Relaxed) >= 30);
    }

    #[test]
    fn evolution_method_and_objective_lines_are_checked() {
        assert_eq!(
            evolution_method(&evolution_run_inputs(0., 250.)).unwrap(),
            0
        );
        assert_eq!(
            evolution_method(&evolution_run_inputs(1., 250.)).unwrap(),
            1
        );
        assert_eq!(
            evolution_method(&evolution_run_inputs(2., 250.)).unwrap(),
            2
        );
        assert!(evolution_method(&evolution_run_inputs(3., 250.)).is_err());
        assert!(objective_lines("").is_err());
        assert!(objective_lines("x\ny\nz\nx\ny\nz\nx\ny\nz").is_err());
        assert_eq!(objective_lines("x").unwrap().len(), 1);
        assert_eq!(objective_lines("(x - 1)^2\n(x - 3)^2").unwrap().len(), 2);
    }

    #[test]
    fn editor_method_prefers_a_wired_value_and_falls_back_to_the_parameter() {
        let mut graph = crate::model::Graph::default();
        let method = graph.add(K::Number, [0., 0.]).unwrap();
        let evolution = graph.add(K::OptEvolution, [300., 0.]).unwrap();
        graph.connect(method, evolution, "method").unwrap();
        let evaluation = crate::engine::Evaluation {
            outputs: crate::engine::Outputs::from([(method, Ok(Tree::single(Value::Number(2.))))]),
            node_timings: Default::default(),
            computed: 0,
            cached: 0,
            elapsed_ms: 0.,
            cancelled: false,
        };
        assert_eq!(
            evolution_editor_method(graph.node(evolution).unwrap(), Some(&evaluation)),
            2.
        );
        let mut unwired = graph.node(evolution).unwrap().clone();
        unwired.inputs.remove("method");
        unwired.params.insert("method".into(), 1.);
        assert_eq!(evolution_editor_method(&unwired, None), 1.);
        assert_eq!(evolution_editor_method(&unwired, Some(&evaluation)), 1.);
    }
}
