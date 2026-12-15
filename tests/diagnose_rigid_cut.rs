use solidcraft_geom::{Mesh, Vec3};
use solidcraft_kernel::{Body, BoolOp, boolean, box_solid, measure_mass, sphere, transform};
use std::f64::consts::PI;

const FIXED_TOL: f64 = 1.0;

struct ToleranceTrace {
    size: f64,
    coarse_tol: f64,
    coarse_min_radius: Option<f64>,
    tight: Option<f64>,
    fine_tol: f64,
    medium_tol: f64,
    fine_faces: usize,
    medium_faces: usize,
    selection: String,
    triangles: (usize, usize, usize),
}

struct Row {
    name: &'static str,
    closed: bool,
    issues_empty: bool,
    issues_text: String,
    default_mass: (f64, f64),
    fixed_mass: (f64, f64),
    trace: ToleranceTrace,
}

// Diagnostic copy of `measure.rs::min_edge_radius` at this diagnostic commit.
fn min_edge_radius(m: &Mesh) -> Option<f64> {
    let mut best: Option<f64> = None;
    for e in &m.edges {
        for w in e.windows(3) {
            let (Some(&a), Some(&b), Some(&c)) = (w.first(), w.get(1), w.get(2)) else {
                continue;
            };
            let (ab, bc, ca) = (b - a, c - b, a - c);
            let cross = ab.cross(bc).len();
            let threshold = 1e-12 * ab.len() * bc.len();
            if cross.partial_cmp(&threshold) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let r = ab.len() * bc.len() * ca.len() / (2.0 * cross);
            if r.is_finite() && r > 0.0 && best.is_none_or(|x| r < x) {
                best = Some(r);
            }
        }
    }
    best
}

// Diagnostic copy of the per-face area term in `measure.rs::face_sums`.
fn face_areas(m: &Mesh, faces: usize) -> Vec<f64> {
    let mut areas = vec![0.0; faces];
    for (t, &f) in m.triangles.iter().zip(&m.tri_face) {
        let Some([a, b, c]) = m.tri(t) else {
            continue;
        };
        if let Some(slot) = areas.get_mut(f as usize) {
            *slot += (b - a).cross(c - a).len() * 0.5;
        }
    }
    areas
}

// Mirrors `mass_at_size` in `measure.rs`: because `size = body.size()`, public
// `tessellate_with(tol, true)` invokes the same `tessellate_at(tol, INF, true, size)` as
// `tessellate_mass_at(tol, size)`. No production code is modified.
fn mass_tolerance_trace(body: &Body) -> ToleranceTrace {
    let faces = body.face_count();
    let size = body.size();
    let coarse_tol = (size * 1e-3).max(1e-3);
    let coarse = body
        .tessellate_with(coarse_tol, true)
        .expect("coarse tessellation");
    let coarse_min_radius = min_edge_radius(&coarse);
    let tight = coarse_min_radius.map(|r| r * 3e-4);
    let fine_tol = (size * 5e-5)
        .min(tight.unwrap_or(f64::INFINITY))
        .max(size * 5e-6)
        .max(1e-4);
    let medium_tol = (fine_tol * 5.0).max(2e-4);
    let fine = body
        .tessellate_with(fine_tol, true)
        .expect("fine tessellation");
    let medium = body
        .tessellate_with(medium_tol, true)
        .expect("medium tessellation");
    let (fine_areas, medium_areas, coarse_areas) = (
        face_areas(&fine, faces),
        face_areas(&medium, faces),
        face_areas(&coarse, faces),
    );
    let close = |x: f64, y: f64| (x - y).abs() <= 0.01 * x.abs().max(y.abs()) + 1e-9;
    let labels: Vec<&'static str> = (0..faces)
        .map(|i| {
            if close(fine_areas[i], medium_areas[i]) {
                "fine"
            } else if close(medium_areas[i], coarse_areas[i]) {
                "medium"
            } else {
                "fine"
            }
        })
        .collect();
    ToleranceTrace {
        size,
        coarse_tol,
        coarse_min_radius,
        tight,
        fine_tol,
        medium_tol,
        fine_faces: labels.iter().filter(|&&l| l == "fine").count(),
        medium_faces: labels.iter().filter(|&&l| l == "medium").count(),
        selection: labels.join(","),
        triangles: (
            coarse.triangles.len(),
            fine.triangles.len(),
            medium.triangles.len(),
        ),
    }
}

fn diagnose_case(name: &'static str, result: &Body) -> Row {
    let closed = solidcraft_kernel::boolean_checked::has_closed_native_shells(result);
    let issues = result.validity();
    let issues_empty = issues.is_empty();
    let mass = measure_mass(result).expect("mass");
    let fixed_mesh = result
        .tessellate_with(FIXED_TOL, true)
        .expect("fixed tolerance tessellation");
    let fixed = fixed_mesh.measure();
    Row {
        name,
        closed,
        issues_empty,
        issues_text: format!("{issues:?}"),
        default_mass: (mass.volume, mass.area),
        fixed_mass: (fixed.volume, fixed.area),
        trace: mass_tolerance_trace(result),
    }
}

#[test]
fn diagnose_rigid_cut() {
    let side = 100_000_f64;
    let r = 40_000_f64;
    let expected = (
        side.powi(3) - 2. / 3. * PI * r.powi(3),
        6. * side * side + PI * r * r,
    );
    let centre = Vec3::new(0., 0., side / 2.);
    let shift = Vec3::new(12_345., -23_456., 34_567.);
    let axis = Vec3::new(1., 2., 3.);
    let angle = 0.37;
    let place = |b: Body, shift: Vec3, axis: Vec3, angle: f64| -> Body {
        if shift == Vec3::ZERO && angle == 0. {
            b
        } else {
            transform(&b, shift, centre, axis, angle).expect("placement")
        }
    };
    let cut = |shift: Vec3, axis: Vec3, angle: f64| -> Body {
        let block = place(
            box_solid(
                Vec3::new(-0.5, -0.5, 0.) * side,
                Vec3::new(0.5, 0.5, 1.) * side,
            )
            .unwrap(),
            shift,
            axis,
            angle,
        );
        let ball = place(
            sphere(Vec3::new(0., 0., side), r).unwrap(),
            shift,
            axis,
            angle,
        );
        boolean(&block, &ball, BoolOp::Cut)
            .expect("boolean")
            .expect("empty cut")
    };
    let baseline = cut(Vec3::ZERO, axis, 0.);
    let control_rotation =
        transform(&baseline, Vec3::ZERO, centre, axis, angle).expect("post-cut rotation");
    let control_shift_rotation =
        transform(&baseline, shift, centre, axis, angle).expect("post-cut shift+rotation");
    let cases = [
        ("baseline", baseline.clone()),
        ("shift_only", cut(shift, axis, 0.)),
        ("rotation_only", cut(Vec3::ZERO, axis, angle)),
        ("shift_rotation", cut(shift, axis, angle)),
        ("z90", cut(Vec3::ZERO, Vec3::Z, PI / 2.)),
        ("post_cut_rotation", control_rotation),
        ("post_cut_shift_rotation", control_shift_rotation),
    ];
    let rows: Vec<Row> = cases
        .into_iter()
        .map(|(name, body)| diagnose_case(name, &body))
        .collect();
    let base_default = rows[0].default_mass;
    let base_fixed = rows[0].fixed_mass;
    let rel = |got: f64, want: f64| (got - want).abs() / want.abs().max(1e-12);

    // Print every diagnostic before any strict assertion.
    for row in &rows {
        let trace = &row.trace;
        let (v, a) = row.default_mass;
        let (fv, fa) = row.fixed_mass;
        eprintln!(
            "[{}] closed={} issues={}",
            row.name, row.closed, row.issues_text
        );
        eprintln!(
            "[{}] size={:?} coarse_tol={:?} min_edge_radius={:?} tight={:?} fine_tol={:?} medium_tol={:?} triangles(coarse,fine,medium)={:?}",
            row.name,
            trace.size,
            trace.coarse_tol,
            trace.coarse_min_radius,
            trace.tight,
            trace.fine_tol,
            trace.medium_tol,
            trace.triangles
        );
        eprintln!(
            "[{}] selected_faces=[{}] fine_faces={} medium_faces={}",
            row.name, trace.selection, trace.fine_faces, trace.medium_faces
        );
        eprintln!(
            "[{}] default=(volume={:.17e}, area={:.17e}) fixed({FIXED_TOL})=(volume={:.17e}, area={:.17e})",
            row.name, v, a, fv, fa
        );
        eprintln!(
            "[{}] rel_base: default volume={:.6e} area={:.6e}; fixed volume={:.6e} area={:.6e}",
            row.name,
            rel(v, base_default.0),
            rel(a, base_default.1),
            rel(fv, base_fixed.0),
            rel(fa, base_fixed.1)
        );
        eprintln!(
            "[{}] rel_expected: default volume={:.6e} area={:.6e}; fixed volume={:.6e} area={:.6e}",
            row.name,
            rel(v, expected.0),
            rel(a, expected.1),
            rel(fv, expected.0),
            rel(fa, expected.1)
        );
    }

    // Strict assertions are kept unchanged (including 1 ppm volume) and applied to every row.
    for row in &rows {
        let (v, a) = row.default_mass;
        let (fv, fa) = row.fixed_mass;
        assert!(
            row.closed && row.issues_empty,
            "{}: closed={} issues={}",
            row.name,
            row.closed,
            row.issues_text
        );
        assert!(
            rel(v, expected.0) < 5e-4,
            "{}: default volume {v} against {}",
            row.name,
            expected.0
        );
        assert!(
            rel(a, expected.1) < 5e-4,
            "{}: default area {a} against {}",
            row.name,
            expected.1
        );
        assert!(
            rel(v, base_default.0) < 1e-6,
            "{}: default volume {v} against baseline {}",
            row.name,
            base_default.0
        );
        assert!(
            rel(a, base_default.1) < 1e-4,
            "{}: default area {a} against baseline {}",
            row.name,
            base_default.1
        );
        assert!(
            rel(fv, expected.0) < 5e-4,
            "{}: fixed volume {fv} against {}",
            row.name,
            expected.0
        );
        assert!(
            rel(fa, expected.1) < 5e-4,
            "{}: fixed area {fa} against {}",
            row.name,
            expected.1
        );
        assert!(
            rel(fv, base_fixed.0) < 1e-6,
            "{}: fixed volume {fv} against baseline {}",
            row.name,
            base_fixed.0
        );
        assert!(
            rel(fa, base_fixed.1) < 1e-4,
            "{}: fixed area {fa} against baseline {}",
            row.name,
            base_fixed.1
        );
    }
}
