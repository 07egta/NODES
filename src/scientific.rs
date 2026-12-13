//! Bounded scientific adapters using the existing row-major numeric-list protocol.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use crate::engine::cancelled;
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, i};
use solidcraft_sketch::linalg::{Mat, least_squares};

mod extensions;

const ROWS: usize = 256;
const COLS: usize = 32;
const SPARSE_LIMIT: usize = 4096;
const CANDIDATES: usize = 512;
const ITERATIONS: usize = 256;

macro_rules! spec {
    ($label:literal, $desc:literal, $words:literal, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "数値",
            description: $desc,
            keywords: $words,
            inputs: &[$($input),*],
            output: DataType::Number,
        };
        Some(&SPEC)
    }};
}

pub fn is_kind(kind: K) -> bool {
    matches!(
        kind,
        K::ScientificLeastSquares
            | K::ScientificPolynomialFit
            | K::ScientificSparseMatVec
            | K::ScientificParetoIndices
            | K::ScientificBoxLeastSquares
            | K::ScientificBoxConvergence
            | K::ScientificSampleIntegral
    ) || extensions::is_kind(kind)
}

pub fn input_is_list(kind: K, index: usize) -> bool {
    match kind {
        K::ScientificLeastSquares
        | K::ScientificPolynomialFit
        | K::ScientificSparseMatVec
        | K::ScientificSampleIntegral => index < 2,
        K::ScientificBoxLeastSquares | K::ScientificBoxConvergence => index < 5,
        K::ScientificParetoIndices => index == 0,
        _ => extensions::input_is_list(kind, index),
    }
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ScientificLeastSquares => spec!(
            "最小二乗 QR",
            "過剰決定 Ax=b を列ピボット付き QR で解く。行優先 A。フル列ランクのみ。",
            "least squares qr regression 最小二乗",
            [
                g("a", "行列 A", DataType::Number),
                g("b", "観測 b", DataType::Number),
                i("cols", "列数", 2., 1., 32.),
            ]
        ),
        K::ScientificPolynomialFit => spec!(
            "多項式フィット",
            "対応する x, y を QR で近似。係数は定数項から昇順。次数 1〜8。",
            "polynomial fit regression 多項式",
            [
                g("x", "X", DataType::Number),
                g("y", "Y", DataType::Number),
                i("degree", "次数", 2., 1., 8.),
            ]
        ),
        K::ScientificSparseMatVec => spec!(
            "疎行列・ベクトル積",
            "COO の (行, 列, 値) の繰り返し。0 始まり。重複位置は加算。",
            "sparse coo matrix vector 疎行列",
            [
                g("triplets", "COO 三つ組", DataType::Number),
                g("x", "ベクトル", DataType::Number),
                i("rows", "行数", 2., 1., 4096.),
            ]
        ),
        K::ScientificParetoIndices => spec!(
            "Pareto 候補番号",
            "行ごとに目的値を並べ、全目的の最小化で非支配な行の番号を返す。0 始まり。",
            "pareto front multiobjective nondominated 多目的",
            [
                g("objectives", "行優先の目的値", DataType::Number),
                i("cols", "目的の数", 2., 1., 16.),
            ]
        ),
        K::ScientificBoxLeastSquares => spec!(
            "範囲付き最小二乗",
            "A, b から残差二乗を最小化。変数の上下限と初期値を指定。未収束はエラー。",
            "bounded projected gradient optimization 最適化",
            [
                g("a", "行列 A", DataType::Number),
                g("b", "目標 b", DataType::Number),
                g("initial", "初期値", DataType::Number),
                g("lower", "下限", DataType::Number),
                g("upper", "上限", DataType::Number),
                i("iterations", "最大反復", 128., 1., 256.),
            ]
        ),
        K::ScientificBoxConvergence => spec!(
            "範囲付き最小二乗・履歴",
            "同じ範囲付き問題の各反復の残差二乗和。途中履歴は返すが収束を保証しない。",
            "optimization convergence history residual",
            [
                g("a", "行列 A", DataType::Number),
                g("b", "目標 b", DataType::Number),
                g("initial", "初期値", DataType::Number),
                g("lower", "下限", DataType::Number),
                g("upper", "上限", DataType::Number),
                i("iterations", "最大反復", 128., 1., 256.),
            ]
        ),
        K::ScientificSampleIntegral => spec!(
            "標本の数値積分",
            "厳密に増加する X と対応する Y を台形則で積分する。",
            "numerical integration trapezoid sampled 積分",
            [g("x", "X", DataType::Number), g("y", "Y", DataType::Number),]
        ),
        _ => extensions::spec(kind),
    }
}

fn finite(x: f64) -> Result<f64, String> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err("科学計算で非有限値または桁あふれが発生しました。".into())
    }
}

fn list(lists: &[&[Value]], index: usize, max: usize) -> Result<Vec<f64>, String> {
    let values = lists.get(index).ok_or("必要なリストがありません。")?;
    if values.len() > max {
        return Err("科学計算の入力上限を超えました。".into());
    }
    values.iter().map(|v| finite(v.number()?)).collect()
}

fn integer(x: f64, min: usize, max: usize) -> Result<usize, String> {
    if x.is_finite() && x.fract() == 0.0 && x >= min as f64 && x <= max as f64 {
        Ok(x as usize)
    } else {
        Err("整数の設定値またはインデックスが範囲外です。".into())
    }
}

fn setting(lists: &[&[Value]], index: usize, max: usize) -> Result<usize, String> {
    let x = lists
        .get(index)
        .and_then(|v| v.first())
        .ok_or("設定値がありません。")?
        .number()?;
    integer(x, 1, max)
}

fn output(xs: Vec<f64>) -> Result<Vec<Value>, String> {
    xs.into_iter()
        .map(|x| finite(x).map(Value::Number))
        .collect()
}

fn qr(a: Vec<f64>, b: &[f64], cols: usize, stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
    if b.len() < cols || a.len() != b.len() * cols {
        return Err("行列と観測値の次元が一致しないか、行数が列数未満です。".into());
    }
    cancelled(stop)?;
    let mat = Mat {
        rows: b.len(),
        cols,
        data: a,
    };
    let solution = least_squares(&mat, b).ok_or("QR: ランク不足または数値不安定です。")?;
    cancelled(stop)?;
    Ok(solution)
}

fn polynomial(
    x: &[f64],
    y: &[f64],
    degree: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if x.len() != y.len() || x.len() <= degree {
        return Err("標本の長さが一致しないか、標本が不足しています。".into());
    }
    let mut a = Vec::with_capacity(x.len() * (degree + 1));
    for &xi in x {
        cancelled(stop)?;
        let mut power = 1.0;
        for j in 0..=degree {
            a.push(finite(power)?);
            if j < degree {
                power *= xi;
            }
        }
    }
    qr(a, y, degree + 1, stop)
}

fn sparse(
    triples: &[f64],
    x: &[f64],
    rows: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if !triples.len().is_multiple_of(3) || x.is_empty() {
        return Err("COO は行・列・値の三つ組で指定してください。".into());
    }
    let mut out = vec![0.0; rows];
    for t in triples.as_chunks::<3>().0 {
        cancelled(stop)?;
        let r = integer(t[0], 0, rows - 1)?;
        let c = integer(t[1], 0, x.len() - 1)?;
        out[r] = finite(t[2].mul_add(x[c], out[r]))?;
    }
    Ok(out)
}

fn pareto(values: &[f64], cols: usize, stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
    if !values.len().is_multiple_of(cols) || values.len() / cols > CANDIDATES {
        return Err("目的行列の形状が不正、または候補数が上限を超えています。".into());
    }
    let rows: Vec<_> = values.chunks_exact(cols).collect();
    let mut out = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        cancelled(stop)?;
        let dominated = rows.iter().any(|other| {
            other.iter().zip(*row).all(|(a, b)| a <= b)
                && other.iter().zip(*row).any(|(a, b)| a < b)
        });
        if !dominated {
            out.push(i as f64);
        }
    }
    Ok(out)
}

fn integral(x: &[f64], y: &[f64], stop: &dyn Fn() -> bool) -> Result<f64, String> {
    if x.len() != y.len() || x.len() < 2 {
        return Err("積分には対応する標本が2組以上必要です。".into());
    }
    let mut sum = 0.0;
    for (xs, ys) in x.windows(2).zip(y.windows(2)) {
        cancelled(stop)?;
        if xs[1] <= xs[0] {
            return Err("積分の X は厳密な昇順にしてください。".into());
        }
        let width = finite(xs[1] - xs[0])?;
        sum = finite(width.mul_add(0.5 * ys[0] + 0.5 * ys[1], sum))?;
    }
    Ok(sum)
}

struct BoxResult {
    x: Vec<f64>,
    history: Vec<f64>,
    converged: bool,
}

fn residual(a: &[f64], b: &[f64], x: &[f64]) -> Result<Vec<f64>, String> {
    a.chunks_exact(x.len())
        .zip(b)
        .map(|(row, &target)| {
            finite(
                row.iter()
                    .zip(x)
                    .fold(-target, |s, (&v, &w)| v.mul_add(w, s)),
            )
        })
        .collect()
}

/// Projected gradient with a conservative fixed step from ||A||_F².
/// This is a convex box-constrained problem, not a general nonlinear optimizer.
fn box_fit(lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<BoxResult, String> {
    let a = list(lists, 0, ROWS * COLS)?;
    let b = list(lists, 1, ROWS)?;
    let mut x = list(lists, 2, COLS)?;
    let lower = list(lists, 3, COLS)?;
    let upper = list(lists, 4, COLS)?;
    let iterations = setting(lists, 5, ITERATIONS)?;
    let n = x.len();
    if n == 0
        || b.is_empty()
        || a.len() != b.len() * n
        || lower.len() != n
        || upper.len() != n
        || lower.iter().zip(&upper).any(|(l, u)| l > u)
    {
        return Err("最適化の次元または上下限が不正です。".into());
    }
    for ((v, l), u) in x.iter_mut().zip(&lower).zip(&upper) {
        *v = v.clamp(*l, *u);
    }
    let lipschitz = finite(a.iter().map(|v| v * v).sum())?;
    if lipschitz == 0.0 {
        return Err("目的行列のノルムがゼロか小さすぎます。".into());
    }
    let step = finite(1.0 / lipschitz)?;
    let mut history = Vec::with_capacity(iterations + 1);
    for iteration in 0..=iterations {
        cancelled(stop)?;
        let r = residual(&a, &b, &x)?;
        let loss = finite(r.iter().map(|v| v * v).sum())?;
        history.push(loss);
        let mut grad = vec![0.0; n];
        for (row, &ri) in a.chunks_exact(n).zip(&r) {
            for (g, &v) in grad.iter_mut().zip(row) {
                *g = v.mul_add(ri, *g);
            }
        }
        let mut next = Vec::with_capacity(n);
        let mut error = 0.0_f64;
        for (((&v, &g), &l), &u) in x.iter().zip(&grad).zip(&lower).zip(&upper) {
            let g = finite(g)?;
            // Projected-gradient residual: ignore outward gradients at active bounds.
            let pg = if l == u || (v <= l && g > 0.0) || (v >= u && g < 0.0) {
                0.0
            } else {
                g
            };
            error = error.max(pg.abs());
            next.push(finite((-step).mul_add(g, v))?.clamp(l, u));
        }
        if error <= 1e-8 {
            return Ok(BoxResult {
                x,
                history,
                converged: true,
            });
        }
        if iteration == iterations {
            break;
        }
        x = next;
    }
    Ok(BoxResult {
        x,
        history,
        converged: false,
    })
}

pub fn run(kind: K, lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let result = match kind {
        K::ScientificLeastSquares => qr(
            list(lists, 0, ROWS * COLS)?,
            &list(lists, 1, ROWS)?,
            setting(lists, 2, COLS)?,
            stop,
        )?,
        K::ScientificPolynomialFit => polynomial(
            &list(lists, 0, ROWS)?,
            &list(lists, 1, ROWS)?,
            setting(lists, 2, 8)?,
            stop,
        )?,
        K::ScientificSparseMatVec => sparse(
            &list(lists, 0, SPARSE_LIMIT * 3)?,
            &list(lists, 1, SPARSE_LIMIT)?,
            setting(lists, 2, SPARSE_LIMIT)?,
            stop,
        )?,
        K::ScientificParetoIndices => pareto(
            &list(lists, 0, CANDIDATES * 16)?,
            setting(lists, 1, 16)?,
            stop,
        )?,
        K::ScientificBoxLeastSquares | K::ScientificBoxConvergence => {
            let result = box_fit(lists, stop)?;
            if kind == K::ScientificBoxConvergence {
                result.history
            } else if result.converged {
                result.x
            } else {
                return Err(
                    "最大反復内に収束しませんでした。履歴ノードで残差を確認できます。".into(),
                );
            }
        }
        K::ScientificSampleIntegral => vec![integral(
            &list(lists, 0, SPARSE_LIMIT)?,
            &list(lists, 1, SPARSE_LIMIT)?,
            stop,
        )?],
        _ => return extensions::run(kind, lists, stop),
    };
    output(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_overdetermined_and_rank_failure() {
        let a = vec![1., 0., 1., 1., 1., 2.];
        let x = qr(a, &[2., 5., 8.], 2, &|| false).unwrap();
        assert!((x[0] - 2.).abs() < 1e-10);
        assert!((x[1] - 3.).abs() < 1e-10);
        assert!(qr(vec![1., 1., 2., 2.], &[1., 2.], 2, &|| false).is_err());
    }

    #[test]
    fn sparse_duplicate_and_pareto_contracts() {
        let out = sparse(&[0., 1., 2., 0., 1., 3.], &[1., 4.], 2, &|| false).unwrap();
        assert_eq!(out, vec![20., 0.]);
        assert!(sparse(&[2., 0., 1.], &[1.], 2, &|| false).is_err());
        let out = pareto(&[1., 4., 2., 2., 3., 3., 4., 1.], 2, &|| false).unwrap();
        assert_eq!(out, vec![0., 1., 3.]);
    }

    #[test]
    fn polynomial_and_integral() {
        let x = polynomial(&[-1., 0., 1., 2.], &[1., 2., 5., 10.], 2, &|| false).unwrap();
        for (a, b) in x.iter().zip([2., 2., 1.]) {
            assert!((a - b).abs() < 1e-10);
        }
        assert_eq!(
            integral(&[0., 1., 2.], &[0., 1., 2.], &|| false).unwrap(),
            2.
        );
        assert!(integral(&[1., 0.], &[0., 1.], &|| false).is_err());
    }

    #[test]
    fn bounded_fit_and_cancellation() {
        let a = [Value::Number(1.)];
        let b = [Value::Number(3.)];
        let x = [Value::Number(0.)];
        let l = [Value::Number(-1.)];
        let u = [Value::Number(2.)];
        let it = [Value::Number(8.)];
        let lists: &[&[Value]] = &[&a, &b, &x, &l, &u, &it];
        let result = box_fit(lists, &|| false).unwrap();
        assert!(result.converged);
        assert_eq!(result.x, vec![2.]);
        assert_eq!(result.history, vec![9., 1.]);
        assert!(run(K::ScientificBoxLeastSquares, lists, &|| true).is_err());
    }

    #[test]
    fn registry_has_scientific_access_contract() {
        for &kind in K::all().iter().filter(|&&k| is_kind(k)) {
            assert!(crate::node_access::uses_list_access(kind));
            for index in 0..kind.spec().inputs.len() {
                let expected = if input_is_list(kind, index) {
                    crate::node_access::InputAccess::List
                } else {
                    crate::node_access::InputAccess::FirstItem
                };
                assert_eq!(crate::node_access::for_input(kind, index), Some(expected));
            }
        }
    }
}
