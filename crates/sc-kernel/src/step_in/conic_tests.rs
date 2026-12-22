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

#[test]
fn finite_subnormal_step_knots_keep_the_rational_quarter_circle() {
    use mt::MetricSpace;

    let read = |range: f64| {
        // A radius-two rational quadratic split at its midpoint in homogeneous
        // coordinates. Cartesian controls and weights have ordinary magnitudes.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let side = (2.0 * w) / (1.0 + w);
        let middle = std::f64::consts::SQRT_2;
        let half_weight = (1.0 + w) * 0.5;
        let half = range * 0.5;
        let text = format!(
            "{HEAD}
#1=CARTESIAN_POINT('',(2.,0.,0.));
#2=CARTESIAN_POINT('',(2.,{side:.17E},0.));
#3=CARTESIAN_POINT('',({middle:.17E},{middle:.17E},0.));
#4=CARTESIAN_POINT('',({side:.17E},2.,0.));
#5=CARTESIAN_POINT('',(0.,2.,0.));
#6=(BOUNDED_CURVE()B_SPLINE_CURVE(2,(#1,#2,#3,#4,#5),.CIRCULAR_ARC.,.F.,.F.)B_SPLINE_CURVE_WITH_KNOTS((3,2,3),(0.,{half:.17E},{range:.17E}),.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE((1.,{half_weight:.17E},{half_weight:.17E},{half_weight:.17E},1.))REPRESENTATION_ITEM(''));
{TAIL}"
        );
        let ex = p21::parse(&text).unwrap();
        let knots = ex.get(6).unwrap().record("B_SPLINE_CURVE_WITH_KNOTS").unwrap()[1].as_list().unwrap();
        assert_eq!(knots[1].as_f64().unwrap().to_bits(), half.to_bits(), "lexical witness changed the interior knot");
        assert_eq!(knots[2].as_f64().unwrap().to_bits(), range.to_bits(), "lexical witness changed the upper knot");
        let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| geom::curve(&cx, 6, 0)));
        let Ok(Ok(geom::CurveGeo::Nurbs(curve))) = result else {
            panic!("finite STEP knot gauge did not yield a rational curve: {range:.17E}");
        };
        curve
    };
    let ordinary = read(1.0);
    let reduced = read(0.00390625);
    let range = f64::from_bits(1 << 50);
    assert!(range.is_subnormal() && (1.0 / range).is_infinite());
    let tiny = read(range);
    let anchor = [mt::Point3::new(2., 0., 0.), mt::Point3::new(std::f64::consts::SQRT_2, std::f64::consts::SQRT_2, 0.), mt::Point3::new(0., 2., 0.)];
    for c in [&ordinary, &reduced, &tiny] {
        assert_eq!(c.range_tuple(), (0., 1.), "finite STEP knot gauge was not normalized");
        for (t, p) in [0.0, 0.5, 1.0].into_iter().zip(anchor) {
            assert!(c.subs(t).distance(p) < 1e-12, "finite STEP knot gauge moved a physical anchor");
        }
        for t in [0.125, 0.375, 0.5, 0.625, 0.875] {
            let p = c.subs(t);
            let d = c.der(t);
            assert!((p.x.hypot(p.y) - 2.).abs() < 1e-12 && p.z == 0.);
            assert!(d.x < 0. && d.y > 0. && (p.x * d.x + p.y * d.y).abs() < 1e-11);
            assert!(p.distance(ordinary.subs(t)) < 1e-12 && (d - ordinary.der(t)).magnitude() < 1e-11);
        }
    }
}

#[test]
fn finite_subnormal_step_u_knots_keep_the_rational_quarter_cylinder() {
    use mt::MetricSpace;

    let read = |range: f64| {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let side = 2.0 * w / (1.0 + w);
        let mid = std::f64::consts::SQRT_2;
        let weight = (1.0 + w) * 0.5;
        let format_poles =
            |id, x, y| format!("#{id}=CARTESIAN_POINT('',({x:.17E},{y:.17E},0.));\n#{}=CARTESIAN_POINT('',({x:.17E},{y:.17E},3.));\n", id + 1);
        let mut text = HEAD.to_owned();
        for (i, (x, y)) in [(2., 0.), (2., side), (mid, mid), (side, 2.), (0., 2.)].into_iter().enumerate() {
            text += &format_poles(2 * i + 1, x, y);
        }
        let half = range * 0.5;
        text += &format!(
            "#11=(BOUNDED_SURFACE()B_SPLINE_SURFACE(2,1,((#1,#2),(#3,#4),(#5,#6),(#7,#8),(#9,#10)),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS((3,2,3),(2,2),(0.,{half:.17E},{range:.17E}),(0.,1.),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE(((1.,1.),({weight:.17E},{weight:.17E}),({weight:.17E},{weight:.17E}),({weight:.17E},{weight:.17E}),(1.,1.)))REPRESENTATION_ITEM('')SURFACE());\n"
        );
        text += TAIL;
        let ex = p21::parse(&text).unwrap();
        let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-6, snap: 1e-6 };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| geom::bspline_surface(&cx, ex.get(11).unwrap())));
        let Ok(Ok(mt::Surface::NurbsSurface(surface))) = result else {
            panic!("finite STEP U knot gauge did not yield a rational surface: {range:.17E}");
        };
        surface
    };
    let ordinary = read(1.0);
    let reduced = read(f64::from_bits(1 << 50));
    for u in [0.125, 0.375, 0.5, 0.625, 0.875] {
        for v in [0.0, 0.25, 0.5, 1.0] {
            let p = reduced.subs(u, v);
            let du = reduced.uder(u, v);
            let dv = reduced.vder(u, v);
            assert!((p.x.hypot(p.y) - 2.).abs() < 1e-12 && (p.z - 3. * v).abs() < 1e-12);
            assert!(p.distance(ordinary.subs(u, v)) < 1e-12);
            assert!((du - ordinary.uder(u, v)).magnitude() < 1e-11);
            assert!((dv - mt::Vector3::new(0., 0., 3.)).magnitude() < 1e-11);
            assert!(du.cross(dv).normalize().dot(mt::Vector3::new(p.x, p.y, 0.).normalize()) > 1. - 1e-12);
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
fn finite_subnormal_uv_knots_keep_trimmed_quadratic_step_roundtrip() {
    use solidcraft_geom::Vec3;
    use std::io::Write;
    let raw = include_str!("fixtures/quadratic_subnormal_knots_ordinary.step");
    let normal_knot_record = "B_SPLINE_SURFACE_WITH_KNOTS((3,3),(3,3),(0.,1.),(0.,1.),.UNSPECIFIED.)";
    assert_eq!(raw.matches(normal_knot_record).count(), 1);
    let overflowing = f64::from_bits(1 << 50);
    let finite = f64::from_bits(1 << 51);
    assert!(overflowing.is_subnormal() && finite.is_subnormal());
    assert!((1. / overflowing).is_infinite() && (1. / finite).is_finite());

    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let ticks = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let tmp = TempDir(std::env::temp_dir().join(format!("nodes-subnormal-rim-{}-{ticks}", std::process::id())));
    std::fs::create_dir(&tmp.0).unwrap();
    let receipt = std::env::var_os("NODES_SUBNORMAL_TRIM_RECEIPT_DIR").map(std::path::PathBuf::from);
    let output = receipt.as_deref().unwrap_or(&tmp.0);
    let height = |x: f64, y: f64| x * x / 4. + y * y / 12. + x * y / 12.;
    let verify = |text: &str, name: &str| {
        let doc = step_import(text).unwrap_or_else(|err| panic!("quadratic rim could not be read at {name}: {err}"));
        assert!(doc.warnings.is_empty(), "{name}: {:?}", doc.warnings);
        assert_eq!(doc.bodies.len(), 1, "{name}");
        let model = &doc.bodies[0];
        assert!(!model.closed && !model.body.is_mesh(), "{name}");
        let plan = model.body.display_plan_without_fills(0.001).unwrap();
        assert_eq!((plan.faces.len(), plan.edges.len()), (1, 4), "{name}");
        let mesh = plan.evaluate();
        assert!((mesh.measure().area - 1.232_510_916_236).abs() < 0.02, "trim area at {name}");
        for (x, y) in [(0.75, 1.25), (1., 1.5), (1.25, 1.75)] {
            let (d, index) = mesh.raycast(Vec3::new(x, y, height(x, y) + 1.), -Vec3::Z).expect("world-space interior");
            assert!((d - 1.).abs() < 0.005, "trimmed height at {name} ({x},{y})");
            let [a, b, c] = mesh.triangles[index].map(|i| mesh.positions[i as usize]);
            let expected = Vec3::new(-x / 2. - y / 12., -y / 6. - x / 12., 1.).normalized().unwrap();
            assert!((b - a).cross(c - a).normalized().unwrap().dot(expected) > 0.99, "outward face orientation at {name}");
        }
        for (x, y) in [(0.25, 1.5), (1.75, 1.5), (1., 0.75), (1., 2.25)] {
            assert!(mesh.raycast(Vec3::new(x, y, height(x, y) + 1.), -Vec3::Z).is_none(), "outside material {name}");
        }
        doc
    };
    for (name, u, v) in [("ordinary", 1., 1.), ("u_overflow", overflowing, finite), ("v_overflow", finite, overflowing)] {
        let format_knots = format!("B_SPLINE_SURFACE_WITH_KNOTS((3,3),(3,3),(0.,{u:.17E}),(0.,{v:.17E}),.UNSPECIFIED.)");
        let authored = raw.replacen(normal_knot_record, &format_knots, 1);
        let p = p21::parse(&authored).unwrap();
        let record = p.get(10).unwrap().record("B_SPLINE_SURFACE_WITH_KNOTS").unwrap();
        assert_eq!(record[2].as_list().unwrap()[1].as_f64().unwrap().to_bits(), u.to_bits(), "{name} U parse");
        assert_eq!(record[3].as_list().unwrap()[1].as_f64().unwrap().to_bits(), v.to_bits(), "{name} V parse");
        let doc = verify(&authored, name);
        let exported = step_export(&[&doc.bodies[0].body], "Quadratic rim with normalized knots").unwrap();
        let path = output.join(format!("{name}.step"));
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(exported.as_bytes()).unwrap();
        drop(file);
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written, exported);
        let _ = verify(&written, name);
    }
}
