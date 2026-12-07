//! Bounded, independent scalar optimization and iteration. No new dependencies.
//! A loop is local to one node; graph edges remain acyclic and evaluations are pure.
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
            "下限・上限（遺伝子ごと1〜4個）を遺伝的アルゴリズムで探索し、式 f(x,y,z,w) の最良の遺伝子を一覧で返します。乱数シードで再現できます。",
            "evolution solver genetic algorithm galapagos optimization 進化 遺伝的 最適化",
            [
                g("lower", "下限（遺伝子ごと）", DataType::Number),
                g("upper", "上限（遺伝子ごと）", DataType::Number),
                POPULATION,
                GENERATIONS,
                SEED,
                MAXIMIZE,
                LIMIT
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
    let lower = numbers(inputs, 0)?;
    let upper = numbers(inputs, 1)?;
    let dims = lower.len();
    if dims == 0 || dims > MAX_GENES || dims != upper.len() {
        return Err("遺伝子は1〜4個で、下限と上限の個数を揃えてください。".into());
    }
    let bounds: Vec<(f64, f64)> = lower.into_iter().zip(upper).collect();
    if bounds
        .iter()
        .any(|&(lo, hi)| !lo.is_finite() || !hi.is_finite() || lo > hi)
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
    let score_of = |genes: &[f64]| -> Result<f64, String> {
        budget.check()?;
        let mut vars = [0.; 4];
        for (slot, &gene) in vars.iter_mut().zip(genes) {
            *slot = gene;
        }
        let raw = f.eval(vars)?;
        budget.check()?;
        if !raw.is_finite() {
            return Ok(f64::INFINITY);
        }
        Ok(if maximize { -raw } else { raw })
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
        let mut scores = Vec::with_capacity(population);
        for genes in &pop {
            let score = score_of(genes)?;
            if score < best {
                best = score;
                best_genes = genes.clone();
            }
            scores.push(score);
        }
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
    let limit = scalar(inputs, inputs.len().checked_sub(1).ok_or("入力なし")?)?;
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
    let f = expr::parse(&node.script)?;
    if node.kind == K::IterationHistory {
        let values = history(&f, &budget, scalar(inputs, 0)?, steps(inputs, 1)?)?;
        budget.check()?;
        return Ok(list_tree(values));
    }
    if node.kind == K::OptEvolution {
        let genes = evolve(inputs, &f, &budget)?;
        budget.check()?;
        return Ok(list_tree(genes));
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
        K::IterationUntil => {
            let tolerance = scalar(inputs, 1)?;
            if tolerance < 0. {
                return Err("収束許容差は 0 以上にしてください。".into());
            }
            repeat(
                &f,
                &budget,
                scalar(inputs, 0)?,
                steps(inputs, 2)?,
                Some(tolerance),
            )?
        }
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
    fn conditional_iteration_is_bounded_and_deterministic() {
        let f = expr::parse("if(lt(y,3),x+10,x+5)").unwrap();
        let expected = vec![0., 10., 20., 30., 35., 40., 45.];
        assert_eq!(history(&f, &open_budget(), 0., 6).unwrap(), expected);
        assert_eq!(history(&f, &open_budget(), 0., 6).unwrap(), expected);
        assert_eq!(repeat(&f, &open_budget(), 0., 6, None).unwrap(), 45.);

        let stop = expr::parse("if(lt(x,3),x+1,x)").unwrap();
        assert_eq!(repeat(&stop, &open_budget(), 0., 4, Some(0.)).unwrap(), 3.);
        assert!(repeat(&stop, &open_budget(), 0., 3, Some(0.)).is_err());
        for invalid in [0., -1., 1.5, 4097., f64::NAN, f64::INFINITY] {
            assert!(steps(&[Tree::single(Value::Number(invalid))], 0).is_err());
        }
        assert_eq!(
            steps(&[Tree::single(Value::Number(4096.))], 0).unwrap(),
            MAX_STEPS
        );
    }

    #[test]
    fn conditional_iteration_checks_cancel_timeout_and_selected_errors() {
        use std::cell::Cell;

        let f = expr::parse("if(eq(y,2),1/0,x+1)").unwrap();
        assert_eq!(
            history(&f, &open_budget(), 0., 2).unwrap(),
            vec![0., 1., 2.]
        );
        let error = history(&f, &open_budget(), 0., 3).unwrap_err();
        assert!(error.contains("ゼロで割っています"));

        let checks = Cell::new(0);
        let cancel = || {
            checks.set(checks.get() + 1);
            checks.get() >= 3
        };
        let budget = Budget {
            deadline: Instant::now() + Duration::from_secs(30),
            cancel: &cancel,
        };
        assert!(history(&f, &budget, 0., 6).is_err());
        assert_eq!(checks.get(), 3);

        let expired = Budget {
            deadline: Instant::now(),
            cancel: &|| false,
        };
        assert_eq!(history(&f, &expired, 0., 6).unwrap_err(), TIMEOUT_ERROR);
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
}
