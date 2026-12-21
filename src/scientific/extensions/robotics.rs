//! Offline robot joint-space tools; no hardware control.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use super::{finite, integer, list, output, scalar, setting};
use crate::engine::{cancelled, finite_point};
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, i, n};

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ScientificRobotYawFk => ext_spec!(
            "3軸アーム順運動学",
            "点",
            "基部ヨーと同一平面の2Rピッチ関節。原点・肘・先端。角度は度、長さはモデル単位。",
            "robot 3d yaw pitch forward kinematics ロボット 順運動学",
            Point,
            [
                n("l1", "第1リンク", 40., 0.01, 1e5, 1.),
                n("l2", "第2リンク", 30., 0.01, 1e5, 1.),
                n("yaw", "基部ヨー (度)", 0., -360., 360., 1.),
                n("q1", "第1ピッチ (度)", 30., -360., 360., 1.),
                n("q2", "第2ピッチ (度)", 60., -360., 360., 1.)
            ]
        ),
        K::ScientificRobotYawIk => ext_spec!(
            "3軸アーム逆運動学",
            "数値",
            "正の半径方向を選ぶヨー+平面2Rの解析解 [yaw,q1,q2] (度)。軸上・肘の特異姿勢はエラー。",
            "robot 3d yaw pitch inverse kinematics ロボット 逆運動学",
            Number,
            [
                n("l1", "第1リンク", 40., 0.01, 1e5, 1.),
                n("l2", "第2リンク", 30., 0.01, 1e5, 1.),
                g("target", "目標点", DataType::Point),
                i("branch", "肘 0:正 1:負", 0., 0., 1.)
            ]
        ),
        K::ScientificRobotTrajectory => ext_spec!(
            "関節軌道・三次補間",
            "数値",
            "関節角を度で入力。両端速度0の三次補間。各行 [時刻(s),各関節角(度)]。上下限を検証。",
            "robot joint trajectory cubic interpolation 軌道 関節制限",
            Number,
            [
                g("start", "開始角", DataType::Number),
                g("end", "終了角", DataType::Number),
                g("lower", "下限", DataType::Number),
                g("upper", "上限", DataType::Number),
                n("duration", "時間 (s)", 1., 1e-6, 1e6, 0.1),
                i("samples", "標本数", 101., 2., 512.)
            ]
        ),
        K::ScientificRobot2rClearance => ext_spec!(
            "平面2R・連続軌道クリアランス",
            "数値",
            "線形関節補間、円障害物、リンク円カプセル。出力 [判定(1安全/-1接触/0不明),保守下限,標本最小距離]。モデル単位。",
            "robot continuous collision clearance circle sweep 衝突検証",
            Number,
            [
                n("l1", "第1リンク", 40., 0.01, 1e5, 1.),
                n("l2", "第2リンク", 30., 0.01, 1e5, 1.),
                g("start", "開始角2個 (度)", DataType::Number),
                g("end", "終了角2個 (度)", DataType::Number),
                g("obstacle", "障害物中心 XY", DataType::Point),
                n("radius", "障害物半径 + リンク半径", 1., 0., 1e6, 0.1),
                i("samples", "標本数", 101., 2., 512.)
            ]
        ),
        _ => None,
    }
}

fn arm(
    l1: f64,
    l2: f64,
    q1: f64,
    q2: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<[f64; 3]>, String> {
    let v = [
        Value::Number(l1),
        Value::Number(l2),
        Value::Number(q1),
        Value::Number(q2),
    ];
    let out = crate::mechanism_nodes::run(K::MechArm2r, &v.iter().collect::<Vec<_>>(), stop)?;
    let Some(Value::Curve(c)) = out.first() else {
        return Err("既存2R順運動学の出力が不正です。".into());
    };
    if c.points.len() != 3 || c.points.iter().any(|&p| !finite_point(p)) {
        return Err("2Rの関節座標が不正です。".into());
    }
    Ok(c.points.clone())
}

fn yaw_fk(
    l1: f64,
    l2: f64,
    yaw: f64,
    q1: f64,
    q2: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    if !(-360. ..=360.).contains(&yaw) {
        return Err("基部ヨーは -360〜360 度です。".into());
    }
    let (s, c) = yaw.to_radians().sin_cos();
    arm(l1, l2, q1, q2, stop)?
        .into_iter()
        .map(|p| {
            let p = [c * p[0], s * p[0], p[1]];
            if finite_point(p) {
                Ok(Value::Point(p))
            } else {
                Err("3D関節座標が不正です。".into())
            }
        })
        .collect()
}

fn yaw_ik(
    l1: f64,
    l2: f64,
    target: [f64; 3],
    branch: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let [x, y, z] = target;
    let r = finite(x.hypot(y))?;
    if r <= 1e-10 * l1.max(l2) {
        return Err("基部軸上のヨー姿勢を一意に決められません。".into());
    }
    let v = [
        Value::Number(l1),
        Value::Number(l2),
        Value::Number(r),
        Value::Number(z),
        Value::Number(branch as f64),
    ];
    let out =
        crate::mechanism_nodes::run(K::MechArm2rInverse, &v.iter().collect::<Vec<_>>(), stop)?;
    if out.len() != 2 {
        return Err("既存2R逆運動学の出力が不正です。".into());
    }
    let yaw = finite(y.atan2(x).to_degrees())?;
    let q1 = finite(out[0].number()?)?;
    let q2 = finite(out[1].number()?)?;
    // For the planar positional Jacobian det J = l1*l2*sin(q2).
    // A dimensionless threshold avoids confusing units or link scale.
    if q2.to_radians().sin().abs() <= 1e-8 {
        return Err("肘が伸び切り又は折り畳みの特異姿勢です。".into());
    }
    // The reused planar IK tolerates a small reach-boundary error. Verify
    // the actual three-dimensional endpoint before accepting its result.
    let fk = yaw_fk(l1, l2, yaw, q1, q2, stop)?;
    let Some(Value::Point(tip)) = fk.last() else {
        return Err("逆運動学の検証用先端がありません。".into());
    };
    let residual = (tip[0] - x).hypot(tip[1] - y).hypot(tip[2] - z);
    if finite(residual)? > 1e-9 * (l1 + l2) {
        return Err("逆運動学の先端残差が許容範囲外です。".into());
    }
    Ok(vec![yaw, q1, q2])
}

fn trajectory(
    start: &[f64],
    end: &[f64],
    lo: &[f64],
    hi: &[f64],
    duration: f64,
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let n = start.len();
    if n == 0
        || n > 16
        || end.len() != n
        || lo.len() != n
        || hi.len() != n
        || duration <= 0.
        || !(2..=512).contains(&count)
    {
        return Err("軌道の次元、時間、標本数が不正です。".into());
    }
    for (j, &s) in start.iter().enumerate() {
        if lo[j] > hi[j] || s < lo[j] || s > hi[j] || end[j] < lo[j] || end[j] > hi[j] {
            return Err("関節角が指定上下限を超えています。".into());
        }
    }
    let mut result = Vec::with_capacity(count * (n + 1));
    for k in 0..count {
        cancelled(stop)?;
        let t = k as f64 / (count - 1) as f64;
        let f = t * t * (3. - 2. * t);
        result.push(finite(duration * t)?);
        for (&s, &e) in start.iter().zip(end) {
            result.push(finite((1. - f) * s + f * e)?);
        }
    }
    Ok(result)
}

fn segment_distance(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> Result<f64, String> {
    use crate::engine::{dot, length, sub};
    let d = sub(b, a);
    let q = sub(p, a);
    let dd = finite(dot(d, d))?;
    if dd <= 0. {
        return Err("リンク長が小さすぎます。".into());
    }
    let t = finite(dot(q, d) / dd)?.clamp(0., 1.);
    finite(length([q[0] - t * d[0], q[1] - t * d[1], q[2] - t * d[2]]))
}

#[allow(clippy::too_many_arguments)]
fn clearance(
    l1: f64,
    l2: f64,
    start: &[f64],
    end: &[f64],
    p: [f64; 3],
    radius: f64,
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if l1 <= 0.
        || l2 <= 0.
        || start.len() != 2
        || end.len() != 2
        || p[2] != 0.
        || radius < 0.
        || !(2..=512).contains(&count)
    {
        return Err("クリアランスのリンク、障害物、角度または標本数が不正です。".into());
    }
    let d1 = finite((end[0] - start[0]).to_radians().abs())?;
    let d2 = finite((end[1] - start[1]).to_radians().abs())?;
    // Lipschitz bound: every point of each link moves no faster in normalized
    // time than the sum of link lengths times the absolute joint speeds.
    let travel = finite(l1 * d1 + l2 * (d1 + d2))?;
    let mut minimum = f64::INFINITY;
    for k in 0..count {
        cancelled(stop)?;
        let t = k as f64 / (count - 1) as f64;
        let a = arm(
            l1,
            l2,
            (1. - t) * start[0] + t * end[0],
            (1. - t) * start[1] + t * end[1],
            stop,
        )?;
        for pair in a.windows(2) {
            minimum = minimum.min(finite(segment_distance(p, pair[0], pair[1])? - radius)?);
        }
    }
    // Every trajectory point is within half a sample interval of a sample.
    // Conservative rounding margin; not a formal interval-arithmetic certificate.
    let margin = 1e-10 * (1. + l1 + l2 + radius + p[0].abs() + p[1].abs() + travel);
    let lower = finite(minimum - travel / (2. * (count - 1) as f64) - margin)?;
    let status = if minimum <= 0. {
        -1.
    } else if lower > 0. {
        1.
    } else {
        0.
    };
    Ok(vec![status, lower, minimum])
}

pub(super) fn run(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let result = match kind {
        K::ScientificRobotYawFk => {
            return yaw_fk(
                scalar(lists, 0)?,
                scalar(lists, 1)?,
                scalar(lists, 2)?,
                scalar(lists, 3)?,
                scalar(lists, 4)?,
                stop,
            );
        }
        K::ScientificRobotYawIk => yaw_ik(
            scalar(lists, 0)?,
            scalar(lists, 1)?,
            super::point(lists, 2)?,
            integer(scalar(lists, 3)?, 0, 1)?,
            stop,
        )?,
        K::ScientificRobotTrajectory => trajectory(
            &list(lists, 0, 16)?,
            &list(lists, 1, 16)?,
            &list(lists, 2, 16)?,
            &list(lists, 3, 16)?,
            scalar(lists, 4)?,
            setting(lists, 5, 512)?,
            stop,
        )?,
        K::ScientificRobot2rClearance => clearance(
            scalar(lists, 0)?,
            scalar(lists, 1)?,
            &list(lists, 2, 2)?,
            &list(lists, 3, 2)?,
            super::point(lists, 4)?,
            scalar(lists, 5)?,
            setting(lists, 6, 512)?,
            stop,
        )?,
        _ => return Err("未知のロボットノードです。".into()),
    };
    output(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn three_axes_and_joint_limits() {
        let fk = yaw_fk(2., 1., 90., 0., 90., &|| false).unwrap();
        let Value::Point(p) = fk[2] else {
            panic!("expected point")
        };
        assert!(p[0].abs() < 1e-10 && (p[1] - 2.).abs() < 1e-10 && (p[2] - 1.).abs() < 1e-10);
        let ik = yaw_ik(2., 1., [0., 2., 1.], 0, &|| false).unwrap();
        for (a, b) in ik.iter().zip([90., 0., 90.]) {
            assert!((a - b).abs() < 1e-10);
        }
        assert!(yaw_ik(2., 1., [0., 0., 1.], 0, &|| false).is_err());
        assert!(yaw_ik(2., 1., [0., 10., 1.], 0, &|| false).is_err());
        for target in [[3., 0., 0.], [1., 0., 0.]] {
            let error = yaw_ik(2., 1., target, 0, &|| false).unwrap_err();
            assert!(error.contains("特異姿勢"), "{error}");
        }
        let alternate = yaw_ik(2., 1., [0., 2., 1.], 1, &|| false).unwrap();
        assert!(alternate[2] < 0.);
        assert!(yaw_fk(2., 1., 361., 0., 0., &|| false).is_err());
        assert!(yaw_ik(0.001, 1., [0., 1., 1.], 0, &|| false).is_err());
        assert_eq!(
            trajectory(&[0.], &[90.], &[-90.], &[90.], 2., 3, &|| false).unwrap(),
            vec![0., 0., 1., 45., 2., 90.]
        );
        assert!(trajectory(&[0.], &[91.], &[-90.], &[90.], 2., 3, &|| false).is_err());
    }
    #[test]
    fn swept_clearance_is_conservative() {
        assert_eq!(
            clearance(
                2.,
                1.,
                &[0., 0.],
                &[90., 0.],
                [10., 10., 0.],
                1.,
                3,
                &|| false
            )
            .unwrap()[0],
            1.
        );
        assert_eq!(
            clearance(2., 1., &[0., 0.], &[90., 0.], [1., 0., 0.], 0.1, 3, &|| {
                false
            })
            .unwrap()[0],
            -1.
        );
        assert!(
            clearance(2., 1., &[0., 0.], &[90., 0.], [1., 0., 0.], 0.1, 3, &|| {
                true
            })
            .is_err()
        );
    }
}
