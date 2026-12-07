//! Scalar-reference parity and opt-in timing for Maths list kernels.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use nodes::{
    gh_maths, math_nodes,
    model::{MAX_ITEMS, NodeKind as K, Value},
};
use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

fn numbers(data: &[f64]) -> Vec<Value> {
    data.iter().copied().map(Value::Number).collect()
}

// Preserve the pre-optimization evaluation order, input conversion,
// intermediate allocation, and final result validation.
fn reference(
    kind: K,
    input: &[Value],
    strength: f64,
    rounds: usize,
    lock: bool,
) -> Result<Vec<Value>, String> {
    let mut v: Vec<f64> = input.iter().map(Value::number).collect::<Result<_, _>>()?;
    let out = match kind {
        K::MathMassAddition | K::MathMassMultiplication => {
            let mut total = if kind == K::MathMassAddition { 0. } else { 1. };
            let mut out = Vec::with_capacity(v.len());
            for x in v {
                total = if kind == K::MathMassAddition {
                    total + x
                } else {
                    total * x
                };
                out.push(total);
            }
            out
        }
        K::MathRelativeDifferences => v.windows(2).map(|w| w[1] - w[0]).collect(),
        K::MathBounds if v.is_empty() => Vec::new(),
        K::MathBounds => {
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            vec![lo, hi]
        }
        K::MathBlur => {
            let count = v.len();
            for _ in 0..rounds {
                let old = v.clone();
                for (k, slot) in v.iter_mut().enumerate() {
                    if lock && (k == 0 || k + 1 == count) {
                        continue;
                    }
                    let mut sum = 0.;
                    let mut neighbours = 0.;
                    if k > 0 {
                        sum += old[k - 1];
                        neighbours += 1.;
                    }
                    if k + 1 < count {
                        sum += old[k + 1];
                        neighbours += 1.;
                    }
                    if neighbours > 0. {
                        *slot = old[k] * (1. - strength) + strength * sum / neighbours;
                    }
                }
            }
            v
        }
        _ => unreachable!("unsupported reference kind"),
    };
    if out.len() > MAX_ITEMS {
        return Err("結果の個数が上限を超えました。".into());
    }
    if out.iter().any(|v| !v.is_finite()) {
        return Err("計算結果が大きすぎます。".into());
    }
    Ok(out.into_iter().map(Value::Number).collect())
}

fn actual(
    kind: K,
    input: &[Value],
    strength: f64,
    rounds: usize,
    lock: bool,
) -> Result<Vec<Value>, String> {
    let strength = [Value::Number(strength)];
    let rounds = [Value::Number(rounds as f64)];
    let lock = [Value::Number(if lock { 1. } else { 0. })];
    gh_maths::run_list(kind, &[input, &strength, &rounds, &lock], &|| false)
}

fn bits(result: Result<Vec<Value>, String>) -> Result<Vec<u64>, String> {
    result?
        .iter()
        .map(|v| v.number().map(f64::to_bits))
        .collect()
}

const KINDS: [K; 5] = [
    K::MathMassAddition,
    K::MathMassMultiplication,
    K::MathRelativeDifferences,
    K::MathBounds,
    K::MathBlur,
];

fn assert_parity(kind: K, data: &[Value], strength: f64, rounds: usize, lock: bool) {
    assert_eq!(
        bits(actual(kind, data, strength, rounds, lock)),
        bits(reference(kind, data, strength, rounds, lock)),
        "{kind:?}, count={}, strength={strength}, rounds={rounds}, lock={lock}",
        data.len()
    );
}

#[test]
fn list_kernels_match_scalar_reference_bits_and_errors() {
    let data = [
        vec![],
        vec![-0.],
        vec![0., -0.],
        vec![-0., 0.],
        vec![-0., -0., -0.],
        vec![1., -2., 3., -4., 5.],
        vec![1e16, 1., -1e16, 1., -1.],
        vec![f64::from_bits(1), -f64::from_bits(1), f64::MIN_POSITIVE],
        vec![f64::MAX, f64::MAX, -f64::MAX],
        vec![f64::MAX, -f64::MAX],
        vec![1., f64::NAN],
        vec![f64::INFINITY, 1.],
        vec![-f64::INFINITY],
    ];
    for kind in KINDS {
        for list in &data {
            let input = numbers(list);
            for lock in [false, true] {
                for strength in [0., 0.125, 0.5, 1.] {
                    for rounds in [0, 1, 2, 7, 64] {
                        assert_parity(kind, &input, strength, rounds, lock);
                    }
                }
            }
        }
    }
    let wrong_type = [
        Value::Number(f64::MAX),
        Value::Number(f64::MAX),
        Value::Point([0., 0., 0.]),
    ];
    for kind in KINDS {
        assert_parity(kind, &wrong_type, 0.5, 2, true);
    }
}

#[test]
fn large_lists_preserve_limits_order_and_cancellation() {
    for size in [255, 256, 257, MAX_ITEMS, MAX_ITEMS + 1, MAX_ITEMS + 2] {
        let data: Vec<Value> = (0..size)
            .map(|i| Value::Number(1. + (i % 31) as f64 * 1e-6))
            .collect();
        for kind in KINDS {
            assert_parity(kind, &data, 0.625, 7, true);
            assert_parity(kind, &data, 0.625, 8, false);
        }
    }
    let input = numbers(&[0., 10., -10., 2.]);
    let strength = numbers(&[0.5]);
    let rounds = numbers(&[64.]);
    let lock = numbers(&[0.]);
    for stop_after in [0, 1, 2, 64] {
        let calls = Cell::new(0);
        let stop = || {
            let count = calls.get();
            calls.set(count + 1);
            count >= stop_after
        };
        assert!(
            gh_maths::run_list(K::MathBlur, &[&input, &strength, &rounds, &lock], &stop)
                .is_err()
        );
        assert_eq!(calls.get(), stop_after + 1);
    }
}

fn median_seconds(mut f: impl FnMut(), repeats: usize) -> f64 {
    let mut samples = Vec::with_capacity(7);
    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..repeats {
            f();
        }
        samples.push(start.elapsed().as_secs_f64() / repeats as f64);
    }
    samples.sort_by(f64::total_cmp);
    samples[3]
}

#[test]
#[ignore = "release benchmark; run with --ignored --nocapture"]
fn benchmark_maths_list_kernels() {
    for size in [256, 4096, MAX_ITEMS] {
        let input: Vec<Value> = (0..size)
            .map(|i| Value::Number(1. + (i % 31) as f64 * 1e-6))
            .collect();
        for kind in KINDS {
            let rounds = 64;
            assert_parity(kind, &input, 0.625, rounds, false);
            let repeats = if kind == K::MathBlur { 4 } else { 128 };
            // Alternate order between the two sets of seven medians.
            let mut pairs = Vec::new();
            for reverse in [false, true] {
                let scalar = || {
                    median_seconds(
                        || {
                            drop(black_box(reference(
                                kind,
                                black_box(&input),
                                0.625,
                                rounds,
                                false,
                            )));
                        },
                        repeats,
                    )
                };
                let optimized = || {
                    median_seconds(
                        || {
                            drop(black_box(actual(
                                kind,
                                black_box(&input),
                                0.625,
                                rounds,
                                false,
                            )));
                        },
                        repeats,
                    )
                };
                let (before, after) = if reverse {
                    let after = optimized();
                    (scalar(), after)
                } else {
                    (scalar(), optimized())
                };
                pairs.push(before / after);
                println!(
                    "{kind:?} n={size} scalar={before:.9}s optimized={after:.9}s ratio={:.3}x",
                    before / after
                );
            }
            println!("{kind:?} n={size} ratios={pairs:?}");
        }
    }
}

#[test]
#[ignore = "unchanged trigonometry timing baseline; run in release"]
fn benchmark_unchanged_trigonometry() {
    let input: Vec<Value> = (0..MAX_ITEMS)
        .map(|i| Value::Number((i % 997) as f64 / 1000.))
        .collect();
    for kind in [K::SinRadians, K::CosRadians, K::TanRadians] {
        for value in &input {
            let x = value.number().unwrap();
            let expected = match kind {
                K::SinRadians => x.sin(),
                K::CosRadians => x.cos(),
                K::TanRadians => x.tan(),
                _ => unreachable!(),
            };
            assert_eq!(
                bits(math_nodes::run_item(kind, &[value], &|| false)),
                Ok(vec![expected.to_bits()])
            );
        }
        let elapsed = median_seconds(
            || {
                for value in black_box(&input) {
                    drop(black_box(math_nodes::run_item(kind, &[value], &|| false)));
                }
            },
            8,
        );
        println!("{kind:?} n={} unchanged scalar={elapsed:.9}s", input.len());
    }
}
