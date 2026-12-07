use solidcraft_geom::Vec3;
use solidcraft_geom::bspline::{Dir, NurbsSurface, SplineResult};
use solidcraft_geom::curved_trim_mass::{CurvedLoop, CurvedMassOptions, LoopRole, UvBezier, integrate_curved_trim};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

fn knots() -> Vec<f64> {
    vec![0.0, 0.0, 1.0, 1.0]
}
fn line(a: [f64; 2], b: [f64; 2]) -> UvBezier {
    UvBezier { control: vec![[a[0], a[1], 1.0], [b[0], b[1], 1.0]] }
}
fn circle(center: [f64; 2], r: f64, role: LoopRole) -> CurvedLoop {
    let [x, y] = center;
    let pts = [[x + r, y], [x, y + r], [x - r, y], [x, y - r]];
    let corners = [[x + r, y + r], [x - r, y + r], [x - r, y - r], [x + r, y - r]];
    let spans = (0..4)
        .map(|i| UvBezier {
            control: vec![
                [pts[i][0], pts[i][1], 1.0],
                [corners[i][0], corners[i][1], FRAC_1_SQRT_2],
                [pts[(i + 1) % 4][0], pts[(i + 1) % 4][1], 1.0],
            ],
        })
        .collect();
    CurvedLoop { role, spans }
}
fn reverse(lp: &mut CurvedLoop) {
    lp.spans.reverse();
    for edge in &mut lp.spans {
        edge.control.reverse();
    }
}
fn rectangle() -> CurvedLoop {
    let pts = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    CurvedLoop { role: LoopRole::Outer, spans: (0..4).map(|i| line(pts[i], pts[(i + 1) % 4])).collect() }
}
fn plane(o: Vec3, width: f64) -> SplineResult<NurbsSurface> {
    NurbsSurface::new([1, 1], [knots(), knots()], &[o, o + Vec3::X * width, o + Vec3::Y * width, o + (Vec3::X + Vec3::Y) * width], &[1.0; 4])
}
fn close(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "actual {a:e}, expected {b:e}, tolerance {tol:e}");
}

#[test]
fn rational_annulus_translation_scale_orientation() -> SplineResult<()> {
    for (origin, l) in [(Vec3::ZERO, 1.0), (Vec3::ZERO, 1e-9), (Vec3::new(2f64.powi(40), -2f64.powi(40), 2f64.powi(39)), 1.0)] {
        let s = plane(origin + Vec3::Z * (2.0 * l), 4.0 * l)?;
        let mut loops = vec![circle([0.5, 0.5], 0.375, LoopRole::Outer), circle([0.5, 0.5], 0.125, LoopRole::Hole)];
        let a = integrate_curved_trim(&s, &loops, origin, true, CurvedMassOptions::default(), &|| false)?;
        loops.swap(0, 1);
        reverse(&mut loops[0]);
        reverse(&mut loops[1]);
        let b = integrate_curved_trim(&s, &loops, origin, false, CurvedMassOptions::default(), &|| false)?;
        let expected = 2.0 * PI;
        close(a.area / l.powi(2), expected, 2e-8);
        close(b.area / l.powi(2), expected, 2e-8);
        let centroid = (a.area_centroid - origin) / l;
        close(centroid.x, 2.0, 2e-8);
        close(centroid.y, 2.0, 2e-8);
        close(centroid.z, 2.0, 2e-8);
        close(a.signed_volume_contribution / l.powi(3), 2.0 * expected / 3.0, 2e-8);
        close(b.signed_volume_contribution / l.powi(3), -2.0 * expected / 3.0, 2e-8);
        close(a.volume_moment.x / l.powi(4), expected, 2e-8);
        close(b.oriented_area.z / l.powi(2), -expected, 2e-8);
        assert!(a.samples <= CurvedMassOptions::default().max_samples);
    }
    Ok(())
}

#[test]
fn parabola_trim_on_nonplanar_nurbs_support() -> SplineResult<()> {
    // S(u,v)=(u,v,u^2); 0<=v<=u^2. No triangulation oracle.
    let s = NurbsSurface::new(
        [2, 1],
        [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots()],
        &[Vec3::ZERO, Vec3::new(0.5, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0), Vec3::Y, Vec3::new(0.5, 1.0, 0.0), Vec3::new(1.0, 1.0, 1.0)],
        &[1.0; 6],
    )?;
    let lp = CurvedLoop {
        role: LoopRole::Outer,
        spans: vec![
            line([0.0, 0.0], [1.0, 0.0]),
            line([1.0, 0.0], [1.0, 1.0]),
            UvBezier { control: vec![[1.0, 1.0, 1.0], [0.5, 0.0, 1.0], [0.0, 0.0, 1.0]] },
        ],
    };
    let a = integrate_curved_trim(&s, &[lp], Vec3::ZERO, true, CurvedMassOptions::default(), &|| false)?;
    close(a.area, (18.0 * 5.0_f64.sqrt() - 2.0_f64.asinh()) / 64.0, 1e-9);
    close(a.signed_volume_contribution, -1.0 / 15.0, 1e-10);
    close(a.volume_moment.x, -1.0 / 24.0, 1e-10);
    close(a.volume_moment.y, -1.0 / 56.0, 1e-10);
    close(a.volume_moment.z, -1.0 / 28.0, 1e-10);
    Ok(())
}

#[test]
fn closed_cylinder_with_curved_caps() -> SplineResult<()> {
    let o = Vec3::new(-1.0, -1.0, 0.0);
    let lp = circle([0.5, 0.5], 0.5, LoopRole::Outer);
    let options = CurvedMassOptions::default();
    let bottom = integrate_curved_trim(&plane(o, 2.0)?, std::slice::from_ref(&lp), Vec3::ZERO, false, options, &|| false)?;
    let top = integrate_curved_trim(&plane(o + Vec3::Z * 2.0, 2.0)?, &[lp], Vec3::ZERO, true, options, &|| false)?;
    let mut area = bottom.area + top.area;
    let mut volume = bottom.signed_volume_contribution + top.signed_volume_contribution;
    let mut moment = bottom.volume_moment + top.volume_moment;
    let mut oriented = bottom.oriented_area + top.oriented_area;
    let ring = [Vec3::X, Vec3::Y, -Vec3::X, -Vec3::Y];
    for i in 0..4 {
        let a = ring[i];
        let b = ring[(i + 1) % 4];
        let z = Vec3::Z * 2.0;
        let s = NurbsSurface::new(
            [2, 1],
            [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots()],
            &[a, a + b, b, a + z, a + b + z, b + z],
            &[1.0, FRAC_1_SQRT_2, 1.0, 1.0, FRAC_1_SQRT_2, 1.0],
        )?;
        let m = integrate_curved_trim(&s, &[rectangle()], Vec3::ZERO, true, options, &|| false)?;
        area += m.area;
        volume += m.signed_volume_contribution;
        moment += m.volume_moment;
        oriented += m.oriented_area;
    }
    close(area, 6.0 * PI, 2e-8);
    close(volume, 2.0 * PI, 2e-8);
    let centroid = moment / volume;
    close(centroid.x, 0.0, 2e-8);
    close(centroid.y, 0.0, 2e-8);
    close(centroid.z, 1.0, 2e-8);
    close(oriented.len(), 0.0, 2e-8);
    Ok(())
}

#[test]
fn disjoint_islands_and_off_center_hole() -> SplineResult<()> {
    let s = plane(Vec3::ZERO, 1.0)?;
    let loops = [circle([0.25, 0.5], 0.2, LoopRole::Outer), circle([0.2, 0.5], 0.05, LoopRole::Hole), circle([0.75, 0.5], 0.1, LoopRole::Outer)];
    let m = integrate_curved_trim(&s, &loops, Vec3::ZERO, true, CurvedMassOptions::default(), &|| false)?;
    let a = 0.2_f64.powi(2) - 0.05_f64.powi(2) + 0.1_f64.powi(2);
    close(m.area, PI * a, 1e-9);
    close(m.area_centroid.x, (0.25 * 0.2_f64.powi(2) - 0.2 * 0.05_f64.powi(2) + 0.75 * 0.1_f64.powi(2)) / a, 1e-9);
    close(m.area_centroid.y, 0.5, 1e-9);
    Ok(())
}

#[test]
fn concave_curved_loop_with_exterior_fan_anchor() -> SplineResult<()> {
    // Top boundary is v=1-3u+3u^2. The fan anchor (0.5,0.5)
    // lies outside the filled region; unsigned triangle areas are wrong.
    let s = plane(Vec3::ZERO, 1.0)?;
    let lp = CurvedLoop {
        role: LoopRole::Outer,
        spans: vec![
            line([0.0, 0.0], [1.0, 0.0]),
            line([1.0, 0.0], [1.0, 1.0]),
            UvBezier { control: vec![[1.0, 1.0, 1.0], [2.0 / 3.0, 0.0, 1.0], [1.0 / 3.0, 0.0, 1.0], [0.0, 1.0, 1.0]] },
            line([0.0, 1.0], [0.0, 0.0]),
        ],
    };
    let m = integrate_curved_trim(&s, &[lp], Vec3::ZERO, true, CurvedMassOptions::default(), &|| false)?;
    close(m.area, 0.5, 1e-10);
    close(m.area_centroid.x, 0.5, 1e-10);
    close(m.area_centroid.y, 0.3, 1e-10);
    Ok(())
}

#[test]
fn cancellation_budget_open_loop_and_knot_crossing_refuse() -> SplineResult<()> {
    let s = plane(Vec3::ZERO, 1.0)?;
    let lp = circle([0.5, 0.5], 0.25, LoopRole::Outer);
    let opts = CurvedMassOptions::default();
    assert!(integrate_curved_trim(&s, std::slice::from_ref(&lp), Vec3::ZERO, true, opts, &|| true).is_err());
    assert!(
        integrate_curved_trim(&s, std::slice::from_ref(&lp), Vec3::ZERO, true, CurvedMassOptions { max_samples: 34, ..opts }, &|| false).is_err()
    );
    let split = s.insert_knot(Dir::S, 0.5)?;
    assert!(integrate_curved_trim(&split, std::slice::from_ref(&lp), Vec3::ZERO, true, opts, &|| false).is_err());
    let seam_crossing = circle([0.95, 0.5], 0.1, LoopRole::Outer);
    assert!(integrate_curved_trim(&s, &[seam_crossing], Vec3::ZERO, true, opts, &|| false).is_err());
    assert!(
        integrate_curved_trim(&s, std::slice::from_ref(&lp), Vec3::ZERO, true, CurvedMassOptions { absolute_tol: f64::NAN, ..opts }, &|| false)
            .is_err()
    );
    let mut open = lp;
    let _ = open.spans.pop();
    assert!(integrate_curved_trim(&s, &[open], Vec3::ZERO, true, opts, &|| false).is_err());
    Ok(())
}

#[test]
#[ignore = "manual release-mode timing; no machine-dependent assertion"]
fn curved_trim_mass_timing() -> SplineResult<()> {
    let s = plane(Vec3::ZERO, 4.0)?;
    let loops = [circle([0.5, 0.5], 0.375, LoopRole::Outer), circle([0.5, 0.5], 0.125, LoopRole::Hole)];
    for absolute_tol in [1e-6, 1e-8, 1e-10] {
        let options = CurvedMassOptions { absolute_tol, relative_tol: absolute_tol, ..CurvedMassOptions::default() };
        let mut times = Vec::new();
        let mut samples = 0;
        let mut residual = 0.0;
        for _ in 0..11 {
            let start = std::time::Instant::now();
            let m = std::hint::black_box(integrate_curved_trim(&s, &loops, Vec3::ZERO, true, options, &|| false)?);
            times.push(start.elapsed());
            samples = m.samples;
            residual = (m.area - 2.0 * PI).abs();
        }
        times.sort();
        eprintln!("tol={absolute_tol:e} median={:?} samples={samples} area_residual={residual:e}", times[5]);
    }
    Ok(())
}

#[test]
fn common_homogeneous_weight_scale_does_not_change_trim_mass() -> SplineResult<()> {
    // The rectangle is four square units at z=1. Its common reference is
    // (-1,-1,-1); the weighted local displacement 2*1e308 overflows,
    // although all original weighted coordinates and physical moments fit.
    let reference = Vec3::new(-1.0, -1.0, -1.0);
    let points = [
        Vec3::new(-1.0, -1.0, 1.0),
        Vec3::new(1.0, -1.0, 1.0),
        Vec3::new(-1.0, 1.0, 1.0),
        Vec3::new(1.0, 1.0, 1.0),
    ];
    for weight in [1e-308, 1e-200, 1.0, 1e200, 1e308] {
        let surface = NurbsSurface::new([1, 1], [knots(), knots()], &points, &[weight; 4])?;
        let mass = integrate_curved_trim(&surface, &[rectangle()], reference, true, CurvedMassOptions::default(), &|| false)?;
        close(mass.area, 4.0, 1e-9);
        close(mass.area_centroid.x, 0.0, 1e-9);
        close(mass.area_centroid.y, 0.0, 1e-9);
        close(mass.area_centroid.z, 1.0, 1e-9);
        close(mass.area_moment.x, 4.0, 1e-9);
        close(mass.area_moment.y, 4.0, 1e-9);
        close(mass.area_moment.z, 8.0, 1e-9);
        close(mass.signed_volume_contribution, 8.0 / 3.0, 1e-9);
        close(mass.oriented_area.z, 4.0, 1e-9);
    }
    Ok(())
}
