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
fn uniform_tiny_step_surface_weights_do_not_erase_tangents() {
    use mt::{ParametricSurface, ParametricSurface3D};
    let point = mt::Point3::new(0.5, 2.25, 0.1875);
    let du = mt::Vector3::new(2., 0., 0.75);
    let dv = mt::Vector3::new(0., 3., 0.25);
    for weight in ["1.", "1.E-170"] {
        let document = format!("{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(0.,3.,0.));
#3=CARTESIAN_POINT('',(2.,0.,0.));
#4=CARTESIAN_POINT('',(2.,3.,1.));
#5=(BOUNDED_SURFACE()B_SPLINE_SURFACE(1,1,((#1,#2),(#3,#4)),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE((({weight},{weight}),({weight},{weight})))REPRESENTATION_ITEM('')SURFACE());
{TAIL}");
        let ex = p21::parse(&document).unwrap();
        let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
        let surface = geom::surface(&cx, 5, &[], &[], true, 0).unwrap();
        assert!(matches!(surface, mt::Surface::NurbsSurface(_)));
        assert!((surface.subs(0.25, 0.75) - point).magnitude() < 1e-10, "weight {weight}");
        let a = surface.uder(0.25, 0.75);
        let b = surface.vder(0.25, 0.75);
        assert!(
            (a - du).magnitude() < 1e-10 && (b - dv).magnitude() < 1e-10,
            "common rational weight scale erased native surface tangents: weight={weight}, du={a:?}, dv={b:?}"
        );
        assert!(surface.normal(0.25, 0.75).dot(du.cross(dv).normalize()) > 1. - 1e-10);
    }
}

#[test]
fn step_tiny_uniform_nurbs_weights_keep_a_bounded_sheet_on_disk() {
    let input=format!("{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(0.,3.,0.));
#3=CARTESIAN_POINT('',(2.,0.,0.));
#4=CARTESIAN_POINT('',(2.,3.,1.));
#5=(BOUNDED_SURFACE()B_SPLINE_SURFACE(1,1,((#1,#2),(#3,#4)),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE(((1.E-170,1.E-170),(1.E-170,1.E-170)))REPRESENTATION_ITEM('')SURFACE());
#6=VERTEX_POINT('',#1);
#7=VERTEX_POINT('',#2);
#8=VERTEX_POINT('',#3);
#9=VERTEX_POINT('',#4);
#10=B_SPLINE_CURVE_WITH_KNOTS('',1,(#1,#3),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#11=B_SPLINE_CURVE_WITH_KNOTS('',1,(#3,#4),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#12=B_SPLINE_CURVE_WITH_KNOTS('',1,(#4,#2),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#13=B_SPLINE_CURVE_WITH_KNOTS('',1,(#2,#1),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#14=EDGE_CURVE('',#6,#8,#10,.T.);
#15=EDGE_CURVE('',#8,#9,#11,.T.);
#16=EDGE_CURVE('',#9,#7,#12,.T.);
#17=EDGE_CURVE('',#7,#6,#13,.T.);
#18=ORIENTED_EDGE('',*,*,#14,.T.);
#19=ORIENTED_EDGE('',*,*,#15,.T.);
#20=ORIENTED_EDGE('',*,*,#16,.T.);
#21=ORIENTED_EDGE('',*,*,#17,.T.);
#22=EDGE_LOOP('',(#18,#19,#20,#21));
#23=FACE_OUTER_BOUND('',#22,.T.);
#24=ADVANCED_FACE('',(#23),#5,.T.);
#25=OPEN_SHELL('',(#24));
#26=SHELL_BASED_SURFACE_MODEL('rational sheet',(#25));
#27=SHAPE_REPRESENTATION('',(#26),#90);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#93))GLOBAL_UNIT_ASSIGNED_CONTEXT((#91,#92))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#92=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#93=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#91,'distance_accuracy_value','');
{TAIL}");
    use solidcraft_geom::Vec3;
    let sample = |body: &crate::Body| {
        let plan = body.display_plan_without_fills(0.001).unwrap();
        assert_eq!(plan.faces.len(), 1);
        assert_eq!(plan.edges.len(), 4);
        let mesh = plan.evaluate();
        assert!(!mesh.triangles.is_empty());
        for (x, y) in [(0.25, 0.4), (0.5, 2.25), (1.7, 2.4)] {
            let d = mesh.raycast(Vec3::new(x, y, 2.), -Vec3::Z).expect("bounded bilinear face at interior probe").0;
            let z = x * y / 6.;
            assert!((2. - d - z).abs() < 0.02, "bounded surface height");
        }
        for (x, y) in [(-0.1, 1.), (2.1, 1.), (1., 3.1)] {
            assert!(mesh.raycast(Vec3::new(x, y, 2.), -Vec3::Z).is_none());
        }
    };
    let read = |raw: &str| {
        let doc = step_import(raw).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.bodies.len(), 1);
        assert!(!doc.bodies[0].closed && !doc.bodies[0].body.is_mesh());
        sample(&doc.bodies[0].body);
        doc
    };
    let parsed = read(&input);
    let bytes = step_export(&[&parsed.bodies[0].body], "Bilinear weight gauge").unwrap();
    if let Some(path) = std::env::var_os("NODES_GAUGE_STEP") {
        use std::io::Write;
        std::fs::File::create_new(path).unwrap().write_all(bytes.as_bytes()).unwrap();
    }
    let _ = read(&bytes);
}

#[test]
fn comparable_tiny_nonuniform_step_surface_weights_preserve_shape_and_tangents() {
    use mt::ParametricSurface3D;
    let build = |weights: [f64; 4]| {
        let [w0, w1, w2, w3] = weights;
        let document = format!("{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(0.,3.,0.));
#3=CARTESIAN_POINT('',(2.,0.,0.));
#4=CARTESIAN_POINT('',(2.,3.,1.));
#5=(BOUNDED_SURFACE() B_SPLINE_SURFACE(1,1,((#1,#2),(#3,#4)),.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE((({w0:.17E},{w1:.17E}),({w2:.17E},{w3:.17E}))) REPRESENTATION_ITEM('') SURFACE());
{TAIL}");
        let ex = p21::parse(&document).unwrap();
        let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
        let mt::Surface::NurbsSurface(surface) = geom::surface(&cx, 5, &[], &[], true, 0).unwrap() else { panic!("reference NURBS surface") };
        surface
    };
    let weights = [1., 2., 4., 8.];
    let hw = |surface: mt::NurbsSurface<mt::Vector4>| {
        surface.into_non_rationalized().control_points().iter().flatten().map(|v| v.w.to_bits()).collect::<Vec<_>>()
    };
    let normal = mt::Vector3::new(-18. / 7., -8. / 7., 6.).normalize();
    let point = mt::Point3::new(8. / 7., 18. / 7., 24. / 49.);
    let du = mt::Vector3::new(128. / 49., 0., 384. / 343.);
    let dv = mt::Vector3::new(0., 96. / 49., 128. / 343.);
    let power = f64::from_bits((423u64) << 52); // 2^-600, exact normal scale.
    for factor in [1., power] {
        let s = build(weights.map(|w| w * factor));
        let (u, v) = (0.25, 0.75);
        assert!((s.subs(u, v) - point).magnitude() < 1e-10, "different nonuniform shape");
        assert!(
            (s.uder(u, v) - du).magnitude() < 1e-10 && (s.vder(u, v) - dv).magnitude() < 1e-10,
            "comparable small nonuniform weight scale erased native tangents: factor {factor}, uder={:?}, vder={:?}",
            s.uder(u, v),
            s.vder(u, v)
        );
        assert!(s.normal(u, v).dot(normal) > 1. - 1e-10);
    }
    assert_eq!(hw(build(weights)), weights.map(f64::to_bits));
    assert_eq!(hw(build(weights.map(|w| w * power))), weights.map(|w| (w / 8.).to_bits()));
    let wide = [power, power, power / 1024., power];
    assert_eq!(hw(build(wide)), wide.map(f64::to_bits), "do not silently normalize extremely different weights");
}

#[test]
fn tiny_uniform_tilted_nurbs_keeps_interior_square_trim_on_disk() {
    use solidcraft_geom::Vec3;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    // The whole bilinear carrier is S(u,v)=(2u,3v,uv). The bounded face is
    // strictly inside it: [1/4,3/4]². A proper rotation and translation make
    // all world-space probes distinct from the untrimmed parameter axes.
    let rotate = |p: Vec3| Vec3::new(0.6 * p.x + 0.8 * p.z, p.y, -0.8 * p.x + 0.6 * p.z);
    let world = |u: f64, v: f64| rotate(Vec3::new(2. * u, 3. * v, u * v)) + Vec3::new(7., -4., 5.);
    let xyz = |u, v| {
        let p = world(u, v);
        format!("{:.17},{:.17},{:.17}", p.x, p.y, p.z)
    };
    let fixture = |weight| {
        let [p00, p01, p10, p11] = [xyz(0., 0.), xyz(0., 1.), xyz(1., 0.), xyz(1., 1.)];
        let [a, b, c, d] = [xyz(0.25, 0.25), xyz(0.75, 0.25), xyz(0.75, 0.75), xyz(0.25, 0.75)];
        format!(
            "{HEAD}
#1=CARTESIAN_POINT('',({p00}));
#2=CARTESIAN_POINT('',({p01}));
#3=CARTESIAN_POINT('',({p10}));
#4=CARTESIAN_POINT('',({p11}));
#5=(BOUNDED_SURFACE()B_SPLINE_SURFACE(1,1,((#1,#2),(#3,#4)),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE((({weight},{weight}),({weight},{weight})))REPRESENTATION_ITEM('')SURFACE());
#31=CARTESIAN_POINT('',({a}));
#32=CARTESIAN_POINT('',({b}));
#33=CARTESIAN_POINT('',({c}));
#34=CARTESIAN_POINT('',({d}));
#6=VERTEX_POINT('',#31);
#7=VERTEX_POINT('',#32);
#8=VERTEX_POINT('',#33);
#9=VERTEX_POINT('',#34);
#10=B_SPLINE_CURVE_WITH_KNOTS('',1,(#31,#32),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#11=B_SPLINE_CURVE_WITH_KNOTS('',1,(#32,#33),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#12=B_SPLINE_CURVE_WITH_KNOTS('',1,(#33,#34),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#13=B_SPLINE_CURVE_WITH_KNOTS('',1,(#34,#31),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#14=EDGE_CURVE('',#6,#7,#10,.T.);
#15=EDGE_CURVE('',#7,#8,#11,.T.);
#16=EDGE_CURVE('',#8,#9,#12,.T.);
#17=EDGE_CURVE('',#9,#6,#13,.T.);
#18=ORIENTED_EDGE('',*,*,#14,.T.);
#19=ORIENTED_EDGE('',*,*,#15,.T.);
#20=ORIENTED_EDGE('',*,*,#16,.T.);
#21=ORIENTED_EDGE('',*,*,#17,.T.);
#22=EDGE_LOOP('',(#18,#19,#20,#21));
#23=FACE_OUTER_BOUND('',#22,.T.);
#24=ADVANCED_FACE('',(#23),#5,.T.);
#25=OPEN_SHELL('',(#24));
#26=SHELL_BASED_SURFACE_MODEL('tilted gauge with interior square trim',(#25));
#27=SHAPE_REPRESENTATION('',(#26),#90);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#93))GLOBAL_UNIT_ASSIGNED_CONTEXT((#91,#92))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#92=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#93=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#91,'distance_accuracy_value','');
{TAIL}"
        )
    };
    // Independent integral of sqrt(36+4u²+9v²) over the trimmed UV square.
    // The tolerance below is for the strict display mesh, not the analytic STEP.
    const AREA: f64 = 1.571_382_607_954_47;
    let vertical = rotate(Vec3::Z);
    let open = |bytes: &str| {
        let doc = step_import(bytes).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let [sheet] = doc.bodies.as_slice() else { panic!("expected one trimmed open sheet") };
        assert!(!sheet.closed && !sheet.body.is_mesh());
        assert_eq!((sheet.file_faces, sheet.body.face_count()), (1, 1));
        let plan = sheet.body.display_plan_without_fills(0.001).unwrap();
        assert_eq!((plan.faces.len(), plan.edges.len()), (1, 4));
        let mesh = plan.evaluate();
        assert!(!mesh.triangles.is_empty());
        assert!((mesh.measure().area - AREA).abs() < 0.02, "trimmed area {}", mesh.measure().area);
        for (u, v) in [(0.33, 0.31), (0.5, 0.5), (0.68, 0.65)] {
            let q = world(u, v);
            let (t, face) = mesh.raycast(q + vertical, -vertical).expect("interior point must hit trimmed surface");
            assert!((t - 1.).abs() < 0.005, "trimmed surface point ({u},{v})");
            let [a, b, c] = mesh.triangles[face].map(|i| mesh.positions[i as usize]);
            let actual = (b - a).cross(c - a).normalized().unwrap();
            let expected = rotate(Vec3::new(-3. * v, -2. * u, 6.)).normalized().unwrap();
            assert!(actual.dot(expected) > 0.99, "trimmed surface normal ({u},{v})");
        }
        // These lie on the mathematical carrier, not on the trimmed material.
        for (u, v) in [(0.125, 0.5), (0.875, 0.5), (0.5, 0.125), (0.5, 0.875)] {
            assert!(mesh.raycast(world(u, v) + vertical, -vertical).is_none(), "unexpected material at ({u},{v})");
        }
        doc
    };

    struct ScratchFile(std::path::PathBuf);
    impl Drop for ScratchFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    for (label, weight) in [("unit", "1."), ("tiny", "1.E-170")] {
        let input = open(&fixture(weight));
        let emitted = step_export(&[&input.bodies[0].body], "NODES tilted interior gauge trim").unwrap();
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("nodes-interior-gauge-{label}-{}-{nonce}.step", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        let path = ScratchFile(path);
        file.write_all(emitted.as_bytes()).unwrap();
        drop(file);
        let bytes = std::fs::read_to_string(&path.0).unwrap();
        assert_eq!(bytes, emitted);
        let exchange = p21::parse(&bytes).unwrap();
        let mut faces = exchange.entities.values().filter(|e| e.name() == "ADVANCED_FACE");
        let face = faces.next().unwrap();
        assert!(faces.next().is_none());
        let carrier = exchange.get(face.params()[2].as_ref_id().unwrap()).unwrap();
        assert!(carrier.record("B_SPLINE_SURFACE_WITH_KNOTS").is_some());
        assert!(carrier.record("RATIONAL_B_SPLINE_SURFACE").is_some());
        let _ = open(&bytes);
        if label == "tiny"
            && let Some(path) = std::env::var_os("NODES_INTERIOR_GAUGE_STEP")
        {
            std::fs::File::create_new(path).unwrap().write_all(bytes.as_bytes()).unwrap();
        }
    }
}

#[test]
fn comparable_nonuniform_step_sheet_preserves_physical_trim_on_disk() {
    use solidcraft_geom::Vec3;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    // For weights proportional to [[1,2],[4,8]], U=4u/(1+3u),
    // V=2v/(1+v). The physical carrier is z=xy/6. Its interior rectangle
    // x=[.5,1.5], y=[1,2] is not a square of raw NURBS knot parameters.
    let rotate = |p: Vec3| Vec3::new(0.6 * p.x + 0.8 * p.z, p.y, -0.8 * p.x + 0.6 * p.z);
    let world = |x: f64, y: f64| rotate(Vec3::new(x, y, x * y / 6.)) + Vec3::new(7., -4., 5.);
    let xyz = |u, v| {
        let p = world(u, v);
        format!("{:.17},{:.17},{:.17}", p.x, p.y, p.z)
    };
    let fixture = |scale: f64| {
        let [w0, w1, w2, w3] = [scale, 2. * scale, 4. * scale, 8. * scale].map(|x| format!("{x:.17E}"));
        let [p00, p01, p10, p11] = [xyz(0., 0.), xyz(0., 3.), xyz(2., 0.), xyz(2., 3.)];
        let [a, b, c, d] = [xyz(0.5, 1.), xyz(1.5, 1.), xyz(1.5, 2.), xyz(0.5, 2.)];
        format!(
            "{HEAD}
#1=CARTESIAN_POINT('',({p00}));
#2=CARTESIAN_POINT('',({p01}));
#3=CARTESIAN_POINT('',({p10}));
#4=CARTESIAN_POINT('',({p11}));
#5=(BOUNDED_SURFACE()B_SPLINE_SURFACE(1,1,((#1,#2),(#3,#4)),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE((({w0},{w1}),({w2},{w3})))REPRESENTATION_ITEM('')SURFACE());
#31=CARTESIAN_POINT('',({a}));
#32=CARTESIAN_POINT('',({b}));
#33=CARTESIAN_POINT('',({c}));
#34=CARTESIAN_POINT('',({d}));
#6=VERTEX_POINT('',#31);
#7=VERTEX_POINT('',#32);
#8=VERTEX_POINT('',#33);
#9=VERTEX_POINT('',#34);
#10=B_SPLINE_CURVE_WITH_KNOTS('',1,(#31,#32),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#11=B_SPLINE_CURVE_WITH_KNOTS('',1,(#32,#33),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#12=B_SPLINE_CURVE_WITH_KNOTS('',1,(#33,#34),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#13=B_SPLINE_CURVE_WITH_KNOTS('',1,(#34,#31),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#14=EDGE_CURVE('',#6,#7,#10,.T.);
#15=EDGE_CURVE('',#7,#8,#11,.T.);
#16=EDGE_CURVE('',#8,#9,#12,.T.);
#17=EDGE_CURVE('',#9,#6,#13,.T.);
#18=ORIENTED_EDGE('',*,*,#14,.T.);
#19=ORIENTED_EDGE('',*,*,#15,.T.);
#20=ORIENTED_EDGE('',*,*,#16,.T.);
#21=ORIENTED_EDGE('',*,*,#17,.T.);
#22=EDGE_LOOP('',(#18,#19,#20,#21));
#23=FACE_OUTER_BOUND('',#22,.T.);
#24=ADVANCED_FACE('',(#23),#5,.T.);
#25=OPEN_SHELL('',(#24));
#26=SHELL_BASED_SURFACE_MODEL('tilted rational gauge with interior physical rectangle',(#25));
#27=SHAPE_REPRESENTATION('',(#26),#90);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#93))GLOBAL_UNIT_ASSIGNED_CONTEXT((#91,#92))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#92=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#93=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#91,'distance_accuracy_value','');
{TAIL}"
        )
    };
    // Independent integral of sqrt(1+(x²+y²)/36) over the physical rectangle.
    // The tolerance below is for the strict display mesh, not the analytic STEP.
    const AREA: f64 = 1.046_286_281_598_55;
    let vertical = rotate(Vec3::Z);
    let open = |bytes: &str| {
        let doc = step_import(bytes).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let [sheet] = doc.bodies.as_slice() else { panic!("expected one trimmed open sheet") };
        assert!(!sheet.closed && !sheet.body.is_mesh());
        assert_eq!((sheet.file_faces, sheet.body.face_count()), (1, 1));
        let plan = sheet.body.display_plan_without_fills(0.001).unwrap();
        assert_eq!((plan.faces.len(), plan.edges.len()), (1, 4));
        let mesh = plan.evaluate();
        assert!(!mesh.triangles.is_empty());
        assert!((mesh.measure().area - AREA).abs() < 0.02, "trimmed area {}", mesh.measure().area);
        for (u, v) in [(1., 1.5), (0.75, 1.25), (1.25, 1.75)] {
            let q = world(u, v);
            let (t, face) = mesh.raycast(q + vertical, -vertical).expect("interior point must hit trimmed surface");
            assert!((t - 1.).abs() < 0.005, "trimmed surface point ({u},{v})");
            let [a, b, c] = mesh.triangles[face].map(|i| mesh.positions[i as usize]);
            let actual = (b - a).cross(c - a).normalized().unwrap();
            let expected = rotate(Vec3::new(-v, -u, 6.)).normalized().unwrap();
            assert!(actual.dot(expected) > 0.99, "trimmed surface normal ({u},{v})");
        }
        // These lie on the mathematical carrier, not on the trimmed material.
        for (u, v) in [(0.25, 1.5), (1.75, 1.5), (1., 0.75), (1., 2.25)] {
            assert!(mesh.raycast(world(u, v) + vertical, -vertical).is_none(), "unexpected material at ({u},{v})");
        }
        doc
    };

    struct ScratchFile(std::path::PathBuf);
    impl Drop for ScratchFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    for (label, weight) in [("unit", 1.), ("tiny", 2.0_f64.powi(-600))] {
        let input = open(&fixture(weight));
        let emitted = step_export(&[&input.bodies[0].body], "NODES tilted nonuniform physical trim").unwrap();
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("nodes-nonuniform-interior-{label}-{}-{nonce}.step", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        let path = ScratchFile(path);
        file.write_all(emitted.as_bytes()).unwrap();
        drop(file);
        let bytes = std::fs::read_to_string(&path.0).unwrap();
        assert_eq!(bytes, emitted);
        let exchange = p21::parse(&bytes).unwrap();
        let mut faces = exchange.entities.values().filter(|e| e.name() == "ADVANCED_FACE");
        let face = faces.next().unwrap();
        assert!(faces.next().is_none());
        let carrier = exchange.get(face.params()[2].as_ref_id().unwrap()).unwrap();
        assert!(carrier.record("B_SPLINE_SURFACE_WITH_KNOTS").is_some());
        assert!(carrier.record("RATIONAL_B_SPLINE_SURFACE").is_some());
        let _ = open(&bytes);
        if label == "tiny"
            && let Some(path) = std::env::var_os("NODES_NONUNIFORM_INTERIOR_STEP")
        {
            std::fs::File::create_new(path).unwrap().write_all(bytes.as_bytes()).unwrap();
        }
    }
}

#[test]
fn tiny_rational_cylinder_keeps_analytic_tangents_on_both_sides_of_the_seam() {
    let build = |scale: f64| {
        let mut poles = String::new();
        let mut pole_rows = Vec::new();
        let mut rows = Vec::new();
        for (i, (x, y)) in
            [(10., 0.), (10., 10.), (0., 10.), (-10., 10.), (-10., 0.), (-10., -10.), (0., -10.), (10., -10.), (10., 0.)].into_iter().enumerate()
        {
            let a = i * 2 + 1;
            let b = a + 1;
            poles.push_str(&format!("#{a}=CARTESIAN_POINT('',({x:.1},{y:.1},0.));\n#{b}=CARTESIAN_POINT('',({x:.1},{y:.1},1.));\n"));
            pole_rows.push(format!("(#{a},#{b})"));
            let q = if i % 2 == 0 { scale } else { scale * std::f64::consts::FRAC_1_SQRT_2 };
            rows.push(format!("({q:.17E},{q:.17E})"));
        }
        let poles_list = pole_rows.join(",");
        let rows = rows.join(",");
        let raw = format!("{HEAD}{poles}
#30=(BOUNDED_SURFACE() B_SPLINE_SURFACE(2,1,({poles_list}),.UNSPECIFIED.,.T.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS((3,2,2,2,3),(2,2),(0.,0.25,0.5,0.75,1.),(0.,1.),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({rows})) REPRESENTATION_ITEM('') SURFACE());
{TAIL}");
        let exchange = p21::parse(&raw).unwrap();
        let ctx = Ctx { ex: &exchange, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
        let mt::Surface::NurbsSurface(surface) = geom::surface(&ctx, 30, &[], &[], true, 0).unwrap() else {
            panic!("expected a rational cylinder carrier");
        };
        surface
    };
    // First and last rational Bézier quarters face the same oriented seam, but
    // are distinct knot intervals. Compare their oriented analytic properties
    // without requiring equality of their global derivatives at distinct x/y.
    let delta = 1. / 4096.;
    for scale in [1., 2.0_f64.powi(-600)] {
        let s = build(scale);
        for (u, side) in [(delta, 1.), (1. - delta, -1.)] {
            let p = s.subs(u, 0.5);
            assert!(side * p.y > 0.005 && (p.z - 0.5).abs() < 1e-10);
            let radial = mt::Vector3::new(p.x, p.y, 0.);
            assert!((radial.magnitude() - 10.).abs() < 1e-10);
            let uder = s.uder(u, 0.5);
            let vder = s.vder(u, 0.5);
            // Rational quadratic quarter parameter t=4*delta. This angular
            // formula is independent of Truck's Cartesian derivative routine.
            let t: f64 = 4. * delta;
            let c = std::f64::consts::FRAC_1_SQRT_2;
            let q = 1. - t;
            let theta = 2. * (t * c / (q + t * c)).atan();
            let dtheta = 4. * std::f64::consts::SQRT_2 / (q * q + 2. * c * t * q + t * t);
            let expected = mt::Vector3::new(-side * 10. * theta.sin() * dtheta, 10. * theta.cos() * dtheta, 0.);
            assert!(
                (uder - expected).magnitude() < 1e-8 && uder.dot(radial).abs() < 1e-7,
                "near-seam angular tangent changed at scale={scale}, u={u}, measured={uder:?}, expected={expected:?}"
            );
            assert!((vder - mt::Vector3::new(0., 0., 1.)).magnitude() < 1e-10);
            assert!(uder.cross(vder).normalize().dot(radial.normalize()) > 1. - 1e-10);
        }
    }
}

#[test]
fn tiny_positive_64_to_1_step_gauge_preserves_doubly_curved_surface_hessian() {
    // Rational parameterizations U=4u/(1+3u), V=2v/(1+v) are exact for
    // quadratic weights formed as [1,4,16] x [1,2,4]. This is curved
    // in both directions with a nonzero mixed derivative and Gaussian curvature.
    let axis_u = [1., 4., 16.];
    let axis_v = [1., 2., 4.];
    let base: [[f64; 3]; 3] = axis_u.map(|a| axis_v.map(|b| a * b));
    let power = 2.0_f64.powi(-600);
    let build = |weights: [[f64; 3]; 3]| {
        let mut points = String::new();
        let mut rows = Vec::new();
        for (i, a) in [0., 0.5, 1.].into_iter().enumerate() {
            let mut ids = Vec::new();
            for (j, b) in [0., 0.5, 1.].into_iter().enumerate() {
                let id = i * 3 + j + 1;
                // Degree-2 Bezier control values for U²/V² are [0,0,1].
                let z = (if i == 2 { 1. } else { 0. }) + (if j == 2 { 0.75 } else { 0. }) + 0.5 * a * b;
                points.push_str(&format!("#{id}=CARTESIAN_POINT('',({:.17E},{:.17E},{:.17E}));\n", 2. * a, 3. * b, z));
                ids.push(format!("#{id}"));
            }
            rows.push(format!("({})", ids.join(",")));
        }
        let poles = rows.join(",");
        let rows = weights.map(|row| format!("({:.17E},{:.17E},{:.17E})", row[0], row[1], row[2])).join(",");
        let raw = format!("{HEAD}{points}
#30=(BOUNDED_SURFACE() B_SPLINE_SURFACE(2,2,({poles}),.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS((3,3),(3,3),(0.,1.),(0.,1.),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({rows})) REPRESENTATION_ITEM('') SURFACE());
{TAIL}");
        let exchange = p21::parse(&raw).unwrap();
        let ctx = Ctx { ex: &exchange, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
        let mt::Surface::NurbsSurface(surface) = geom::surface(&ctx, 30, &[], &[], true, 0).unwrap() else {
            panic!("expected the rational quadratic surface");
        };
        surface
    };
    for factor in [1., power] {
        let surface = build(base.map(|row| row.map(|w| w * factor)));
        for (u, v) in [(0.17, 0.38), (0.65, 0.21)] {
            let a: f64 = 1. + 3. * u;
            let b: f64 = 1. + v;
            let x = 4. * u / a;
            let y = 2. * v / b;
            let ux = 4. / a.powi(2);
            let vy = 2. / b.powi(2);
            let uux = -24. / a.powi(3);
            let vvy = -4. / b.powi(3);
            let zx = 2. * x + 0.5 * y;
            let zy = 1.5 * y + 0.5 * x;
            let p = mt::Point3::new(2. * x, 3. * y, x * x + 0.75 * y * y + 0.5 * x * y);
            assert!((surface.subs(u, v) - p).magnitude() < 1e-10, "analytic point changed before the derivative check");
            let got = [surface.uder(u, v), surface.vder(u, v), surface.uuder(u, v), surface.uvder(u, v), surface.vvder(u, v)];
            let expected = [
                mt::Vector3::new(2. * ux, 0., zx * ux),
                mt::Vector3::new(0., 3. * vy, zy * vy),
                mt::Vector3::new(2. * uux, 0., 2. * ux * ux + zx * uux),
                mt::Vector3::new(0., 0., 0.5 * ux * vy),
                mt::Vector3::new(0., 3. * vvy, 1.5 * vy * vy + zy * vvy),
            ];
            for (index, (value, reference)) in got.into_iter().zip(expected).enumerate() {
                assert!(
                    (value - reference).magnitude() < 1e-8,
                    "64:1 positive normal weights erased the analytic Hessian: factor={factor}, derivative={index}, got={value:?}, expected={reference:?}"
                );
            }
            let [du, dv, duu, duv, dvv] = got;
            let n = du.cross(dv).normalize();
            let metric = du.dot(du) * dv.dot(dv) - du.dot(dv).powi(2);
            let measured_k = (n.dot(duu) * n.dot(dvv) - n.dot(duv).powi(2)) / metric;
            // z(X,Y)=X²/4+Y²/12+XY/12; analytic graph curvature in world coordinates.
            let fx = p.x / 2. + p.y / 12.;
            let fy = p.y / 6. + p.x / 12.;
            let expected_k = (11. / 144.) / (1. + fx * fx + fy * fy).powi(2);
            assert!(measured_k > 0. && (measured_k - expected_k).abs() < 1e-9);
        }
    }
    let bits = |weights| build(weights).into_non_rationalized().control_points().iter().flatten().map(|p| p.w.to_bits()).collect::<Vec<_>>();
    let split = |weights: [[f64; 3]; 3]| weights.into_iter().flatten().map(f64::to_bits).collect::<Vec<_>>();
    let tiny = base.map(|row| row.map(|w| w * power));
    assert_eq!(bits(base), split(base));
    assert_eq!(bits(tiny), split(base.map(|row| row.map(|w| w / 64.))));
    let mut just_wider = tiny;
    just_wider[0][0] = f64::from_bits(power.to_bits() - 1);
    assert_eq!(bits(just_wider), split(just_wider), "do not rescale beyond the verified 64:1 bound");
}

#[test]
fn sixty_four_to_one_quadratic_trim_keeps_curved_boundaries_on_disk() {
    use solidcraft_geom::Vec3;
    use std::io::Write;
    let height = |x: f64, y: f64| x * x / 4. + y * y / 12. + x * y / 12.;
    let open = |bytes: &str| {
        let doc = step_import(bytes).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.bodies.len(), 1);
        let sheet = &doc.bodies[0];
        assert!(!sheet.closed && !sheet.body.is_mesh());
        let plan = sheet.body.display_plan_without_fills(0.001).unwrap();
        assert_eq!((plan.faces.len(), plan.edges.len()), (1, 4));
        let mesh = plan.evaluate();
        let area = mesh.measure().area;
        assert!((area - 1.232_510_916_236).abs() < 0.015, "trimmed curved area={area}");
        for (x, y) in [(0.75, 1.2), (1., 1.5), (1.25, 1.75)] {
            let z = height(x, y);
            let (dist, face) = mesh.raycast(Vec3::new(x, y, z + 1.), -Vec3::Z).expect("trimmed quadratic surface");
            assert!((dist - 1.).abs() < 0.005, "curved height at ({x},{y})");
            let [a, b, c] = mesh.triangles[face].map(|i| mesh.positions[i as usize]);
            let got = (b - a).cross(c - a).normalized().unwrap();
            let want = Vec3::new(-x / 2. - y / 12., -y / 6. - x / 12., 1.).normalized().unwrap();
            assert!(got.dot(want) > 0.99, "curved normal at ({x},{y})");
        }
        for (x, y) in [(0.25, 1.5), (1.75, 1.5), (1., 0.75), (1., 2.25)] {
            assert!(mesh.raycast(Vec3::new(x, y, height(x, y) + 1.), -Vec3::Z).is_none());
        }
        doc
    };
    struct Staged(std::path::PathBuf);
    impl Drop for Staged {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    for (label, raw) in [("ordinary", include_str!("fixtures/curved-ordinary.step")), ("tiny", include_str!("fixtures/curved-tiny.step"))] {
        let solid = open(raw);
        let exported = step_export(&[&solid.bodies[0].body], "Quadratic rational interior").unwrap();
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("nodes-quadratic-trim-{label}-{}-{nonce}.step", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        let cleanup = Staged(path);
        file.write_all(exported.as_bytes()).unwrap();
        drop(file);
        let exact = std::fs::read_to_string(&cleanup.0).unwrap();
        assert_eq!(exact, exported);
        let _ = open(&exact);
        if label == "tiny"
            && let Some(receipt) = std::env::var_os("NODES_QUADRATIC_TRIM_64_STEP")
        {
            std::fs::File::create_new(receipt).unwrap().write_all(exact.as_bytes()).unwrap();
        }
    }
}

#[test]
fn reflected_tiny_nonuniform_open_trim_keeps_visible_side_after_step_roundtrip() {
    use solidcraft_geom::Vec3;
    let initial = include_str!("fixtures/tiny_nonuniform_open_trim.step");
    let lift = |x: f64, y: f64| {
        let z = x * y / 6.;
        Vec3::new(7. + 0.6 * x + 0.8 * z, -4. + y, 5. - 0.8 * x + 0.6 * z)
    };
    let map_point = |p: Vec3, mirrored| if mirrored { Vec3::new(20. - p.x, p.y, p.z) } else { p };
    let map_dir = |p: Vec3, mirrored| if mirrored { Vec3::new(-p.x, p.y, p.z) } else { p };
    let sample = |body: &crate::Body, mirrored| {
        let plan = body.display_plan_without_fills(0.001).unwrap();
        assert_eq!((plan.faces.len(), plan.edges.len()), (1, 4));
        let mesh = plan.evaluate();
        let up = map_dir(Vec3::new(0.8, 0., 0.6), mirrored);
        let area = mesh.measure().area;
        assert!((area - 1.046_286_281_598_55).abs() < 0.02, "mirror area {area}");
        for (x, y) in [(1., 1.5), (0.75, 1.25), (1.25, 1.75)] {
            let q = map_point(lift(x, y), mirrored);
            let (distance, index) = mesh.raycast(q + up, -up).expect("trimmed material exists");
            assert!((distance - 1.).abs() < 0.005);
            let [a, b, c] = mesh.triangles[index].map(|i| mesh.positions[i as usize]);
            let normal = (b - a).cross(c - a).normalized().unwrap();
            let expected = map_dir(Vec3::new(4.8 - 0.6 * y, -x, 3.6 + 0.8 * y), mirrored).normalized().unwrap();
            assert!(normal.dot(expected) > 0.99, "reflection flipped the physical face side");
        }
        for (x, y) in [(0.25, 1.5), (1.75, 1.5), (1., 0.75), (1., 2.25)] {
            assert!(mesh.raycast(map_point(lift(x, y), mirrored) + up, -up).is_none(), "material outside trim");
        }
        if mirrored {
            let original = lift(1., 1.5);
            let vertical = Vec3::new(0.8, 0., 0.6);
            assert!(mesh.raycast(original + vertical, -vertical).is_none(), "old unreflected material survived");
        }
    };
    let open = |bytes: &str| {
        let doc = step_import(bytes).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.bodies.len(), 1);
        assert!(!doc.bodies[0].closed && !doc.bodies[0].body.is_mesh());
        doc
    };
    let original = open(initial);
    sample(&original.bodies[0].body, false);
    let mirror = crate::place_matrix(&original.bodies[0].body, [[-1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [20., 0., 0., 1.]]).unwrap();
    sample(&mirror, true);
    let bytes = step_export(&[&mirror], "Reflected tiny nonuniform open trim").unwrap();
    use std::io::Write;
    struct KeptStep(Option<std::path::PathBuf>);
    impl Drop for KeptStep {
        fn drop(&mut self) {
            if let Some(path) = &self.0 {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let receipt = std::env::var_os("NODES_REFLECTED_NONUNIFORM_STEP").map(std::path::PathBuf::from);
    let output = receipt.clone().unwrap_or_else(|| {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("nodes-readback-reflected-trim-{}-{nonce}.step", std::process::id()))
    });
    let mut file = std::fs::File::create_new(&output).unwrap();
    let _cleanup = KeptStep(receipt.is_none().then_some(output.clone()));
    file.write_all(bytes.as_bytes()).unwrap();
    drop(file);
    let saved = std::fs::read_to_string(output).unwrap();
    assert_eq!(saved, bytes);
    let result = open(&saved);
    sample(&result.bodies[0].body, true);
}
