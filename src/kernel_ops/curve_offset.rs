//! Offset-specific curve construction and conservative sampled diagnostics.
use super::*;

const FIT_TOLERANCE: f64 = 0.01;
const MAX_FIT_CONTROLS: usize = 128;

/// The circumcentre of three points, calculated in a local frame.
fn circumcentre(a: P3, b: P3, c: P3) -> Option<P3> {
    let u = sub(b, a);
    let v = sub(c, a);
    let x = unit(u)?;
    let n = unit(cross(u, v))?;
    let y = cross(n, x);
    let bx = norm(u);
    let cx = dot(v, x);
    let cy = dot(v, y);
    if cy.abs() <= 1e-8 * norm(v) {
        return None;
    }
    let centre = add(
        a,
        add(
            scale(x, bx / 2.),
            scale(y, (dot(v, v) - bx * cx) / (2. * cy)),
        ),
    );
    centre.iter().all(|q| q.is_finite()).then_some(centre)
}

/// Recognise a circular quadratic rational curve without inferring exactness
/// from point samples alone. In every Bezier span check the five Bernstein
/// coefficients of |H_xyz - centre H_w|^2 - r^2 H_w^2, and the plane identity.
/// Positive weights turn the coefficient residual into a relative bound on
/// the squared radial residual. The test is conservative under roundoff.
fn circular(c: &Curve, g: &CurveGeometry, normal: P3, stop: Stop) -> R<Option<(P3, f64, f64)>> {
    if !g.as_nurbs().is_some_and(|n| n.degree() == 2) {
        return Ok(None);
    }
    let (pieces, _) = kb::curve_pieces(c, stop)?;
    if pieces.iter().any(|p| p.h.len() != 3) {
        return Ok(None);
    }
    let Some(piece) = pieces.iter().max_by(|a, b| {
        norm(sub(a.point_at(1.), a.point_at(0.)))
            .total_cmp(&norm(sub(b.point_at(1.), b.point_at(0.))))
    }) else {
        return Ok(None);
    };
    let Some(centre) = circumcentre(piece.point_at(0.), piece.point_at(0.5), piece.point_at(1.))
    else {
        return Ok(None);
    };
    let r = norm(sub(piece.point_at(0.), centre));
    if !r.is_finite() || r <= tol::ABS {
        return Ok(None);
    }
    let relative = (tol::ABS / r).min(1e-10);
    let binom = [1., 2., 1.];
    let mut direction = 0.0f64;
    let mut turn = 0.0f64;
    let mut previous = None;
    for piece in &pieces {
        stopped(stop)?;
        let max_w = piece.h.iter().map(|h| h[3]).fold(0.0f64, f64::max);
        let mut q = [[0.; 3]; 3];
        let mut w = [0.; 3];
        for (i, h) in piece.h.iter().enumerate() {
            if !h[3].is_finite() || h[3] <= 0. {
                return Ok(None);
            }
            w[i] = h[3] / max_w;
            q[i] = scale(
                sub([h[0] / h[3], h[1] / h[3], h[2] / h[3]], centre),
                w[i] / r,
            );
            if !w[i].is_finite()
                || w[i] <= 0.
                || !q[i].iter().all(|v| v.is_finite())
                || dot(q[i], normal).abs() > relative * w[i]
            {
                return Ok(None);
            }
        }
        for k in 0..=4 {
            let mut residual = 0.;
            let mut weight = 0.;
            for i in 0..=2 {
                if k < i || k - i > 2 {
                    continue;
                }
                let j = k - i;
                let factor = binom[i] * binom[j];
                residual += factor * (dot(q[i], q[j]) - w[i] * w[j]);
                weight += factor * w[i] * w[j];
            }
            if !residual.is_finite() || weight <= 0. || residual.abs() > relative * weight {
                return Ok(None);
            }
        }
        // Reject discontinuous or retraced arcs, including multiple revolutions.
        let a = piece.point_at(0.);
        let b = piece.point_at(0.5);
        let c = piece.point_at(1.);
        if previous.is_some_and(|p| norm(sub(a, p)) > tol::ABS) {
            return Ok(None);
        }
        previous = Some(c);
        for (p, next) in [(a, b), (b, c)] {
            let x = scale(sub(p, centre), 1. / r);
            let y = scale(sub(next, centre), 1. / r);
            let angle = dot(normal, cross(x, y)).atan2(dot(x, y));
            if !angle.is_finite() || angle.abs() <= 1e-12 {
                return Ok(None);
            }
            if direction == 0. {
                direction = angle.signum();
            }
            if angle * direction <= 0. {
                return Err("円弧の向きが途中で反転しています。".into());
            }
            turn += angle.abs();
        }
    }
    if turn > std::f64::consts::TAU + 1e-8 {
        return Err("同じ円を複数周する曲線はオフセットできません。".into());
    }
    Ok(Some((centre, r, direction)))
}

fn target(g: &CurveGeometry, t: f64, origin: P3, normal: P3, d: f64) -> R<P3> {
    let (p, tangent, curvature) = frame(g, t)?;
    if dot(sub(p, origin), normal).abs() > tol::PLANAR || dot(tangent, normal).abs() > 1e-6 {
        return Err("曲線が同じ平面上にありません。".into());
    }
    let side = unit(cross(tangent, normal)).ok_or("オフセット方向が決まりません。")?;
    // The derivative in the oriented tangent direction is 1 - d k_side.
    let stretch = 1. - d * dot(curvature, side);
    if !stretch.is_finite() || stretch <= 1e-6 {
        return Err(format!(
            "曲率半径に達するオフセットです（t={t:.6}）。折り返しが発生します。"
        ));
    }
    let q = add(p, scale(side, d));
    if !q
        .iter()
        .all(|v| v.is_finite() && v.abs() <= kb::limits::MAX_COORDINATE)
    {
        return Err("オフセット座標が範囲外です。".into());
    }
    Ok(q)
}

/// Reject sampled proper crossings, not a certificate of global simplicity.
/// All points are coplanar. Skip neighbours (also the closed seam).
fn reject_crossings(points: &[P3], normal: P3, closed: bool, stop: Stop) -> R<()> {
    let n = points.len().saturating_sub(1);
    let orient = |a: P3, b: P3, p: P3| dot(cross(sub(b, a), sub(p, a)), normal);
    for i in 0..n {
        stopped(stop)?;
        let (a, b) = (points[i], points[i + 1]);
        for j in i + 2..n {
            if closed && i == 0 && j + 1 == n {
                continue;
            }
            let (c, d) = (points[j], points[j + 1]);
            let (p, q, r, s) = (
                orient(a, b, c),
                orient(a, b, d),
                orient(c, d, a),
                orient(c, d, b),
            );
            if ((p > 0. && q < 0.) || (p < 0. && q > 0.))
                && ((r > 0. && s < 0.) || (r < 0. && s > 0.))
            {
                return Err("オフセットの標本線分に自己交差があります。".into());
            }
        }
    }
    Ok(())
}

/// General smooth offsets are not, in general, rational curves. Keep the
/// existing smooth NURBS output, but refine and check independent quarter
/// points against the fitted curve using its chord-length parameterisation.
/// No fallback to an unchecked fit. This is a sampled bound, not an exact one.
fn fitted(g: &CurveGeometry, normal: P3, distance: f64, stop: Stop) -> R<Curve> {
    let origin = g.point(0.)?;
    let closed = g.closed()?;
    let breaks = g.breaks();
    // A C0 corner has no single normal displacement. Do not bridge it silently.
    for w in breaks.windows(3) {
        stopped(stop)?;
        let t = w[1];
        let eps = (t - w[0]).min(w[2] - t) * 1e-7;
        if dot(g.tangent(t - eps)?, g.tangent(t + eps)?) < 0.999999 {
            return Err("折れ角のある曲線です。近似折れ線オフセット等を使用してください。".into());
        }
    }
    if closed && dot(g.tangent(0.)?, g.tangent(1.)?) < 0.999999 {
        return Err("閉曲線の継ぎ目に折れ角があります。".into());
    }
    for n in [16, 32, 64, 127] {
        stopped(stop)?;
        let mut ts = breaks.clone();
        ts.extend((0..=n).map(|i| i as f64 / n as f64));
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        if ts.len() > MAX_FIT_CONTROLS {
            continue;
        }
        let points = ts
            .iter()
            .map(|&t| {
                stopped(stop)?;
                target(g, t, origin, normal, distance)
            })
            .collect::<R<Vec<_>>>()?;
        let mut chord = vec![0.];
        for w in points.windows(2) {
            let length = norm(sub(w[1], w[0]));
            if !length.is_finite() || length <= tol::ABS {
                return Err("オフセットの標本が重なっています。".into());
            }
            chord.push(chord.last().copied().unwrap_or(0.) + length);
        }
        let length = chord.last().copied().unwrap_or(0.);
        if !length.is_finite() || length <= 0. {
            return Err("オフセットの長さが無効です。".into());
        }
        // Interpolation uses these same cumulative chord lengths.
        let fit = CurveGeometry::nurbs(NurbsCurve::interpolate(&points, 3, stop)?);
        let mut worst = 0.0f64;
        let mut source_samples = vec![points[0]];
        let mut fit_samples = vec![fit.point(0.)?];
        for (i, w) in ts.windows(2).enumerate() {
            stopped(stop)?;
            let mut check = [points[i]; 5];
            for (j, q) in check.iter_mut().enumerate().skip(1) {
                *q = target(
                    g,
                    w[0] + (w[1] - w[0]) * j as f64 / 4.,
                    origin,
                    normal,
                    distance,
                )?;
            }
            let mut arc = [0.; 5];
            for j in 1..5 {
                arc[j] = arc[j - 1] + norm(sub(check[j], check[j - 1]));
            }
            if !arc[4].is_finite() || arc[4] <= tol::ABS {
                return Err("オフセット区間が退化しています。".into());
            }
            for j in 1..5 {
                let u = ((chord[i] + (chord[i + 1] - chord[i]) * arc[j] / arc[4]) / length)
                    .clamp(0., 1.);
                let q = fit.point(u)?;
                let error = norm(sub(q, check[j]));
                if !error.is_finite() {
                    return Err("オフセットの近似誤差が有限ではありません。".into());
                }
                worst = worst.max(error);
                source_samples.push(check[j]);
                fit_samples.push(q);
            }
        }
        if worst <= FIT_TOLERANCE {
            reject_crossings(&source_samples, normal, closed, stop)?;
            reject_crossings(&fit_samples, normal, closed, stop)?;
            if closed && (!fit.closed()? || dot(fit.tangent(0.)?, fit.tangent(1.)?) < 0.999999) {
                continue;
            }
            return kb::curve_value(fit, stop);
        }
    }
    Err(format!(
        "オフセットの標本誤差 {FIT_TOLERANCE} mm を 128 制御点以内で確認できません。"
    ))
}

pub(super) fn run(c: &Curve, distance: f64, stop: Stop) -> R<Curve> {
    stopped(stop)?;
    if !distance.is_finite() || distance.abs() > kb::limits::MAX_COORDINATE {
        return Err("オフセット距離が無効です。".into());
    }
    let g = geometry(c)?;
    if distance == 0. {
        return Ok(c.clone());
    }
    if g.as_nurbs().is_some_and(|n| n.degree() == 1) && g.breaks().len() == 2 {
        let tangent = unit(sub(g.point(1.)?, g.point(0.)?)).ok_or("直線に長さがありません。")?;
        let mut side = cross(tangent, [0., 0., 1.]);
        if norm(side) <= 1e-12 {
            side = cross(tangent, [0., 1., 0.]);
        }
        let shift = scale(
            unit(side).ok_or("直線のオフセット方向が無効です。")?,
            distance,
        );
        return kb::curve_value(g.affine(|p| add(p, shift))?, stop);
    }
    let samples = kb::sample_curve(c, 8, stop)?;
    let plane = kb::fit_plane(&samples, Some([0., 0., 1.]))?;
    let normal = p3(plane.normal());
    if let Some((centre, r, sign)) = circular(c, &g, normal, stop)? {
        let new_r = r + sign * distance;
        if !new_r.is_finite() || new_r <= tol::ABS {
            return Err(format!("オフセットが円の曲率半径 {r:.6} mm に達します。"));
        }
        return kb::curve_value(
            g.affine(|p| add(centre, scale(sub(p, centre), new_r / r)))?,
            stop,
        );
    }
    fitted(&g, normal, distance, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_line_and_vertical_line_keep_degree_and_signed_distance() {
        for (end, expected) in [
            ([10., 0., 0.], [0., -2., 0.]),
            ([0., 0., 10.], [-2., 0., 0.]),
        ] {
            let input = Curve {
                points: vec![[0.; 3], end],
                closed: false,
                geometry: None,
            };
            let result = run(&input, 2., &|| false).unwrap();
            let g = result.geometry.unwrap();
            assert_eq!(g.as_nurbs().unwrap().degree(), 1);
            assert_eq!(g.point(0.).unwrap(), expected);
            assert_eq!(g.point(1.).unwrap(), add(end, expected));
        }
    }

    #[test]
    fn rational_circle_preserves_weights_and_radius_in_both_directions() {
        let centre = [20., -10., 3.];
        for reversed in [false, true] {
            let g = CurveGeometry::circle(centre, [0., 0., 1.], 10.).unwrap();
            let g = if reversed { g.reversed() } else { g };
            let input = kb::curve_value(g.clone(), &|| false).unwrap();
            for d in [-2., 2.] {
                let out = run(&input, d, &|| false).unwrap();
                assert!(out.closed);
                let result = out.geometry.unwrap();
                assert_eq!(result.as_nurbs().unwrap().degree(), 2);
                assert_eq!(
                    result.as_nurbs().unwrap().knots(),
                    g.as_nurbs().unwrap().knots()
                );
                for i in 0..=256 {
                    let t = i as f64 / 256.;
                    let r = if reversed { 10. - d } else { 10. + d };
                    assert!((norm(sub(result.point(t).unwrap(), centre)) - r).abs() < 1e-9);
                    assert!(
                        (norm(sub(result.point(t).unwrap(), g.point(t).unwrap())) - d.abs()).abs()
                            < 1e-9
                    );
                }
            }
            let collapse = if reversed { 10. } else { -10. };
            assert!(run(&input, collapse, &|| false).is_err());
            assert!(run(&input, collapse * 1.1, &|| false).is_err());
        }
    }

    #[test]
    fn rational_arc_retains_open_interval_and_general_ellipse_is_not_a_circle() {
        let g = CurveGeometry::arc([0.; 3], [10., 0., 0.], [0., 10., 0.], 0., 1.2).unwrap();
        let c = kb::curve_value(g.clone(), &|| false).unwrap();
        let out = run(&c, 2., &|| false).unwrap();
        assert!(!out.closed);
        let h = out.geometry.unwrap();
        assert_eq!(h.as_nurbs().unwrap().degree(), 2);
        assert!((norm(h.point(0.37).unwrap()) - 12.).abs() < 1e-9);
        let ellipse = CurveGeometry::arc([0.; 3], [10., 0., 0.], [0., 8., 0.], 0., 1.2).unwrap();
        let c = kb::curve_value(ellipse.clone(), &|| false).unwrap();
        assert!(
            circular(&c, &ellipse, [0., 0., 1.], &|| false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn sampled_crossing_is_reported_and_cancellation_is_respected() {
        let bow = [[0., 0., 0.], [2., 2., 0.], [0., 2., 0.], [2., 0., 0.]];
        assert!(reject_crossings(&bow, [0., 0., 1.], false, &|| false).is_err());
        let c = Curve {
            points: vec![[0.; 3], [1., 0., 0.]],
            closed: false,
            geometry: None,
        };
        assert!(run(&c, 1., &|| true).is_err());
        assert!(run(&c, f64::NAN, &|| false).is_err());
    }
}
