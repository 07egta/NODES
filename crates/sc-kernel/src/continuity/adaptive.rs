//! Bounded, deterministic location of sampled maxima on two-sided edges.
use super::{
    Body, ContinuityTolerances, FaceSurface, KernelError, MAX_STATIONS, Result, SeamReport, SeamWorst, Station, check_request, select_edges, station,
    topology, verdict,
};
use std::collections::{BTreeMap, BTreeSet};
use truck_modeling::{self as mt, ParametricCurve};

const ROUNDS: usize = 8;
const STRIDE: usize = 1 << ROUNDS;

/// Inspect selected native edge indices in display order (empty = all two-sided
/// edges). Probe midpoints and bracket the largest observation of each metric
/// separately. This is a sampling diagnostic, not a bound between stations.
/// Refuse incomplete inspection instead of classifying an unmeasured edge as
/// passing. Use fewer samples or request one edge on a large model.
pub fn adaptive_seams(
    body: &Body,
    edges: &[usize],
    samples: usize,
    tolerances: ContinuityTolerances,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<SeamReport>> {
    check_request(body, samples, tolerances)?;
    crate::guard("adaptive seam inspection", || {
        cancelled(stop)?;
        let (list, adjacent) = topology(body)?;
        let (selected, _) = select_edges(edges, &adjacent)?;
        let mut budget = MAX_STATIONS;
        if selected.len() > budget / (2 * samples - 1) {
            return Err(limit());
        }
        let faces: Vec<&mt::Face> = body.solid.face_iter().collect();
        let mut reports = Vec::with_capacity(selected.len());
        for index in selected {
            cancelled(stop)?;
            let [a, b] = adjacent[index].as_slice() else { return Err(incomplete(index)) };
            let curve = list[index].curve();
            let (lo, hi) = curve.try_range_tuple().ok_or_else(|| incomplete(index))?;
            if !lo.is_finite() || !(hi - lo).is_finite() || hi <= lo {
                return Err(incomplete(index));
            }
            let mut on_a = FaceSurface::new(faces[*a]);
            let mut on_b = FaceSurface::new(faces[*b]);
            let report = inspect(index, samples, tolerances, &mut budget, |f| {
                cancelled(stop)?;
                let t = if f == 1. { hi } else { lo + (hi - lo) * f };
                station(&curve, t, &mut on_a, &mut on_b).ok_or_else(|| incomplete(index))
            })?;
            reports.push(report);
        }
        Ok(reports)
    })
}

fn incomplete(index: usize) -> KernelError {
    KernelError::Failed(format!("稜線 {index} 上で面の投影または曲率を測定できません"))
}
fn limit() -> KernelError {
    KernelError::TooLarge(format!("測定点の上限 {MAX_STATIONS} を超えます。稜線番号を指定するか測定点を減らしてください"))
}
fn cancelled(stop: &dyn Fn() -> bool) -> Result<()> {
    if stop() {
        return Err(KernelError::Failed("計算を停止しました".into()));
    }
    Ok(())
}

// A fixed integer lattice keeps the equal-grid stations and the subdivisions
// identical where they coincide, even for a non-power-of-two sample count.
fn inspect(
    index: usize,
    samples: usize,
    tolerances: ContinuityTolerances,
    budget: &mut usize,
    mut probe: impl FnMut(f64) -> Result<Station>,
) -> Result<SeamReport> {
    let end = 2 * (samples - 1) * STRIDE;
    let mut grid = BTreeMap::<usize, Station>::new();
    let mut pending: BTreeSet<_> = (0..=end).step_by(STRIDE).collect();
    let mut peaks = [0; 3];
    for round in 0..=ROUNDS {
        for k in std::mem::take(&mut pending) {
            *budget = budget.checked_sub(1).ok_or_else(limit)?;
            let sample = probe(k as f64 / end as f64)?;
            if !sample.at.is_finite() || !sample.values.into_iter().all(f64::is_finite) {
                return Err(incomplete(index));
            }
            grid.insert(k, sample);
        }
        for (axis, best) in peaks.iter_mut().enumerate() {
            // A box may have a constant 90 degree deviation. Prefer the
            // middle station to the shared vertex for an unambiguous marker.
            let mut min = f64::INFINITY;
            for (&k, s) in &grid {
                let x = s.values[axis];
                min = min.min(x);
                let y = grid[best].values[axis];
                if x > y || (x == y && k.abs_diff(end / 2) < best.abs_diff(end / 2)) {
                    *best = k;
                }
            }
            if round == ROUNDS || grid[best].values[axis] == min {
                continue;
            }
            let left = grid.range(..*best).next_back();
            let right = grid.range((*best + 1)..).next();
            for (&other, _) in [left, right].into_iter().flatten() {
                if best.abs_diff(other) > 1 {
                    pending.insert((*best + other) / 2);
                }
            }
        }
        if pending.is_empty() {
            break;
        }
    }
    let worst = |axis: usize| {
        let k = peaks[axis];
        let s = grid[&k];
        SeamWorst { value: s.values[axis], at: s.at, edge_fraction: k as f64 / end as f64 }
    };
    let [gap_mm, normal_angle_deg, curvature_jump_per_mm] = [0, 1, 2].map(worst);
    let points: Vec<_> = grid.values().map(|s| s.at).collect();
    let length: f64 = points.windows(2).map(|w| w[0].dist(w[1])).sum();
    if !length.is_finite() {
        return Err(incomplete(index));
    }
    Ok(SeamReport {
        edge: index,
        length,
        samples: points.len(),
        gap_mm,
        normal_angle_deg,
        curvature_jump_per_mm,
        verdict: verdict([gap_mm.value, normal_angle_deg.value, curvature_jump_per_mm.value], tolerances),
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SeamVerdict;
    use solidcraft_geom::Vec3;

    const TOL: ContinuityTolerances = ContinuityTolerances { gap_mm: 0.999999, angle_deg: 1., curvature_per_mm: 1. };

    #[test]
    fn resolves_three_different_extrema_with_unique_ordered_probes() {
        let mut used = BTreeSet::new();
        let mut budget = 200;
        let targets = [0.375, 0.716, 0.081];
        let report = inspect(7, 3, TOL, &mut budget, |t| {
            assert!(used.insert(t.to_bits()));
            Ok(Station { at: Vec3::new(t, 0., 0.), values: targets.map(|peak| 1. - (t - peak).powi(2)) })
        })
        .unwrap();
        assert_eq!(report.verdict, SeamVerdict::Gap);
        assert_eq!(report.gap_mm.edge_fraction, 0.375);
        for (peak, measured) in targets.into_iter().zip([report.gap_mm, report.normal_angle_deg, report.curvature_jump_per_mm]) {
            assert!((peak - measured.at.x).abs() <= 1. / 1024.);
        }
        assert!(report.points.windows(2).all(|w| w[0].x < w[1].x));
        assert_eq!(report.samples, 200 - budget);
        assert!(report.samples <= 5 + 6 * ROUNDS);
    }

    #[test]
    fn revisiting_a_fillet_never_reports_the_cylinder_diameter_as_a_gap() {
        let body = crate::box_solid(Vec3::new(-20., -15., 0.), Vec3::new(20., 15., 20.)).unwrap();
        let tol = ContinuityTolerances { gap_mm: 0.001, angle_deg: 0.5, curvature_per_mm: 0.01 };
        for r in [2., 4., 5.] {
            let rounded = crate::fillet(&body, &[Vec3::new(-20., 0., 0.)], r).unwrap();
            let report = adaptive_seams(&rounded, &[], 9, tol, &|| false).unwrap();
            assert_eq!(report.len(), 15);
            for seam in &report {
                assert!(seam.gap_mm.value < 1e-6, "radius {r}, edge {}: {:?}", seam.edge, seam.gap_mm);
            }
            assert_eq!(report.iter().filter(|s| s.verdict == SeamVerdict::Sharp).count(), 13);
            assert_eq!(report.iter().filter(|s| s.verdict == SeamVerdict::CurvatureJump).count(), 2);
        }
    }

    #[test]
    fn missing_or_budget_exhausted_measurements_never_look_smooth() {
        let station = Station { at: Vec3::new(0., 0., 0.), values: [0.; 3] };
        assert!(inspect(7, 3, TOL, &mut 4, |_| Ok(station)).is_err());
        assert!(inspect(7, 3, TOL, &mut 40, |t| if t == 0.75 { Err(incomplete(7)) } else { Ok(station) }).is_err());
        assert!(inspect(7, 3, TOL, &mut 40, |_| Ok(Station { values: [0., f64::NAN, 0.], ..station })).is_err());
        let flat = inspect(7, 3, TOL, &mut 5, |_| Ok(station)).unwrap();
        assert_eq!(flat.samples, 5);
        assert_eq!(flat.normal_angle_deg.edge_fraction, 0.5);
    }
}
