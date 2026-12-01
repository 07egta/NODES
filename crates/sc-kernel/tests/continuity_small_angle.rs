//! Small but real planar ridge, from a closed native B-rep rather than synthetic normals.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{ContinuityTolerances, EdgePick, EdgeSpec, FaceSpec, SeamVerdict, SurfSpec, pick_edges, seam_diagnostics, sew};

fn ridge_report(slope: f64, angle_deg: f64) -> solidcraft_kernel::SeamReport {
    let section = [(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0 + 5.0 * slope), (0.0, 5.0), (-5.0, 5.0)];
    let vertices = |y| section.map(|(x, z)| Vec3::new(x, y, z));
    let front = vertices(0.0);
    let back = vertices(10.0);
    let face = |points: &[Vec3]| FaceSpec {
        loops: vec![(0..points.len()).map(|i| EdgeSpec::Line { a: points[i], b: points[(i + 1) % points.len()] }).collect()],
        surface: SurfSpec::Plane,
        probe: None,
    };
    let mut faces = vec![face(&front), face(&back.iter().rev().copied().collect::<Vec<_>>())];
    for i in 0..front.len() {
        let j = (i + 1) % front.len();
        faces.push(face(&[front[j], front[i], back[i], back[j]]));
    }
    let body = sew(&faces).expect("closed fixture must sew");
    let edge = pick_edges(&body, &[EdgePick::Point(Vec3::new(0.0, 5.0, 5.0))]).expect("ridge edge must be picked");
    let tolerances = ContinuityTolerances { gap_mm: 1e-9, angle_deg, curvature_per_mm: 1e-9 };
    let report = seam_diagnostics(&body, &edge, 5, tolerances).expect("native B-rep seam diagnostics");
    assert_eq!(report.seams.len(), 1);
    report.seams.into_iter().next().unwrap()
}

#[test]
fn shallow_ridge_is_not_reported_as_tangent() {
    let slope = 1.0 / 536_870_912.0_f64;
    let expected = slope.atan().to_degrees();
    let report = ridge_report(slope, expected / 2.0);
    eprintln!("ridge wanted {expected:.16e} deg, measured {:.16e}, verdict {:?}", report.normal_angle_deg.value, report.verdict);
    assert!((report.normal_angle_deg.value - expected).abs() < 1e-12);
    assert_eq!(report.verdict, SeamVerdict::Sharp);
}

#[test]
fn ordinary_planar_ridge_has_analytic_angle_and_no_curvature_jump() {
    let slope = 0.25_f64;
    let expected = slope.atan().to_degrees();
    let report = ridge_report(slope, expected / 2.0);
    assert!((report.normal_angle_deg.value - expected).abs() < 1e-12);
    assert_eq!(report.verdict, SeamVerdict::Sharp);
    assert_eq!(report.curvature_jump_per_mm.value, 0.0);
}
