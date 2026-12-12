//! Bounded differentiable scalar tapes, tensor reduction and restricted ODE/PDE.
//! SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::needless_range_loop)]
use super::{finite, integer, list, output, scalar, setting};
use crate::engine::cancelled;
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, i, n};

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ScientificTapeGradient | K::ScientificTapeHessian => {
            static GRAD: NodeSpec = NodeSpec {
                label: "自動微分・逆伝播",
                category: "数値",
                description: "初期値の先頭 n 個を変数、残りを定数とする演算テープ。出力は値、勾配の順。命令は opcode,a,b の三つ組。",
                keywords: "automatic differentiation reverse gradient 自動微分",
                inputs: &[
                    g("values", "変数・定数", DataType::Number),
                    g("tape", "命令三つ組", DataType::Number),
                    i("variables", "変数数", 2., 1., 16.),
                ],
                output: DataType::Number,
            };
            static HESS: NodeSpec = NodeSpec {
                label: "自動微分・Hessian",
                category: "数値",
                description: "同じテープを前進二階微分。値、勾配、行優先 Hessian の順。",
                keywords: "automatic differentiation forward hessian 自動微分 ヘッセ",
                inputs: GRAD.inputs,
                output: DataType::Number,
            };
            Some(if kind == K::ScientificTapeGradient {
                &GRAD
            } else {
                &HESS
            })
        }
        K::ScientificTapeJacobian => ext_spec!(
            "自動微分・Jacobian",
            "数値",
            "指定した出力スロットの値と行優先 Jacobian。出力番号は 0 始まり、最大16出力・16変数。",
            "automatic differentiation vector jacobian 自動微分 ヤコビアン",
            Number,
            [
                g("values", "変数・定数", DataType::Number),
                g("tape", "命令三つ組", DataType::Number),
                g("outputs", "出力スロット番号", DataType::Number),
                i("variables", "変数数", 2., 1., 16.)
            ]
        ),
        K::ScientificTensorAxisSum => ext_spec!(
            "テンソル軸総和",
            "数値",
            "行優先テンソルの指定軸を縮約。軸は 0 始まり。最大4階。",
            "tensor axis sum reduction テンソル",
            Number,
            [
                g("values", "値", DataType::Number),
                g("shape", "形状", DataType::Number),
                i("axis", "軸", 0., 0., 3.)
            ]
        ),
        K::ScientificOdeLinear => ext_spec!(
            "線形 ODE・適応刻み",
            "数値",
            "一定行列 A の y'=Ay。時刻0から指定秒まで RK4 刻み倍分。絶対誤差許容値。",
            "ode differential equation adaptive rk4 微分方程式",
            Number,
            [
                g("matrix", "行優先 A (1/s)", DataType::Number),
                g("initial", "初期状態", DataType::Number),
                n("time", "時間 (s)", 1., 0., 1e6, 0.1),
                n("tolerance", "絶対許容誤差", 1e-8, 1e-12, 1., 1e-8),
                i("steps", "最大試行", 1024., 1., 4096.)
            ]
        ),
        K::ScientificHeat1d => ext_spec!(
            "1次元熱拡散",
            "数値",
            "等間隔の初期温度から陽解法。両端固定、alpha*dt/dx² <= 0.5。",
            "heat diffusion pde finite difference 熱拡散",
            Number,
            [
                g("initial", "初期温度 (K)", DataType::Number),
                n("alpha", "熱拡散率 (m²/s)", 0.1, 0., 1e6, 0.01),
                n("dx", "間隔 (m)", 1., 1e-9, 1e6, 0.1),
                n("dt", "刻み (s)", 0.1, 1e-9, 1e6, 0.01),
                i("steps", "反復", 10., 1., 4096.)
            ]
        ),
        _ => None,
    }
}

// Each instruction appends a slot. Partial derivatives of f(a,b) are stored
// once and shared by reverse gradient and forward second-order propagation.
struct Step {
    a: usize,
    b: usize,
    p: [f64; 6],
}

fn partials(op: usize, a: f64, b: f64) -> Result<[f64; 6], String> {
    let p = match op {
        0 => [a + b, 1., 1., 0., 0., 0.],
        1 => [a - b, 1., -1., 0., 0., 0.],
        2 => [a * b, b, a, 0., 1., 0.],
        3 if b != 0. => {
            let inv = 1. / b;
            let f = a * inv;
            [f, inv, -f * inv, 0., -inv * inv, 2. * f * inv * inv]
        }
        4 => [a.sin(), a.cos(), 0., -a.sin(), 0., 0.],
        5 => [a.cos(), -a.sin(), 0., -a.cos(), 0., 0.],
        6 => {
            let f = a.exp();
            [f, f, 0., f, 0., 0.]
        }
        7 if a > 0. => [a.ln(), 1. / a, 0., -(1. / a).powi(2), 0., 0.],
        8 => [-a, -1., 0., 0., 0., 0.],
        _ => return Err("自動微分の命令または定義域が不正です。".into()),
    };
    for x in p {
        finite(x)?;
    }
    Ok(p)
}

fn build_tape(
    initial: &[f64],
    code: &[f64],
    variables: usize,
    stop: &dyn Fn() -> bool,
) -> Result<(Vec<f64>, Vec<Step>), String> {
    if variables == 0
        || variables > 16
        || variables > initial.len()
        || initial.len() > 128
        || code.len() > 3 * 512
        || !code.len().is_multiple_of(3)
        || code.is_empty()
    {
        return Err("自動微分の変数数・テープ形状・上限が不正です。".into());
    }
    let mut values = initial.to_vec();
    let mut steps = Vec::new();
    for inst in code.as_chunks::<3>().0 {
        cancelled(stop)?;
        let op = integer(inst[0], 0, 8)?;
        let a = integer(inst[1], 0, values.len() - 1)?;
        let b = if op <= 3 {
            integer(inst[2], 0, values.len() - 1)?
        } else {
            0
        };
        let p = partials(op, values[a], values[b])?;
        values.push(p[0]);
        steps.push(Step { a, b, p });
    }
    Ok((values, steps))
}

fn reverse_row(
    steps: &[Step],
    initial_len: usize,
    variables: usize,
    target: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let mut adjoint = vec![0.; initial_len + steps.len()];
    adjoint[target] = 1.;
    for (k, s) in steps.iter().enumerate().rev() {
        cancelled(stop)?;
        let d = adjoint[initial_len + k];
        if d == 0. {
            continue;
        }
        adjoint[s.a] = finite(adjoint[s.a] + d * s.p[1])?;
        adjoint[s.b] = finite(adjoint[s.b] + d * s.p[2])?;
    }
    adjoint.truncate(variables);
    Ok(adjoint)
}

fn jacobian(
    initial: &[f64],
    code: &[f64],
    outputs: &[f64],
    variables: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if outputs.is_empty() || outputs.len() > 16 {
        return Err("Jacobian の出力数は1〜16です。".into());
    }
    let (values, steps) = build_tape(initial, code, variables, stop)?;
    let targets: Vec<usize> = outputs
        .iter()
        .map(|&index| integer(index, 0, values.len() - 1))
        .collect::<Result<_, _>>()?;
    let mut result: Vec<f64> = targets.iter().map(|&index| values[index]).collect();
    for target in targets {
        cancelled(stop)?;
        result.extend(reverse_row(&steps, initial.len(), variables, target, stop)?);
    }
    Ok(result)
}

fn tape(
    initial: &[f64],
    code: &[f64],
    variables: usize,
    hessian: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let (values, steps) = build_tape(initial, code, variables, stop)?;
    let last = values.len() - 1;
    let mut result = vec![values[last]];
    if !hessian {
        result.extend(reverse_row(&steps, initial.len(), variables, last, stop)?);
        return Ok(result);
    }
    let n = variables;
    let mut grad = vec![vec![0.; n]; initial.len()];
    let mut hess = vec![vec![0.; n * n]; initial.len()];
    for k in 0..n {
        grad[k][k] = 1.;
    }
    for s in &steps {
        cancelled(stop)?;
        let [_, fa, fb, faa, fab, fbb] = s.p;
        let a = &grad[s.a];
        let b = &grad[s.b];
        let mut g = vec![0.; n];
        let mut h = vec![0.; n * n];
        for row in 0..n {
            g[row] = finite(fa * a[row] + fb * b[row])?;
            for col in 0..n {
                let k = row * n + col;
                h[k] = finite(
                    fa * hess[s.a][k]
                        + fb * hess[s.b][k]
                        + faa * a[row] * a[col]
                        + fab * (a[row] * b[col] + b[row] * a[col])
                        + fbb * b[row] * b[col],
                )?;
            }
        }
        grad.push(g);
        hess.push(h);
    }
    result.extend_from_slice(&grad[last]);
    result.extend_from_slice(&hess[last]);
    Ok(result)
}

fn axis_sum(
    values: &[f64],
    dims: &[f64],
    axis: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if dims.is_empty() || dims.len() > 4 || axis >= dims.len() {
        return Err("テンソルの階数・軸が不正です。".into());
    }
    let dims: Vec<usize> = dims
        .iter()
        .map(|&x| integer(x, 1, 4096))
        .collect::<Result<_, _>>()?;
    let total = dims
        .iter()
        .try_fold(1usize, |a, &b| a.checked_mul(b).filter(|v| *v <= 4096))
        .ok_or("テンソルの要素数が上限を超えています。")?;
    if total != values.len() {
        return Err("テンソルの形状と要素数が一致しません。".into());
    }
    let inner = dims[axis + 1..].iter().product::<usize>();
    let size = dims[axis];
    let mut out = vec![0.; total / size];
    for (idx, &v) in values.iter().enumerate() {
        cancelled(stop)?;
        let k = (idx / (inner * size)) * inner + idx % inner;
        out[k] = finite(out[k] + v)?;
    }
    Ok(out)
}

fn derivative(a: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    a.chunks_exact(y.len())
        .map(|row| finite(row.iter().zip(y).map(|(a, b)| a * b).sum()))
        .collect()
}

fn shifted(y: &[f64], k: &[f64], h: f64) -> Result<Vec<f64>, String> {
    y.iter()
        .zip(k)
        .map(|(&y, &k)| finite(k.mul_add(h, y)))
        .collect()
}

fn rk4(a: &[f64], y: &[f64], h: f64) -> Result<Vec<f64>, String> {
    let k1 = derivative(a, y)?;
    let k2 = derivative(a, &shifted(y, &k1, h / 2.)?)?;
    let k3 = derivative(a, &shifted(y, &k2, h / 2.)?)?;
    let k4 = derivative(a, &shifted(y, &k3, h)?)?;
    (0..y.len())
        .map(|j| finite(y[j] + (h / 6.) * (k1[j] + 2. * k2[j] + 2. * k3[j] + k4[j])))
        .collect()
}

fn ode(
    a: &[f64],
    initial: &[f64],
    time: f64,
    tol: f64,
    trials: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let n = initial.len();
    if n == 0
        || n > 16
        || a.len() != n * n
        || !(0. ..=1e6).contains(&time)
        || !(1e-12..=1.).contains(&tol)
        || trials == 0
        || trials > 4096
    {
        return Err("ODE の次元・時刻・許容誤差・上限が不正です。".into());
    }
    let mut y = initial.to_vec();
    let mut t = 0.;
    let mut h = time / 16.;
    for _ in 0..trials {
        cancelled(stop)?;
        if t >= time {
            return Ok(y);
        }
        h = h.min(time - t);
        if h <= 0. || t + h <= t {
            return Err("ODE 刻みが小さすぎます。".into());
        }
        let coarse = rk4(a, &y, h);
        let fine = rk4(a, &y, h / 2.).and_then(|mid| rk4(a, &mid, h / 2.));
        let error = match (&coarse, &fine) {
            (Ok(c), Ok(f)) => c
                .iter()
                .zip(f)
                .map(|(a, b)| (a - b).abs() / 15.)
                .fold(0., f64::max),
            _ => f64::INFINITY,
        };
        if error <= tol {
            y = fine?;
            t += h;
            if t >= time {
                return Ok(y);
            }
        }
        let scale = if error == 0. {
            2.
        } else {
            (0.9 * (tol / error).powf(0.2)).clamp(0.2, 2.)
        };
        h *= scale;
    }
    Err("ODE が最大試行内に指定時刻へ到達しませんでした。".into())
}

fn heat(
    initial: &[f64],
    alpha: f64,
    dx: f64,
    dt: f64,
    steps: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if initial.len() < 3
        || initial.len() > 4096
        || alpha < 0.
        || dx <= 0.
        || dt <= 0.
        || steps == 0
        || steps > 4096
        || initial.len().saturating_mul(steps) > 1_000_000
        || initial.iter().any(|&v| v < 0.)
    {
        return Err("熱拡散の入力・反復上限が不正です。".into());
    }
    let r = finite((alpha / dx) * (dt / dx))?;
    if !(0. ..=0.5).contains(&r) {
        return Err("陽解法の安定条件 alpha*dt/dx² <= 0.5 を満たしません。".into());
    }
    let mut y = initial.to_vec();
    let mut next = y.clone();
    for _ in 0..steps {
        cancelled(stop)?;
        for k in 1..y.len() - 1 {
            next[k] = finite((1. - 2. * r) * y[k] + r * y[k - 1] + r * y[k + 1])?;
        }
        std::mem::swap(&mut y, &mut next);
    }
    Ok(y)
}

pub(super) fn run(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let result = match kind {
        K::ScientificTapeGradient | K::ScientificTapeHessian => tape(
            &list(lists, 0, 128)?,
            &list(lists, 1, 1536)?,
            setting(lists, 2, 16)?,
            kind == K::ScientificTapeHessian,
            stop,
        )?,
        K::ScientificTapeJacobian => jacobian(
            &list(lists, 0, 128)?,
            &list(lists, 1, 1536)?,
            &list(lists, 2, 16)?,
            setting(lists, 3, 16)?,
            stop,
        )?,
        K::ScientificTensorAxisSum => axis_sum(
            &list(lists, 0, 4096)?,
            &list(lists, 1, 4)?,
            integer(scalar(lists, 2)?, 0, 3)?,
            stop,
        )?,
        K::ScientificOdeLinear => ode(
            &list(lists, 0, 256)?,
            &list(lists, 1, 16)?,
            scalar(lists, 2)?,
            scalar(lists, 3)?,
            setting(lists, 4, 4096)?,
            stop,
        )?,
        K::ScientificHeat1d => heat(
            &list(lists, 0, 4096)?,
            scalar(lists, 1)?,
            scalar(lists, 2)?,
            scalar(lists, 3)?,
            setting(lists, 4, 4096)?,
            stop,
        )?,
        _ => return Err("未知の数学ノードです。".into()),
    };
    output(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn derivatives_of_x_squared_y() {
        let code = [2., 0., 0., 2., 2., 1.];
        assert_eq!(
            tape(&[2., 3.], &code, 2, false, &|| false).unwrap(),
            vec![12., 12., 4.]
        );
        assert_eq!(
            tape(&[2., 3.], &code, 2, true, &|| false).unwrap(),
            vec![12., 12., 4., 6., 4., 4., 0.]
        );
        assert!(tape(&[0.], &[7., 0., 0.], 1, false, &|| false).is_err());
        assert!(tape(&[1.], &[0., 9., 0.], 1, false, &|| false).is_err());
    }
    #[test]
    fn jacobian_respects_output_order_and_shared_tape() {
        // f = (xy, x+y, x), evaluated at (2,3).
        let initial = [2., 3.];
        let code = [2., 0., 1., 0., 0., 1.];
        assert_eq!(
            jacobian(&initial, &code, &[2., 3., 0.], 2, &|| false).unwrap(),
            vec![6., 5., 2., 3., 2., 1., 1., 1., 0.]
        );
        assert_eq!(
            jacobian(&initial, &code, &[3., 3.], 2, &|| false).unwrap(),
            vec![5., 5., 1., 1., 1., 1.]
        );
        assert!(jacobian(&initial, &code, &[4.], 2, &|| false).is_err());
        assert!(jacobian(&initial, &code, &[2.5], 2, &|| false).is_err());
        assert!(jacobian(&initial, &code, &[], 2, &|| false).is_err());
        assert!(jacobian(&initial, &code, &[2.], 2, &|| true).is_err());
    }

    #[test]
    fn tensor_ode_and_heat_oracles() {
        assert_eq!(
            axis_sum(&[1., 2., 3., 4., 5., 6., 7., 8.], &[2., 2., 2.], 1, &|| {
                false
            })
            .unwrap(),
            vec![4., 6., 12., 14.]
        );
        let y = ode(&[1.], &[1.], 1., 1e-10, 4096, &|| false).unwrap();
        assert!((y[0] - std::f64::consts::E).abs() < 1e-7);
        assert_eq!(
            heat(&[0., 100., 0.], 1., 1., 0.25, 1, &|| false).unwrap(),
            vec![0., 50., 0.]
        );
        assert!(heat(&[0., 100., 0.], 1., 1., 0.6, 1, &|| false).is_err());
        assert!(ode(&[1.], &[1.], 1., 1e-10, 4096, &|| true).is_err());
    }
}
