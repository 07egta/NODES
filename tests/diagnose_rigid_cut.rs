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
    invariant_scale: f64,
    invariant_vertices: usize,
    invariant_mass: (f64, f64),
    invariant_trace: ToleranceTrace,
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

// Diagnostic copy of the per-face area and 6*volume sums in `measure.rs::face_sums`.
fn face_sums_about(m: &Mesh, faces: usize, origin: Vec3) -> Vec<(f64, f64)> {
    let mut out = vec![(0.0, 0.0); faces];
    for (t, &f) in m.triangles.iter().zip(&m.tri_face) {
        let Some([a, b, c]) = m.tri(t) else {
            continue;
        };
        let n = (b - a).cross(c - a) * 0.5;
        let (a, b, c) = (a - origin, b - origin, c - origin);
        let d = a.dot(b.cross(c));
        if let Some(slot) = out.get_mut(f as usize) {
            slot.0 += n.len();
            slot.1 += d;
        }
    }
    out
}

// Mirrors `mass_at_size` in `measure.rs` with an explicit `size` in place of `body.size()`:
// public `tessellate_with(tol, true)` invokes `tessellate_at(tol, INF, true, body.size())`,
// which matches `tessellate_mass_at(tol, size)` up to the negligible `size*1e-6` chord floor
// whenever `tol` (and `coarse_tol`) is above that floor. No production code is modified.
fn mass_tolerance(body: &Body, size: f64) -> (ToleranceTrace, (f64, f64)) {
    let faces = body.face_count();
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
    let origin = fine.bounds().center();
    let (fine_sums, medium_sums, coarse_sums) = (
        face_sums_about(&fine, faces, origin),
        face_sums_about(&medium, faces, origin),
        face_sums_about(&coarse, faces, origin),
    );
    let close = |x: f64, y: f64| (x - y).abs() <= 0.01 * x.abs().max(y.abs()) + 1e-9;
    let mut labels = Vec::with_capacity(faces);
    let (mut area, mut volume6) = (0.0, 0.0);
    for i in 0..faces {
        let (label, pick) = if close(fine_sums[i].0, medium_sums[i].0) {
            ("fine", fine_sums[i])
        } else if close(medium_sums[i].0, coarse_sums[i].0) {
            ("medium", medium_sums[i])
        } else {
            ("fine", fine_sums[i])
        };
        labels.push(label);
        area += pick.0;
        volume6 += pick.1;
    }
    let trace = ToleranceTrace {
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
    };
    (trace, (volume6 / 6.0, area))
}

fn fixed_mass(body: &Body, tol: f64) -> (f64, f64) {
    let mesh = body
        .tessellate_with(tol, true)
        .expect("fixed tolerance tessellation");
    let mass = mesh.measure();
    (mass.volume, mass.area)
}

// O(V) rotation/translation-invariant, bounded diameter scale from the body's existing B-rep
// vertices (endpoints of its edges): `2 * max |v - mean(v)|`. Every vertex lies inside this
// ball, so it is an upper bound on the diameter and stays fixed under rigid motions.
fn bounded_vertex_scale(body: &Body) -> (f64, usize) {
    let sample_tol = (body.size() * 1e-3).max(1.0);
    let edges = body.edges(sample_tol).expect("edges for vertex scale");
    let mut seen = std::collections::HashSet::new();
    let mut vertices = Vec::new();
    for edge in &edges {
        for point in [edge.points.first(), edge.points.last()]
            .into_iter()
            .flatten()
        {
            if seen.insert([point.x.to_bits(), point.y.to_bits(), point.z.to_bits()]) {
                vertices.push(*point);
            }
        }
    }
    if vertices.is_empty() {
        return (body.size(), 0);
    }
    let mean = vertices.iter().fold(Vec3::ZERO, |acc, &p| acc + p) * (1.0 / vertices.len() as f64);
    let radius = vertices
        .iter()
        .map(|p| p.dist(mean))
        .fold(0.0_f64, f64::max);
    (2.0 * radius, vertices.len())
}

fn diagnose_case(name: &'static str, result: &Body) -> Row {
    let closed = solidcraft_kernel::boolean_checked::has_closed_native_shells(result);
    let issues = result.validity();
    let issues_empty = issues.is_empty();
    let mass = measure_mass(result).expect("mass");
    let fixed = fixed_mass(result, FIXED_TOL);
    let (trace, _) = mass_tolerance(result, result.size());
    let (invariant_scale, invariant_vertices) = bounded_vertex_scale(result);
    let (invariant_trace, invariant_mass) = mass_tolerance(result, invariant_scale);
    Row {
        name,
        closed,
        issues_empty,
        issues_text: format!("{issues:?}"),
        default_mass: (mass.volume, mass.area),
        fixed_mass: fixed,
        trace,
        invariant_scale,
        invariant_vertices,
        invariant_mass,
        invariant_trace,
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
        .iter()
        .map(|case| diagnose_case(case.0, &case.1))
        .collect();
    let base_default = rows[0].default_mass;
    let base_fixed = rows[0].fixed_mass;
    let base_invariant = rows[0].invariant_mass;
    let rel = |got: f64, want: f64| (got - want).abs() / want.abs().max(1e-12);

    // Print every diagnostic before any strict assertion.
    for row in &rows {
        let trace = &row.trace;
        let inv = &row.invariant_trace;
        let (v, a) = row.default_mass;
        let (fv, fa) = row.fixed_mass;
        let (iv, ia) = row.invariant_mass;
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
        eprintln!(
            "[{}] invariant_scale={:?} invariant_vertices={} invariant_coarse_tol={:?} invariant_min_edge_radius={:?} invariant_tight={:?} invariant_fine_tol={:?} invariant_medium_tol={:?} invariant_triangles(coarse,fine,medium)={:?}",
            row.name,
            row.invariant_scale,
            row.invariant_vertices,
            inv.coarse_tol,
            inv.coarse_min_radius,
            inv.tight,
            inv.fine_tol,
            inv.medium_tol,
            inv.triangles
        );
        eprintln!(
            "[{}] invariant_selected_faces=[{}] invariant_fine_faces={} invariant_medium_faces={} invariant_mass=(volume={:.17e}, area={:.17e}) invariant_rel_base=(volume={:.6e}, area={:.6e}) invariant_rel_expected=(volume={:.6e}, area={:.6e})",
            row.name,
            inv.selection,
            inv.fine_faces,
            inv.medium_faces,
            iv,
            ia,
            rel(iv, base_invariant.0),
            rel(ia, base_invariant.1),
            rel(iv, expected.0),
            rel(ia, expected.1)
        );
    }

    // Finer-resolution convergence of the remaining pre-cut shift+rotation discrepancy.
    eprintln!("[sweep] fixed absolute tolerance convergence: baseline vs shift_rotation");
    for tol in [8.0, 4.0, 2.0, 1.0, 0.5] {
        let (baseline_mass, shifted_rotated_mass) = if tol == FIXED_TOL {
            (rows[0].fixed_mass, rows[3].fixed_mass)
        } else {
            (fixed_mass(&cases[0].1, tol), fixed_mass(&cases[3].1, tol))
        };
        eprintln!(
            "[sweep] tol={tol:?} baseline=(volume={:.17e}, area={:.17e}) shift_rotation=(volume={:.17e}, area={:.17e}) rel_volume={:.6e} rel_area={:.6e} baseline_rel_expected=(volume={:.6e}, area={:.6e}) shift_rotation_rel_expected=(volume={:.6e}, area={:.6e})",
            baseline_mass.0,
            baseline_mass.1,
            shifted_rotated_mass.0,
            shifted_rotated_mass.1,
            rel(shifted_rotated_mass.0, baseline_mass.0),
            rel(shifted_rotated_mass.1, baseline_mass.1),
            rel(baseline_mass.0, expected.0),
            rel(baseline_mass.1, expected.1),
            rel(shifted_rotated_mass.0, expected.0),
            rel(shifted_rotated_mass.1, expected.1)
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
