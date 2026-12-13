//! G-continuous free forms, using one-sided arc-length derivatives at the join.
//! The parameter speeds of the two supports need not be the same.
use super::*;
use crate::curve_geometry::KnotSide;

fn jet(g: &CurveGeometry, end: bool, order: usize) -> R<Vec<P3>> {
    let (t, side) = if end {
        (1., KnotSide::Left)
    } else {
        (0., KnotSide::Right)
    };
    if order == 0 {
        return Ok(vec![g.derivative_jet(t, 0, side)?[0]]);
    }
    let line = g.certified_regular_linear_direction(t, side)?;
    continuity_arc_jet(g, t, order, side, line)
}

fn errors(a: &[P3], b: &[P3]) -> R<[f64; 4]> {
    let mut out = [0.; 4];
    for (k, (x, y)) in a.iter().zip(b).enumerate() {
        out[k] = if k == 1 {
            continuity_norm(cross(*x, *y))
                .atan2(dot(*x, *y))
                .to_degrees()
        } else {
            continuity_norm(sub(*x, *y))
        };
        if !out[k].is_finite() {
            return Err("接続部の偏差が有限値になりません。".into());
        }
    }
    Ok(out)
}

/// Separation, tangent angle (degrees), curvature vector and its arc derivative.
pub fn form_deviation(a: &Curve, b: &Curve, order: usize) -> R<f64> {
    if order > 3 {
        return Err("測定次数は0〜3です。".into());
    }
    Ok(errors(
        &jet(&geometry(a)?, true, order)?,
        &jet(&geometry(b)?, false, order)?,
    )?[order])
}

fn verify(g: &CurveGeometry, end: bool, want: &[P3]) -> R<()> {
    let got = jet(g, end, want.len() - 1)?;
    let delta = errors(want, &got)?;
    for k in 0..want.len() {
        let bound = match k {
            0 => tol::ABS,
            1 => 0.01,
            _ => 1e-4 * (1. + continuity_norm(want[k])),
        };
        if delta[k] > bound {
            return Err(format!(
                "座標精度が不足して G{k} を満たせません。寸法やふくらみを調整してください。"
            ));
        }
    }
    Ok(())
}

fn choose(n: usize, k: usize) -> f64 {
    (0..k).fold(1., |v, j| v * (n - j) as f64 / (j + 1) as f64)
}

// At the right end the inward parameter runs opposite to the traversal.
// Invert Bézier forward differences in a frame anchored at the endpoint.
fn controls(jet: &[P3], degree: usize, speed: f64) -> Vec<P3> {
    let mut factor = 1.;
    let mut values = vec![jet[0]];
    for (k, d) in jet.iter().enumerate().skip(1) {
        factor *= speed / (degree + 1 - k) as f64;
        let mut p = scale(*d, factor);
        for (j, old) in values.iter().enumerate().skip(1) {
            let sign = if (k - j) % 2 == 1 { 1. } else { -1. };
            p = add(p, scale(sub(*old, jet[0]), sign * choose(k, j)));
        }
        values.push(add(jet[0], p));
    }
    values
}

/// Independent contact orders and endpoint speeds. Displacing the one
/// unconstrained pole after degree elevation moves t=1/2 by exactly offset.
pub fn form_blend(
    a: &Curve,
    b: &Curve,
    orders: [usize; 2],
    bulge: [f64; 2],
    offset: P3,
    stop: Stop,
) -> R<Curve> {
    stopped(stop)?;
    if orders.iter().any(|&x| x > 3)
        || bulge.iter().any(|x| !(0.01..=10.).contains(x))
        || offset.iter().any(|x| !x.is_finite())
    {
        return Err("連続性は0〜3、ふくらみは0.01〜10、移動量は有限値にしてください。".into());
    }
    let ja = jet(&geometry(a)?, true, orders[0])?;
    let jb = jet(&geometry(b)?, false, orders[1])?;
    let length = continuity_norm(sub(ja[0], jb[0]));
    if length <= tol::ABS {
        return Err("接続点が重なっています。マッチを使ってください。".into());
    }
    let d = orders[0] + orders[1] + 1;
    let mut c = controls(&ja, d, length * bulge[0]);
    c.extend(controls(&jb, d, -length * bulge[1]).into_iter().rev());
    if offset != [0.; 3] {
        let n = d + 1;
        let mut elevated = vec![c[0]];
        for i in 1..n {
            elevated.push(add(c[i], scale(sub(c[i - 1], c[i]), i as f64 / n as f64)));
        }
        elevated.push(c[d]);
        let free = orders[0] + 1;
        let gain = 2_f64.powi(n as i32) / choose(n, free);
        elevated[free] = add(elevated[free], scale(offset, gain));
        c = elevated;
    }
    let g = CurveGeometry::nurbs(NurbsCurve::bezier(c)?);
    verify(&g, false, &ja)?;
    verify(&g, true, &jb)?;
    kb::curve_value(g, stop)
}

/// End derivatives of weighted basis functions in the inward coordinate
/// measured in last-span units. This also works at nonuniform knots.
fn end_coefficients(n: &NurbsCurve, order: usize, w: &[f64]) -> R<[[f64; 4]; 4]> {
    let p = n.degree();
    let k = n.knots();
    let count = w.len();
    let h = k[count] - k[count - 1];
    let mut work = [[0.; 4]; 4];
    for j in 0..=order {
        work[j][j] = w[count - 1 - j];
    }
    let mut rows = [[0.; 4]; 4];
    rows[0] = work[0];
    for r in 1..=order {
        for i in 0..=order - r {
            let width = k[count + p - i - r] - k[count - 1 - i];
            let factor = (p + 1 - r) as f64 * (h / width);
            if !factor.is_finite() || factor <= 0. {
                return Err("終端ノットの間隔が不正です。".into());
            }
            work[i] = std::array::from_fn(|j| (work[i + 1][j] - work[i][j]) * factor);
        }
        rows[r] = work[0];
    }
    Ok(rows)
}

/// Match a clamped rational spline by changing only its last order+1 poles.
/// Solve (W C)^(k) = sum binomial(k,j) W^(k-j) C^(j) in a translated frame.
pub fn match_curve(a: &Curve, b: &Curve, level: usize, stop: Stop) -> R<Curve> {
    stopped(stop)?;
    let ga = geometry(a)?;
    let n = ga.as_nurbs().ok_or("曲線 A は NURBS にしてください。")?;
    let (p, w, knots) = (n.degree(), n.weights(), n.knots());
    if ga.domain() != n.domain()
        || n.periodic()
        || knots.iter().rev().take(p + 1).any(|&x| x != n.domain()[1])
    {
        return Err("曲線 A は反転・トリムのない終端クランプ NURBS にしてください。".into());
    }
    if level > 3 || level > p || w.len() < level + 2 {
        return Err(
            "G0〜G3 を指定し、次数は指定値以上、制御点は指定値+2 個以上にしてください。".into(),
        );
    }
    let mut points = n.control_points();
    let j = jet(&geometry(b)?, false, level)?;
    let last = points.len() - 1;
    let speed =
        continuity_norm(sub(points[last], points[last - 1])) * p as f64 * (w[last - 1] / w[last]);
    if level > 0 && (!speed.is_finite() || speed == 0.) {
        return Err("曲線 A の終端の接線が定まりません。".into());
    }
    let rows = end_coefficients(n, level, &w)?;
    let dw = rows.map(|row| row.iter().sum::<f64>());
    points[last] = j[0];
    for k in 1..=level {
        let mut rhs = [0.; 3];
        for r in 1..=k {
            rhs = add(
                rhs,
                scale(j[r], choose(k, r) * dw[k - r] * (-speed).powi(r as i32)),
            );
        }
        for i in 1..k {
            rhs = sub(rhs, scale(sub(points[last - i], j[0]), rows[k][i]));
        }
        points[last - k] = add(j[0], scale(rhs, 1. / rows[k][k]));
    }
    let g = CurveGeometry::nurbs(NurbsCurve::new(p, points, w, knots.to_vec())?);
    verify(&g, true, &j)?;
    kb::curve_value(g, stop)
}
