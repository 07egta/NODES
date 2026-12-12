//! Linear SI-unit structural checks. Not a design-code verification tool.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use super::{finite, integer, list, output, scalar};
use crate::engine::cancelled;
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, n};
use solidcraft_sketch::linalg::{Mat, least_squares};

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ScientificCantilever => ext_spec!(
            "片持ち梁・先端荷重",
            "数値",
            "小変形 Euler–Bernoulli 梁。先端集中荷重による位置 x の変位(m)、傾き(rad)、曲げモーメント(Nm)。",
            "cantilever beam structural analysis 片持ち梁 構造解析",
            Number,
            [
                n("length", "梁長 (m)", 2., 1e-6, 1e6, 0.1),
                n("young", "ヤング率 (Pa)", 2e11, 1., 1e15, 1e8),
                n("inertia", "断面二次モーメント (m⁴)", 1e-6, 1e-18, 1e6, 1e-7),
                n("load", "先端荷重 (N)", 100., -1e9, 1e9, 1.),
                n("x", "固定端からの位置 (m)", 2., 0., 1e6, 0.1)
            ]
        ),
        K::ScientificTruss2d => ext_spec!(
            "2D トラス・線形変位",
            "数値",
            "SI単位、ピン接合、微小変形。節点XY、部材(i,j,E,A)、節点荷重XY、固定自由度番号。変位XY(m)。",
            "truss linear finite element structural analysis トラス 有限要素",
            Number,
            [
                g("nodes", "節点 XY (m)", DataType::Number),
                g("members", "部材 i,j,E(Pa),A(m²)", DataType::Number),
                g("loads", "節点荷重 XY (N)", DataType::Number),
                g("fixed", "固定自由度 (0始まり)", DataType::Number)
            ]
        ),
        K::ScientificTruss2dForces => ext_spec!(
            "2D トラス・反力と軸力",
            "数値",
            "線形ピン接合トラス。各節点の拘束反力 [Rx,Ry] (N)、次に入力部材順の軸力 (N、引張正) を返す。自由自由度の反力は0。設計認証用ではない。",
            "truss structural reaction axial force トラス 支点反力 軸力",
            Number,
            [
                g("nodes", "節点 XY (m)", DataType::Number),
                g("members", "部材 i,j,E(Pa),A(m²)", DataType::Number),
                g("loads", "節点荷重 XY (N)", DataType::Number),
                g("fixed", "固定自由度 (0始まり)", DataType::Number)
            ]
        ),
        K::ScientificThermalResistance => ext_spec!(
            "壁の定常熱流束",
            "数値",
            "均質層の厚さ(m)と熱伝導率(W/(m K))の直列熱抵抗。表面温度差 K から W/m²。表面熱伝達は含まない。",
            "thermal resistance wall conduction 建築環境 熱貫流",
            Number,
            [
                g("thickness", "各層厚さ (m)", DataType::Number),
                g("conductivity", "各層熱伝導率 (W/(m K))", DataType::Number),
                n("delta", "表面温度差 (K)", 20., -1000., 1000., 1.)
            ]
        ),
        _ => None,
    }
}

fn cantilever(l: f64, e: f64, inertia: f64, load: f64, x: f64) -> Result<Vec<f64>, String> {
    if l <= 0. || e <= 0. || inertia <= 0. || x < 0. || x > l {
        return Err("梁の長さ、材料、断面、評価位置が不正です。".into());
    }
    let ei = finite(e * inertia)?;
    if ei <= 0. {
        return Err("曲げ剛性が小さすぎます。".into());
    }
    Ok(vec![
        finite(load * x * x * (3. * l - x) / (6. * ei))?,
        finite(load * x * (2. * l - x) / (2. * ei))?,
        finite(load * (l - x))?,
    ])
}

fn truss_solution(
    coords: &[f64],
    members: &[f64],
    loads: &[f64],
    fixed: &[f64],
    stop: &dyn Fn() -> bool,
) -> Result<(Vec<f64>, Mat), String> {
    let nd = coords.len();
    if !(4..=64).contains(&nd)
        || !nd.is_multiple_of(2)
        || loads.len() != nd
        || members.is_empty()
        || !members.len().is_multiple_of(4)
        || members.len() > 1024
        || fixed.is_empty()
        || fixed.len() > nd
    {
        return Err("トラスの節点・部材・荷重・拘束の形状または上限が不正です。".into());
    }
    let mut locked = vec![false; nd];
    for &d in fixed {
        locked[integer(d, 0, nd - 1)?] = true;
    }
    let free: Vec<_> = (0..nd).filter(|&d| !locked[d]).collect();
    let mut k = Mat::zeros(nd, nd);
    for m in members.as_chunks::<4>().0 {
        cancelled(stop)?;
        let a = integer(m[0], 0, nd / 2 - 1)?;
        let b = integer(m[1], 0, nd / 2 - 1)?;
        let dx = finite(coords[2 * b] - coords[2 * a])?;
        let dy = finite(coords[2 * b + 1] - coords[2 * a + 1])?;
        let l = finite(dx.hypot(dy))?;
        if a == b || l <= 1e-12 || m[2] <= 0. || m[3] <= 0. {
            return Err("ゼロ長部材または無効な材料・断面です。".into());
        }
        let ea = finite(m[2] * m[3] / l)?;
        if ea <= 0. {
            return Err("部材剛性が小さすぎます。".into());
        }
        let v = [-dx / l, -dy / l, dx / l, dy / l];
        let ids = [2 * a, 2 * a + 1, 2 * b, 2 * b + 1];
        for (r, &i) in ids.iter().enumerate() {
            for (c, &j) in ids.iter().enumerate() {
                k.set(i, j, finite(k.get(i, j) + ea * v[r] * v[c])?);
            }
        }
    }
    let mut out = vec![0.; nd];
    if free.is_empty() {
        return Ok((out, k));
    }
    let n = free.len();
    let mut reduced = Mat::zeros(n, n);
    let mut rhs = Vec::with_capacity(n);
    // Normalize the stiffness matrix before the existing rank-aware QR solve.
    let scale = free.iter().map(|&i| k.get(i, i).abs()).fold(0., f64::max);
    if scale <= 0. {
        return Err("自由自由度の剛性がありません。".into());
    }
    for (r, &i) in free.iter().enumerate() {
        rhs.push(finite(loads[i] / scale)?);
        for (c, &j) in free.iter().enumerate() {
            reduced.set(r, c, finite(k.get(i, j) / scale)?);
        }
    }
    cancelled(stop)?;
    let u = least_squares(&reduced, &rhs).ok_or("トラスが不安定、拘束不足、または悪条件です。")?;
    cancelled(stop)?;
    for (j, &d) in free.iter().enumerate() {
        out[d] = finite(u[j])?;
    }
    // Check equilibrium of every unrestrained degree, not the QR objective alone.
    for &i in &free {
        let mut internal = 0.;
        let mut scale = loads[i].abs().max(1e-12);
        for (j, &v) in out.iter().enumerate() {
            let term = finite(k.get(i, j) * v)?;
            internal = finite(internal + term)?;
            scale = finite(scale + term.abs())?;
        }
        // A large force on a locked DOF must not mask a free-DOF residual.
        if finite(internal - loads[i])?.abs() > 1e-7 * scale {
            return Err("トラスの釣合い残差が許容値を超えました。".into());
        }
    }
    Ok((out, k))
}

fn truss(
    coords: &[f64],
    members: &[f64],
    loads: &[f64],
    fixed: &[f64],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    truss_solution(coords, members, loads, fixed, stop).map(|(u, _)| u)
}

fn truss_forces(
    coords: &[f64],
    members: &[f64],
    loads: &[f64],
    fixed: &[f64],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let (u, k) = truss_solution(coords, members, loads, fixed, stop)?;
    let mut result = vec![0.; u.len()];
    // K*u - F is the support force on a locked degree of freedom.
    // The same stiffness assembly/solver is used for the displacement node.
    for &d in fixed {
        cancelled(stop)?;
        let i = integer(d, 0, u.len() - 1)?;
        result[i] = finite(
            u.iter()
                .enumerate()
                .map(|(j, &v)| k.get(i, j) * v)
                .sum::<f64>()
                - loads[i],
        )?;
    }
    // Member axial force = EA/L times projected relative displacement.
    for member in members.as_chunks::<4>().0 {
        cancelled(stop)?;
        let a = integer(member[0], 0, u.len() / 2 - 1)?;
        let b = integer(member[1], 0, u.len() / 2 - 1)?;
        let dx = coords[2 * b] - coords[2 * a];
        let dy = coords[2 * b + 1] - coords[2 * a + 1];
        let length = dx.hypot(dy);
        let extension =
            (dx / length) * (u[2 * b] - u[2 * a]) + (dy / length) * (u[2 * b + 1] - u[2 * a + 1]);
        result.push(finite((member[2] * member[3] / length) * extension)?);
    }
    Ok(result)
}

fn wall(
    thickness: &[f64],
    conductivity: &[f64],
    delta: f64,
    stop: &dyn Fn() -> bool,
) -> Result<f64, String> {
    if thickness.is_empty() || thickness.len() != conductivity.len() || thickness.len() > 128 {
        return Err("壁層の厚さと熱伝導率の長さが一致しません。".into());
    }
    let mut r = 0.;
    for (&d, &k) in thickness.iter().zip(conductivity) {
        cancelled(stop)?;
        if d <= 0. || k <= 0. {
            return Err("厚さと熱伝導率は正にしてください。".into());
        }
        r = finite(r + d / k)?;
    }
    if r <= 0. {
        return Err("熱抵抗が小さすぎます。".into());
    }
    finite(delta / r)
}

pub(super) fn run(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let result = match kind {
        K::ScientificCantilever => cantilever(
            scalar(lists, 0)?,
            scalar(lists, 1)?,
            scalar(lists, 2)?,
            scalar(lists, 3)?,
            scalar(lists, 4)?,
        )?,
        K::ScientificTruss2d => truss(
            &list(lists, 0, 64)?,
            &list(lists, 1, 1024)?,
            &list(lists, 2, 64)?,
            &list(lists, 3, 64)?,
            stop,
        )?,
        K::ScientificTruss2dForces => truss_forces(
            &list(lists, 0, 64)?,
            &list(lists, 1, 1024)?,
            &list(lists, 2, 64)?,
            &list(lists, 3, 64)?,
            stop,
        )?,
        K::ScientificThermalResistance => vec![wall(
            &list(lists, 0, 128)?,
            &list(lists, 1, 128)?,
            scalar(lists, 2)?,
            stop,
        )?],
        _ => return Err("未知の建築解析ノードです。".into()),
    };
    output(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn textbook_beam_and_wall() {
        let v = cantilever(2., 2e11, 1e-6, 100., 2.).unwrap();
        assert!((v[0] - 1. / 750.).abs() < 1e-14);
        assert!((v[1] - 0.001).abs() < 1e-14);
        assert_eq!(v[2], 0.);
        assert!((wall(&[0.2, 0.1], &[0.4, 0.1], 15., &|| false).unwrap() - 10.).abs() < 1e-12);
        assert!(cantilever(2., 0., 1., 1., 1.).is_err());
    }
    #[test]
    fn axial_reactions_tension_and_compression() {
        let coords = [0., 0., 2., 0.];
        let members = [0., 1., 2e11, 0.01];
        let fixed = [0., 1., 3.];
        for force in [-1000., 1000.] {
            let result =
                truss_forces(&coords, &members, &[0., 0., force, 0.], &fixed, &|| false).unwrap();
            let expected = [-force, 0., 0., 0., force];
            for (actual, expected) in result.iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-8);
            }
        }
        assert_eq!(
            truss_forces(
                &coords,
                &members,
                &[0., 7., 0., 0.],
                &[0., 1., 2., 3.],
                &|| false,
            )
            .unwrap(),
            vec![0., -7., 0., 0., 0.]
        );
        assert!(truss_forces(&coords, &members, &[0.; 4], &[0., 1.], &|| false).is_err());
        assert!(truss_forces(&coords, &members, &[0.; 4], &fixed, &|| true).is_err());
    }

    #[test]
    fn axial_member_and_mechanism() {
        let coords = [0., 0., 2., 0.];
        let members = [0., 1., 2e11, 0.01];
        let loads = [0., 0., 1000., 0.];
        let u = truss(&coords, &members, &loads, &[0., 1., 3.], &|| false).unwrap();
        assert!((u[2] - 1e-6).abs() < 1e-14);
        assert_eq!([u[0], u[1], u[3]], [0.; 3]);
        assert!(truss(&coords, &members, &loads, &[0., 1.], &|| false).is_err());
        assert!(truss(&coords, &members, &loads, &[0., 1., 3.], &|| true).is_err());
    }
}
