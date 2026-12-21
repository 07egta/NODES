//! Independent, externally validated IGES Type 128/142/144 qualification.
//! The strict round-trip tests are deliberately ignored until sheet export is supported;
//! run them explicitly to observe failures. The regular tests are not a compatibility badge.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, StepHeader, StepImport, iges_export_bodies, iges_import, iges_to_step, measure,
};

const DUAL: &str = include_str!("fixtures/iges_trimmed_nurbs/dual.igs");
const UV_ONLY: &str = include_str!("fixtures/iges_trimmed_nurbs/uv_only.igs");
const MODEL_ONLY: &str = include_str!("fixtures/iges_trimmed_nurbs/model_only.igs");
const AREA: f64 = 179.824_211_479_691_85;
const LENGTH: f64 = 80.946_825_431_040_35;
const AREA_TOL: f64 = 0.2;
const LENGTH_TOL: f64 = 0.02;
const EDGE_TOL: f64 = 0.005;

fn point(x: f64, y: f64) -> Vec3 {
    Vec3::new(x, y, x * y / 100.0)
}

fn segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.len2()).clamp(0.0, 1.0);
    p.dist(a + d * t)
}

fn boundaries() -> [(Vec3, Vec3); 8] {
    let outer = [
        point(10.0, 5.0),
        point(30.0, 5.0),
        point(30.0, 15.0),
        point(10.0, 15.0),
    ];
    let inner = [
        point(15.0, 7.5),
        point(15.0, 12.5),
        point(20.0, 12.5),
        point(20.0, 7.5),
    ];
    std::array::from_fn(|i| {
        let loop_points = if i < 4 { outer } else { inner };
        let j = i % 4;
        (loop_points[j], loop_points[(j + 1) % 4])
    })
}

fn close(label: &str, actual: f64, expected: f64, tol: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tol,
        "{label}: actual={actual}, expected={expected}, absolute tolerance={tol}"
    );
}

fn verify_geometry(label: &str, imported: &StepImport) {
    println!(
        "{label}: warnings={:?}, bodies={}",
        imported.warnings,
        imported.bodies.len()
    );
    assert_eq!(imported.bodies.len(), 1, "{label}: partial or missing body");
    assert!(
        !imported
            .warnings
            .iter()
            .any(|w| w.contains("not read") || w.contains("face #")),
        "{label}: {:?}",
        imported.warnings
    );
    let b = &imported.bodies[0];
    assert!(!b.closed, "{label}: an open sheet must not become a solid");
    let m = measure(&b.body).unwrap();
    assert_eq!(m.faces, 1, "{label}: wrong face count");
    close("surface area (mm^2)", m.area, AREA, AREA_TOL);
    let edges = b.body.edges(0.001).unwrap();
    assert_eq!(
        edges.len(),
        8,
        "{label}: missing hole or incorrect boundary edge count"
    );
    let expected = boundaries();
    let mut seen = [false; 8];
    let mut max_error = 0.0_f64;
    for edge in &edges {
        assert!(edge.points.len() >= 2, "{label}: empty boundary");
        let (i, (a, b)) = expected
            .iter()
            .copied()
            .enumerate()
            .min_by(|(_, (a, b)), (_, (c, d))| {
                segment_distance(edge.mid, *a, *b).total_cmp(&segment_distance(edge.mid, *c, *d))
            })
            .unwrap();
        assert!(!seen[i], "{label}: duplicate boundary segment {i}");
        seen[i] = true;
        for p in &edge.points {
            max_error = max_error.max(segment_distance(*p, a, b));
        }
        for end in [a, b] {
            let error = edge
                .points
                .iter()
                .map(|p| p.dist(end))
                .fold(f64::INFINITY, f64::min);
            max_error = max_error.max(error);
        }
    }
    assert!(seen.into_iter().all(|v| v));
    let length = edges.iter().map(|e| e.length).sum::<f64>();
    close("boundary length (mm)", length, LENGTH, LENGTH_TOL);
    close("sampled boundary error (mm)", max_error, 0.0, EDGE_TOL);
    println!(
        "{label}: area={}, area error={}, perimeter={}, perimeter error={}, boundary error={max_error}",
        m.area,
        (m.area - AREA).abs(),
        length,
        (length - LENGTH).abs()
    );
}

#[test]
fn authored_fixed_records_and_geometry_oracle() {
    for (fixture, records) in [(DUAL, 78), (UV_ONLY, 48), (MODEL_ONLY, 48)] {
        assert_eq!(fixture.lines().count(), records);
        assert!(
            fixture
                .lines()
                .all(|line| line.is_ascii() && line.len() == 80)
        );
    }
    let length: f64 = boundaries().iter().map(|(a, b)| a.dist(*b)).sum();
    close("analytic perimeter", length, LENGTH, 1e-10);
    // Independent midpoint quadrature on the model-space graph z = xy/100.
    let integral = |x0: f64, x1: f64, y0: f64, y1: f64| {
        let n = 256;
        let dx = (x1 - x0) / f64::from(n);
        let dy = (y1 - y0) / f64::from(n);
        let mut sum = 0.0;
        for i in 0..n {
            for j in 0..n {
                let x = (x0 + (f64::from(i) + 0.5) * dx) / 100.0;
                let y = (y0 + (f64::from(j) + 0.5) * dy) / 100.0;
                sum += (1.0 + x * x + y * y).sqrt() * dx * dy;
            }
        }
        sum
    };
    close(
        "independent quadrature",
        integral(10.0, 30.0, 5.0, 15.0) - integral(15.0, 20.0, 7.5, 12.5),
        AREA,
        0.001,
    );
}

#[test]
fn dual_boundary_import_geometry() {
    verify_geometry("dual import", &iges_import(DUAL).unwrap());
}

#[test]
fn model_only_boundary_import_geometry() {
    verify_geometry("model-only import", &iges_import(MODEL_ONLY).unwrap());
}

#[test]
fn uv_only_is_not_silently_dropped() {
    // Current translator requires CPTR. Explicit rejection is a diagnostic outcome,
    // NOT an import success. If that restriction is lifted, demand full geometry.
    let (step, warnings) = iges_to_step(UV_ONLY).unwrap();
    if warnings
        .iter()
        .any(|w| w.contains("without its model-space curve"))
    {
        println!("UV-only import UNSUPPORTED: {warnings:?}");
        assert!(
            !step.contains("ADVANCED_FACE("),
            "unsupported fixture must not return a filled or partial face"
        );
    } else {
        verify_geometry("UV-only import", &iges_import(UV_ONLY).unwrap());
    }
}

fn round_trip(label: &str, fixture: &str) {
    let mut model = iges_import(fixture).unwrap();
    verify_geometry(label, &model);
    for cycle in 1..=2 {
        let b = &model.bodies[0];
        let output = iges_export_bodies(
            &[ExportBody {
                name: b.name.clone(),
                body: &b.body,
                color: b.color,
            }],
            &StepHeader::default(),
        )
        .unwrap_or_else(|e| panic!("{label}: cycle {cycle} export UNSUPPORTED/FAILED: {e}"));
        model = iges_import(&output).unwrap();
        verify_geometry(&format!("{label} cycle {cycle}"), &model);
        // The source is a rational B-spline, not just any tessellated approximation.
        let (translated, _) = iges_to_step(&output).unwrap();
        assert!(
            translated.contains("RATIONAL_B_SPLINE_SURFACE"),
            "{label}: rational support was not retained"
        );
    }
}

#[test]
#[ignore = "qualification: open-sheet export not yet supported; run explicitly"]
fn require_dual_round_trip() {
    round_trip("dual", DUAL);
}

#[test]
#[ignore = "qualification: UV-only import and open-sheet export not yet supported"]
fn require_uv_only_round_trip() {
    round_trip("UV-only", UV_ONLY);
}

#[test]
#[ignore = "qualification: open-sheet export not yet supported; run explicitly"]
fn require_model_only_round_trip() {
    round_trip("model-only", MODEL_ONLY);
}
