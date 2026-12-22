//! Hyperbola and parabola edges (ISO 10303-42 HYPERBOLA, PARABOLA): a cone cut by a plane
//! parallel to its axis meets it in a hyperbola, by a plane parallel to a generator in a
//! parabola. Hand-written files, volumes against closed forms.

use std::f64::consts::{FRAC_PI_4, PI};

use mt::{BoundedCurve, InnerSpace, ParametricCurve};
use truck_modeling as mt;

use super::geom::{Frame, hyperbola_arc, parabola_arc};
use super::*;
use crate::{measure, step_export};

const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('t','',(''),(''),'','hand','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n";
const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;\n";
const CONTEXT: &str = "#90=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#81),#91);\n#91=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#92))GLOBAL_UNIT_ASSIGNED_CONTEXT((#93,#94))REPRESENTATION_CONTEXT('',''));\n#92=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),#93,'','');\n#93=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#94=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n";

/// Height of the cone pieces: the 45° cone `x² + y² = z²` up to `z = H`.
const H: f64 = 10.0;

#[test]
fn extruded_ellipse_seam_uses_profile_angles_for_oblique_sweeps() {
    use mt::{MetricSpace, ParametricSurface};

    let text = format!(
        "{HEAD}
#1=CARTESIAN_POINT('',(10.,-20.,3.));
#2=DIRECTION('',(0.,0.,1.));
#3=DIRECTION('',(1.,0.,0.));
#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);
#5=ELLIPSE('',#4,9.,4.);
#6=DIRECTION('',(0.5,0.25,1.));
#7=VECTOR('',#6,1.);
#8=SURFACE_OF_LINEAR_EXTRUSION('',#5,#7);
{TAIL}"
    );
    let ex = p21::parse(&text).unwrap();
    let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
    let origin = mt::Point3::new(10.0, -20.0, 3.0);
    let d = mt::Vector3::new(0.5, 0.25, 1.0).normalize();
    let point = |angle: f64, h: f64| origin + mt::Vector3::new(9.0 * angle.cos(), 4.0 * angle.sin(), 0.0) + d * h;
    let extent: Vec<_> = [-0.04, 0.0, 0.04].into_iter().flat_map(|a| [point(a, 0.0), point(a, 10.0)]).collect();
    for seam in [Vec::new(), vec![point(-0.04, 0.0), point(-0.04, 10.0)]] {
        let surface = geom::surface(&cx, 8, &extent, &seam, true, 0).unwrap();
        for i in 0..=16 {
            for j in 0..=4 {
                let q = surface.subs(i as f64 / 16.0, j as f64 / 4.0) - origin;
                let q = q - d * (q.z / d.z);
                assert!(((q.x / 9.0).powi(2) + (q.y / 4.0).powi(2) - 1.0).abs() < 1e-12);
            }
        }
        let start = surface.subs(0.0, 0.5);
        let q = start - d * ((start.z - origin.z) / d.z);
        if seam.is_empty() {
            assert!(q.distance(point(std::f64::consts::PI, 0.0)) < 1e-9);
        } else {
            assert!(q.distance(point(-0.04, 0.0)) < 1e-9);
        }
    }
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-9)
}

/// A solid bounded by the 45° cone (apex at the origin, axis Z), its top plane `z = H` and a
/// cutting plane. `curve` defines `#30` (the conic edge from `v1` to `v2`, rising parameter) and
/// `#41`, the cutting plane's placement (normal pointing out of the solid). The top circle runs
/// `#51` from `circle_from` to the other vertex counter-clockwise seen from above; the loops say
/// which way each face uses each edge.
fn cone_piece(curve: &str, v1: [f64; 3], v2: [f64; 3], circle_from_v1: bool, loops: [&str; 3]) -> String {
    let mut t = String::from(HEAD);
    t += "#1=CARTESIAN_POINT('',(0.,0.,10.));\n#2=DIRECTION('',(0.,0.,1.));\n#3=DIRECTION('',(1.,0.,0.));\n#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n";
    t += &format!("#5=CONICAL_SURFACE('',#4,10.,{FRAC_PI_4:.15});\n#6=PLANE('',#4);\n");
    t += &format!("#10=CARTESIAN_POINT('',({:.15},{:.15},{:.15}));\n#11=VERTEX_POINT('',#10);\n", v1[0], v1[1], v1[2]);
    t += &format!("#12=CARTESIAN_POINT('',({:.15},{:.15},{:.15}));\n#13=VERTEX_POINT('',#12);\n", v2[0], v2[1], v2[2]);
    t += curve;
    t += "#31=EDGE_CURVE('',#11,#13,#30,.T.);\n#42=PLANE('',#41);\n";
    t += "#50=CIRCLE('',#4,10.);\n";
    t += if circle_from_v1 { "#51=EDGE_CURVE('',#11,#13,#50,.T.);\n" } else { "#51=EDGE_CURVE('',#13,#11,#50,.T.);\n" };
    t += "#52=VECTOR('',#3,1.);\n#53=LINE('',#10,#52);\n#54=EDGE_CURVE('',#11,#13,#53,.T.);\n";
    // Faces: the cone, the cutting plane, the top.
    for (k, (lp, surface)) in loops.iter().zip(["#5", "#42", "#6"]).enumerate() {
        let b = 60 + 6 * k;
        let edges: Vec<&str> = lp.split(' ').collect();
        let mut oes = Vec::new();
        for (j, e) in edges.iter().enumerate() {
            let (id, fwd) = e.split_at(e.len() - 1);
            t += &format!("#{}=ORIENTED_EDGE('',*,*,{id},{});\n", b + j, if fwd == "+" { ".T." } else { ".F." });
            oes.push(format!("#{}", b + j));
        }
        t += &format!("#{}=EDGE_LOOP('',({}));\n#{}=FACE_OUTER_BOUND('',#{},.T.);\n", b + 3, oes.join(","), b + 4, b + 3);
        t += &format!("#{}=ADVANCED_FACE('',(#{}),{surface},.T.);\n", b + 5, b + 4);
    }
    t += "#80=CLOSED_SHELL('',(#65,#71,#77));\n#81=MANIFOLD_SOLID_BREP('Piece',#80);\n";
    t += CONTEXT;
    t += TAIL;
    t
}

/// The cone inside `z ≤ H` cut by the plane `y = D` (parallel to the axis), keeping `y ≥ D`:
/// the cut meets the cone in the hyperbola `z² − x² = D²`, centre `(0, D, 0)`, both semi axes D.
fn hyperbola_piece() -> String {
    const D: f64 = 4.0;
    let w = (H * H - D * D).sqrt();
    // Real axis up the plane (X = +z), normal +y, so the imaginary axis is +x:
    // (x, y, z) = (D·sinh t, D, D·cosh t).
    let curve = "#20=CARTESIAN_POINT('',(0.,4.,0.));\n#21=DIRECTION('',(0.,1.,0.));\n#22=AXIS2_PLACEMENT_3D('',#20,#21,#2);\n#30=HYPERBOLA('',#22,4.,4.);\n#40=DIRECTION('',(0.,-1.,0.));\n#41=AXIS2_PLACEMENT_3D('',#20,#40,#3);\n";
    // Cone: up the hyperbola from +x to −x, back along the arc; the plane (seen from −y):
    // the hyperbola from −x to +x, back along the line; the top: the arc, then the line.
    cone_piece(curve, [-w, D, H], [w, D, H], false, ["#31- #51-", "#31+ #54-", "#51+ #54+"])
}

/// The cone inside `z ≤ H` cut by the plane `z − y = C` (parallel to the generator in the
/// x = 0, y > 0 half plane), keeping `z − y ≥ C`: the cut meets the cone in a parabola with its
/// vertex at `(0, −C/2, C/2)`, axis along (0, 1, 1) and focal distance `C·√2 / 4`.
fn parabola_piece() -> String {
    const C: f64 = 8.0;
    let w = (H * H - (H - C) * (H - C)).sqrt();
    // Normal (0, 1, −1) out of the solid, axis X = (0, 1, 1), so Y = Z × X = +x:
    // (x, y, z) = (4√2·t, −4 + 2t², 4 + 2t²).
    let curve = format!(
        "#20=CARTESIAN_POINT('',(0.,-4.,4.));\n#21=DIRECTION('',(0.,1.,-1.));\n#23=DIRECTION('',(0.,1.,1.));\n#22=AXIS2_PLACEMENT_3D('',#20,#21,#23);\n#30=PARABOLA('',#22,{:.15});\n#41=AXIS2_PLACEMENT_3D('',#20,#21,#23);\n",
        C * 2f64.sqrt() / 4.0
    );
    // Cone (seen from −y): the parabola from −x to +x, back along the arc; the plane (seen from
    // outside, +x on the left): the parabola from +x to −x, back along the line; the top: the
    // arc round through −y, then the line back.
    cone_piece(&curve, [-w, H - C, H], [w, H - C, H], true, ["#31+ #51-", "#31- #54+", "#51+ #54-"])
}

/// ∫ from D to H of the circular segment `y ≥ D` of the disc of radius z.
fn hyperbola_piece_volume() -> f64 {
    let d = 4.0;
    let s = (H * H - d * d).sqrt();
    H.powi(3) / 3.0 * (d / H).acos() - 2.0 / 3.0 * d * H * s + d.powi(3) / 3.0 * ((H + s) / d).ln()
}

/// ∫ from C/2 to H of the part `y ≤ z − C` of the disc of radius z.
fn parabola_piece_volume() -> f64 {
    let c = 8.0;
    let q: f64 = 2.0 * c * H - c * c;
    H.powi(3) / 3.0 * (PI - (1.0 - c / H).acos())
        - (0.4 * q.powf(2.5) + 4.0 / 3.0 * c * c * q.powf(1.5) + 2.0 * c.powi(4) * q.sqrt()) / (24.0 * c * c)
        + (0.4 * q.powf(2.5) - 2.0 / 3.0 * c * c * q.powf(1.5)) / (4.0 * c * c)
}

fn import_piece(text: &str, want: f64) -> StepImport {
    assert_eq!(step_orientation_errors(text).unwrap(), Vec::<String>::new());
    let imp = step_import(text).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert_eq!(imp.bodies.len(), 1);
    assert!(imp.bodies[0].closed);
    let m = measure(&imp.bodies[0].body).unwrap();
    assert_eq!(m.faces, 3);
    assert!(rel(m.volume, want) < 1e-4, "volume {} vs {want}", m.volume);
    imp
}

/// Export the imported piece and read it back: the conic edges are written as exact rational
/// B-splines and come back as the same solid.
fn round_trip(imp: &StepImport, want: f64) {
    let text = step_export(&[&imp.bodies[0].body], "conic").unwrap();
    step_validate(&text).unwrap();
    let back = step_import(&text).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!(back.bodies.len(), 1);
    assert!(back.bodies[0].closed);
    let v = measure(&back.bodies[0].body).unwrap().volume;
    assert!(rel(v, want) < 1e-4, "round trip volume {v} vs {want}");
}

#[test]
fn hyperbola_bounded_faces_import() {
    let want = hyperbola_piece_volume();
    assert!(rel(want, 175.447_506_9) < 1e-9, "{want}");
    let imp = import_piece(&hyperbola_piece(), want);
    round_trip(&imp, want);
}

#[test]
fn parabola_bounded_faces_import() {
    let want = parabola_piece_volume();
    assert!(rel(want, 447.014_684_29) < 1e-9, "{want}");
    let imp = import_piece(&parabola_piece(), want);
    round_trip(&imp, want);
}

/// The kernel curves lie exactly on the conics, end to end, whichever way they run.
#[test]
fn conic_arcs_are_exact() {
    let f = Frame { o: mt::Point3::new(1.0, 2.0, 3.0), x: mt::Vector3::unit_y(), y: mt::Vector3::unit_z(), z: mt::Vector3::unit_x() };
    let local = |p: mt::Point3| ((p - f.o).dot(f.x), (p - f.o).dot(f.y), (p - f.o).dot(f.z));
    for (t0, t1) in [(-1.5, 2.0), (3.0, -0.25), (0.0, 7.5)] {
        let c = hyperbola_arc(&f, 3.0, 2.0, t0, t1);
        let (s0, s1) = c.range_tuple();
        for i in 0..=200 {
            let (x, y, z) = local(c.subs(s0 + (s1 - s0) * i as f64 / 200.0));
            assert!((x * x / 9.0 - y * y / 4.0 - 1.0).abs() < 1e-9 && x > 0.0 && z.abs() < 1e-12, "{x} {y}");
        }
        let (x, y, _) = local(c.subs(s0));
        assert!((x - 3.0 * f64::cosh(t0)).abs() < 1e-9 && (y - 2.0 * f64::sinh(t0)).abs() < 1e-9);
        let (x, y, _) = local(c.subs(s1));
        assert!((x - 3.0 * f64::cosh(t1)).abs() < 1e-9 && (y - 2.0 * f64::sinh(t1)).abs() < 1e-9);

        let c = parabola_arc(&f, 1.5, t0, t1);
        let (s0, s1) = c.range_tuple();
        for i in 0..=200 {
            let (x, y, z) = local(c.subs(s0 + (s1 - s0) * i as f64 / 200.0));
            assert!((y * y - 4.0 * 1.5 * x).abs() < 1e-9 * (1.0 + x.abs()) && z.abs() < 1e-12, "{x} {y}");
        }
        let (x, y, _) = local(c.subs(s1));
        assert!((x - 1.5 * t1 * t1).abs() < 1e-9 && (y - 3.0 * t1).abs() < 1e-9);
    }
}

/// Hostile conics are errors (the face is reported and left out), never panics.
#[test]
fn hostile_conics_never_panic() {
    let good = hyperbola_piece();
    for bad in [
        good.replace("HYPERBOLA('',#22,4.,4.)", "HYPERBOLA('',#22,0.,4.)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "HYPERBOLA('',#22,4.,-1.)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "HYPERBOLA('',#22,4.)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "HYPERBOLA('',#22,1.E300,4.)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "HYPERBOLA('',#22,1.E-300,1.E-300)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "HYPERBOLA('',#22,5.,4.)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "PARABOLA('',#22,0.)"),
        good.replace("HYPERBOLA('',#22,4.,4.)", "PARABOLA('',#22,1.)"),
        good.replace("#31=EDGE_CURVE('',#11,#13,#30,.T.)", "#31=EDGE_CURVE('',#11,#11,#30,.T.)"),
    ] {
        let r = std::panic::catch_unwind(|| step_import(&bad));
        let Ok(r) = r else { panic!("STEP import panicked") };
        if let Ok(imp) = r {
            assert!(!imp.warnings.is_empty(), "a broken conic imported silently");
        }
    }
}

/// A cone to a point written with no vertex at its point (#258): the cone face's only loop is
/// its base circle, or that circle and a VERTEX_LOOP at the point, which has no edges. It was
/// read as a sliver at the base and the solid came in as a flat disc; the face reaches the
/// point now.
#[test]
fn a_cone_bounded_only_by_its_base_circle_reaches_its_point() {
    let (r, h) = (6.0f64, 15.0f64);
    for apex_loop in [false, true] {
        let mut t = String::from(HEAD);
        t += "#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=DIRECTION('',(0.,0.,-1.));\n#3=DIRECTION('',(1.,0.,0.));\n#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n";
        t += &format!("#5=CONICAL_SURFACE('',#4,{r:.1},{:.15});\n", (r / h).atan());
        t += "#6=DIRECTION('',(0.,0.,1.));\n#7=AXIS2_PLACEMENT_3D('',#1,#6,#3);\n#8=PLANE('',#7);\n";
        t += &format!("#9=CIRCLE('',#7,{r:.1});\n#10=CARTESIAN_POINT('',({r:.1},0.,0.));\n#11=VERTEX_POINT('',#10);\n");
        t += "#12=EDGE_CURVE('',#11,#11,#9,.T.);\n";
        t += "#20=ORIENTED_EDGE('',*,*,#12,.F.);\n#21=EDGE_LOOP('',(#20));\n#22=FACE_OUTER_BOUND('',#21,.T.);\n#23=ADVANCED_FACE('',(#22),#8,.F.);\n";
        t += "#30=ORIENTED_EDGE('',*,*,#12,.T.);\n#31=EDGE_LOOP('',(#30));\n#32=FACE_OUTER_BOUND('',#31,.T.);\n";
        if apex_loop {
            t += &format!(
                "#33=CARTESIAN_POINT('',(0.,0.,{h:.1}));\n#34=VERTEX_POINT('',#33);\n#35=VERTEX_LOOP('',#34);\n#36=FACE_BOUND('',#35,.T.);\n"
            );
            t += "#37=ADVANCED_FACE('',(#32,#36),#5,.T.);\n";
        } else {
            t += "#37=ADVANCED_FACE('',(#32),#5,.T.);\n";
        }
        t += "#80=CLOSED_SHELL('',(#23,#37));\n#81=MANIFOLD_SOLID_BREP('Cone',#80);\n";
        t += CONTEXT;
        t += TAIL;
        let imp = step_import(&t).unwrap();
        let body = &imp.bodies[0].body;
        let m = measure(body).unwrap();
        let exact = PI * r * r * h / 3.0;
        assert!(rel(m.volume, exact) < 2e-3, "vertex loop {apex_loop}: volume {} vs {exact}", m.volume);
        let top = body.tessellate(0.01).unwrap().positions.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        assert!((top - h).abs() < 1e-6, "vertex loop {apex_loop}: reaches z = {top}, not {h}");
    }
}

fn conic_trim_document(basis: &str, trim: &str) -> String {
    format!(
        "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=DIRECTION('',(1.,0.,0.));
#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);
#5={basis};
#6=CARTESIAN_POINT('',(10.,0.,0.));
#7=CARTESIAN_POINT('',(0.,-10.,0.));
#8=TRIMMED_CURVE('',#5,{trim});
#9=VECTOR('',#2,1.);
#10=SURFACE_OF_LINEAR_EXTRUSION('',#8,#9);
{TAIL}"
    )
}

#[test]
fn authored_conic_trims_preserve_edge_and_sweep_domain() {
    use mt::{MetricSpace, ParametricSurface};

    for (trim, ang, basis, y) in [
        ("(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(-1.5707963267948966)),.F.,.PARAMETER.", 1.0, "CIRCLE('',#4,10.)", -10.0),
        ("(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(270.)),.F.,.PARAMETER.", PI / 180.0, "CIRCLE('',#4,10.)", -10.0),
        ("(#6),(#7),.F.,.CARTESIAN.", 1.0, "CIRCLE('',#4,10.)", -10.0),
        ("(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.5707963267948966)),.T.,.PARAMETER.", 1.0, "ELLIPSE('',#4,10.,3.)", 3.0),
    ] {
        let ex = p21::parse(&conic_trim_document(basis, trim)).unwrap();
        let cx = Ctx { ex: &ex, len: 1.0, ang, tol: 1e-6, snap: 1e-6 };
        let start = mt::Point3::new(10.0, 0.0, 0.0);
        let end = mt::Point3::new(0.0, y, 0.0);
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let mid = mt::Point3::new(10.0 * q, y * q, 0.0);
        let lift = mt::Vector3::new(0.0, 0.0, 5.0);
        let g = geom::curve(&cx, 8, 0).unwrap();

        for (a, b, forward) in [(start, end, true), (end, start, false)] {
            let edge = geom::edge_pieces(&g, a, b, forward, false, cx.tol, cx.snap).unwrap();
            assert_eq!(edge.len(), 1);
            let (lo, hi) = edge[0].range_tuple();
            assert!(edge[0].subs(lo).distance(a) < 1e-10, "{trim}");
            assert!(edge[0].subs(hi).distance(b) < 1e-10, "{trim}");
            assert!(edge[0].subs((lo + hi) * 0.5).distance(mid) < 1e-10, "{trim}");
        }

        let surface = geom::surface(&cx, 10, &[start, end, start + lift, end + lift], &[], true, 0).unwrap();
        for (u, want) in [(0.0, start), (0.5, mid), (1.0, end)] {
            let p = surface.subs(u, 0.5);
            assert!(mt::Point3::new(p.x, p.y, 0.0).distance(want) < 1e-10, "{trim}");
        }
    }
}

#[test]
fn authored_eccentric_ellipse_cartesian_trim_uses_only_verified_distance_witnesses() {
    use mt::MetricSpace;

    for (len, major, minor, x, y, far_y, off_z) in [
        (1.0, "1000.", "1.", "600.", "0.8000005", "0.800005", "0.000002"),
        (1000.0, "1.", "0.001", "0.6", "0.0008000005", "0.000800005", "0.000000002"),
    ] {
        for (forward, axis_sign) in [(true, 1.0), (false, -1.0)] {
            // Both representations describe the same narrow ellipse and the same
            // near trim, with the local direction reversed in the second case.
            let base = conic_trim_document(&format!("ELLIPSE('',#4,{major},{minor})"), "(#6),(#7),.T.,.CARTESIAN.");
            let sign = if forward { "" } else { "-" };
            let base = base
                .replace("#3=DIRECTION('',(1.,0.,0.));", &format!("#3=DIRECTION('',({sign}1.,0.,0.));"))
                .replace("#7=CARTESIAN_POINT('',(0.,-10.,0.));", &format!("#7=CARTESIAN_POINT('',(0.,{sign}{minor},0.));"));
            for (y, z, accepted) in [(y, "0.", true), (far_y, "0.", false), (y, off_z, false)] {
                let txt = base.replace("#6=CARTESIAN_POINT('',(10.,0.,0.));", &format!("#6=CARTESIAN_POINT('',({sign}{x},{sign}{y},{z}));"));
                let ex = p21::parse(&txt).unwrap();
                let cx = Ctx { ex: &ex, len, ang: 1.0, tol: 1e-6, snap: 1e-6 };
                let result = geom::curve(&cx, 8, 0);
                if accepted {
                    let geom::CurveGeo::Nurbs(edge) = result.unwrap() else { panic!("exact rational arc expected") };
                    let (lo, hi) = edge.range_tuple();
                    let q = mt::Point3::new(axis_sign * 600.0, axis_sign * 0.8, 0.0);
                    let end = mt::Point3::new(0.0, axis_sign, 0.0);
                    assert!(edge.subs(lo).distance(q) < 1e-10);
                    assert!(edge.subs(hi).distance(end) < 1e-10);
                } else {
                    assert!(result.unwrap_err().contains("conic trim point is off"), "{txt}");
                }
            }
        }
    }
}

#[test]
fn authored_thin_ellipse_near_axis_has_a_bounded_monotone_trim_witness() {
    use mt::MetricSpace;

    let input = conic_trim_document("ELLIPSE('',#4,1000.,1.)", "(#6),(#7),.T.,.CARTESIAN.")
        .replace("#7=CARTESIAN_POINT('',(0.,-10.,0.));", "#7=CARTESIAN_POINT('',(0.,1.,0.));");
    for sign in [1., -1.] {
        for (z, expect_accepted) in [(0., true), (2e-6, false)] {
            let y = sign * 0.001000699750000062;
            let text = input.replace("#6=CARTESIAN_POINT('',(10.,0.,0.));", &format!("#6=CARTESIAN_POINT('',(999.999500700125,{y:.17},{z:.17}));"));
            let ex = p21::parse(&text).unwrap();
            let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
            let curve = geom::curve(&cx, 8, 0);
            if expect_accepted {
                let geom::CurveGeo::Nurbs(curve) = curve.unwrap() else { panic!("exact rational arc expected") };
                let (lo, hi) = curve.range_tuple();
                // Verify the authored and reconstructed endpoints in model space.
                let start = curve.subs(lo);
                assert!(start.distance(mt::Point3::new(999.999500700125, y, z)) <= cx.snap);
                assert_eq!(start.y.signum(), sign);
                assert!(curve.subs(hi).distance(mt::Point3::new(0., 1., 0.)) < 1e-10);
            } else {
                assert!(curve.unwrap_err().contains("conic trim point is off"));
            }
        }
    }
}

#[test]
fn authored_conic_trim_rejects_off_curve_point_and_zero_interval() {
    for (basis, trim) in
        [("ELLIPSE('',#4,10.,3.)", "(#6),(#7),.F.,.CARTESIAN."), ("CIRCLE('',#4,10.)", "(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(0.)),.T.,.PARAMETER.")]
    {
        let ex = p21::parse(&conic_trim_document(basis, trim)).unwrap();
        let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
        assert!(geom::curve(&cx, 8, 0).is_err(), "{trim}");
    }
}

#[test]
fn reversed_trim_behind_surface_curve_keeps_closed_cone_piece() {
    let control = hyperbola_piece();
    let authored = control.replace(
        "#51=EDGE_CURVE('',#13,#11,#50,.T.);",
        "#55=TRIMMED_CURVE('',#50,(#10),(#12),.F.,.CARTESIAN.);\n#56=SURFACE_CURVE('',#55,(#5,#6),.CURVE_3D.);\n#51=EDGE_CURVE('',#13,#11,#56,.F.);",
    );
    assert_ne!(authored, control);
    import_piece(&authored, hyperbola_piece_volume());
}

#[test]
fn rooted_ellipse_sheet_preserves_periodic_loop_and_rejects_shared_off_plane_trim() {
    let forward = include_str!("fixtures/ellipse-periodic-trim-sheet.step");
    let reverse = forward
        .replace("#23=TRIMMED_CURVE('',#5,(#17),(#18),.T.,.CARTESIAN.);", "#23=TRIMMED_CURVE('',#5,(#18),(#17),.F.,.CARTESIAN.);")
        .replace("#35=EDGE_CURVE('',#29,#30,#23,.T.);", "#35=EDGE_CURVE('',#29,#30,#23,.F.);");
    let off_plane = forward.replace(
        "#18=CARTESIAN_POINT('',(0.450701249968750781230469238269,0.100697500062498437539061523462,0.000000000000000000000000000000));",
        "#18=CARTESIAN_POINT('',(0.450701249968750781230469238269,0.100697500062498437539061523462,0.002000000000000000000000000000));",
    );
    assert_ne!(forward, reverse);
    assert_ne!(forward, off_plane);
    for data in [forward, reverse.as_str(), off_plane.as_str()] {
        assert_eq!(step_validate(data).unwrap(), 64);
    }

    let area = [forward, reverse.as_str()].map(|data| {
        let parsed = step_import(data).unwrap();
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let [shape] = parsed.bodies.as_slice() else { panic!("exactly one open sheet expected") };
        assert!(!shape.closed);
        assert_eq!((shape.body.face_count(), shape.body.edge_count(), shape.body.vertex_count()), (1, 6, 6));
        // Independent integral of the elliptical arc speed times the extrusion height.
        // The measured tessellation need not equal that analytic area bit-for-bit.
        let measured = measure::measure(&shape.body).unwrap().area;
        assert!((measured - 0.0534398724030472).abs() < 1.5e-5);
        measured
    });
    assert!((area[0] - area[1]).abs() < 1e-9);
    let err = step_import(&off_plane).unwrap_err().to_string();
    assert!(err.contains("conic trim point is off its basis curve"), "{err}");
}

#[test]
fn open_rational_spline_uses_authored_trim_domain_and_sense() {
    let reversed = include_str!("fixtures/rational-spline-trim-sheet.step");
    let ascending = reversed
        .replace("(PARAMETER_VALUE(25.)),(PARAMETER_VALUE(15.)),.F.,.PARAMETER.", "(PARAMETER_VALUE(15.)),(PARAMETER_VALUE(25.)),.T.,.PARAMETER.")
        .replace("#22=EDGE_CURVE('',#10,#11,#5,.T.);", "#22=EDGE_CURVE('',#10,#11,#5,.F.);");
    let short_span = reversed
        .replace("(10.,30.),.UNSPECIFIED.", "(10.,10.000020),.UNSPECIFIED.")
        .replace("PARAMETER_VALUE(25.)", "PARAMETER_VALUE(10.000015)")
        .replace("PARAMETER_VALUE(15.)", "PARAMETER_VALUE(10.000005)");
    let outside = ascending.replace("PARAMETER_VALUE(15.)", "PARAMETER_VALUE(16.)").replace("PARAMETER_VALUE(25.)", "PARAMETER_VALUE(24.)");
    assert_ne!(ascending, reversed);
    assert_ne!(short_span, reversed);
    assert_ne!(outside, ascending);
    for text in [reversed, ascending.as_str(), short_span.as_str()] {
        assert_eq!(step_validate(text).unwrap(), 49);
        let parsed = step_import(text).unwrap();
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let [sheet] = parsed.bodies.as_slice() else { panic!("expected one open sheet") };
        assert!(!sheet.closed);
        assert_eq!((sheet.body.face_count(), sheet.body.edge_count(), sheet.body.vertex_count()), (1, 4, 4));
        assert!((measure::measure(&sheet.body).unwrap().area - 80.0 / 11.0).abs() < 1e-8);
    }
    assert_eq!(step_validate(&outside).unwrap(), 49);
    let err = step_import(&outside).unwrap_err().to_string();
    assert!(err.contains("edge vertices") && err.contains("off their curve"), "{err}");
}

#[test]
fn explicit_spline_trim_refuses_distinct_near_knots_but_keeps_exact_knot_cut() {
    // At the million-millimetre coordinate scale, Truck's knot epsilon can
    // otherwise preserve the numeric domain at 4-1e-8 but move this curve by
    // over 0.01 mm. Check both sides, both trim endpoints and domain ends.
    let input = |start, end| {
        format!(
            "{HEAD}#1=CARTESIAN_POINT('',(0.,-1000000.,0.));
#2=CARTESIAN_POINT('',(3000000.,2000000.,500000.));
#3=CARTESIAN_POINT('',(5000000.,-3000000.,2000000.));
#4=CARTESIAN_POINT('',(8000000.,1000000.,1000000.));
#5=(BOUNDED_CURVE()B_SPLINE_CURVE(2,(#1,#2,#3,#4),.UNSPECIFIED.,.F.,.F.)B_SPLINE_CURVE_WITH_KNOTS((3,1,3),(2.,4.,6.),.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE((1.,3.,2.,1.))REPRESENTATION_ITEM(''));
#6=TRIMMED_CURVE('',#5,(PARAMETER_VALUE({start})),(PARAMETER_VALUE({end})),.T.,.PARAMETER.);
{TAIL}"
        )
    };
    for (start, end) in
        [(3.99999999, 5.), (4.00000001, 5.), (3., 3.99999999), (3., 4.00000001), (2.00000001, 5.), (3., 5.99999999), (4.5, 4.50000001)]
    {
        let ex = p21::parse(&input(start, end)).unwrap();
        let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-3, snap: 1e-3 };
        let err = geom::curve(&cx, 6, 0).unwrap_err();
        assert!(err.contains("too close to a distinct knot"), "{start}..{end}: {err}");
    }
    for (start, end) in [(2., 4.), (4., 6.), (2., 6.)] {
        let ex = p21::parse(&input(start, end)).unwrap();
        let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-3, snap: 1e-3 };
        let geom::CurveGeo::Nurbs(basis) = geom::curve(&cx, 5, 0).unwrap() else { panic!("rational basis expected") };
        let geom::CurveGeo::Nurbs(cut) = geom::curve(&cx, 6, 0).unwrap() else { panic!("rational cut expected") };
        assert_eq!(cut.range_tuple(), (start, end));
        for i in 0..=8 {
            let u = start + (end - start) * f64::from(i) / 8.;
            assert!((cut.subs(u) - basis.subs(u)).magnitude() < 1e-7);
        }
    }
}

// Strictly monotone weighted quadratic on x: endpoint ambiguity cannot
// explain a sheet continuing beyond declared Cartesian trim points.
#[test]
fn authored_cartesian_spline_trim_must_not_ignore_dual_verified_narrow_selectors() {
    let good_parameter = include_str!("fixtures/spline-valid-parameter.step");
    let good_points = include_str!("fixtures/spline-valid-point.step");
    let good_dual = include_str!("fixtures/spline-valid-dual.step");
    let bad_parameter = include_str!("fixtures/spline-narrow-parameter.step");
    let bad_dual = include_str!("fixtures/spline-narrow-dual.step");
    let bad_points = include_str!("fixtures/spline-narrow-point.step");
    // Invalid secondary values do not override valid point selectors.
    let mismatched_witness =
        good_dual.replace("PARAMETER_VALUE(15.)", "PARAMETER_VALUE(16.)").replace("PARAMETER_VALUE(25.)", "PARAMETER_VALUE(24.)");
    assert_ne!(mismatched_witness, good_dual);
    for (source, entities) in [(good_parameter, 49), (good_points, 51), (good_dual, 51), (mismatched_witness.as_str(), 51)] {
        assert_eq!(step_validate(source).unwrap(), entities);
        let parsed = step_import(source).unwrap();
        let [sheet] = parsed.bodies.as_slice() else { panic!("expected one open sheet") };
        assert!(parsed.warnings.is_empty() && !sheet.closed);
        assert_eq!((sheet.body.face_count(), sheet.body.edge_count(), sheet.body.vertex_count()), (1, 4, 4));
        assert!((measure::measure(&sheet.body).unwrap().area - 80.0 / 11.0).abs() <= 1e-8);
    }
    assert_eq!(step_validate(bad_parameter).unwrap(), 49);
    assert_eq!(step_validate(bad_dual).unwrap(), 51);
    assert_eq!(step_validate(bad_points).unwrap(), 51);
    // A nested typed value is not an authored scalar witness. Retain legacy
    // handling rather than consulting a nested length measure as a parameter.
    let nested = bad_dual.replace("PARAMETER_VALUE(16.)", "PARAMETER_VALUE(LENGTH_MEASURE(16.))");
    assert_ne!(nested, bad_dual);
    assert_eq!(step_validate(&nested).unwrap(), 51);
    let parsed = step_import(&nested).unwrap();
    let [legacy] = parsed.bodies.as_slice() else { panic!("expected unsupported selector fallback") };
    assert!((measure::measure(&legacy.body).unwrap().area - 80.0 / 11.0).abs() <= 1e-8);
    let err = step_import(bad_parameter).unwrap_err().to_string();
    assert!(err.contains("edge vertices") && err.contains("off their curve"), "{err}");
    // Point-only narrowing is a separate observation; it must not serve as
    // proof for a general Cartesian inverse or justify overriding its master.
    match step_import(bad_points) {
        Ok(parsed) => {
            let [shape] = parsed.bodies.as_slice() else { panic!("unexpected point-only shape count") };
            let area = measure::measure(&shape.body).unwrap().area;
            println!("POINT_ONLY_OBSERVED,{area:.12}");
        }
        Err(err) => println!("POINT_ONLY_REFUSED,{err}"),
    }
    match step_import(bad_dual) {
        Ok(parsed) => {
            let [shape] = parsed.bodies.as_slice() else { panic!("unexpected narrow dual shape count") };
            let area = measure::measure(&shape.body).unwrap().area;
            assert!((area - 80.0 / 11.0).abs() <= 1e-8, "unexpected width before explicit trim enforcement: {area}");
            panic!("verified dual Cartesian selectors ignored: widened to {area:.12} mm^2");
        }
        Err(err) => {
            let text = err.to_string();
            assert!(
                (text.contains("edge vertices") && text.contains("off their curve")) || text.contains("outside its declared trim interval"),
                "{text}"
            );
        }
    }
}
