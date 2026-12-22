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
fn skew_revolved_line_carrier_contains_hyperboloid_trim() {
    use mt::ParametricSurface;
    for axial_sign in [1.0, -1.0] {
        let text = format!(
            "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=AXIS1_PLACEMENT('',#1,#2);
#4=CARTESIAN_POINT('',(5.,0.,0.));
#5=DIRECTION('',(0.,1.,{axial_sign:.1}));
#6=VECTOR('',#5,1.);
#7=LINE('',#4,#6);
#8=SURFACE_OF_REVOLUTION('',#7,#3);
{TAIL}"
        );
        let z = |height| height * axial_sign;
        let extent = [
            mt::Point3::new(5.0, 10.0, z(10.0)),
            mt::Point3::new(-10.0, 5.0, z(10.0)),
            mt::Point3::new(5.0, 12.0, z(12.0)),
            mt::Point3::new(-12.0, 5.0, z(12.0)),
        ];
        let ex = p21::parse(&text).unwrap();
        let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
        let surface = geom::surface(&cx, 8, &extent, &[], true, 0).unwrap();
        let low = surface.subs(0., 0.).z * axial_sign;
        let high = surface.subs(1., 0.).z * axial_sign;
        assert!(low < 10.0 && high > 12.0 && high - low < 2.1, "carrier must bound skew generator heights 10..12: found {low}..{high}");
        for u in [0., 0.25, 0.5, 0.75, 1.] {
            for angle in [0., FRAC_PI_4, 2. * FRAC_PI_4] {
                let p = surface.subs(u, angle);
                assert!((p.x * p.x + p.y * p.y - p.z * p.z - 25.).abs() < 1e-10, "rotating a skew straight line must remain on its hyperboloid");
            }
        }
    }
}

#[derive(Clone, Copy)]
enum QuarterFrame {
    Canonical,
    Tilted,
}

impl QuarterFrame {
    fn direction(self, v: solidcraft_geom::Vec3) -> solidcraft_geom::Vec3 {
        use solidcraft_geom::Vec3;
        match self {
            Self::Canonical => v,
            Self::Tilted => Vec3::new(0.6 * v.x + 0.8 * v.z, v.y, -0.8 * v.x + 0.6 * v.z),
        }
    }

    fn point(self, p: solidcraft_geom::Vec3) -> solidcraft_geom::Vec3 {
        use solidcraft_geom::Vec3;
        match self {
            Self::Canonical => p,
            Self::Tilted => self.direction(p) + Vec3::new(17., -11., 13.),
        }
    }

    fn to_local(self, p: solidcraft_geom::Vec3) -> solidcraft_geom::Vec3 {
        use solidcraft_geom::Vec3;
        match self {
            Self::Canonical => p,
            Self::Tilted => {
                let q = p - Vec3::new(17., -11., 13.);
                Vec3::new(0.6 * q.x - 0.8 * q.z, q.y, 0.8 * q.x + 0.6 * q.z)
            }
        }
    }
}

fn quarter_hyperboloid_step_fixture(frame: QuarterFrame) -> String {
    use solidcraft_geom::Vec3;
    let tuple = |v: Vec3| format!("({:.17},{:.17},{:.17})", v.x, v.y, v.z);
    let p = |x, y, z| tuple(frame.point(Vec3::new(x, y, z)));
    let d = |x, y, z| tuple(frame.direction(Vec3::new(x, y, z)));
    let bottom = 125.0_f64.sqrt();
    format!(
        "{HEAD}
#1=CARTESIAN_POINT('',{p1});
#2=DIRECTION('',{d2});
#3=AXIS1_PLACEMENT('',#1,#2);
#4=CARTESIAN_POINT('',{p4});
#5=DIRECTION('',{d5});
#6=VECTOR('',#5,1.);
#7=LINE('',#4,#6);
#8=SURFACE_OF_REVOLUTION('',#7,#3);
#10=CARTESIAN_POINT('',{p10});
#11=CARTESIAN_POINT('',{p11});
#12=CARTESIAN_POINT('',{p12});
#13=CARTESIAN_POINT('',{p13});
#20=VERTEX_POINT('',#10);
#21=VERTEX_POINT('',#11);
#22=VERTEX_POINT('',#12);
#23=VERTEX_POINT('',#13);
#30=DIRECTION('',{d30});
#31=DIRECTION('',{d31});
#32=CARTESIAN_POINT('',{p32});
#33=CARTESIAN_POINT('',{p33});
#34=AXIS2_PLACEMENT_3D('',#32,#2,#30);
#35=AXIS2_PLACEMENT_3D('',#33,#2,#31);
#36=CIRCLE('',#34,{bottom:.17});
#37=CIRCLE('',#35,13.);
#38=DIRECTION('',{d38});
#39=VECTOR('',#38,1.);
#40=LINE('',#11,#39);
#50=EDGE_CURVE('',#20,#21,#36,.T.);
#51=EDGE_CURVE('',#21,#22,#40,.T.);
#52=EDGE_CURVE('',#23,#22,#37,.T.);
#53=EDGE_CURVE('',#20,#23,#7,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#51,.T.);
#62=ORIENTED_EDGE('',*,*,#52,.F.);
#63=ORIENTED_EDGE('',*,*,#53,.F.);
#64=EDGE_LOOP('',(#60,#61,#62,#63));
#65=FACE_OUTER_BOUND('',#64,.T.);
#66=ADVANCED_FACE('',(#65),#8,.T.);
#67=OPEN_SHELL('',(#66));
#68=SHELL_BASED_SURFACE_MODEL('Ruled quarter',(#67));
#69=SHAPE_REPRESENTATION('',(#68),#90);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#93))GLOBAL_UNIT_ASSIGNED_CONTEXT((#91,#92))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#92=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#93=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#91,'distance_accuracy_value','');
{TAIL}",
        p1 = p(0., 0., 0.),
        p4 = p(5., 0., 0.),
        p10 = p(5., 10., 10.),
        p11 = p(-10., 5., 10.),
        p12 = p(-12., 5., 12.),
        p13 = p(5., 12., 12.),
        p32 = p(0., 0., 10.),
        p33 = p(0., 0., 12.),
        d2 = d(0., 0., 1.),
        d5 = d(0., 1., 1.),
        d30 = d(5., 10., 0.),
        d31 = d(5., 12., 0.),
        d38 = d(-1., 0., 1.),
    )
}

#[test]
fn native_step_quarter_hyperboloid_keeps_open_trim_and_orientation() {
    let frame = QuarterFrame::Canonical;
    let doc = step_import(&quarter_hyperboloid_step_fixture(frame)).unwrap();
    assert_quarter_hyperboloid_open_sheet(&doc, frame);
}

fn assert_quarter_hyperboloid_open_sheet(doc: &StepImport, frame: QuarterFrame) {
    assert_quarter_hyperboloid_orientation(doc, frame, 1.);
}

fn assert_quarter_hyperboloid_orientation(doc: &StepImport, frame: QuarterFrame, sense: f64) {
    use solidcraft_geom::Vec3;
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let [sheet] = doc.bodies.as_slice() else { panic!("expected one analytic open shell") };
    assert!(!sheet.closed && !sheet.body.is_mesh());
    assert_eq!((sheet.file_faces, sheet.body.face_count()), (1, 1));
    let mut mesh = sheet.body.display_plan_without_fills(0.02).unwrap().evaluate();
    for p in &mut mesh.positions {
        *p = frame.to_local(*p);
    }
    assert!(!mesh.triangles.is_empty());
    let area = mesh.measure().area;
    let exact = |z: f64| 0.5 * z * (25.0 + 2.0 * z * z).sqrt() + 25.0 / (2.0 * 2.0_f64.sqrt()) * (2.0_f64.sqrt() * z / 5.0).asinh();
    let expected = (exact(12.0) - exact(10.0)) * std::f64::consts::FRAC_PI_2;
    assert!((area - expected).abs() < 0.12, "quarter area {area} vs {expected}");
    let aabb = mesh.bounds();
    assert!(aabb.min.dist(Vec3::new(-12.0, 5.0, 10.0)) < 0.04, "{:?}", aabb);
    assert!(aabb.max.dist(Vec3::new(5.0, 13.0, 12.0)) < 0.04, "{:?}", aabb);
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
        let mid = (a + b + c) / 3.0;
        assert!(sense * (b - a).cross(c - a).dot(Vec3::new(mid.x, mid.y, -mid.z)) > 0.0);
    }
    for (phi, expected_hit) in [(-0.1, false), (FRAC_PI_4, true), (std::f64::consts::FRAC_PI_2 + 0.1, false)] {
        let angle = 11.0_f64.atan2(5.0) + phi;
        let hit = mesh.raycast(Vec3::new(0.0, 0.0, 11.0), Vec3::new(angle.cos(), angle.sin(), 0.0));
        assert_eq!(hit.is_some(), expected_hit, "phi={phi}");
        if let Some((r, _)) = hit {
            assert!((r - 146.0_f64.sqrt()).abs() < 0.05, "radius={r}");
        }
    }
}

#[test]
fn native_step_quarter_hyperboloid_file_roundtrip_keeps_open_trim() {
    roundtrip_quarter_hyperboloid(QuarterFrame::Canonical, false);
}

#[test]
fn tilted_step_quarter_hyperboloid_file_roundtrip_keeps_open_trim() {
    roundtrip_quarter_hyperboloid(QuarterFrame::Tilted, false);
}

#[test]
fn reversed_quarter_hyperboloid_open_shell_roundtrip_keeps_inward_winding() {
    roundtrip_quarter_hyperboloid(QuarterFrame::Canonical, true);
}

fn quarter_hyperboloid_input(frame: QuarterFrame, inward: bool) -> String {
    let input = quarter_hyperboloid_step_fixture(frame);
    if inward {
        input.replacen(
            "#68=SHELL_BASED_SURFACE_MODEL('Ruled quarter',(#67));",
            "#68=SHELL_BASED_SURFACE_MODEL('Ruled quarter',(#70));\n#70=ORIENTED_OPEN_SHELL('',*,#67,.F.);",
            1,
        )
    } else {
        input
    }
}

fn roundtrip_quarter_hyperboloid(frame: QuarterFrame, inward: bool) {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct ScratchFile(PathBuf);
    impl Drop for ScratchFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    let fixture = step_import(&quarter_hyperboloid_input(frame, inward)).unwrap();
    let sense = if inward { -1. } else { 1. };
    assert_quarter_hyperboloid_orientation(&fixture, frame, sense);
    let exported = step_export(&[&fixture.bodies[0].body], "NODES test").expect("export open STEP sheet");
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("nodes-skew-sheet-{}-{nonce}.step", std::process::id()));
    let mut file = fs::File::create_new(&path).unwrap();
    let path = ScratchFile(path);
    std::io::Write::write_all(&mut file, exported.as_bytes()).unwrap();
    drop(file);
    let bytes = fs::read_to_string(&path.0).unwrap();
    assert_eq!(bytes, exported);
    let exchange = p21::parse(&bytes).unwrap();
    let mut shells = exchange.entities.values().filter(|e| e.name() == "SHELL_BASED_SURFACE_MODEL");
    let shell = shells.next().expect("written STEP has a shell-based surface model");
    assert!(shells.next().is_none());
    let [open] = shell.params()[1].as_list().unwrap() else { panic!("expected a sole emitted shell") };
    let open = exchange.get(open.as_ref_id().unwrap()).unwrap();
    assert_eq!(open.name(), "OPEN_SHELL");
    let [face] = open.params()[1].as_list().unwrap() else { panic!("expected a sole emitted face") };
    let face = exchange.get(face.as_ref_id().unwrap()).unwrap();
    assert_eq!(face.name(), "ADVANCED_FACE");
    let carrier = exchange.get(face.params()[2].as_ref_id().unwrap()).unwrap();
    assert_eq!(carrier.name(), "SURFACE_OF_REVOLUTION");
    let generator = exchange.get(carrier.params()[1].as_ref_id().unwrap()).unwrap();
    assert_eq!(generator.name(), "LINE");
    let reopened = step_import(&bytes).expect("reopen actual STEP file");
    assert_quarter_hyperboloid_orientation(&reopened, frame, sense);
}

#[test]
#[ignore = "writes the exact STEP exchange files for an independent CAD reader"]
fn emit_quarter_hyperboloid_step_for_external_reader() {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    let dir = PathBuf::from(std::env::var_os("NODES_QUARTER_STEP_FIXTURE_DIR").expect("set NODES_QUARTER_STEP_FIXTURE_DIR"));
    fs::create_dir(&dir).expect("must choose an unused fixture directory");
    for (name, frame, inward) in
        [("canonical", QuarterFrame::Canonical, false), ("tilted", QuarterFrame::Tilted, false), ("inward", QuarterFrame::Canonical, true)]
    {
        let original = quarter_hyperboloid_input(frame, inward);
        let doc = step_import(&original).unwrap();
        assert_quarter_hyperboloid_orientation(&doc, frame, if inward { -1. } else { 1. });
        let native = step_export(&[&doc.bodies[0].body], "NODES external STEP test").unwrap();
        for (kind, text) in [("source", original), ("native", native)] {
            fs::File::create_new(dir.join(format!("{name}-{kind}.step"))).unwrap().write_all(text.as_bytes()).unwrap();
        }
    }
}

fn planar_offset_annulus_step() -> String {
    format!(
        "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=AXIS1_PLACEMENT('',#1,#2);
#4=CARTESIAN_POINT('',(5.,0.,3.));
#5=DIRECTION('',(0.,1.,0.));
#6=VECTOR('',#5,1.);
#7=LINE('',#4,#6);
#8=SURFACE_OF_REVOLUTION('',#7,#3);
#9=CARTESIAN_POINT('',(0.,0.,3.));
#10=CARTESIAN_POINT('',(10.,0.,3.));
#11=CARTESIAN_POINT('',(12.,0.,3.));
#12=CARTESIAN_POINT('',(0.,12.,3.));
#13=CARTESIAN_POINT('',(0.,10.,3.));
#20=VERTEX_POINT('',#10);
#21=VERTEX_POINT('',#11);
#22=VERTEX_POINT('',#12);
#23=VERTEX_POINT('',#13);
#30=DIRECTION('',(1.,0.,0.));
#31=AXIS2_PLACEMENT_3D('',#9,#2,#30);
#32=CIRCLE('',#31,12.);
#33=CIRCLE('',#31,10.);
#34=VECTOR('',#30,1.);
#35=LINE('',#10,#34);
#36=LINE('',#13,#6);
#50=EDGE_CURVE('',#20,#21,#35,.T.);
#51=EDGE_CURVE('',#21,#22,#32,.T.);
#52=EDGE_CURVE('',#23,#22,#36,.T.);
#53=EDGE_CURVE('',#20,#23,#33,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#51,.T.);
#62=ORIENTED_EDGE('',*,*,#52,.F.);
#63=ORIENTED_EDGE('',*,*,#53,.F.);
#64=EDGE_LOOP('',(#60,#61,#62,#63));
#65=FACE_OUTER_BOUND('',#64,.T.);
#66=ADVANCED_FACE('',(#65),#8,.F.);
#67=OPEN_SHELL('',(#66));
#68=SHELL_BASED_SURFACE_MODEL('planar offset revolution',(#67));
#69=SHAPE_REPRESENTATION('',(#68),#90);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#93))GLOBAL_UNIT_ASSIGNED_CONTEXT((#91,#92))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#92=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#93=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#91,'distance_accuracy_value','');
{TAIL}"
    )
}

#[test]
fn offset_planar_revolution_carrier_spans_the_authored_radii() {
    use mt::ParametricSurface;
    let ex = p21::parse(&planar_offset_annulus_step()).unwrap();
    let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-7, snap: 1e-7 };
    let extent = [mt::Point3::new(10., 0., 3.), mt::Point3::new(12., 0., 3.), mt::Point3::new(0., 12., 3.), mt::Point3::new(0., 10., 3.)];
    let carrier = geom::surface(&cx, 8, &extent, &[], false, 0).unwrap();
    let radial = |u: f64| {
        let p = carrier.subs(u, 0.);
        assert!((p.z - 3.0).abs() < 1e-12);
        p.x.hypot(p.y)
    };
    let (lo, hi) = (radial(0.), radial(1.));
    assert!(lo.min(hi) <= 10. && lo.max(hi) >= 12., "authored radii 10..12 missing from carrier {lo:.10}..{hi:.10}");
    assert!(lo.min(hi) > 5.0, "carrier must not fold at its tangency");
}

#[test]
fn offset_planar_revolution_imports_a_quarter_annular_open_face() {
    let doc = step_import(&planar_offset_annulus_step()).unwrap();
    assert_offset_planar_quarter(&doc);
}

fn assert_offset_planar_quarter(doc: &StepImport) {
    use solidcraft_geom::Vec3;
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let [open] = doc.bodies.as_slice() else { panic!("expected sole analytic open shell") };
    assert!(!open.closed && !open.body.is_mesh());
    assert_eq!((open.file_faces, open.body.face_count()), (1, 1));
    let mesh = open.body.display_plan_without_fills(0.02).unwrap().evaluate();
    let area = mesh.measure().area;
    assert!((area - 11. * PI).abs() < 0.08, "analytic quarter annulus area: {area}");
    assert!(mesh.positions.iter().all(|p| (p.z - 3.).abs() < 1e-9));
    for (angle, radius, expected) in [(FRAC_PI_4, 11., true), (FRAC_PI_4, 9.8, false), (FRAC_PI_4, 12.2, false), (-0.1, 11., false)] {
        let ray = Vec3::new(radius * angle.cos(), radius * angle.sin(), 1.);
        assert_eq!(mesh.raycast(ray, Vec3::Z).is_some(), expected, "radius={radius}, angle={angle}");
    }
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        assert!((b - a).cross(c - a).z > 0., "quarter shell must face +Z");
    }
}

#[test]
#[ignore = "writes and reopens the native STEP exchange for an optional external reader"]
fn emit_offset_planar_quarter_for_external_reader() {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    let dir = PathBuf::from(std::env::var_os("NODES_OFFSET_ANNULUS_DIR").expect("set NODES_OFFSET_ANNULUS_DIR"));
    fs::create_dir(&dir).expect("use an unused directory");
    let doc = step_import(&planar_offset_annulus_step()).unwrap();
    assert_offset_planar_quarter(&doc);
    let output = step_export(&[&doc.bodies[0].body], "NODES offset annulus verification").unwrap();
    let output_path = dir.join("offset-annulus-native.step");
    fs::File::create_new(&output_path).unwrap().write_all(output.as_bytes()).unwrap();
    let read = fs::read_to_string(output_path).unwrap();
    assert_eq!(read, output);
    let exchange = p21::parse(&read).unwrap();
    let face = exchange.entities.values().find(|e| e.name() == "ADVANCED_FACE").unwrap();
    let surface = exchange.get(face.params()[2].as_ref_id().unwrap()).unwrap();
    assert_eq!(surface.name(), "PLANE", "exported annulus must use its analytic plane");
    assert_offset_planar_quarter(&step_import(&read).unwrap());
}

#[test]
fn offset_annulus_exact_plane_and_one_sided_spline_are_positive_controls() {
    let raw = planar_offset_annulus_step();
    let plane = raw.replacen("#8=SURFACE_OF_REVOLUTION('',#7,#3);", "#8=PLANE('',#31);", 1).replacen(
        "#66=ADVANCED_FACE('',(#65),#8,.F.);",
        "#66=ADVANCED_FACE('',(#65),#8,.T.);",
        1,
    );
    let one_sided = raw.replacen(
        "#7=LINE('',#4,#6);",
        "#7=B_SPLINE_CURVE_WITH_KNOTS('',1,(#71,#72),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);\n#71=CARTESIAN_POINT('',(5.,8.,3.));\n#72=CARTESIAN_POINT('',(5.,12.,3.));",
        1,
    );
    assert_offset_planar_quarter(&step_import(&plane).unwrap());
    assert_offset_planar_quarter(&step_import(&one_sided).unwrap());
}

fn offset_planar_annulus_with_window() -> String {
    planar_offset_annulus_step().replace(
        "#66=ADVANCED_FACE('',(#65),#8,.F.);",
        "#100=CARTESIAN_POINT('',(7.5,7.5,3.));
#101=CARTESIAN_POINT('',(7.5,8.,3.));
#102=CARTESIAN_POINT('',(8.,8.,3.));
#103=CARTESIAN_POINT('',(8.,7.5,3.));
#104=VERTEX_POINT('',#100);
#105=VERTEX_POINT('',#101);
#106=VERTEX_POINT('',#102);
#107=VERTEX_POINT('',#103);
#108=LINE('',#100,#6);
#109=LINE('',#101,#34);
#110=LINE('',#103,#6);
#111=LINE('',#100,#34);
#112=EDGE_CURVE('',#104,#105,#108,.T.);
#113=EDGE_CURVE('',#105,#106,#109,.T.);
#114=EDGE_CURVE('',#107,#106,#110,.T.);
#115=EDGE_CURVE('',#104,#107,#111,.T.);
#116=ORIENTED_EDGE('',*,*,#112,.T.);
#117=ORIENTED_EDGE('',*,*,#113,.T.);
#118=ORIENTED_EDGE('',*,*,#114,.F.);
#119=ORIENTED_EDGE('',*,*,#115,.F.);
#120=EDGE_LOOP('',(#116,#117,#118,#119));
#121=FACE_BOUND('',#120,.T.);
#66=ADVANCED_FACE('',(#65,#121),#8,.F.);",
    )
}

fn assert_offset_window(doc: &StepImport) {
    use solidcraft_geom::Vec3;
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let [open] = doc.bodies.as_slice() else { panic!("expected one open shell") };
    assert!(!open.closed && !open.body.is_mesh());
    assert_eq!((open.file_faces, open.body.face_count()), (1, 1));
    let mesh = open.body.display_plan_without_fills(0.01).unwrap().evaluate();
    let area = mesh.measure().area;
    assert!((area - (11. * PI - 0.25)).abs() < 0.06, "analytic window area: {area}");
    for (x, y, retained) in [(7.75, 7.75, false), (7.25, 7.75, true), (7.75, 8.25, true), (6.9, 6.9, false), (8.7, 8.7, false)] {
        let ray = Vec3::new(x, y, 1.);
        assert_eq!(mesh.raycast(ray, Vec3::Z).is_some(), retained, "({x},{y})");
    }
    assert!(mesh.positions.iter().all(|p| (p.z - 3.).abs() < 1e-9));
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        assert!((b - a).cross(c - a).z > 0.);
    }
}

#[test]
fn offset_planar_window_survives_saved_step_roundtrip() {
    let original = step_import(&offset_planar_annulus_with_window()).unwrap();
    assert_offset_window(&original);
    let step = step_export(&[&original.bodies[0].body], "NODES offset annulus window").unwrap();
    let parsed = p21::parse(&step).unwrap();
    let face = parsed.entities.values().find(|e| e.name() == "ADVANCED_FACE").unwrap();
    assert_eq!(parsed.get(face.params()[2].as_ref_id().unwrap()).unwrap().name(), "PLANE");
    assert_eq!(parsed.entities.values().filter(|e| matches!(e.name(), "FACE_OUTER_BOUND" | "FACE_BOUND")).count(), 2);
    assert_offset_window(&step_import(&step).unwrap());
    if let Some(path) = std::env::var_os("NODES_OFFSET_WINDOW_STEP") {
        use std::io::Write;
        std::fs::File::create_new(&path).unwrap().write_all(step.as_bytes()).unwrap();
        let persisted = std::fs::read_to_string(path).unwrap();
        assert_eq!(persisted, step);
        assert_offset_window(&step_import(&persisted).unwrap());
    }
}

#[test]
fn decreasing_radius_window_exports_an_upward_analytic_plane() {
    use solidcraft_geom::{
        Vec3,
        brep::{Curve, Surface},
    };
    let import = step_import(&offset_planar_annulus_with_window()).unwrap();
    assert_offset_window(&import);
    let (mut portable, _) = import.bodies[0].body.inspection_topology().unwrap();
    let [shell] = portable.shells.as_mut_slice() else { panic!("one input shell") };
    let [face] = shell.faces.as_mut_slice() else { panic!("one input face") };
    let Surface::PlacedRevolution { profile, origin, axis, .. } = &mut face.surface else {
        panic!("must exercise the native placed revolution, not an existing plane");
    };
    let Curve::Line { start, end } = profile.as_mut() else { panic!("must exercise the linear branch") };
    let [ox, oy, _] = *origin;
    let radial = |p: [f64; 3]| (p[0] - ox).hypot(p[1] - oy);
    assert_eq!(*axis, [0., 0., 1.]);
    assert!(radial(*end) > radial(*start));
    std::mem::swap(start, end);
    face.forward = !face.forward;
    let expected_surface = face.surface.clone();
    let expected_forward = face.forward;
    // Compression can renumber vertices/edges; compare directed physical loops.
    let endpoints = |shell: &solidcraft_geom::brep::Shell| {
        shell.faces[0]
            .loops
            .iter()
            .map(|wire| {
                wire.iter()
                    .map(|usage| {
                        let mut edge = shell.edges[usage.edge as usize].vertices;
                        if !usage.forward {
                            edge.swap(0, 1);
                        }
                        edge.map(|i| shell.vertices[i as usize])
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let expected_loops = endpoints(shell);
    let body = crate::from_portable_brep(portable).unwrap();
    let (actual, _) = body.inspection_topology().unwrap();
    let [actual_shell] = actual.shells.as_slice() else { panic!("one reconstructed shell") };
    let [actual_face] = actual_shell.faces.as_slice() else { panic!("one reconstructed face") };
    assert_eq!(actual_face.surface, expected_surface);
    assert_eq!(actual_face.forward, expected_forward);
    assert_eq!(endpoints(actual_shell), expected_loops);
    let mesh = body.display_plan_without_fills(0.01).unwrap().evaluate();
    assert!((mesh.measure().area - (11. * PI - 0.25)).abs() < 0.06);
    assert!(mesh.positions.iter().all(|p| (p.z - 3.).abs() < 1e-9));
    assert!(!mesh.triangles.is_empty());
    assert!(mesh.triangles.iter().all(|t| {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        (b - a).cross(c - a).z > 0.
    }));
    assert!(mesh.raycast(Vec3::new(7.75, 7.75, 1.), Vec3::Z).is_none());
    assert!(mesh.raycast(Vec3::new(7.25, 7.75, 1.), Vec3::Z).is_some());
    let step = step_export(&[&body], "NODES decreasing radial planar window").unwrap();
    let parsed = p21::parse(&step).unwrap();
    let face = parsed.entities.values().find(|e| e.name() == "ADVANCED_FACE").expect("native emitted face");
    assert_eq!(parsed.get(face.params()[2].as_ref_id().unwrap()).unwrap().name(), "PLANE");
    assert_offset_window(&step_import(&step).unwrap());
    if let Some(path) = std::env::var_os("NODES_OFFSET_REVERSED_STEP") {
        use std::io::Write;
        std::fs::File::create_new(&path).unwrap().write_all(step.as_bytes()).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), step);
    }
}

/// Two physical closed rings with different anchor azimuths; no shared radial seam.
fn offset_planar_full_annulus_step(use_plane: bool) -> String {
    let mut file = planar_offset_annulus_step();
    let start = file.find("#50=EDGE_CURVE").unwrap();
    let finish = file.find("#67=OPEN_SHELL").unwrap();
    file.replace_range(
        start..finish,
        "#50=EDGE_CURVE('',#21,#21,#32,.T.);
#51=EDGE_CURVE('',#23,#23,#33,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#51,.F.);
#64=EDGE_LOOP('',(#60));
#65=FACE_OUTER_BOUND('',#64,.T.);
#71=EDGE_LOOP('',(#61));
#72=FACE_BOUND('',#71,.T.);
#66=ADVANCED_FACE('',(#65,#72),#8,.F.);
",
    );
    // Independent exact analytic plane control, without changing any boundary.
    if use_plane {
        file = file.replace("#8=SURFACE_OF_REVOLUTION('',#7,#3);", "#8=PLANE('',#31);");
        file = file.replace("#66=ADVANCED_FACE('',(#65,#72),#8,.F.);", "#66=ADVANCED_FACE('',(#65,#72),#8,.T.);");
    }
    file
}

fn assert_full_annulus(import: &StepImport) {
    use solidcraft_geom::Vec3;
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    let [open] = import.bodies.as_slice() else { panic!("expected sole analytic open shell") };
    assert!(!open.closed && !open.body.is_mesh());
    assert_eq!((open.file_faces, open.body.face_count()), (1, 1));
    let (record, _) = open.body.inspection_topology().unwrap();
    let [shell] = record.shells.as_slice() else { panic!("expected one topology shell") };
    let [face] = shell.faces.as_slice() else { panic!("expected one topology face") };
    assert_eq!(face.loops.len(), 2, "outer and inner radial cuts must remain separate loops");
    let mesh = open.body.display_plan_without_fills(0.01).unwrap().evaluate();
    assert!(!mesh.triangles.is_empty());
    assert!(mesh.positions.iter().all(|p| (p.z - 3.).abs() < 1e-9));
    let area = mesh.measure().area;
    assert!((area - 44. * PI).abs() < 0.18, "analytic full circle area: {area}");
    for angle in [0., 0.17, FRAC_PI_4, PI / 2., PI, 4.6, 2. * PI - 0.02] {
        for (radius, expected) in [(0., false), (9.8, false), (11., true), (12.2, false)] {
            let a = Vec3::new(radius * angle.cos(), radius * angle.sin(), 1.);
            assert_eq!(mesh.raycast(a, Vec3::Z).is_some(), expected, "radius {radius}, angle {angle}");
        }
    }
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        assert!((b - a).cross(c - a).z > 0., "the open full ring must face +Z");
    }
}

#[test]
fn full_annulus_exact_plane_control_has_both_closed_rings() {
    let doc = step_import(&offset_planar_full_annulus_step(true)).unwrap();
    assert_full_annulus(&doc);
}

#[test]
fn full_annulus_native_revolution_exports_without_inventing_a_seam() {
    let input = step_import(&offset_planar_full_annulus_step(false)).unwrap();
    assert_full_annulus(&input);
    let text = step_export(&[&input.bodies[0].body], "NODES full offset annulus").unwrap();
    let parsed = p21::parse(&text).unwrap();
    let face = parsed.entities.values().find(|e| e.name() == "ADVANCED_FACE").unwrap();
    assert_eq!(parsed.get(face.params()[2].as_ref_id().unwrap()).unwrap().name(), "PLANE");
    assert_full_annulus(&step_import(&text).unwrap());
    if let Some(path) = std::env::var_os("NODES_FULL_OFFSET_ANNULUS_STEP") {
        use std::io::Write;
        std::fs::File::create_new(&path).unwrap().write_all(text.as_bytes()).unwrap();
        let read = std::fs::read_to_string(path).unwrap();
        assert_eq!(read, text);
        assert_full_annulus(&step_import(&read).unwrap());
    }
}

#[test]
fn full_annulus_explicit_arc_control_varies_only_ring_segmentation() {
    let half_rings = "#140=CARTESIAN_POINT('',(-12.,0.,3.));
#141=CARTESIAN_POINT('',(0.,-10.,3.));
#142=VERTEX_POINT('',#140);
#143=VERTEX_POINT('',#141);
#50=EDGE_CURVE('',#21,#142,#32,.T.);
#54=EDGE_CURVE('',#142,#21,#32,.T.);
#51=EDGE_CURVE('',#23,#143,#33,.T.);
#55=EDGE_CURVE('',#143,#23,#33,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#54,.T.);
#62=ORIENTED_EDGE('',*,*,#55,.F.);
#63=ORIENTED_EDGE('',*,*,#51,.F.);
#64=EDGE_LOOP('',(#60,#61));
#65=FACE_OUTER_BOUND('',#64,.T.);
#71=EDGE_LOOP('',(#62,#63));
#72=FACE_BOUND('',#71,.T.);
";
    for use_plane in [true, false] {
        let mut file = offset_planar_full_annulus_step(use_plane);
        let start = file.find("#50=EDGE_CURVE").unwrap();
        let finish = file.find("#66=ADVANCED_FACE").unwrap();
        file.replace_range(start..finish, half_rings);
        let input = step_import(&file).unwrap();
        assert_full_annulus(&input);
    }
}

/// Two authored complementary faces with shared radial edges, not a single face with a seam.
fn authored_partitioned_annulus_step(use_plane: bool) -> String {
    let mut text = offset_planar_full_annulus_step(use_plane);
    let a = text.find("#50=EDGE_CURVE").unwrap();
    let b = text.find("#68=SHELL_BASED_SURFACE_MODEL").unwrap();
    let sense = if use_plane { ".T." } else { ".F." };
    text.replace_range(
        a..b,
        &format!(
            "#140=CARTESIAN_POINT('',(-12.,0.,3.));
#141=CARTESIAN_POINT('',(-10.,0.,3.));
#142=VERTEX_POINT('',#140);
#143=VERTEX_POINT('',#141);
#144=DIRECTION('',(-1.,0.,0.));
#145=VECTOR('',#144,1.);
#146=LINE('',#141,#145);
#50=EDGE_CURVE('',#21,#142,#32,.T.);
#51=EDGE_CURVE('',#142,#21,#32,.T.);
#52=EDGE_CURVE('',#20,#143,#33,.T.);
#53=EDGE_CURVE('',#143,#20,#33,.T.);
#54=EDGE_CURVE('',#20,#21,#35,.T.);
#55=EDGE_CURVE('',#143,#142,#146,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#55,.F.);
#62=ORIENTED_EDGE('',*,*,#52,.F.);
#63=ORIENTED_EDGE('',*,*,#54,.T.);
#64=EDGE_LOOP('',(#60,#61,#62,#63));
#65=FACE_OUTER_BOUND('',#64,.T.);
#66=ADVANCED_FACE('',(#65),#8,{sense});
#70=ORIENTED_EDGE('',*,*,#51,.T.);
#71=ORIENTED_EDGE('',*,*,#54,.F.);
#72=ORIENTED_EDGE('',*,*,#53,.F.);
#73=ORIENTED_EDGE('',*,*,#55,.T.);
#74=EDGE_LOOP('',(#70,#71,#72,#73));
#75=FACE_OUTER_BOUND('',#74,.T.);
#76=ADVANCED_FACE('',(#75),#8,{sense});
#67=OPEN_SHELL('',(#66,#76));
"
        ),
    );
    text
}

fn assert_partitioned_ring(doc: &StepImport) {
    use solidcraft_geom::Vec3;
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let [open] = doc.bodies.as_slice() else { panic!("expected one connected open shell") };
    assert!(!open.closed && !open.body.is_mesh());
    assert_eq!((open.file_faces, open.body.face_count()), (2, 2));
    let (record, _) = open.body.inspection_topology().unwrap();
    let [shell] = record.shells.as_slice() else { panic!("expected one data shell") };
    let [first, second] = shell.faces.as_slice() else { panic!("must retain both authored faces") };
    let [upper] = first.loops.as_slice() else { panic!("each authored half has one closed trim loop") };
    let [lower] = second.loops.as_slice() else { panic!("each authored half has one closed trim loop") };
    let shared = upper.iter().filter_map(|a| lower.iter().find(|b| b.edge == a.edge).map(|b| (a, b))).collect::<Vec<_>>();
    assert_eq!(shared.len(), 2, "both radial partition edges must remain shared between faces");
    for (a, b) in shared {
        assert_ne!(a.forward, b.forward, "opposite uses are required across shared edges");
        let edge = &shell.edges[a.edge as usize];
        let [x, y] = edge.vertices.map(|i| shell.vertices[i as usize]);
        assert!((x[0].abs().min(y[0].abs()) - 10.).abs() < 1e-8);
        assert!((x[0].abs().max(y[0].abs()) - 12.).abs() < 1e-8);
        assert!(x[0] * y[0] > 0. && x[1].abs() < 1e-8 && y[1].abs() < 1e-8);
    }
    let mesh = open.body.display_plan_without_fills(0.01).unwrap().evaluate();
    let area = mesh.measure().area;
    assert!((area - 44. * PI).abs() < 0.18, "analytic partitioned ring area: {area}");
    for angle in [1e-4, -1e-4, PI - 1e-4, PI + 1e-4, PI / 2., 3. * PI / 2.] {
        for (r, expected) in [(9.8, false), (11., true), (12.2, false)] {
            assert_eq!(mesh.raycast(Vec3::new(r * angle.cos(), r * angle.sin(), 1.), Vec3::Z).is_some(), expected);
        }
    }
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        assert!((b - a).cross(c - a).z > 0.);
    }
}

#[test]
fn partitioned_annulus_plane_control_preserves_both_authored_faces() {
    assert_partitioned_ring(&step_import(&authored_partitioned_annulus_step(true)).unwrap());
}

#[test]
fn partitioned_annulus_roundtrip_retains_shared_edges() {
    let doc = step_import(&authored_partitioned_annulus_step(false)).unwrap();
    assert_partitioned_ring(&doc);
    let text = step_export(&[&doc.bodies[0].body], "NODES partitioned offset annulus").unwrap();
    let ex = p21::parse(&text).unwrap();
    let faces = ex.entities.values().filter(|entry| entry.name() == "ADVANCED_FACE").collect::<Vec<_>>();
    assert_eq!(faces.len(), 2);
    assert!(faces.iter().all(|face| ex.get(face.params()[2].as_ref_id().unwrap()).unwrap().name() == "PLANE"));
    assert_partitioned_ring(&step_import(&text).unwrap());
    if let Some(path) = std::env::var_os("NODES_PARTITIONED_ANNULUS_STEP") {
        use std::io::Write;
        std::fs::File::create_new(&path).unwrap().write_all(text.as_bytes()).unwrap();
    }
}

fn composite_polyline_rectangle(use_composite: bool) -> String {
    let curve = if use_composite { "#41" } else { "#40" };
    format!(
        "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(4.,0.,0.));
#3=CARTESIAN_POINT('',(4.,3.,0.));
#4=CARTESIAN_POINT('',(0.,3.,0.));
#5=DIRECTION('',(0.,0.,1.));
#6=DIRECTION('',(1.,0.,0.));
#7=AXIS2_PLACEMENT_3D('',#1,#5,#6);
#8=PLANE('',#7);
#10=VERTEX_POINT('',#1);
#11=VERTEX_POINT('',#3);
#12=VERTEX_POINT('',#4);
#19=DIRECTION('',(-1.,0.,0.));
#20=VECTOR('',#19,1.);
#21=LINE('',#3,#20);
#22=DIRECTION('',(0.,-1.,0.));
#23=VECTOR('',#22,1.);
#24=LINE('',#4,#23);
#30=POLYLINE('',(#1,#2));
#31=POLYLINE('',(#3,#2));
#32=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#30);
#33=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.,.F.,#31);
#40=POLYLINE('',(#1,#2,#3));
#41=COMPOSITE_CURVE('',(#32,#33),.F.);
#50=EDGE_CURVE('',#10,#11,{curve},.T.);
#51=EDGE_CURVE('',#11,#12,#21,.T.);
#52=EDGE_CURVE('',#12,#10,#24,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#51,.T.);
#62=ORIENTED_EDGE('',*,*,#52,.T.);
#63=EDGE_LOOP('',(#60,#61,#62));
#64=FACE_OUTER_BOUND('',#63,.T.);
#65=FACE_SURFACE('',(#64),#8,.T.);
#66=OPEN_SHELL('',(#65));
#67=SHELL_BASED_SURFACE_MODEL('composite border',(#66));
#68=SHAPE_REPRESENTATION('',(#67),#90);
#69=REPRESENTATION('bounded curve parents',(#30,#31),#90);
#90=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#93))GLOBAL_UNIT_ASSIGNED_CONTEXT((#91,#92))REPRESENTATION_CONTEXT('',''));
#91=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#92=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#93=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#91,'distance_accuracy_value','');
{TAIL}"
    )
}

#[test]
fn open_composite_polyline_preserves_the_authored_corner() {
    use solidcraft_geom::Vec3;
    for use_composite in [false, true] {
        let doc = step_import(&composite_polyline_rectangle(use_composite)).unwrap_or_else(|error| panic!("composite={use_composite}: {error}"));
        assert!(doc.warnings.is_empty(), "composite={use_composite}: {:?}", doc.warnings);
        let [part] = doc.bodies.as_slice() else { panic!("one open rectangle") };
        assert!(!part.closed && !part.body.is_mesh());
        assert_eq!((part.file_faces, part.body.face_count()), (1, 1));
        let mesh = part.body.display_plan_without_fills(0.01).unwrap().evaluate();
        assert!((mesh.measure().area - 12.).abs() < 1e-7, "loss of the right-angle corner");
        assert!(mesh.raycast(Vec3::new(3.8, 0.2, -1.), Vec3::Z).is_some(), "the L-shaped composite is not the diagonal chord");
        assert!(mesh.raycast(Vec3::new(4.1, 0.2, -1.), Vec3::Z).is_none());
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            assert!((b - a).cross(c - a).z > 0.);
        }
    }
}

#[test]
fn composite_polyline_rejects_gaps_and_unsupported_segment_types() {
    let good = composite_polyline_rectangle(true);
    for (old, new, reason) in [
        ("#32=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.", "#32=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.", "transition"),
        ("#33=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.,.F.,#31)", "#33=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.,.T.,#31)", "coincident"),
        ("#33=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.,.F.,#31)", "#33=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.,.F.,#41)", "POLYLINE"),
        ("#33=COMPOSITE_CURVE_SEGMENT(.DISCONTINUOUS.", "#33=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.", "transition"),
    ] {
        assert!(good.contains(old));
        let ex = p21::parse(&good.replace(old, new)).unwrap();
        let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
        let Err(error) = geom::curve(&cx, 41, 0) else { panic!("unsafe segment must be rejected: {reason}") };
        assert!(error.contains(reason), "{reason}: {error}");
    }
}

#[test]
fn composite_polyline_native_rectangle_exports_as_a_bounded_face() {
    use solidcraft_geom::Vec3;
    let before = step_import(&composite_polyline_rectangle(true)).unwrap();
    assert!(before.warnings.is_empty());
    let text = step_export(&[&before.bodies[0].body], "NODES composite polyline corner").unwrap();
    fn verify(bytes: &str) {
        let reopened = step_import(bytes).unwrap();
        assert!(reopened.warnings.is_empty());
        let [part] = reopened.bodies.as_slice() else { panic!("not one reopened rectangle") };
        assert!(!part.closed && !part.body.is_mesh());
        let mesh = part.body.display_plan_without_fills(0.01).unwrap().evaluate();
        assert!((mesh.measure().area - 12.).abs() < 1e-7);
        assert!(mesh.raycast(Vec3::new(3.8, 0.2, -1.), Vec3::Z).is_some());
        assert!(mesh.raycast(Vec3::new(4.1, 0.2, -1.), Vec3::Z).is_none());
    }
    verify(&text);
    if let Some(path) = std::env::var_os("NODES_COMPOSITE_ROUNDTRIP_STEP") {
        use std::io::Write;
        std::fs::File::create_new(&path).unwrap().write_all(text.as_bytes()).unwrap();
        let bytes = std::fs::read_to_string(path).unwrap();
        assert_eq!(bytes, text);
        verify(&bytes);
    }
}

#[test]
fn a_trimmed_composite_cannot_silently_replace_its_authored_interval() {
    // The lexically valid trim ends at #2, not the far endpoint #3 claimed by
    // the topological edge. Accepting the full composite would invent a face.
    let source = composite_polyline_rectangle(true).replace(
        "#50=EDGE_CURVE('',#10,#11,#41,.T.);",
        "#42=TRIMMED_CURVE('',#41,(#1),(#2),.T.,.CARTESIAN.);
#50=EDGE_CURVE('',#10,#11,#42,.T.);",
    );
    assert!(source.contains("#42=TRIMMED_CURVE"));
    let error = match step_import(&source) {
        Ok(doc) => panic!("nonconic trim incorrectly ignored; {} face(s) admitted", doc.bodies.len()),
        Err(error) => error,
    };
    assert!(error.to_string().contains("TRIMMED_CURVE on a composite polyline"));
}

#[test]
fn composite_trim_is_refused_even_behind_a_surface_curve_alias() {
    let source = composite_polyline_rectangle(true).replace(
        "#50=EDGE_CURVE('',#10,#11,#41,.T.);",
        "#44=SURFACE_CURVE('',#41,(),.CURVE_3D.);
#42=TRIMMED_CURVE('',#44,(#1),(#2),.T.,.CARTESIAN.);
#50=EDGE_CURVE('',#10,#11,#42,.T.);",
    );
    let ex = p21::parse(&source).unwrap();
    let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
    let Err(error) = geom::curve(&cx, 42, 0) else { panic!("alias must not erase the composite basis provenance") };
    assert!(error.contains("TRIMMED_CURVE on a composite polyline"));
}

#[test]
fn oblique_extruded_line_carrier_covers_remote_trim() {
    use mt::ParametricSurface;

    for (run, offset, z) in [(0.0, 100.0, 0.0), (1.0, 100.0, 0.0), (-1.0, -125.0, 9.0)] {
        let text = format!(
            "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,{z}));
#2=DIRECTION('',(1.,0.,0.));
#3=VECTOR('',#2,1.);
#4=LINE('',#1,#3);
#5=DIRECTION('',({run},1.,0.));
#6=VECTOR('',#5,1.);
#7=SURFACE_OF_LINEAR_EXTRUSION('',#4,#6);
{TAIL}"
        );
        let corners = [
            mt::Point3::new(run * offset, offset, z),
            mt::Point3::new(run * offset + 2.0, offset, z),
            mt::Point3::new(run * (offset + 1.0) + 2.0, offset + 1.0, z),
            mt::Point3::new(run * (offset + 1.0), offset + 1.0, z),
        ];
        let exchange = p21::parse(&text).unwrap();
        let cx = Ctx { ex: &exchange, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
        let surface = geom::surface(&cx, 7, &corners, &[], true, 0).unwrap();
        // A swept point (x,y) lies above generator coordinate x - run*y.
        // On our bilinear, unit-weight [0,1] carrier, its extrema are at the
        // corners, so an unconstrained search cannot mask an undersized domain.
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for u in [0.0, 1.0] {
            for v in [0.0, 1.0] {
                let point = surface.subs(u, v);
                let generator = point.x - run * point.y;
                assert!(generator.is_finite() && (point.z - z).abs() < 1e-9);
                min = min.min(generator);
                max = max.max(generator);
            }
        }
        assert!(
            min < 0.0 && max > 2.0 && max - min < 4.0,
            "trim generator span 0..2 must fit the extrusion carrier; sweep={run}, actual={min}..{max}"
        );
    }
}

#[test]
fn linear_extrusion_with_parallel_generator_is_not_a_surface() {
    let text = format!(
        "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(1.,0.,0.));
#3=VECTOR('',#2,1.);
#4=LINE('',#1,#3);
#5=SURFACE_OF_LINEAR_EXTRUSION('',#4,#3);
{TAIL}"
    );
    let exchange = p21::parse(&text).unwrap();
    let cx = Ctx { ex: &exchange, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
    assert!(geom::surface(&cx, 5, &[mt::Point3::new(0., 0., 0.), mt::Point3::new(2., 0., 0.)], &[], true, 0).is_err());
}

#[test]
fn oblique_extruded_line_import_keeps_remote_open_trim() {
    for run in [0, 1] {
        let x = 100 * run;
        let text = format!(
            "{HEAD}
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(1.,0.,0.));
#3=VECTOR('',#2,1.);
#4=LINE('',#1,#3);
#5=DIRECTION('',({run}.,1.,0.));
#6=VECTOR('',#5,1.);
#7=SURFACE_OF_LINEAR_EXTRUSION('',#4,#6);
#10=CARTESIAN_POINT('',({x}.,100.,0.));
#11=CARTESIAN_POINT('',({x2}.,100.,0.));
#12=CARTESIAN_POINT('',({x3}.,101.,0.));
#13=CARTESIAN_POINT('',({x4}.,101.,0.));
#20=VERTEX_POINT('',#10);
#21=VERTEX_POINT('',#11);
#22=VERTEX_POINT('',#12);
#23=VERTEX_POINT('',#13);
#30=DIRECTION('',(-1.,0.,0.));
#31=DIRECTION('',({negative}.,-1.,0.));
#34=VECTOR('',#30,1.);
#35=VECTOR('',#31,1.);
#40=LINE('',#10,#3);
#41=LINE('',#11,#6);
#42=LINE('',#12,#34);
#43=LINE('',#13,#35);
#50=EDGE_CURVE('',#20,#21,#40,.T.);
#51=EDGE_CURVE('',#21,#22,#41,.T.);
#52=EDGE_CURVE('',#22,#23,#42,.T.);
#53=EDGE_CURVE('',#23,#20,#43,.T.);
#60=ORIENTED_EDGE('',*,*,#50,.T.);
#61=ORIENTED_EDGE('',*,*,#51,.T.);
#62=ORIENTED_EDGE('',*,*,#52,.T.);
#63=ORIENTED_EDGE('',*,*,#53,.T.);
#64=EDGE_LOOP('',(#60,#61,#62,#63));
#65=FACE_OUTER_BOUND('',#64,.T.);
#66=ADVANCED_FACE('',(#65),#7,.T.);
#67=OPEN_SHELL('',(#66));
#68=SHELL_BASED_SURFACE_MODEL('Strip',(#67));
#69=SHAPE_REPRESENTATION('',(#68),$);
{TAIL}",
            x2 = x + 2,
            x3 = x + 2 + run,
            x4 = x + run,
            negative = -run,
        );
        let doc = step_import(&text).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let [sheet] = doc.bodies.as_slice() else { panic!("expected one open swept sheet") };
        assert!(!sheet.closed && !sheet.body.is_mesh());
        assert_eq!(sheet.file_faces, 1);
        let m = measure(&sheet.body).unwrap();
        assert!((m.area - 2.0).abs() < 1e-8, "sweep {run}: area {}", m.area);
        assert!(m.bbox.min.dist(solidcraft_geom::Vec3::new(f64::from(x), 100., 0.)) < 1e-8);
        assert!(m.bbox.max.dist(solidcraft_geom::Vec3::new(f64::from(x + 2 + run), 101., 0.)) < 1e-8);
    }
}

fn tilted_orthogonal_annulus_step() -> (String, [mt::Point3; 4], mt::Vector3) {
    let x = mt::Vector3::new(34., -11., -5.).normalize();
    let y = mt::Vector3::new(1., 4., -2.).normalize();
    let z = mt::Vector3::new(2., 3., 7.).normalize();
    let project = |a: f64, b: f64, c: f64| {
        let v = a * x + b * y + c * z;
        mt::Point3::new(v.x, v.y, v.z)
    };
    let points = [(4, 5., 0.), (9, 0., 0.), (10, 10., 0.), (11, 12., 0.), (12, 0., 12.), (13, 0., 10.)];
    let mut text = planar_offset_annulus_step();
    for (id, a, b) in points {
        let start = text.find(&format!("#{id}=CARTESIAN_POINT")).unwrap();
        let end = start + text[start..].find(';').unwrap();
        let p = project(a, b, 3.);
        text.replace_range(start..end, &format!("#{id}=CARTESIAN_POINT('',({:.17},{:.17},{:.17}))", p.x, p.y, p.z));
    }
    text = text
        .replace("#2=DIRECTION('',(0.,0.,1.));", "#2=DIRECTION('',(2,3,7));")
        .replace("#5=DIRECTION('',(0.,1.,0.));", "#5=DIRECTION('',(1,4,-2));")
        .replace("#30=DIRECTION('',(1.,0.,0.));", "#30=DIRECTION('',(34.,-11.,-5.));");
    (text, [project(10., 0., 3.), project(12., 0., 3.), project(0., 12., 3.), project(0., 10., 3.)], z)
}

#[test]
fn tilted_authored_orthogonal_profile_spans_offset_planar_annulus() {
    use mt::ParametricSurface;
    let (raw, extent, z) = tilted_orthogonal_annulus_step();
    let ex = p21::parse(&raw).unwrap();
    let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
    let surface = geom::surface(&cx, 8, &extent, &[], false, 0).unwrap();
    assert!(matches!(surface, mt::Surface::Plane(_)));
    for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (7., 9.)] {
        let p = surface.subs(u, v) - mt::Point3::new(0., 0., 0.);
        assert!((p.dot(z) - 3.).abs() < 1e-10);
    }
    let opened = step_import(&raw).unwrap();
    assert!(opened.warnings.is_empty());
    let [part] = opened.bodies.as_slice() else { panic!("one tilted open annulus face") };
    assert!(!part.closed && !part.body.is_mesh());
    let mesh = part.body.display_plan_without_fills(0.02).unwrap().evaluate();
    assert!((mesh.measure().area - 11. * PI).abs() < 0.08);
}

#[test]
fn orthogonality_certificate_does_not_round_a_real_tilt_away() {
    let (raw, _, _) = tilted_orthogonal_annulus_step();
    for (data, expected) in [
        (raw.clone(), true),
        (raw.replace("(1,4,-2)", "(1,4,-2,0)"), false),
        (raw.replace("(1,4,-2)", "(1.,4.,-1.9999999999997726)"), false),
        (raw.replace("(1,4,-2)", "(1,4,-1)"), false),
    ] {
        let ex = p21::parse(&data).unwrap();
        let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
        assert_eq!(geom::authored_line_is_orthogonal(&cx, 7, 3), expected);
    }
}

#[test]
fn saved_tilted_offset_annulus_keeps_both_radii_in_its_authored_plane() {
    use solidcraft_geom::Vec3;
    let (raw, _, normal) = tilted_orthogonal_annulus_step();
    let x = Vec3::new(34., -11., -5.) / 1302.0_f64.sqrt();
    let y = Vec3::new(1., 4., -2.) / 21.0_f64.sqrt();
    let z = Vec3::new(normal.x, normal.y, normal.z);
    let imported = step_import(&raw).unwrap();
    assert!(imported.warnings.is_empty());
    let [one] = imported.bodies.as_slice() else { panic!("source must be one oblique open sheet") };
    let emitted = step_export(&[&one.body], "NODES exactly orthogonal tilted annulus").unwrap();
    if let Some(path) = std::env::var_os("NODES_TILTED_ANNULUS_STEP") {
        use std::io::Write;
        std::fs::File::create_new(&path).unwrap().write_all(emitted.as_bytes()).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), emitted);
    }
    assert!(emitted.contains("=PLANE(") && !emitted.contains("=SURFACE_OF_REVOLUTION("));
    let doc = step_import(&emitted).unwrap();
    assert!(doc.warnings.is_empty());
    let [opened] = doc.bodies.as_slice() else { panic!("reopen must produce one oblique open sheet") };
    assert!(!opened.closed && !opened.body.is_mesh());
    assert_eq!(opened.body.face_count(), 1);
    let strict = opened.body.display_plan_without_fills(0.01).unwrap().evaluate();
    let area = strict.measure().area;
    assert!((area - 11. * PI).abs() < 0.06, "reopened area {area}");
    for (radius, want) in [(9., false), (11., true), (13., false)] {
        let p = (x + y) * (radius / 2.0_f64.sqrt()) + z * 2.;
        assert_eq!(strict.raycast(p, z).is_some(), want, "reopened radius {radius}");
    }
    for t in &strict.triangles {
        let [p, q, r] = t.map(|i| strict.positions[i as usize]);
        assert!((q - p).cross(r - p).dot(z) > 0.);
        assert!([p, q, r].iter().all(|p| (p.dot(z) - 3.).abs() < 1e-8));
    }
}

#[test]
fn tilted_planar_carrier_does_not_move_with_the_infinite_line_anchor() {
    use mt::ParametricSurface;
    let x = mt::Vector3::new(34., -11., -5.).normalize();
    let y = mt::Vector3::new(1., 4., -2.).normalize();
    let axis = mt::Vector3::new(2., 3., 7.);
    let expected_height = 186. / 62.0_f64.sqrt();
    for translation in [[0, 0, 0], [262144, -131072, 65536]] {
        let origin = mt::Point3::new(translation[0] as f64, translation[1] as f64, translation[2] as f64);
        let center = origin + axis * 3.;
        let extent = [center + 40. * x, center + 42. * x, center + 42. * y, center + 40. * y];
        for shift in [0i64, 1 << 27] {
            let (mut raw, _, _) = tilted_orthogonal_annulus_step();
            let mut edit = |id, xyz: String| {
                let start = raw.find(&format!("#{id}=CARTESIAN_POINT")).unwrap();
                let end = start + raw[start..].find(';').unwrap();
                raw.replace_range(start..end, &format!("#{id}=CARTESIAN_POINT('',({xyz}))"));
            };
            let [a, b, c] = translation;
            edit(1, format!("{a},{b},{c}"));
            edit(4, format!("{},{},{}", a + 40 + shift, b - 2 + 4 * shift, c + 16 - 2 * shift));
            for (id, p) in [center].into_iter().chain(extent).enumerate() {
                edit(id + 9, format!("{:.17},{:.17},{:.17}", p.x, p.y, p.z));
            }
            raw = raw.replace("#32=CIRCLE('',#31,12.);", "#32=CIRCLE('',#31,42.);").replace("#33=CIRCLE('',#31,10.);", "#33=CIRCLE('',#31,40.);");
            let ex = p21::parse(&raw).unwrap();
            let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-7, snap: 1e-7 };
            let shape = geom::surface(&cx, 8, &extent, &[], false, 0).unwrap();
            assert!(matches!(shape, mt::Surface::Plane(_)));
            let actual = (shape.subs(0., 0.) - origin).dot(axis.normalize());
            assert!(
                (actual - expected_height).abs() < 1e-9,
                "infinite line anchor moved an identical plane: shift {shift}, translation {translation:?}, actual {actual:.14}, expected {expected_height:.14}"
            );
            let imported = step_import(&raw).unwrap();
            assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
            let [one] = imported.bodies.as_slice() else { panic!("one planar annulus") };
            assert!(!one.closed && !one.body.is_mesh());
            let area = one.body.display_plan_without_fills(0.01).unwrap().evaluate().measure().area;
            assert!((area - 41. * PI).abs() < 0.12, "area {area}");
        }
    }
}

#[test]
fn far_integer_centimetre_anchor_roundtrips_as_an_explicit_plane() {
    use solidcraft_geom::Vec3;
    let x = mt::Vector3::new(34., -11., -5.).normalize();
    let y = mt::Vector3::new(1., 4., -2.).normalize();
    let axis = mt::Vector3::new(2., 3., 7.);
    let raw_origin = mt::Point3::new(1024., -512., 256.);
    let raw_center = raw_origin + axis * 3.;
    let raw_extent = [raw_center + 40. * x, raw_center + 42. * x, raw_center + 42. * y, raw_center + 40. * y];
    let (mut raw, _, _) = tilted_orthogonal_annulus_step();
    let mut edit = |id, xyz: String| {
        let start = raw.find(&format!("#{id}=CARTESIAN_POINT")).unwrap();
        let end = start + raw[start..].find(';').unwrap();
        raw.replace_range(start..end, &format!("#{id}=CARTESIAN_POINT('',({xyz}))"));
    };
    let shift = 1i64 << 24;
    edit(1, "1024,-512,256".into());
    edit(4, format!("{},{},{}", 1064 + shift, -514 + 4 * shift, 272 - 2 * shift));
    for (id, p) in [raw_center].into_iter().chain(raw_extent).enumerate() {
        edit(id + 9, format!("{:.17},{:.17},{:.17}", p.x, p.y, p.z));
    }
    raw = raw
        .replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT(.CENTI.,.METRE.)")
        .replace("#32=CIRCLE('',#31,12.);", "#32=CIRCLE('',#31,42.);")
        .replace("#33=CIRCLE('',#31,10.);", "#33=CIRCLE('',#31,40.);");
    assert!(raw.contains("SI_UNIT(.CENTI.,.METRE.)"));
    let xyz = |p: mt::Vector3| Vec3::new(p.x, p.y, p.z);
    let n = xyz(axis.normalize());
    let origin = Vec3::new(10240., -5120., 2560.);
    let center = Vec3::new(10300., -5030., 2770.);
    let check = |step: &str, native: bool| {
        let doc = step_import(step).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let [one] = doc.bodies.as_slice() else { panic!("one open face") };
        assert!(!one.closed && !one.body.is_mesh());
        let plane = one.body.planar_face(0).expect("actual native plane");
        let h = (plane.origin - origin).dot(n);
        assert!((h - 1860. / 62.0_f64.sqrt()).abs() < 1e-8, "centimetre source height {h}");
        let emitted = step_export(&[&one.body], "NODES centimetre authored far line").unwrap();
        if native && let Some(path) = std::env::var_os("NODES_FAR_CM_STEP") {
            use std::io::Write;
            std::fs::File::create_new(&path).unwrap().write_all(emitted.as_bytes()).unwrap();
            assert_eq!(std::fs::read_to_string(path).unwrap(), emitted);
        }
        assert!(emitted.contains("=PLANE(") && !emitted.contains("=SURFACE_OF_REVOLUTION("));
        let mesh = one.body.display_plan_without_fills(0.002).unwrap().evaluate();
        let area = mesh.measure().area;
        eprintln!("FAR_CM_AREA,native={native},fine={area},triangles={}", mesh.triangles.len());
        assert!((area - 4100. * PI).abs() < 3., "annulus area {area}; expected {}", 4100. * PI);
        for (r, hit) in [(390., false), (410., true), (430., false)] {
            assert_eq!(mesh.raycast(center - n + xyz(x + y) * (r / 2.0_f64.sqrt()), n).is_some(), hit);
        }
        emitted
    };
    let written = check(&raw, true);
    let _ = check(&written, false);
}
