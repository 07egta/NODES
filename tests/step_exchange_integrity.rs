//! Root-package STEP regressions: reuse the independently generated CC0 fixtures
//! already tracked by #2076 (see tests/STEP_FIXTURES.md). The ordinary Check
//! workflow runs this integration target without selecting the kernel package.
use nodes::kernel_bridge as kb;
use solidcraft_geom::{Aabb3, Vec3};
use solidcraft_kernel as sk;

fn go() -> bool {
    false
}

fn near(value: f64, expected: f64, relative: f64, context: &str) {
    assert!(
        value.is_finite() && (value - expected).abs() <= expected.abs() * relative,
        "{context}: {value} != {expected} (relative tolerance {relative})"
    );
}

fn check_solid_exchange(source: &str, count: usize, volume: f64, min: Vec3, max: Vec3) {
    // Same geometric tolerances as the conformance import test; a round trip
    // may split a periodic face differently, but not open or lose a shell.
    let scale = min.dist(max);
    let length_tol = scale * 1e-3;
    let original = kb::step_import(source, &go).expect("strict source import");
    assert_eq!(original.len(), count);
    let measure_all = |parts: &[kb::BrepValue]| {
        let mut measures: Vec<_> = parts
            .iter()
            .map(|part| {
                assert!(part.native_is_closed() && !part.body().is_mesh());
                let m = sk::measure(part.body()).unwrap();
                assert_eq!(m.shells, 1, "expected one closed shell per solid");
                assert!(m.faces > 0 && m.volume > 0.0 && m.area > 0.0);
                assert!(m.volume.is_finite() && m.area.is_finite());
                m
            })
            .collect();
        measures.sort_by(|a, b| a.bbox.min.x.total_cmp(&b.bbox.min.x));
        measures
    };
    let baseline = measure_all(&original);
    let mut parts = original;
    for phase in 0..=2 {
        let measures = measure_all(&parts);
        assert_eq!(measures.len(), count);
        let bbox = measures
            .iter()
            .fold(Aabb3::EMPTY, |bounds, m| bounds.union(&m.bbox));
        near(
            measures.iter().map(|m| m.volume).sum(),
            volume,
            1e-3,
            "analytic volume",
        );
        assert!(bbox.min.dist(min) <= length_tol, "phase {phase}: {bbox:?}");
        assert!(bbox.max.dist(max) <= length_tol, "phase {phase}: {bbox:?}");
        for (current, first) in measures.iter().zip(&baseline) {
            near(current.volume, first.volume, 1e-3, "per-solid volume");
            near(current.area, first.area, 1e-3, "per-solid area");
            assert!(current.bbox.min.dist(first.bbox.min) <= length_tol);
            assert!(current.bbox.max.dist(first.bbox.max) <= length_tol);
        }
        if phase < 2 {
            let refs: Vec<_> = parts.iter().collect();
            let written = kb::step_export(&refs, &go).expect("STEP export");
            assert!(written.contains("MANIFOLD_SOLID_BREP("));
            assert!(!written.contains("FACETED_BREP("));
            parts = kb::step_import(&written, &go).expect("strict STEP reimport");
        }
    }
}

#[test]
fn washer_hole_survives_two_strict_round_trips() {
    check_solid_exchange(
        include_str!("step-conformance/washer.step"),
        1,
        1125.0 * std::f64::consts::PI,
        Vec3::new(-20., -20., 0.),
        Vec3::new(20., 20., 3.),
    );
}

#[test]
fn rational_cylinder_survives_two_strict_round_trips() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_nurbs.step"),
        1,
        3000.0 * std::f64::consts::PI,
        Vec3::new(-10., -10., 0.),
        Vec3::new(10., 10., 30.),
    );
}

#[test]
fn repeated_occurrences_keep_both_solids_after_export() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_twice.step"),
        2,
        6000.0 * std::f64::consts::PI,
        Vec3::new(-10., -10., 0.),
        Vec3::new(90., 10., 30.),
    );
}

#[test]
fn rotated_placed_cylinder_keeps_world_bounds() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_placed.step"),
        1,
        3000.0 * std::f64::consts::PI,
        Vec3::new(31.835, -33.165, 1.835),
        Vec3::new(65.485, 0.485, 35.485),
    );
}

#[test]
fn inch_cylinder_keeps_physical_dimensions() {
    check_solid_exchange(
        include_str!("step-conformance/cylinder_inch.step"),
        1,
        3000.0 * std::f64::consts::PI,
        Vec3::new(-10., -10., 0.),
        Vec3::new(10., 10., 30.),
    );
}

#[test]
fn retracing_bore_rim_remains_importable_under_root_ci() {
    // #2076 restored this original SolidCraft regression. It is explicitly
    // approximate: the importer may shave a little off the crossing rim.
    // Do not claim strict/lossless export support for this malformed contour.
    let doc = sk::step_import(include_str!("step-regressions/rod_doubled_edge.step")).unwrap();
    assert_eq!(doc.bodies.len(), 1, "{:?}", doc.warnings);
    let m = sk::measure(&doc.bodies[0].body).unwrap();
    near(m.volume, 74_898.5, 2e-3, "retracing rim");
    assert_eq!(m.merged.faces, 5);
}

fn hollow_fixture() -> String {
    // Same analytic construction as the existing missing-cavity kernel tests:
    // 1000 - 64 = 936 mm^3, plus an independent 30 mm^3 control solid.
    let outer = sk::box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
    let void = sk::box_solid(Vec3::new(3., 3., 3.), Vec3::new(7., 7., 7.)).unwrap();
    let hollow = sk::boolean(&outer, &void, sk::BoolOp::Cut)
        .unwrap()
        .unwrap();
    let control = sk::box_solid(Vec3::new(20., 0., 0.), Vec3::new(22., 3., 5.)).unwrap();
    sk::step_export_bodies(
        &[
            sk::ExportBody {
                name: "Hollow".into(),
                body: &hollow,
                color: None,
            },
            sk::ExportBody {
                name: "Control".into(),
                body: &control,
                color: None,
            },
        ],
        &sk::StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn duplicate_or_aliased_void_shell_cannot_change_material_volume() {
    let text = hollow_fixture();
    let valid = kb::step_import_document(&text, &go).unwrap();
    assert_eq!(valid.bodies.len(), 2);
    assert!(valid.warnings.is_empty());
    let hollow = valid.bodies.iter().find(|b| b.name == "Hollow").unwrap();
    assert!(hollow.closed);
    let m = sk::measure(&hollow.body).unwrap();
    near(m.volume, 936.0, 1e-9, "valid hollow volume");
    assert_eq!(m.shells, 2);

    let brep = text
        .lines()
        .find(|l| l.contains("=BREP_WITH_VOIDS("))
        .unwrap();
    let wrapper = text
        .lines()
        .find(|l| l.contains("=ORIENTED_CLOSED_SHELL("))
        .unwrap();
    let wrapper_id = wrapper.split_once('=').unwrap().0.trim();
    let outer = brep.split(',').nth(1).unwrap().trim();
    let cavity = wrapper.split(',').nth(2).unwrap().trim();
    // Changing the declared void orientation must not add its volume.
    let flipped = text.replacen(
        wrapper,
        &format!("{wrapper_id}=ORIENTED_CLOSED_SHELL('',*,{cavity},.F.);"),
        1,
    );
    assert_ne!(flipped, text);
    for input in [&text, &flipped] {
        let mut parts = kb::step_import(input, &go).unwrap();
        for phase in 0..=2 {
            assert_eq!(parts.len(), 2);
            let mut volumes: Vec<_> = parts
                .iter()
                .map(|p| {
                    assert!(p.native_is_closed() && !p.body().is_mesh());
                    let measured = sk::measure(p.body()).unwrap();
                    (measured.volume, measured.shells)
                })
                .collect();
            volumes.sort_by(|a, b| a.0.total_cmp(&b.0));
            near(volumes[0].0, 30.0, 1e-9, "control round trip");
            near(volumes[1].0, 936.0, 1e-9, "cavity round trip");
            assert_eq!((volumes[0].1, volumes[1].1), (1, 2));
            if phase < 2 {
                let refs: Vec<_> = parts.iter().collect();
                let out = kb::step_export(&refs, &go).unwrap();
                assert!(out.contains("BREP_WITH_VOIDS("));
                parts = kb::step_import(&out, &go).unwrap();
            }
        }
    }

    let list = format!("({wrapper_id})");
    assert!(brep.contains(&list));
    assert!(!text.contains("#999999"));
    let with_list = |replacement: &str| {
        let changed = brep.replacen(&list, replacement, 1);
        text.replacen(brep, &changed, 1)
    };
    let alias = format!("#999999=ORIENTED_CLOSED_SHELL('',*,{cavity},.F.);");
    let outer_alias = format!("{wrapper_id}=ORIENTED_CLOSED_SHELL('',*,{outer},.T.);");

    for broken in [
        with_list(&format!("({wrapper_id},{wrapper_id})")),
        with_list(&format!("({wrapper_id},{cavity})")),
        with_list(&format!("({wrapper_id},#999999)")).replacen(
            wrapper,
            &format!("{wrapper}\n{alias}"),
            1,
        ),
        text.replacen(wrapper, &outer_alias, 1),
    ] {
        assert_ne!(broken, text);
        // Diagnostic importer retains only the valid sibling and reports loss.
        let loose = sk::step_import(&broken).unwrap();
        let [control] = loose.bodies.as_slice() else {
            panic!("unexpected retained bodies: {:?}", loose.warnings);
        };
        assert_eq!(control.name, "Control");
        assert!(control.closed);
        near(
            sk::measure(&control.body).unwrap().volume,
            30.0,
            1e-9,
            "control",
        );
        assert!(loose.warnings.iter().any(|w| w.contains("void shell")));
        // Application import must not silently return the partial document.
        let error = kb::step_import_document(&broken, &go).unwrap_err();
        assert!(error.contains("void shell"), "{error}");
    }

    // A failed read must not poison a subsequent good import.
    assert_eq!(kb::step_import(&text, &go).unwrap().len(), 2);
}

#[test]
fn incomplete_step_exchange_returns_error_without_poisoning_next_read() {
    let source = include_str!("step-conformance/washer.step");
    let end = source.rfind("END-ISO-10303-21;").unwrap();
    for broken in [
        &source[..end],
        "ISO-10303-21;DATA;#1=CARTESIAN_POINT('',(1E999,0.,0.));ENDSEC;END-ISO-10303-21;",
        "ISO-10303-21;DATA;#1=ADVANCED_FACE(",
    ] {
        assert!(kb::step_import(broken, &go).is_err());
    }
    let parts = kb::step_import(source, &go).unwrap();
    assert_eq!(parts.len(), 1);
    assert!(parts[0].native_is_closed());
}

// Inspection topology already stores explicit loop direction (Face::forward
// changes the surface normal only). This known fixture check does not prove
// general trim coverage or identical geometric seam sides.
fn half_torus_rim_adjacency(brep: &solidcraft_geom::brep::Brep) -> Result<(), &'static str> {
    use solidcraft_geom::brep::{Curve, Face, Surface};
    use std::collections::{BTreeMap, BTreeSet};
    let [shell] = brep.shells.as_slice() else {
        return Err("one shell");
    };
    if shell.faces.len() != 2 {
        return Err("one cap and one skin");
    }
    let skin = shell
        .faces
        .iter()
        .find(|f| matches!(&f.surface, Surface::RationalSpline { .. }))
        .ok_or("rational skin")?;
    let cap = shell
        .faces
        .iter()
        .find(|f| {
            matches!(
                &f.surface,
                Surface::Plane { .. } | Surface::PlaneThrough { .. }
            )
        })
        .ok_or("planar cap")?;
    let xyz = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
    let (origin, u, v) = match &cap.surface {
        Surface::Plane {
            origin,
            u_axis,
            v_axis,
        } => (xyz(*origin), xyz(*u_axis), xyz(*v_axis)),
        Surface::PlaneThrough {
            origin,
            u_point,
            v_point,
        } => (
            xyz(*origin),
            xyz(*u_point) - xyz(*origin),
            xyz(*v_point) - xyz(*origin),
        ),
        _ => unreachable!(),
    };
    let n = u.cross(v).normalized().ok_or("invalid cap axes")?;
    let n = if cap.forward { n } else { -n };
    if !origin.z.is_finite() || origin.z.abs() > 1e-11 || n.z > -1. + 1e-12 {
        return Err("outward planar bottom cap");
    }

    type Rings = [BTreeMap<u32, bool>; 2];
    let rings = |face: &Face| -> Result<Rings, &'static str> {
        if face.loops.len() != 2 {
            return Err("two rims per face");
        }
        let mut rings: Rings = Default::default();
        let mut all_edges = BTreeSet::new();
        let mut all_vertices = BTreeSet::new();
        for wire in &face.loops {
            let mut band = None;
            let mut uses = BTreeMap::new();
            let mut starts = BTreeSet::new();
            let mut first = None;
            let mut previous = None;
            for e in wire {
                let edge = shell.edges.get(e.edge as usize).ok_or("edge exists")?;
                let [a, b] = edge.vertices;
                let (a, b) = if e.forward { (a, b) } else { (b, a) };
                if previous.is_some_and(|p| p != a) {
                    return Err("rim vertices join in order");
                }
                first.get_or_insert(a);
                previous = Some(b);
                if !all_edges.insert(e.edge) || !starts.insert(a) || !all_vertices.insert(a) {
                    return Err("two disjoint nonretraced rims");
                }
                let [x, y, z] = *shell.vertices.get(a as usize).ok_or("vertex exists")?;
                if ![x, y, z].iter().all(|v| v.is_finite()) || z.abs() > 1e-11 {
                    return Err("rim endpoints lie on the cap");
                }
                let r = x.hypot(y);
                let b = if (r - 15.).abs() <= 1e-11 {
                    0
                } else if (r - 25.).abs() <= 1e-11 {
                    1
                } else {
                    return Err("rim endpoint radial band");
                };
                if band.is_some_and(|x| x != b) {
                    return Err("one radial band per rim");
                }
                band = Some(b);
                let Curve::RationalSpline { knots, homogeneous } = &edge.curve else {
                    return Err("rational rim curve");
                };
                if knots.is_empty()
                    || homogeneous.is_empty()
                    || !homogeneous
                        .iter()
                        .all(|p| p.iter().all(|v| v.is_finite()) && p[3] > 0.)
                {
                    return Err("finite positive rational rim controls");
                }
                uses.insert(e.edge, e.forward);
            }
            if first.is_none() || first != previous {
                return Err("rim wire is closed");
            }
            let band = band.ok_or("nonempty rim")?;
            if !rings[band].is_empty() {
                return Err("inner and outer rims are distinct");
            }
            rings[band] = uses;
        }
        Ok(rings)
    };
    let cap_rings = rings(cap)?;
    let skin_rings = rings(skin)?;
    for (cap, skin) in cap_rings.iter().zip(&skin_rings) {
        if cap.len() != skin.len() || cap.keys().ne(skin.keys()) {
            return Err("cap and skin share precisely the same rim edges");
        }
        if cap.iter().zip(skin).any(|((_, a), (_, b))| a == b) {
            return Err("cap and skin traverse each rim edge in opposite directions");
        }
    }
    if cap_rings.iter().map(BTreeMap::len).sum::<usize>() != shell.edges.len() {
        return Err("no extra shell edges");
    }
    Ok(())
}

#[test]
fn rational_half_torus_support_survives_two_strict_step_round_trips() {
    use solidcraft_geom::brep::Surface;

    type TensorSupport = (Vec<f64>, Vec<f64>, Vec<Vec<[f64; 4]>>);

    fn carried_support(body: &sk::Body) -> TensorSupport {
        let (brep, _) = body.inspection_topology().expect("read native topology");
        half_torus_rim_adjacency(&brep).expect("known torus rim topology");
        let [shell] = brep.shells.as_slice() else {
            panic!("expected one toroidal solid");
        };
        let mut exact = shell.faces.iter().filter_map(|face| match &face.surface {
            Surface::RationalSpline {
                u_knots,
                v_knots,
                homogeneous,
            } => Some((u_knots.clone(), v_knots.clone(), homogeneous.clone())),
            _ => None,
        });
        let support = exact.next().expect("carried rational tensor surface");
        assert!(exact.next().is_none());
        support
    }

    let fixture = include_str!("step-conformance/torus_ring_nurbs.step");
    let mut parts = kb::step_import(fixture, &go).expect("strict foreign torus import");
    let feature = carried_support(parts[0].body());
    let (mut wrong, _) = parts[0].body().inspection_topology().unwrap();
    let cap = wrong.shells[0]
        .faces
        .iter_mut()
        .find(|f| {
            matches!(
                &f.surface,
                Surface::Plane { .. } | Surface::PlaneThrough { .. }
            )
        })
        .unwrap();
    cap.loops[0].reverse();
    cap.loops[0].iter_mut().for_each(|e| e.forward = !e.forward);
    assert_eq!(
        half_torus_rim_adjacency(&wrong),
        Err("cap and skin traverse each rim edge in opposite directions")
    );
    assert_eq!(feature.2.len(), 9);
    assert!(feature.2.iter().all(|row| row.len() == 5));
    let exact_volume = 500. * std::f64::consts::PI.powi(2);
    let exact_area = 200. * std::f64::consts::PI.powi(2) + 400. * std::f64::consts::PI;
    let bounds = [Vec3::new(-25., -25., 0.), Vec3::new(25., 25., 5.)];
    for cycle in 0..=2 {
        let [solid] = parts.as_slice() else {
            panic!("expected one toroidal solid after cycle {cycle}");
        };
        assert!(solid.native_is_closed() && !solid.body().is_mesh());
        let measured = sk::measure(solid.body()).unwrap();
        // Meshed scalar values are supporting checks, not a certificate of
        // exact geometry. Also see the direct tensor support check below.
        near(measured.volume, exact_volume, 1e-3, "sampled torus volume");
        near(
            measured.area,
            exact_area,
            2e-3,
            "sampled torus with annular cap area",
        );
        assert!(measured.bbox.min.dist(bounds[0]) <= 0.075);
        assert!(measured.bbox.max.dist(bounds[1]) <= 0.075);

        let (u, v, controls) = carried_support(solid.body());
        // For this tracked fixture, require the same knot space and ordered
        // weights. Positive rational basis functions are a partition of unity,
        // so bounding every control displacement bounds the common support.
        assert_eq!((&u, &v), (&feature.0, &feature.1));
        assert_eq!(controls.len(), feature.2.len());
        for (row, original) in controls.iter().zip(&feature.2) {
            assert_eq!(row.len(), original.len());
            for (current, before) in row.iter().zip(original) {
                assert!(current[3].is_finite() && current[3] > 0.);
                assert_eq!(current[3], before[3]);
                for axis in 0..3 {
                    let delta = ((current[axis] - before[axis]) / before[3]).abs();
                    assert!(
                        delta <= 1e-11,
                        "tensor control changed in cycle {cycle}: {delta}"
                    );
                }
            }
        }
        if cycle < 2 {
            let step = kb::step_export(&[solid], &go).expect("export closed rational torus");
            assert!(step.contains("MANIFOLD_SOLID_BREP(") && !step.contains("FACETED_BREP("));
            parts = kb::step_import(&step, &go).expect("strict half-torus reopen");
        }
    }
}

#[test]
fn authored_two_degree_half_torus_sector_keeps_its_step_gap() {
    use solidcraft_geom::brep::{Face, Surface};
    use std::collections::BTreeMap;

    // Authored externally as the upper half of a 358-degree torus sector
    // (R=20, r=5); each end of the missing sweep has its own real face.
    // This is not the tiny numerical join of the full annular fixture.
    let source = include_str!("step-conformance/half-torus-two-degree-gap.step");
    let expected =
        (2. * std::f64::consts::PI - std::f64::consts::PI / 90.) * 20. * std::f64::consts::PI * 25.
            / 2.;
    let full = 500. * std::f64::consts::PI.powi(2);
    let mut step = source.to_owned();
    for cycle in 0..=1 {
        let solids = kb::step_import(&step, &go).expect("strict sector STEP import");
        let [solid] = solids.as_slice() else {
            panic!("one solid after cycle {cycle}");
        };
        assert!(solid.native_is_closed() && !solid.body().is_mesh());
        let (brep, _) = solid
            .body()
            .inspection_topology()
            .expect("native sector inspection");
        let [shell] = brep.shells.as_slice() else {
            panic!("one native sector shell");
        };
        let vec = |v: [f64; 3]| Vec3::new(v[0], v[1], v[2]);
        let mut bottom = None;
        let mut radial = Vec::new();
        let mut skin = None;
        for face in &shell.faces {
            let (p, u, v) = match &face.surface {
                Surface::Plane {
                    origin,
                    u_axis,
                    v_axis,
                } => (vec(*origin), vec(*u_axis), vec(*v_axis)),
                Surface::PlaneThrough {
                    origin,
                    u_point,
                    v_point,
                } => (
                    vec(*origin),
                    vec(*u_point) - vec(*origin),
                    vec(*v_point) - vec(*origin),
                ),
                _ => {
                    assert!(skin.replace(face).is_none(), "single curved sector wall");
                    continue;
                }
            };
            let normal = u.cross(v).normalized().expect("valid plane");
            let n = if face.forward { normal } else { -normal };
            if n.z < -1. + 1e-10 {
                assert!(p.z.abs() < 1e-8);
                assert!(
                    bottom.replace(face).is_none(),
                    "single annular sector floor"
                );
            } else {
                assert!(
                    n.z.abs() <= 1e-10 && n.dot(p).abs() < 1e-8,
                    "vertical end cap through the authored axis"
                );
                radial.push((face, n));
            }
        }
        let [(left, n0), (right, n1)] = radial.as_slice() else {
            panic!("two separate meridional end caps");
        };
        let dot = n0.dot(*n1);
        assert!(
            dot < 0.,
            "outward ends face opposite sides of the intentional gap"
        );
        let gap = n0.cross(*n1).z.abs().atan2(-dot);
        assert!((gap - std::f64::consts::PI / 90.).abs() < 1e-8);
        let edges = |face: &Face| {
            let mut result = BTreeMap::new();
            for use_edge in face.loops.iter().flatten() {
                assert!(
                    result.insert(use_edge.edge, use_edge.forward).is_none(),
                    "fixture does not retrace boundary edges"
                );
            }
            result
        };
        let bottom = edges(bottom.expect("sector floor"));
        let skin = edges(skin.expect("sector skin"));
        let left = edges(left);
        let right = edges(right);
        assert!(left.keys().all(|e| !right.contains_key(e)));
        for end in [&left, &right] {
            for neighbor in [&bottom, &skin] {
                let shared = end
                    .iter()
                    .filter_map(|(id, dir)| neighbor.get(id).map(|opposite| (*dir, *opposite)))
                    .collect::<Vec<_>>();
                assert!(
                    !shared.is_empty(),
                    "each cap meets both curved skin and floor"
                );
                assert!(
                    shared.into_iter().all(|(a, b)| a != b),
                    "every shared edge is used in opposite directions"
                );
            }
        }
        // This is the legacy estimator, not an assertion of exact geometric volume.
        let sampled = sk::measure_mass(solid.body()).unwrap().volume;
        assert!(
            (sampled - expected).abs() < 8. && full - sampled > 15.,
            "legacy result must describe the sector, not the full torus: {sampled}"
        );
        if cycle == 0 {
            step = kb::step_export(&[solid], &go).expect("re-export native sector");
        }
    }
}

#[test]
fn oblique_authored_sector_keeps_gap_width_and_world_phase() {
    use solidcraft_geom::brep::Surface;

    let source = include_str!("step-conformance/half-torus-two-degree-gap.step");
    let imported = kb::step_import(source, &go).expect("strict fixture import");
    let [original] = imported.as_slice() else {
        panic!("one source solid")
    };
    let origin = Vec3::new(256., -128., 32.);
    // Q = Rz(c=.6,s=.8) Ry(c=.8,s=.6), with the expected basis written
    // independently below rather than read back from the transform.
    let tipped = sk::transform(
        original.body(),
        Vec3::ZERO,
        Vec3::ZERO,
        Vec3::new(0., 1., 0.),
        0.6_f64.atan2(0.8),
    )
    .unwrap();
    let placed = sk::transform(&tipped, origin, Vec3::ZERO, Vec3::Z, 0.8_f64.atan2(0.6)).unwrap();
    let before = kb::BrepValue::new(placed, &go).expect("placed native solid");
    let step = kb::step_export(&[&before], &go).expect("native oblique export");
    assert!(step.contains("MANIFOLD_SOLID_BREP(") && !step.contains("FACETED_BREP("));
    let reopened = kb::step_import(&step, &go).expect("strict reimport");
    let [after] = reopened.as_slice() else {
        panic!("one reopened solid")
    };

    let x = Vec3::new(0.48, 0.64, -0.6);
    let y = Vec3::new(-0.8, 0.6, 0.);
    let axis = Vec3::new(0.36, 0.48, 0.8);
    let gap = std::f64::consts::PI / 90.;
    let phase_ends = [-y, x * gap.sin() + y * gap.cos()];
    let vector = |v: [f64; 3]| Vec3::new(v[0], v[1], v[2]);
    for (label, solid) in [("placed", &before), ("reopened", after)] {
        assert!(
            solid.native_is_closed() && !solid.body().is_mesh(),
            "{label}"
        );
        let (brep, _) = solid.body().inspection_topology().unwrap();
        let [shell] = brep.shells.as_slice() else {
            panic!("one exact shell")
        };
        let (mut floor, mut skin) = (0, 0);
        let mut radial = Vec::new();
        for face in &shell.faces {
            let (p, u, v) = match &face.surface {
                Surface::Plane {
                    origin,
                    u_axis,
                    v_axis,
                } => (vector(*origin), vector(*u_axis), vector(*v_axis)),
                Surface::PlaneThrough {
                    origin,
                    u_point,
                    v_point,
                } => (
                    vector(*origin),
                    vector(*u_point) - vector(*origin),
                    vector(*v_point) - vector(*origin),
                ),
                _ => {
                    skin += 1;
                    continue;
                }
            };
            let normal = u.cross(v).normalized().expect("valid plane");
            let n = if face.forward { normal } else { -normal };
            if n.dot(axis) < -1. + 1e-10 {
                assert!((p - origin).dot(axis).abs() < 1e-8, "{label}: tilted floor");
                floor += 1;
            } else {
                assert!(
                    n.dot(axis).abs() < 1e-10 && n.dot(p - origin).abs() < 1e-8,
                    "{label}: radial plane contains the world axis"
                );
                radial.push(n);
            }
        }
        assert_eq!((floor, skin), (1, 1), "{label}");
        let [p, q] = radial.as_slice() else {
            panic!("two meridian planes: {label}")
        };
        let same = |a: Vec3, b: Vec3| a.dist(b) < 1e-8;
        assert!(
            (same(*p, phase_ends[0]) && same(*q, phase_ends[1]))
                || (same(*q, phase_ends[0]) && same(*p, phase_ends[1])),
            "{label}: the 2° opening must also keep its expected phase around the tilted axis"
        );
    }
}

#[test]
fn mirrored_authored_sector_reverses_gap_handedness_in_step() {
    use solidcraft_geom::brep::Surface;
    let source = include_str!("step-conformance/half-torus-two-degree-gap.step");
    let imported = kb::step_import(source, &go).expect("strict sector import");
    let [part] = imported.as_slice() else {
        panic!("one source solid");
    };
    let mirror = sk::transform_matrix(
        part.body(),
        [
            [1., 0., 0., 0.],
            [0., -1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
    )
    .expect("Y reflection");
    let mirrored = kb::BrepValue::new(mirror, &go).expect("mirrored native body");
    let raw = kb::step_export(&[&mirrored], &go).expect("native STEP export");
    assert!(raw.contains("MANIFOLD_SOLID_BREP(") && !raw.contains("FACETED_BREP("));
    let reopened = kb::step_import(&raw, &go).expect("strict mirrored reimport");
    let [out] = reopened.as_slice() else {
        panic!("one mirrored solid");
    };
    let angle = std::f64::consts::PI / 90.;
    let ends = [
        Vec3::new(0., 1., 0.),
        Vec3::new(angle.sin(), -angle.cos(), 0.),
    ];
    let opposite = [
        Vec3::new(0., -1., 0.),
        Vec3::new(angle.sin(), angle.cos(), 0.),
    ];
    let vec = |v: [f64; 3]| Vec3::new(v[0], v[1], v[2]);
    let matching = |radial: &[Vec3], expected: [Vec3; 2]| {
        radial.len() == 2
            && expected
                .iter()
                .all(|e| radial.iter().filter(|n| n.dist(*e) < 1e-8).count() == 1)
    };
    for shape in [&mirrored, out] {
        assert!(shape.native_is_closed() && !shape.body().is_mesh());
        let (topology, _) = shape.body().inspection_topology().unwrap();
        let [shell] = topology.shells.as_slice() else {
            panic!("one mirrored shell")
        };
        let mut radial = Vec::new();
        let (mut floor, mut skin) = (0, 0);
        for face in &shell.faces {
            let (origin, u, v) = match &face.surface {
                Surface::Plane {
                    origin,
                    u_axis,
                    v_axis,
                } => (vec(*origin), vec(*u_axis), vec(*v_axis)),
                Surface::PlaneThrough {
                    origin,
                    u_point,
                    v_point,
                } => (
                    vec(*origin),
                    vec(*u_point) - vec(*origin),
                    vec(*v_point) - vec(*origin),
                ),
                _ => {
                    skin += 1;
                    continue;
                }
            };
            let n = u.cross(v).normalized().unwrap() * if face.forward { 1. } else { -1. };
            if n.z < -1. + 1e-10 {
                assert!(origin.z.abs() < 1e-8);
                floor += 1;
            } else {
                assert!(n.z.abs() < 1e-10 && n.dot(origin).abs() < 1e-8);
                radial.push(n);
            }
        }
        assert_eq!((floor, skin), (1, 1));
        assert!(
            matching(&radial, ends),
            "the gap must be mirrored to the positive sweep side"
        );
        assert!(
            !matching(&radial, opposite),
            "unmirrored endpoint orientation is not accepted"
        );
    }
}

#[test]
fn missing_sector_cap_is_not_silently_reclassified_as_a_sheet() {
    let original = include_str!("step-conformance/half-torus-two-degree-gap.step");
    let swap_once = |text: &str, before: &str, after: &str| {
        assert_eq!(
            text.matches(before).count(),
            1,
            "fixture edit must target one entity"
        );
        text.replacen(before, after, 1)
    };
    // The same three geometric faces are retained in both modified inputs.
    // A deliberately open surface model is not a valid substitute for a
    // declared solid whose closing face was lost.
    let damaged = swap_once(
        original,
        "#16 = CLOSED_SHELL('',(#17,#136,#179,#184));",
        "#16 = CLOSED_SHELL('',(#17,#136,#179));",
    );
    assert!(
        kb::step_import(&damaged, &go).is_err(),
        "a missing solid cap may not be accepted as an intentional sheet"
    );
    let sheet = swap_once(
        &damaged,
        "#10 = ADVANCED_BREP_SHAPE_REPRESENTATION('',(#11,#15),#189);",
        "#10 = MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#11,#15),#189);",
    );
    let sheet = swap_once(
        &sheet,
        "#15 = MANIFOLD_SOLID_BREP('',#16);",
        "#15 = SHELL_BASED_SURFACE_MODEL('',(#16));",
    );
    let sheet = swap_once(
        &sheet,
        "#16 = CLOSED_SHELL('',(#17,#136,#179));",
        "#16 = OPEN_SHELL('',(#17,#136,#179));",
    );
    let opened =
        kb::step_import(&sheet, &go).expect("the same faces explicitly declared as an open sheet");
    let [surface] = opened.as_slice() else {
        panic!("one deliberate sheet")
    };
    assert!(!surface.native_is_closed() && !surface.body().is_mesh());
    assert_eq!(surface.face_count(), 3);

    let intact = kb::step_import(original, &go)
        .expect("the prior failed read must not affect the intact sector");
    let [solid] = intact.as_slice() else {
        panic!("one intact solid")
    };
    assert!(solid.native_is_closed() && !solid.body().is_mesh());
    assert_eq!(solid.face_count(), 4);
}
