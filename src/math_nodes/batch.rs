//! Dense, bounded Maths/Vector evaluation. Only one-output, weight-one nodes
//! are admitted by the evaluator. No change to tree matching or storage.
use super::{compensated_cross, compensated_dot, norm, unit};
use crate::engine::{cancelled, finite_point};
use crate::model::{NodeKind as K, Value};

const BLOCK: usize = 256;
const MIN_BATCH: usize = 64;

#[derive(Clone, Copy, Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

impl Op {
    #[inline]
    fn scalar(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Add => a + b,
            Self::Sub => a - b,
            Self::Mul => a * b,
            Self::Div => a / b,
        }
    }
}

fn binary_scalar(op: Op, a: &mut [f64], b: &[f64]) {
    for (x, &y) in a.iter_mut().zip(b) {
        *x = op.scalar(*x, y);
    }
}

fn binary(op: Op, a: &mut [f64], b: &[f64]) {
    binary_with_avx(op, a, b, true);
}

// Keep the runtime feature gate even when AVX is allowed. Tests can disable
// the optimized path on an AVX-capable host without changing global state.
#[inline]
fn binary_with_avx(op: Op, a: &mut [f64], b: &[f64], allow_avx: bool) {
    assert_eq!(a.len(), b.len());
    #[cfg(not(target_arch = "x86_64"))]
    let _ = allow_avx;
    #[cfg(target_arch = "x86_64")]
    if allow_avx && a.len() >= MIN_BATCH && std::arch::is_x86_feature_detected!("avx") {
        // SAFETY: the only precondition of a `#[target_feature]` fn is that
        // the CPU supports the feature, and AVX was detected just above. The
        // kernel is otherwise safe code over borrowed slices.
        unsafe { avx::binary(op, a, b) };
        return;
    }
    binary_scalar(op, a, b);
}

/// AVX kernels. They are safe `#[target_feature]` functions: their bodies
/// contain no `unsafe`. Lanes move between `[f64; 4]` and `__m256d` through
/// `bytemuck::cast`, a by-value copy with no pointer, alignment or length
/// obligation, so unaligned or odd-length slices cannot cause UB. Callers
/// still need `unsafe` solely to assert that the CPU supports AVX.
#[cfg(target_arch = "x86_64")]
mod avx {
    use super::Op;
    use bytemuck::cast;
    use std::arch::x86_64::*;

    #[target_feature(enable = "avx")]
    pub(super) fn binary(op: Op, a: &mut [f64], b: &[f64]) {
        let (left, left_rem) = a.as_chunks_mut::<4>();
        let (right, right_rem) = b.as_chunks::<4>();
        for (x, y) in left.iter_mut().zip(right.iter()) {
            let p: __m256d = cast(*x);
            let q: __m256d = cast(*y);
            let r = match op {
                Op::Add => _mm256_add_pd(p, q),
                Op::Sub => _mm256_sub_pd(p, q),
                Op::Mul => _mm256_mul_pd(p, q),
                Op::Div => _mm256_div_pd(p, q),
            };
            *x = cast(r);
        }
        super::binary_scalar(op, left_rem, right_rem);
    }

    #[target_feature(enable = "avx")]
    pub(super) fn remap(data: &mut [f64], source: [f64; 2], target: [f64; 2], clamp: bool) {
        let origin = _mm256_set1_pd(source[0]);
        let span = _mm256_set1_pd(source[1] - source[0]);
        let low = _mm256_set1_pd(target[0]);
        let width = _mm256_set1_pd(target[1] - target[0]);
        let zero = _mm256_setzero_pd();
        let one = _mm256_set1_pd(1.);
        let (chunks, remainder) = data.as_chunks_mut::<4>();
        for x in chunks.iter_mut() {
            let v: __m256d = cast(*x);
            let mut t = _mm256_div_pd(_mm256_sub_pd(v, origin), span);
            if clamp {
                // Comparisons, not min/max: preserve signed zero at the
                // boundary, exactly like the scalar f64::clamp.
                t = _mm256_blendv_pd(t, zero, _mm256_cmp_pd::<_CMP_LT_OQ>(t, zero));
                t = _mm256_blendv_pd(t, one, _mm256_cmp_pd::<_CMP_GT_OQ>(t, one));
            }
            *x = cast(_mm256_add_pd(low, _mm256_mul_pd(width, t)));
        }
        for v in remainder {
            *v = super::remap_one(*v, source, target, clamp);
        }
    }
}

/// The ordinary Remap expression, including its overflow-safe source ratio.
/// Keep the same order of operations, clamp semantics and degenerate midpoint.
#[inline]
fn remap_one(v: f64, source: [f64; 2], target: [f64; 2], clamp: bool) -> f64 {
    let span = source[1] - source[0];
    let mut t = if span == 0. {
        0.5
    } else {
        let delta = v - source[0];
        if span.is_finite() && delta.is_finite() {
            delta / span
        } else {
            (v * 0.5 - source[0] * 0.5) / (source[1] * 0.5 - source[0] * 0.5)
        }
    };
    if clamp {
        t = t.clamp(0., 1.);
    }
    target[0] + (target[1] - target[0]) * t
}

/// In-place processing avoids a second full-size numeric allocation. Exceptional
/// source ranges retain the scalar expression; no fast-math or reciprocal estimates.
pub(crate) fn remap(
    data: &mut [f64],
    source: [f64; 2],
    target: [f64; 2],
    clamp: bool,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    let span = source[1] - source[0];
    for chunk in data.chunks_mut(BLOCK) {
        cancelled(stop)?;
        // Exceptional source ranges retain the overflow-recovery expression.
        #[cfg(target_arch = "x86_64")]
        if span.is_finite()
            && span != 0.
            && chunk.len() >= MIN_BATCH
            && std::arch::is_x86_feature_detected!("avx")
            && chunk.iter().all(|&v| (v - source[0]).is_finite())
        {
            // SAFETY: AVX was detected above, which is the kernel's only
            // precondition. (Finite deltas and span are for bit-exactness with
            // `remap_one`, not for memory safety.)
            unsafe { avx::remap(chunk, source, target, clamp) };
            continue;
        }
        for v in chunk {
            *v = remap_one(*v, source, target, clamp);
        }
    }
    cancelled(stop)
}

fn arity(kind: K) -> Option<usize> {
    match kind {
        K::Add
        | K::Subtract
        | K::Multiply
        | K::Divide
        | K::DotProduct
        | K::CrossProduct
        | K::VectorAddition
        | K::VectorSubtraction
        | K::VectorMultiply
        | K::VectorDivide => Some(2),
        K::VectorLength | K::Unitize => Some(1),
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(x) if x.is_finite() => Some(*x),
        _ => None,
    }
}

fn point(v: &Value) -> Option<[f64; 3]> {
    match v {
        Value::Point(p) if finite_point(*p) => Some(*p),
        _ => None,
    }
}

fn at(list: &[Value], i: usize) -> &Value {
    &list[if list.len() == 1 { 0 } else { i }]
}

/// None means use the original evaluator, including its exact error ordering.
/// The caller must already have validated cardinality using ItemMatches, and
/// must exclude Cross, expressions and insufficient output weight. Only dense
/// equal-length or singleton-broadcast branches are eligible.
pub(crate) fn try_dense(
    kind: K,
    lists: &[&[Value]],
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Option<Result<Vec<Value>, String>> {
    if count < MIN_BATCH
        || arity(kind)? != lists.len()
        || lists
            .iter()
            .any(|list| list.len() != count && list.len() != 1)
    {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    let op = match kind {
        K::Add | K::VectorAddition => Some(Op::Add),
        K::Subtract | K::VectorSubtraction => Some(Op::Sub),
        K::Multiply | K::VectorMultiply => Some(Op::Mul),
        K::Divide | K::VectorDivide => Some(Op::Div),
        _ => None,
    };
    for start in (0..count).step_by(BLOCK) {
        if let Err(e) = cancelled(stop) {
            return Some(Err(e));
        }
        let n = (count - start).min(BLOCK);
        if let Some(op) = op {
            let vector = matches!(
                kind,
                K::VectorAddition | K::VectorSubtraction | K::VectorMultiply | K::VectorDivide
            );
            // Fixed-size stack buffers; pack only one block of tagged Values.
            let mut a = [0.; BLOCK * 3];
            let mut b = [0.; BLOCK * 3];
            for i in 0..n {
                let x = at(lists[0], start + i);
                let y = at(lists[1], start + i);
                if vector {
                    a[3 * i..3 * i + 3].copy_from_slice(&point(x)?);
                    let rhs = if matches!(kind, K::VectorAddition | K::VectorSubtraction) {
                        point(y)?
                    } else {
                        let k = number(y)?;
                        if kind == K::VectorDivide && k == 0. {
                            return None;
                        }
                        [k; 3]
                    };
                    b[3 * i..3 * i + 3].copy_from_slice(&rhs);
                } else {
                    a[i] = number(x)?;
                    b[i] = number(y)?;
                    if kind == K::Divide && b[i] == 0. {
                        return None;
                    }
                }
            }
            let len = if vector { n * 3 } else { n };
            binary(op, &mut a[..len], &b[..len]);
            if vector {
                for xyz in a[..len].as_chunks::<3>().0 {
                    let p = [xyz[0], xyz[1], xyz[2]];
                    if !finite_point(p) {
                        return None;
                    }
                    out.push(Value::Point(p));
                }
            } else {
                for &x in &a[..len] {
                    if !x.is_finite() {
                        return None;
                    }
                    out.push(Value::Number(x));
                }
            }
        } else {
            // Do not replace compensated dot/cross or hypot with naive SIMD.
            // Their existing precision and signed-zero contracts are important.
            // Still avoid per-item Vec allocation and generic evaluator dispatch.
            for i in start..start + n {
                let p = point(at(lists[0], i))?;
                let v = match kind {
                    K::DotProduct => Value::Number(compensated_dot(p, point(at(lists[1], i))?)),
                    K::CrossProduct => Value::Point(compensated_cross(p, point(at(lists[1], i))?)),
                    K::VectorLength => Value::Number(norm(p)),
                    K::Unitize => Value::Point(unit(p).ok()?),
                    _ => return None,
                };
                match &v {
                    Value::Number(x) if x.is_finite() => {}
                    Value::Point(p) if finite_point(*p) => {}
                    _ => return None,
                }
                out.push(v);
            }
        }
    }
    Some(cancelled(stop).map(|()| out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_same(got: f64, want: f64) {
        if want.is_nan() {
            assert!(got.is_nan());
        } else {
            assert_eq!(got.to_bits(), want.to_bits());
        }
    }

    #[test]
    fn binary_edges_and_tails() {
        let special = [
            0.,
            -0.,
            f64::from_bits(1),
            -f64::MIN_POSITIVE,
            f64::MAX,
            -f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            3.,
            -7.,
        ];
        for n in [0, 1, 63, 64, 65, 255, 256, 257, 1027] {
            let a: Vec<_> = (0..n).map(|i| special[i % special.len()]).collect();
            let b: Vec<_> = (0..n)
                .map(|i| special[(i / special.len()) % special.len()])
                .collect();
            for op in [Op::Add, Op::Sub, Op::Mul, Op::Div] {
                let mut dispatched = a.clone();
                binary(op, &mut dispatched, &b);
                // Use offset slices with sentinels to detect out-of-range
                // writes as well as errors in the SIMD tail or scalar fallback.
                let guard = 12345.6789_f64;
                let mut padded = vec![guard; n + 2];
                padded[1..n + 1].copy_from_slice(&a);
                let mut rhs = vec![guard; n + 2];
                rhs[1..n + 1].copy_from_slice(&b);
                binary_with_avx(op, &mut padded[1..n + 1], &rhs[1..n + 1], false);
                assert_same(padded[0], guard);
                assert_same(padded[n + 1], guard);
                for i in 0..n {
                    assert_same(padded[i + 1], dispatched[i]);
                    assert_same(dispatched[i], op.scalar(a[i], b[i]));
                }
                padded[1..n + 1].copy_from_slice(&a);
                binary_with_avx(op, &mut padded[1..n + 1], &rhs[1..n + 1], true);
                assert_same(padded[0], guard);
                assert_same(padded[n + 1], guard);
                for i in 0..n {
                    assert_same(padded[i + 1], dispatched[i]);
                }
            }
        }
    }

    /// Unsafe-boundary edge cases (#1391): empty, every tail length, and
    /// sub-slices at every offset from a 32-byte boundary, run directly
    /// against the AVX kernels when the CPU has AVX.
    #[test]
    fn avx_kernels_accept_empty_unaligned_and_odd_lengths() {
        let base: Vec<f64> = (0..64).map(|i| i as f64 * 0.37 - 9.).collect();
        let rhs: Vec<f64> = (0..64).map(|i| (i % 7) as f64 - 3.5).collect();
        for offset in 0..4 {
            for len in 0..=13 {
                let b = &rhs[offset..offset + len];
                for op in [Op::Add, Op::Sub, Op::Mul, Op::Div] {
                    let mut want = base[offset..offset + len].to_vec();
                    binary_scalar(op, &mut want, b);
                    let mut buf = base.clone();
                    binary(op, &mut buf[offset..offset + len], b);
                    #[cfg(target_arch = "x86_64")]
                    if std::arch::is_x86_feature_detected!("avx") {
                        let mut direct = base.clone();
                        // SAFETY: AVX detected on this CPU.
                        unsafe { avx::binary(op, &mut direct[offset..offset + len], b) };
                        assert_eq!(direct[..offset], base[..offset]);
                        assert_eq!(direct[offset + len..], base[offset + len..]);
                        for (g, w) in direct[offset..offset + len].iter().zip(&want) {
                            assert_same(*g, *w);
                        }
                    }
                    assert_eq!(buf[offset + len..], base[offset + len..]);
                    for (g, w) in buf[offset..offset + len].iter().zip(&want) {
                        assert_same(*g, *w);
                    }
                }
                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("avx") {
                    for clamp in [false, true] {
                        let source = [-4., 6.];
                        let target = [1., -1.];
                        let mut direct = base.clone();
                        // SAFETY: AVX detected on this CPU.
                        unsafe {
                            avx::remap(&mut direct[offset..offset + len], source, target, clamp)
                        };
                        assert_eq!(direct[..offset], base[..offset]);
                        assert_eq!(direct[offset + len..], base[offset + len..]);
                        for (g, &v) in direct[offset..offset + len]
                            .iter()
                            .zip(&base[offset..offset + len])
                        {
                            assert_same(*g, remap_one(v, source, target, clamp));
                        }
                    }
                }
            }
        }
    }

    /// The AVX kernel is memory-safe even for mismatched lengths (it only
    /// pairs the common prefix of whole chunks); the public entry rejects
    /// them before dispatch.
    #[test]
    #[should_panic(expected = "assertion `left == right` failed")]
    fn binary_rejects_mismatched_lengths() {
        let mut a = vec![1.; 70];
        binary(Op::Add, &mut a, &[1.; 69]);
    }

    #[test]
    fn remap_matches_reference() {
        let input: Vec<_> = (0..1027).map(|i| i as f64 - 500.).collect();
        for source in [
            [-200., 200.],
            [200., -200.],
            [0., 0.],
            [-f64::MAX, f64::MAX],
        ] {
            for target in [[-5., 8.], [8., -5.], [-0., 0.], [-f64::MAX, f64::MAX]] {
                for clamp in [true, false] {
                    let mut data = input.clone();
                    remap(&mut data, source, target, clamp, &|| false).unwrap();
                    for (got, &v) in data.into_iter().zip(&input) {
                        assert_same(got, remap_one(v, source, target, clamp));
                    }
                }
            }
        }
    }

    #[test]
    fn remap_extreme_delta_and_signed_zero() {
        let mut data = vec![f64::MAX; 257];
        data[0] = -0.;
        data[1] = 0.;
        let input = data.clone();
        for (source, target) in [
            ([-f64::MAX, -f64::MAX / 2.], [-1., 1.]),
            ([0., 1.], [-0., 0.]),
        ] {
            for clamp in [true, false] {
                data.copy_from_slice(&input);
                remap(&mut data, source, target, clamp, &|| false).unwrap();
                for (&got, &v) in data.iter().zip(&input) {
                    assert_same(got, remap_one(v, source, target, clamp));
                }
            }
        }
    }

    #[test]
    fn dense_vectors_match_existing_item_contract() {
        let a: Vec<_> = (0..513)
            .map(|i| Value::Point([i as f64 / 13., -2., 1e-300]))
            .collect();
        let b = [Value::Point([1., -3., 2.])];
        let k = [Value::Number(-3.)];
        for kind in [
            K::DotProduct,
            K::CrossProduct,
            K::VectorLength,
            K::Unitize,
            K::VectorAddition,
            K::VectorSubtraction,
            K::VectorMultiply,
            K::VectorDivide,
        ] {
            let lists: Vec<&[Value]> = match kind {
                K::VectorLength | K::Unitize => vec![&a],
                K::VectorMultiply | K::VectorDivide => vec![&a, &k],
                _ => vec![&a, &b],
            };
            let got = try_dense(kind, &lists, a.len(), &|| false)
                .unwrap()
                .unwrap();
            for (i, actual) in got.iter().enumerate() {
                let args: Vec<_> = lists.iter().map(|l| at(l, i)).collect();
                let expected = super::super::run_item(kind, &args, &|| false).unwrap();
                match (actual, &expected[0]) {
                    (Value::Number(x), Value::Number(y)) => assert_same(*x, *y),
                    (Value::Point(x), Value::Point(y)) => {
                        for (x, y) in x.iter().zip(y) {
                            assert_same(*x, *y);
                        }
                    }
                    _ => panic!("unexpected output type"),
                }
            }
        }
    }

    #[test]
    fn invalid_data_and_cancel_fall_back_or_stop() {
        let a = vec![Value::Number(2.); 257];
        let b = [Value::Number(-0.)];
        assert!(try_dense(K::Divide, &[&a, &b], a.len(), &|| false).is_none());
        assert!(
            try_dense(K::Add, &[&a, &b], a.len(), &|| true)
                .unwrap()
                .is_err()
        );
        let mut bad = a.clone();
        bad[256] = Value::Number(f64::NAN);
        assert!(try_dense(K::Add, &[&bad, &b], a.len(), &|| false).is_none());
        bad[256] = Value::Number(f64::INFINITY);
        assert!(try_dense(K::Add, &[&bad, &b], a.len(), &|| false).is_none());
        let large = vec![Value::Number(f64::MAX); 257];
        assert!(try_dense(K::Multiply, &[&large, &a], a.len(), &|| false).is_none());
        let z = vec![Value::Point([0.; 3]); 257];
        assert!(try_dense(K::Unitize, &[&z], z.len(), &|| false).is_none());
    }

    #[test]
    #[ignore = "release Remap benchmark"]
    fn benchmark_remap_kernel() {
        use std::{hint::black_box, time::Instant};
        for n in [100_000, 1_000_000, 10_000_000] {
            let a: Vec<_> = (0..n).map(|i| i as f64 * 0.001 - 7.).collect();
            let mut x = a.clone();
            for clamp in [false, true] {
                let source = [-5000., 5000.];
                let target = [-1., 1.];
                let mut before = [0.; 5];
                let mut after = [0.; 5];
                for trial in 0..5 {
                    x.copy_from_slice(&a);
                    let t = Instant::now();
                    for v in black_box(x.as_mut_slice()) {
                        *v = remap_one(*v, source, target, clamp);
                    }
                    before[trial] = t.elapsed().as_secs_f64();
                    black_box(&x);
                    x.copy_from_slice(&a);
                    let t = Instant::now();
                    remap(black_box(x.as_mut_slice()), source, target, clamp, &|| {
                        false
                    })
                    .unwrap();
                    after[trial] = t.elapsed().as_secs_f64();
                    for (got, &v) in x.iter().zip(&a) {
                        assert_same(*got, remap_one(v, source, target, clamp));
                    }
                }
                before.sort_by(f64::total_cmp);
                after.sort_by(f64::total_cmp);
                println!(
                    "Remap n={n} clamp={clamp}: scalar={:.3} ms batch={:.3} ms ratio={:.3}x (bit-exact)",
                    before[2] * 1000.,
                    after[2] * 1000.,
                    before[2] / after[2]
                );
            }
        }
    }

    // Run explicitly in release mode; no wall-clock threshold in CI.
    #[test]
    #[ignore = "release microbenchmark; allocates up to 240 MB"]
    fn benchmark_numeric_kernels() {
        use std::{hint::black_box, time::Instant};
        for n in [100_000, 1_000_000, 10_000_000] {
            let a: Vec<_> = (0..n).map(|i| i as f64 * 0.001 - 7.).collect();
            let b: Vec<_> = (0..n).map(|i| (i % 127 + 1) as f64 * 0.01).collect();
            for op in [Op::Add, Op::Sub, Op::Mul, Op::Div] {
                let mut samples = [0.; 5];
                let mut fast = [0.; 5];
                let mut x = a.clone();
                for trial in 0..5 {
                    x.copy_from_slice(&a);
                    let t = Instant::now();
                    binary_scalar(op, black_box(&mut x), black_box(&b));
                    samples[trial] = t.elapsed().as_secs_f64();
                    black_box(&x);
                    x.copy_from_slice(&a);
                    let t = Instant::now();
                    binary(op, black_box(&mut x), black_box(&b));
                    fast[trial] = t.elapsed().as_secs_f64();
                    for ((got, &l), &r) in x.iter().zip(&a).zip(&b) {
                        assert_same(*got, op.scalar(l, r));
                    }
                }
                samples.sort_by(f64::total_cmp);
                fast.sort_by(f64::total_cmp);
                println!(
                    "{op:?} n={n}: scalar={:.3} ms batch={:.3} ms ratio={:.3}x (bit-exact)",
                    samples[2] * 1000.,
                    fast[2] * 1000.,
                    samples[2] / fast[2]
                );
            }
        }
    }
}
