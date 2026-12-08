//! Bounded, linear dimensional tolerance analysis. No manufacturing certification.
//! All outputs are millimetres, independent of drawing scale and geometry error.
//! RSS is an engineering estimate of deviation limits, not a probability bound.
use serde::{Deserialize, Serialize};

pub const MAX_TERMS: usize = 256;
pub const MAX_SAMPLES: usize = 100_000;
pub const MAX_SAMPLE_WORK: usize = 5_000_000;
const MAX_MM: f64 = 1e12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    Mm,
    Cm,
    M,
    Inch,
}

impl Unit {
    pub fn millimetres(self, value: f64) -> Result<f64, &'static str> {
        let factor = match self {
            Self::Mm => 1.0,
            Self::Cm => 10.0,
            Self::M => 1000.0,
            Self::Inch => 25.4,
        };
        let mm = value * factor;
        if !mm.is_finite() || mm.abs() > MAX_MM {
            return Err("寸法が有限範囲を超えています。");
        }
        Ok(mm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Distribution {
    Unspecified,
    Uniform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dependence {
    Unspecified,
    Independent,
    Correlated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Add,
    Subtract,
}

/// Lower/upper are signed deviations from nominal (not absolute sizes).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    pub nominal: f64,
    pub lower: f64,
    pub upper: f64,
    pub unit: Unit,
    pub distribution: Distribution,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Term {
    pub dimension: Dimension,
    pub direction: Direction,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Interval {
    pub nominal_mm: f64,
    pub lower_deviation_mm: f64,
    pub upper_deviation_mm: f64,
    pub min_mm: f64,
    pub max_mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Stack {
    pub worst_case: Interval,
    pub rss: Option<Interval>,
    pub dependence: Dependence,
    pub all_distributions_specified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum FitKind {
    Clearance,
    Interference,
    TransitionOrLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Fit {
    pub clearance: Stack,
    pub kind: FitKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Simulation {
    pub seed: u64,
    pub samples: usize,
    pub nominal_mm: f64,
    pub mean_deviation_mm: f64,
    pub population_stddev_mm: f64,
    pub min_deviation_mm: f64,
    pub max_deviation_mm: f64,
}

/// Normalize each term separately; accumulate deviations separately from
/// nominal values to avoid subtracting nearly equal absolute dimensions.
fn normalize(term: &Term) -> Result<(f64, f64, f64), &'static str> {
    let d = term.dimension;
    if d.lower > 0.0 || d.upper < 0.0 {
        return Err("下側偏差は非正、上側偏差は非負で指定してください。");
    }
    let n = d.unit.millimetres(d.nominal)?;
    let lo = d.unit.millimetres(d.lower)?;
    let hi = d.unit.millimetres(d.upper)?;
    match term.direction {
        Direction::Add => Ok((n, lo, hi)),
        Direction::Subtract => Ok((-n, -hi, -lo)),
    }
}

fn normalized(terms: &[Term]) -> Result<Vec<(f64, f64, f64)>, &'static str> {
    if terms.is_empty() || terms.len() > MAX_TERMS {
        return Err("寸法チェーンの要素数が範囲外です。");
    }
    terms.iter().map(normalize).collect()
}

/// Neumaier compensation preserves small terms during nominal cancellation.
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut correction) = (0.0_f64, 0.0);
    for value in values {
        let next = total + value;
        correction += if total.abs() >= value.abs() {
            (total - next) + value
        } else {
            (value - next) + total
        };
        total = next;
    }
    total + correction
}

fn interval(nominal: f64, lo: f64, hi: f64) -> Result<Interval, &'static str> {
    let min = nominal + lo;
    let max = nominal + hi;
    if !min.is_finite()
        || !max.is_finite()
        || (lo < 0.0 && min == nominal)
        || (hi > 0.0 && max == nominal)
    {
        return Err("絶対寸法で公差を表現できません。");
    }
    Ok(Interval {
        nominal_mm: nominal,
        lower_deviation_mm: lo,
        upper_deviation_mm: hi,
        min_mm: min,
        max_mm: max,
    })
}

/// Worst case is available without a statistical assumption. RSS requires
/// explicit independent terms and uses separate lower/upper deviation norms.
pub fn analyze(terms: &[Term], dependence: Dependence) -> Result<Stack, &'static str> {
    let values = normalized(terms)?;
    let nominal = sum(values.iter().map(|v| v.0));
    let lo = sum(values.iter().map(|v| v.1));
    let hi = sum(values.iter().map(|v| v.2));
    let worst_case = interval(nominal, lo, hi)?;
    let rss = if dependence == Dependence::Independent {
        let lower = sum(values.iter().map(|v| v.1 * v.1)).sqrt();
        let upper = sum(values.iter().map(|v| v.2 * v.2)).sqrt();
        Some(interval(nominal, -lower, upper)?)
    } else {
        None
    };
    Ok(Stack {
        worst_case,
        rss,
        dependence,
        all_distributions_specified: terms
            .iter()
            .all(|t| t.dimension.distribution != Distribution::Unspecified),
    })
}

/// Hole minus shaft, using explicit dimensional limits, not an ISO fit table.
pub fn fit(
    hole: Dimension,
    shaft: Dimension,
    dependence: Dependence,
) -> Result<Fit, &'static str> {
    for d in [hole, shaft] {
        let (n, lo, _) = normalize(&Term {
            dimension: d,
            direction: Direction::Add,
        })?;
        if n <= 0.0 || n + lo <= 0.0 {
            return Err("穴・軸の最小直径は正である必要があります。");
        }
    }
    let clearance = analyze(
        &[
            Term {
                dimension: hole,
                direction: Direction::Add,
            },
            Term {
                dimension: shaft,
                direction: Direction::Subtract,
            },
        ],
        dependence,
    )?;
    let limits = clearance.worst_case;
    let kind = if limits.min_mm > 0.0 {
        FitKind::Clearance
    } else if limits.max_mm < 0.0 {
        FitKind::Interference
    } else {
        FitKind::TransitionOrLine
    };
    Ok(Fit { clearance, kind })
}

/// SplitMix64, fixed algorithm and top 53 bits mapped to [0, 1).
fn uniform(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^= z >> 31;
    ((z >> 11) as f64) * (1.0 / 9007199254740992.0)
}

/// Independent, bounded uniform deviations only. Repeated references must
/// be represented as one correlated variable; this API does not model them.
/// Population variance of simulated samples, not a yield or safety guarantee.
pub fn monte_carlo(
    terms: &[Term],
    dependence: Dependence,
    samples: usize,
    seed: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Simulation, &'static str> {
    if dependence != Dependence::Independent {
        return Err("Monte Carlo には独立性の明示が必要です。");
    }
    if samples == 0
        || samples > MAX_SAMPLES
        || terms.len().saturating_mul(samples) > MAX_SAMPLE_WORK
    {
        return Err("サンプル数または計算量が上限を超えています。");
    }
    let values = normalized(terms)?;
    if terms.iter().any(|t| {
        t.dimension.distribution == Distribution::Unspecified
            && (t.dimension.lower != 0.0 || t.dimension.upper != 0.0)
    }) {
        return Err("非ゼロ公差の分布を明示してください。");
    }
    let nominal = sum(values.iter().map(|v| v.0));
    let mut state = seed;
    let (mut mean, mut m2) = (0.0, 0.0);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in 0..samples {
        if cancelled() {
            return Err("公差解析を取り消しました。");
        }
        let x = sum(values.iter().map(|&(_, lo, hi)| {
            let u = uniform(&mut state);
            lo + (hi - lo) * u
        }));
        min = min.min(x);
        max = max.max(x);
        let delta = x - mean;
        mean += delta / (i + 1) as f64;
        m2 += delta * (x - mean);
    }
    Ok(Simulation {
        seed,
        samples,
        nominal_mm: nominal,
        mean_deviation_mm: mean,
        population_stddev_mm: (m2 / samples as f64).max(0.0).sqrt(),
        min_deviation_mm: min,
        max_deviation_mm: max,
    })
}
