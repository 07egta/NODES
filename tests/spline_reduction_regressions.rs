use solidcraft_geom::{
    Vec3,
    bspline::{
        Dir, HPoint, MAX_SPLINE_DEGREE, NurbsSurface, SplineError, SplineResult, insert_knot,
    },
    spline_reduction::{reduce_bezier_degree, reduce_curve_knots, remove_curve_knot},
};

fn missing() -> SplineError {
    SplineError::Invalid("expected a removable knot".into())
}

#[test]
fn disjoint_spans_share_the_tolerance_but_overlapping_edits_accumulate() -> SplineResult<()> {
    fn reduce(y: &[f64]) -> SplineResult<(usize, f64)> {
        let mut knots = vec![0.];
        let mut ctrl = Vec::new();
        for (i, &value) in y.iter().enumerate() {
            knots.push(i as f64);
            ctrl.push(HPoint::weighted(Vec3::new(1e12 + i as f64, value, 0.), 1.));
        }
        knots.push((y.len() - 1) as f64);
        let result = reduce_curve_knots(1, &knots, &ctrl, 0.1, &|| false)?.ok_or_else(missing)?;
        let bound = result.position_error_bound;
        let (new_knots, new_ctrl) = result.value;
        // The difference of two piecewise-linear polynomial curves is
        // affine on each original span. Its maximum occurs at a knot.
        for &t in &knots {
            let a = de_boor(1, &knots, &ctrl, t)?;
            let b = de_boor(1, &new_knots, &new_ctrl, t)?;
            assert!(
                a.dist(b) <= bound + 1e-13,
                "t={t}: {a:?} {b:?}, bound={bound}"
            );
        }
        assert!(bound <= 0.1);
        Ok((new_ctrl.len(), bound))
    }
    // Two independent 0.075 changes are both legal under one 0.1 budget.
    let (count, bound) = reduce(&[0., 0.075, 0., -1., 0., 0.075, 0.])?;
    assert_eq!(count, 5);
    assert!((0.075..0.076).contains(&bound));
    // Each individual removal can be cheap, but a single straight line
    // would miss the middle by 0.12. Reusing 0.1 at every step is wrong.
    let (count, _) = reduce(&[0., 0.095, 0.12, 0.095, 0.])?;
    assert!((3..5).contains(&count));
    Ok(())
}

#[test]
fn adaptive_reduction_checks_all_degrees_with_an_independent_de_boor() -> SplineResult<()> {
    let mut seed = 0x2026_1212_u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 11) as f64 / ((1_u64 << 53) as f64)
    };
    for degree in 1..=MAX_SPLINE_DEGREE {
        let mut removed = 0;
        for case in 0..48 {
            let mut knots = vec![-1.; degree + 1];
            for k in 1..10 {
                let t = -1. + k as f64 * 0.2;
                knots.extend(std::iter::repeat_n(t, 1 + (k + case) % degree));
            }
            knots.extend(std::iter::repeat_n(1., degree + 1));
            let mut ctrl = (0..knots.len() - degree - 1)
                .map(|_| HPoint::weighted(Vec3::new(random(), random(), random()), 0.1 + random()))
                .collect::<Vec<_>>();
            for t in [-0.95, -0.15, 0.06, 0.95] {
                (knots, ctrl) = insert_knot(degree, &knots, &ctrl, t)?;
            }
            let tolerance = [1e-9, 0.02, 0.4, 1.5][case % 4];
            let r = reduce_curve_knots(degree, &knots, &ctrl, tolerance, &|| false)?
                .ok_or_else(missing)?;
            let (rk, rc) = r.value;
            assert!(r.position_error_bound <= tolerance);
            assert_eq!(ctrl.first(), rc.first());
            assert_eq!(ctrl.last(), rc.last());
            removed += ctrl.len() - rc.len();
            for span in knots.windows(2).filter(|s| s[0] < s[1]) {
                for f in [0., 0.13, 0.5, 0.94] {
                    let t = span[0] + f * (span[1] - span[0]);
                    let a = de_boor(degree, &knots, &ctrl, t)?;
                    let b = de_boor(degree, &rk, &rc, t)?;
                    assert!(
                        a.dist(b) <= r.position_error_bound + 2e-12,
                        "degree={degree} case={case} t={t}"
                    );
                }
            }
        }
        assert!(removed >= 48 * 4, "degree {degree} removed {removed}");
    }
    Ok(())
}

// Independent point oracle: de Boor recursion, not the removal equations
// or the production local-basis evaluator.
fn de_boor(p: usize, knots: &[f64], ctrl: &[HPoint], u: f64) -> SplineResult<Vec3> {
    let n = ctrl.len();
    let k = if u == knots[n] {
        n - 1
    } else {
        knots[..n].partition_point(|&x| x <= u) - 1
    };
    let mut d = ctrl[k - p..=k].to_vec();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = k - p + j;
            let den = knots[i + p + 1 - r] - knots[i];
            let a = (u - knots[i]) / den;
            d[j] = d[j - 1] * (1.0 - a) + d[j] * a;
        }
    }
    d[p].project().ok_or_else(missing)
}

#[test]
fn fixed_seed_all_degrees_and_scales() -> SplineResult<()> {
    let mut seed = 0x259_2026_1206_u64;
    let mut rand = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 11) as f64 / ((1_u64 << 53) as f64)
    };
    for p in 1..=MAX_SPLINE_DEGREE {
        for case in 0..256 {
            let scale = [1e-7, 1.0, 1e6][case % 3];
            let mut knots = vec![0.0; p + 1];
            knots.extend(std::iter::repeat_n(0.3, 1 + case % p));
            knots.extend([0.7]);
            knots.extend(std::iter::repeat_n(1.0, p + 1));
            let ctrl: Vec<_> = (0..knots.len() - p - 1)
                .map(|_| {
                    HPoint::weighted(
                        Vec3::new(rand(), rand(), rand()) * scale,
                        0.25 + 3.75 * rand(),
                    )
                })
                .collect();
            let u = if case.is_multiple_of(2) {
                0.3
            } else {
                0.05 + 0.9 * rand()
            };
            let (k, c) = insert_knot(p, &knots, &ctrl, u)?;
            let removed = remove_curve_knot(p, &k, &c, u, scale * 1e-8)?.ok_or_else(missing)?;
            let (rk, rc) = removed.value;
            assert_eq!(rk, knots);
            assert_eq!(rc.len(), ctrl.len());
            for j in 0..=16 {
                let t = j as f64 / 16.0;
                let a = de_boor(p, &k, &c, t)?;
                let b = de_boor(p, &rk, &rc, t)?;
                assert!(a.dist(b) <= removed.position_error_bound + scale * 1e-13);
                let original = de_boor(p, &knots, &ctrl, t)?;
                assert!(original.dist(b) <= scale * 1e-9);
            }
        }
    }
    Ok(())
}

#[test]
fn rational_circle_repeated_knots_and_clustered_knots() -> SplineResult<()> {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let ctrl = [
        HPoint::weighted(Vec3::X, 1.0),
        HPoint::weighted(Vec3::new(1.0, 1.0, 0.0), w),
        HPoint::weighted(Vec3::Y, 1.0),
    ];
    for u in [f64::EPSILON, 0.25, 1.0 - f64::EPSILON] {
        let (k, c) = insert_knot(2, &knots, &ctrl, u)?;
        let (kk, cc) = insert_knot(2, &k, &c, u)?;
        let a = remove_curve_knot(2, &kk, &cc, u, 1e-10)?.ok_or_else(missing)?;
        let b = remove_curve_knot(2, &a.value.0, &a.value.1, u, 1e-10)?.ok_or_else(missing)?;
        assert_eq!(b.value.0, knots);
        for i in 0..=100 {
            let t = i as f64 / 100.0;
            let q = de_boor(2, &b.value.0, &b.value.1, t)?;
            assert!((q.len() - 1.0).abs() < 1e-12);
            assert!(q.dist(de_boor(2, &knots, &ctrl, t)?) < 1e-12);
        }
    }
    Ok(())
}

#[test]
fn genuine_corner_requires_nonzero_tolerance() -> SplineResult<()> {
    let k = [0.0, 0.0, 0.5, 1.0, 1.0];
    let c = [
        HPoint::weighted(Vec3::ZERO, 1.0),
        HPoint::weighted(Vec3::new(0.5, 1.0, 0.0), 1.0),
        HPoint::weighted(Vec3::X, 1.0),
    ];
    assert!(remove_curve_knot(1, &k, &c, 0.5, 0.1)?.is_none());
    let r = remove_curve_knot(1, &k, &c, 0.5, 1.01)?.ok_or_else(missing)?;
    assert!((1.0..=1.01).contains(&r.position_error_bound));
    assert_eq!(r.value.1, vec![c[0], c[2]]);
    Ok(())
}

#[test]
fn tensor_weight_change_is_not_just_row_error() -> SplineResult<()> {
    let s = NurbsSurface::new(
        [1, 1],
        [vec![0.0, 0.0, 0.5, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
        &[
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::X * 100.0,
            Vec3::X * 100.0,
            Vec3::X * 100.0,
        ],
        &[1.0, 2.0, 1.0, 1.0, 1.0, 1.0],
    )?;
    // Each row is a constant Cartesian curve, yet modifying its weights
    // changes how rows blend across v. A row-only geometry test is unsafe.
    assert!(s.remove_knot_checked(Dir::S, 0.5, 1.0)?.is_none());
    let r = s
        .remove_knot_checked(Dir::S, 0.5, 101.0)?
        .ok_or_else(missing)?;
    let change = s.eval(0.5, 0.5)?.dist(r.value.eval(0.5, 0.5)?);
    assert!(change > 16.0 && change <= r.position_error_bound);
    Ok(())
}

#[test]
fn tensor_roundtrip_in_both_directions() -> SplineResult<()> {
    let points: Vec<_> = (0..12)
        .map(|i| Vec3::new((i % 3) as f64, (i / 3) as f64, (i % 5) as f64))
        .collect();
    let weights: Vec<_> = (0..12).map(|i| 0.3 + i as f64 * 0.25).collect();
    let s = NurbsSurface::new(
        [2, 3],
        [
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![2.0, 2.0, 2.0, 2.0, 5.0, 5.0, 5.0, 5.0],
        ],
        &points,
        &weights,
    )?;
    let refined = s.insert_knot(Dir::S, 0.2)?.insert_knot(Dir::T, 4.2)?;
    let u = refined
        .remove_knot_checked(Dir::S, 0.2, 1e-10)?
        .ok_or_else(missing)?;
    let v = u
        .value
        .remove_knot_checked(Dir::T, 4.2, 1e-10)?
        .ok_or_else(missing)?;
    assert_eq!(v.value.count(), s.count());
    assert_eq!(v.value.knots(), s.knots());
    for i in 0..=20 {
        for j in 0..=20 {
            let x = i as f64 / 20.0;
            let y = 2.0 + 3.0 * j as f64 / 20.0;
            assert!(s.eval(x, y)?.dist(v.value.eval(x, y)?) < 1e-10);
            assert!(
                refined.eval(x, y)?.dist(v.value.eval(x, y)?)
                    <= u.position_error_bound + v.position_error_bound + 1e-12
            );
        }
    }
    Ok(())
}

#[test]
fn extreme_inputs_are_bounded_or_refused() -> SplineResult<()> {
    let k = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    for (scale, weights) in [
        (1e-150, [1.0, 1.0, 1.0]),
        (1e150, [1e-100, 2e-100, 3e-100]),
        (1.0, [1e-100, 1e100, 1e-100]),
    ] {
        let c = [
            HPoint::weighted(Vec3::X * scale, weights[0]),
            HPoint::weighted(Vec3::Y * scale, weights[1]),
            HPoint::weighted(Vec3::Z * scale, weights[2]),
        ];
        let (kk, cc) = insert_knot(2, &k, &c, 0.5)?;
        let got = remove_curve_knot(2, &kk, &cc, 0.5, scale * 1e-8)?;
        if weights[1] < 1e50 {
            assert!(got.is_some());
        }
        if let Some(got) = got {
            assert!(got.position_error_bound <= scale * 1e-8);
            for i in 0..=16 {
                let t = i as f64 / 16.0;
                let a = de_boor(2, &kk, &cc, t)?;
                let b = de_boor(2, &got.value.0, &got.value.1, t)?;
                assert!(a.dist(b) <= got.position_error_bound + scale * 1e-13);
            }
        }
    }
    Ok(())
}

#[test]
fn invalid_inputs_and_missing_knots() -> SplineResult<()> {
    let k = [0.0, 0.0, 0.5, 1.0, 1.0];
    let c = [HPoint::weighted(Vec3::ZERO, 1.0); 3];
    assert!(remove_curve_knot(1, &k, &c, 0.4, 1e-6)?.is_none());
    assert!(remove_curve_knot(1, &k, &c, 0.0, 1e-6).is_err());
    assert!(remove_curve_knot(1, &k, &c, 0.5, f64::NAN).is_err());
    assert!(remove_curve_knot(1, &k, &c[..2], 0.5, 1e-6).is_err());
    assert!(remove_curve_knot(1, &[-1.0, 0.0, 0.5, 1.0, 2.0], &c, 0.5, 1e-6).is_err());
    let mut bad = c;
    bad[1].w = -1.0;
    assert!(remove_curve_knot(1, &k, &bad, 0.5, 1e-6).is_err());
    Ok(())
}

// Independent forward degree elevation for constructing test fixtures.
fn elevate(ctrl: &[HPoint]) -> Vec<HPoint> {
    let p = ctrl.len();
    let mut out = vec![ctrl[0]];
    for i in 1..p {
        let t = i as f64 / p as f64;
        out.push(ctrl[i - 1] * t + ctrl[i] * (1.0 - t));
    }
    out.push(ctrl[p - 1]);
    out
}

#[test]
fn fixed_seed_single_span_degree_reduction() -> SplineResult<()> {
    let mut seed = 0x0825_0259_u64;
    let mut rand = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 11) as f64 / ((1_u64 << 53) as f64)
    };
    for p in 2..=MAX_SPLINE_DEGREE {
        let knots = [vec![-3.0; p + 1], vec![8.0; p + 1]].concat();
        for case in 0..128 {
            let scale = [1e-9, 1.0, 1e9][case % 3];
            let ctrl: Vec<_> = (0..p)
                .map(|_| {
                    HPoint::weighted(
                        Vec3::new(rand(), rand(), rand()) * scale,
                        0.2 + 4.0 * rand(),
                    )
                })
                .collect();
            let high = elevate(&ctrl);
            let result =
                reduce_bezier_degree(p, &knots, &high, scale * 1e-8)?.ok_or_else(missing)?;
            assert_eq!(result.value.0.len(), 2 * p);
            assert_eq!(result.value.1.len(), p);
            assert_eq!(result.value.1[0], ctrl[0]);
            assert_eq!(result.value.1[p - 1], ctrl[p - 1]);
            for i in 0..=16 {
                let u = -3.0 + 11.0 * i as f64 / 16.0;
                let a = de_boor(p, &knots, &high, u)?;
                let b = de_boor(p - 1, &result.value.0, &result.value.1, u)?;
                assert!(a.dist(b) <= result.position_error_bound + scale * 1e-13);
            }
        }
    }
    Ok(())
}

#[test]
fn non_reducible_circle_and_multispan_are_not_silently_reduced() -> SplineResult<()> {
    let k = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let c = [
        HPoint::weighted(Vec3::X, 1.0),
        HPoint::weighted(Vec3::new(1.0, 1.0, 0.0), std::f64::consts::FRAC_1_SQRT_2),
        HPoint::weighted(Vec3::Y, 1.0),
    ];
    assert!(reduce_bezier_degree(2, &k, &c, 1e-6)?.is_none());
    let (kk, cc) = insert_knot(2, &k, &c, 0.5)?;
    assert!(reduce_bezier_degree(2, &kk, &cc, 1e-6).is_err());
    Ok(())
}

#[test]
fn tensor_degree_reduction_preserves_transverse_knots() -> SplineResult<()> {
    let kv = vec![2.0, 2.0, 3.0, 5.0, 5.0];
    let mut high = Vec::new();
    let mut low = Vec::new();
    for j in 0..3 {
        let row = [
            HPoint::weighted(Vec3::new(0.0, j as f64, 1.0), 0.5 + j as f64),
            HPoint::weighted(Vec3::new(2.0, j as f64, 2.0), 1.0),
        ];
        high.extend(elevate(&row));
        low.extend(row);
    }
    let original = NurbsSurface::from_homogeneous(
        [2, 1],
        [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], kv.clone()],
        high,
    )?;
    let expected =
        NurbsSurface::from_homogeneous([1, 1], [vec![0.0, 0.0, 1.0, 1.0], kv.clone()], low)?;
    let r = original
        .reduce_bezier_degree_checked(Dir::S, 1e-10)?
        .ok_or_else(missing)?;
    assert_eq!(r.value.degree(), [1, 1]);
    assert_eq!(r.value.knots()[1], kv);
    for i in 0..=16 {
        for j in 0..=16 {
            let u = i as f64 / 16.0;
            let v = 2.0 + 3.0 * j as f64 / 16.0;
            assert!(r.value.eval(u, v)?.dist(expected.eval(u, v)?) < 1e-12);
            assert!(
                r.value.eval(u, v)?.dist(original.eval(u, v)?) <= r.position_error_bound + 1e-12
            );
        }
    }
    Ok(())
}

#[test]
fn arbitrary_curves_never_exceed_reported_position_bound() -> SplineResult<()> {
    let mut seed = 0x0259_2026_u64;
    let mut rand = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 11) as f64 / ((1_u64 << 53) as f64)
    };
    let mut accepted = 0;
    for p in 1..=MAX_SPLINE_DEGREE {
        let knots = [vec![0.0; p + 1], vec![0.25, 0.5, 0.75], vec![1.0; p + 1]].concat();
        for _ in 0..128 {
            let ctrl: Vec<_> = (0..knots.len() - p - 1)
                .map(|_| {
                    HPoint::weighted(
                        Vec3::new(rand(), rand(), rand()) * 20.0 - Vec3::new(10.0, 10.0, 10.0),
                        10_f64.powf(-2.0 + 4.0 * rand()),
                    )
                })
                .collect();
            if let Some(r) = remove_curve_knot(p, &knots, &ctrl, 0.5, 1e12)? {
                accepted += 1;
                for i in 0..=32 {
                    let u = i as f64 / 32.0;
                    let a = de_boor(p, &knots, &ctrl, u)?;
                    let b = de_boor(p, &r.value.0, &r.value.1, u)?;
                    assert!(a.dist(b) <= r.position_error_bound + 1e-10);
                }
            }
        }
    }
    assert!(accepted > 0);
    Ok(())
}

#[test]
#[ignore = "manual release-mode throughput measurement"]
fn benchmark_knot_removal() -> SplineResult<()> {
    let k = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let c = [
        HPoint::weighted(Vec3::ZERO, 1.0),
        HPoint::weighted(Vec3::Y, 0.7),
        HPoint::weighted(Vec3::X, 1.0),
    ];
    let (knots, ctrl) = insert_knot(2, &k, &c, 0.4)?;
    let now = std::time::Instant::now();
    for _ in 0..100_000 {
        let result = remove_curve_knot(2, &knots, &ctrl, 0.4, 1e-10)?.ok_or_else(missing)?;
        std::hint::black_box(result);
    }
    eprintln!("100000 checked removals: {:?}", now.elapsed());
    Ok(())
}
