//! Direct rational spline edge trimming, without changing STEP tolerances.

use super::*;

#[test]
fn tiny_rational_curve_gauge_does_not_lose_off_grid_trimmed_arc() {
    use solidcraft_geom::Vec3;
    use std::io::Write;
    let start: f64 = 0.455_121_102_251_281;
    let end = std::f64::consts::FRAC_PI_2 - start;
    let middle = std::f64::consts::FRAC_PI_4;
    let check = |raw: &str, label: &str| {
        let doc = step_import(raw).unwrap_or_else(|err| panic!("{label}: {err}"));
        assert!(doc.warnings.is_empty(), "{label}: {:?}", doc.warnings);
        assert_eq!(doc.bodies.len(), 1, "{label}");
        let sheet = &doc.bodies[0];
        assert!(!sheet.closed && !sheet.body.is_mesh());
        let pose = sheet.body.display_plan_without_fills(0.0002).unwrap();
        assert_eq!((sheet.body.shell_count(), pose.faces.len(), pose.edges.len()), (1, 1, 3), "{label}");
        let mesh = pose.evaluate();
        let expected = 2. * (end - start);
        assert!((mesh.measure().area - expected).abs() < 0.001, "{label}: analytic area");
        for (radius, theta, hit) in [
            (1.96, middle, true),
            (1., start + 0.05, true),
            (1., end - 0.05, true),
            (1.5, start - 0.02, false),
            (1.5, end + 0.02, false),
            (2.02, middle, false),
        ] {
            let p = Vec3::new(radius * theta.cos(), radius * theta.sin(), 1.);
            let ray = mesh.raycast(p, -Vec3::Z);
            assert_eq!(ray.is_some(), hit, "{label}: sector at {radius} {theta}");
            if let Some((t, k)) = ray {
                assert!((t - 1.).abs() < 1e-8);
                let [a, b, c] = mesh.triangles[k].map(|i| mesh.positions[i as usize]);
                assert!((b - a).cross(c - a).normalized().unwrap().dot(Vec3::Z) > 0.999);
            }
        }
        doc
    };
    let _ = check(include_str!("fixtures/sector-circle.step"), "analytic circle");
    let _ = check(include_str!("fixtures/sector-ordinary.step"), "ordinary rational");
    let doc = check(include_str!("fixtures/sector-tiny.step"), "tiny rational off-grid");
    let malformed = step_import(include_str!("fixtures/sector-off-curve.step")).expect_err("off-curve endpoint must not be snapped into place");
    assert!(malformed.to_string().contains("off their curve"), "{malformed}");
    let bytes = step_export(&[&doc.bodies[0].body], "Direct rational sector").unwrap();
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("nodes-rational-sector-{}-{nonce}.step", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    let path = Scratch(path);
    file.write_all(bytes.as_bytes()).unwrap();
    drop(file);
    let actual = std::fs::read_to_string(&path.0).unwrap();
    assert_eq!(actual, bytes);
    let _ = check(&actual, "saved tiny rational edge");
    if let Some(receipt) = std::env::var_os("NODES_TINY_RATIONAL_EDGE_STEP") {
        std::fs::File::create_new(receipt).unwrap().write_all(actual.as_bytes()).unwrap();
    }
}

#[test]
fn direct_rational_curve_gauge_preserves_authored_ratios_and_real_circle_derivatives() {
    use mt::MetricSpace;
    let curve = |w: [f64; 3]| {
        let [a, b, c] = w;
        let raw=format!("{HEAD}
#1=CARTESIAN_POINT('',(2.,0.,0.));
#2=CARTESIAN_POINT('',(2.,2.,0.));
#3=CARTESIAN_POINT('',(0.,2.,0.));
#4=(BOUNDED_CURVE() B_SPLINE_CURVE(2,(#1,#2,#3),.UNSPECIFIED.,.F.,.F.) B_SPLINE_CURVE_WITH_KNOTS((3,3),(0.,1.),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(({a:.17E},{b:.17E},{c:.17E})) REPRESENTATION_ITEM('') CURVE());
{TAIL}");
        let ex = p21::parse(&raw).unwrap();
        let cx = Ctx { ex: &ex, len: 1., ang: 1., tol: 1e-6, snap: 1e-6 };
        let geom::CurveGeo::Nurbs(curve) = geom::curve(&cx, 4, 0).unwrap() else { panic!("expected rational curve") };
        curve
    };
    let weight_bits = |w| curve(w).into_non_rationalized().control_points().iter().map(|p| p.w.to_bits()).collect::<Vec<_>>();
    let exact = |w: [f64; 3]| w.into_iter().map(f64::to_bits).collect::<Vec<_>>();
    let gauge = 2_f64.powi(-600);
    let ordinary = [1., std::f64::consts::FRAC_1_SQRT_2, 1.];
    assert_eq!(weight_bits(ordinary), exact(ordinary));
    assert_eq!(weight_bits(ordinary.map(|v| v * gauge)), exact(ordinary));
    let inside = [gauge, gauge / 2., gauge];
    assert_eq!(weight_bits(inside), exact([1., 0.5, 1.]));
    let outside = [gauge, f64::from_bits((gauge / 2.).to_bits() - 1), gauge];
    assert_eq!(weight_bits(outside), exact(outside));

    let n = curve(ordinary.map(|v| v * gauge));
    let ref_curve = curve(ordinary);
    for t in [76.5 / 256., 0.5, 1. - 76.5 / 256.] {
        let p = n.subs(t);
        assert!((p.x * p.x + p.y * p.y - 4.).abs() < 1e-10);
        assert!(p.distance(ref_curve.subs(t)) < 1e-10);
        let d = n.der(t);
        let dd = n.der2(t);
        assert!((d - ref_curve.der(t)).magnitude() < 1e-9);
        assert!((dd - ref_curve.der2(t)).magnitude() < 1e-9);
        let r = mt::Vector3::new(p.x, p.y, p.z);
        assert!(r.dot(d).abs() < 1e-9 && r.dot(dd) < 0.);
        // For this exact rational quarter circle the half-angle relation
        // yields independent world derivatives (not computed by Truck).
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let a = (1. - t).powi(2);
        let b = 2. * c * t * (1. - t);
        let edge_c = t * t;
        let weight = a + b + edge_c;
        let theta = (b + edge_c).atan2(a + b);
        let angular_speed = std::f64::consts::SQRT_2 / weight;
        let angular_acc = -std::f64::consts::SQRT_2 * 2. * (1. - c) * (2. * t - 1.) / weight.powi(2);
        let tangent = mt::Vector3::new(-theta.sin(), theta.cos(), 0.);
        let radial = mt::Vector3::new(theta.cos(), theta.sin(), 0.);
        assert!((d - tangent * (2. * angular_speed)).magnitude() < 1e-9);
        assert!((dd - (tangent * (2. * angular_acc) - radial * (2. * angular_speed.powi(2)))).magnitude() < 1e-9);
    }
}

#[test]
fn reversed_rational_basis_keeps_the_directed_arc_through_step_exchange() {
    use mt::MetricSpace;
    use solidcraft_geom::Vec3;
    use std::io::Write;
    // Reverse the curve's parameter direction without reversing its
    // topological edge or face. The STEP EDGE_CURVE alone changes sense.
    let reverse = |raw: &str| {
        let p = "B_SPLINE_CURVE(2,(#11,#12,#13)";
        let e = "EDGE_CURVE('',#9,#10,#14,.T.)";
        assert_eq!(raw.matches(p).count(), 1);
        assert_eq!(raw.matches(e).count(), 1);
        raw.replace(p, "B_SPLINE_CURVE(2,(#13,#12,#11)").replace(e, "EDGE_CURVE('',#9,#10,#14,.F.)")
    };
    let start: f64 = 0.455_121_102_251_281;
    let end = std::f64::consts::FRAC_PI_2 - start;
    let a = mt::Point3::new(2. * start.cos(), 2. * start.sin(), 0.);
    let b = mt::Point3::new(2. * end.cos(), 2. * end.sin(), 0.);
    let check = |raw: &str| {
        let doc = step_import(raw).unwrap();
        assert!(doc.warnings.is_empty());
        assert_eq!(doc.bodies.len(), 1);
        let body = &doc.bodies[0];
        assert!(!body.closed && !body.body.is_mesh());
        let face = body.body.solid.face_iter().next().unwrap();
        let wires = face.boundaries();
        let [outer] = wires.as_slice() else { panic!("single boundary was split") };
        let mut arcs = 0;
        for edge in outer.edge_iter() {
            let curve = edge.oriented_curve();
            let (low, high) = curve.range_tuple();
            let f = curve.subs(low);
            let t = curve.subs(high);
            if f.distance(a) > 1e-7 || t.distance(b) > 1e-7 {
                continue;
            }
            let mid = (low + high) / 2.;
            let p = curve.subs(mid);
            let d = curve.der(mid);
            assert!((p.x * p.x + p.y * p.y - 4.).abs() < 1e-8);
            // Positive angular derivative along the actual face wire.
            assert!(p.x * d.y - p.y * d.x > 0., "directed arc ran B to A");
            arcs += 1;
        }
        assert_eq!(arcs, 1, "face wire lost the directed A to B arc");
        let plan = body.body.display_plan_without_fills(0.0002).unwrap();
        assert_eq!((plan.faces.len(), plan.edges.len()), (1, 3));
        let mesh = plan.evaluate();
        assert!((mesh.measure().area - 2. * (end - start)).abs() < 0.001);
        let m = 1.96 / std::f64::consts::SQRT_2;
        let (_, i) = mesh.raycast(Vec3::new(m, m, 1.), -Vec3::Z).expect("true arc, not chord");
        let [p, q, r] = mesh.triangles[i].map(|x| mesh.positions[x as usize]);
        assert!((q - p).cross(r - p).normalized().unwrap().dot(Vec3::Z) > 0.999);
        doc
    };
    let _ = check(&reverse(include_str!("fixtures/sector-ordinary.step")));
    let doc = check(&reverse(include_str!("fixtures/sector-tiny.step")));
    let bad = step_import(&reverse(include_str!("fixtures/sector-off-curve.step")))
        .expect_err("reversing a parameter must not authorize an off-curve endpoint");
    assert!(bad.to_string().contains("off their curve"));
    let bytes = step_export(&[&doc.bodies[0].body], "Reversed parameter trimmed sector").unwrap();
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("nodes-reversed-sector-{}-{nonce}.step", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    let path = Scratch(path);
    file.write_all(bytes.as_bytes()).unwrap();
    drop(file);
    let actual = std::fs::read_to_string(&path.0).unwrap();
    assert_eq!(actual, bytes);
    let _ = check(&actual);
    if let Some(receipt) = std::env::var_os("NODES_REVERSED_RATIONAL_EDGE_STEP") {
        std::fs::File::create_new(receipt).unwrap().write_all(actual.as_bytes()).unwrap();
    }
}
