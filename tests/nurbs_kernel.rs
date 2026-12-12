//! Exact NURBS / B-rep / T-spline checks on the vendored SolidCraft kernel (`kernel_bridge`,
//! `subd`, `nurbs_nodes`).
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge::{self as kb, Bool, BrepValue};
use nodes::model::{Curve, Mesh, Tree, Value};
use nodes::subd::Cage;
use std::f64::consts::PI;
use std::sync::Arc;

fn go() -> bool {
    false
}

fn circle(center: [f64; 3], r: f64) -> Curve {
    let g = CurveGeometry::circle(center, [0., 0., 1.], r).unwrap();
    kb::curve_value(g, &go).unwrap()
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

/// Largest angle (radians) between the normals of triangles sharing an edge.
fn max_crease(m: &Mesh) -> f64 {
    let normal = |t: &[u32; 3]| {
        let p = |i: u32| m.vertices[i as usize];
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        [n[0] / l, n[1] / l, n[2] / l]
    };
    let mut by_edge: std::collections::HashMap<(u32, u32), Vec<usize>> = Default::default();
    for (i, t) in m.triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    let mut worst = 0f64;
    for faces in by_edge.values() {
        if let [a, b] = faces.as_slice() {
            let (na, nb) = (normal(&m.triangles[*a]), normal(&m.triangles[*b]));
            let d = (na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2]).clamp(-1., 1.);
            worst = worst.max(d.acos());
        }
    }
    worst
}

#[test]
fn exact_circle_pieces_have_no_radius_error() {
    let r = 17.25;
    let c = circle([3., -2., 5.], r);
    let (pieces, closed) = kb::curve_pieces(&c, &go).unwrap();
    assert!(closed);
    assert!(pieces.len() >= 4);
    let pts = kb::sample_curve(&c, 64, &go).unwrap();
    let worst = pts
        .iter()
        .map(|p| {
            (((p[0] - 3.).powi(2) + (p[1] + 2.).powi(2)).sqrt() - r)
                .abs()
                .max((p[2] - 5.).abs())
        })
        .fold(0f64, f64::max);
    assert!(worst < 1e-9, "radius error {worst}");
    // Extruded, the side is an exact cylinder: the volume matches πr²h.
    let solid = kb::extrude(&c, &[], 10., &go).unwrap();
    assert!(solid.is_closed());
    let v = solid.volume().unwrap();
    assert!(rel(v, PI * r * r * 10.) < 1e-3, "volume {v}");
}

#[test]
fn loft_of_three_sections_is_watertight() {
    let a = circle([0., 0., 0.], 20.);
    let b = circle([0., 0., 40.], 30.);
    let c = circle([0., 0., 80.], 15.);
    let solid = kb::loft(&[&a, &b, &c], true, &go).unwrap();
    assert!(solid.is_closed(), "loft is not closed");
    assert!(kb::is_watertight(solid.preview()));
    assert!(solid.volume().unwrap() > 0.);
    let stats = nodes::persistence::mesh_stats(&[nodes::model::Tree::single(
        nodes::model::Value::Brep(std::sync::Arc::new(solid)),
    )])
    .unwrap();
    assert!(stats.is_closed(), "{stats:?}");
}

#[test]
fn one_rail_sweep_requires_a_path_that_leaves_the_profile_plane() {
    let profile = circle([0., 0., 0.], 5.);
    let planar_rail = circle([20., 0., 0.], 15.);
    assert!(
        kb::sweep1(&profile, &planar_rail, &go)
            .unwrap_err()
            .contains("立体を作れません")
    );

    let rising_rail = Curve {
        points: vec![[0., 0., 0.], [0., 0., 20.]],
        closed: false,
        geometry: None,
    };
    let swept = kb::sweep1(&profile, &rising_rail, &go).unwrap();
    assert!(swept.is_closed());
    assert!(rel(swept.volume().unwrap(), 500. * PI) < 1e-3);
}

#[test]
fn crossing_cylinders_boolean_is_watertight_with_exact_volume() {
    let r = 10.;
    let z = kb::cylinder([0., 0., -30.], [0., 0., 1.], r, 60., &go).unwrap();
    let x = kb::cylinder([-30., 0., 0.], [1., 0., 0.], r, 60., &go).unwrap();
    let both = kb::boolean(&z, &x, Bool::Intersection, &go).unwrap();
    assert!(both.is_closed());
    // Steinmetz bicylinder: 16 r³ / 3.
    let v = both.volume().unwrap();
    assert!(
        rel(v, 16. * r * r * r / 3.) < 1e-3,
        "intersection volume {v}"
    );
    let union = kb::boolean(&z, &x, Bool::Union, &go).unwrap();
    assert!(union.is_closed());
    let expected = 2. * PI * r * r * 60. - 16. * r * r * r / 3.;
    let v = union.volume().unwrap();
    assert!(rel(v, expected) < 1e-3, "union volume {v} vs {expected}");
    for solid in [both, union] {
        // The repaired preview passes the same topology checks as the STL exporter,
        // while the underlying geometry still uses cylindrical faces.
        let body = solid.body();
        assert!((0..body.face_count()).any(|face| matches!(
            solidcraft_kernel::face_surface(body, face),
            Some(solidcraft_kernel::FaceSurface::Cylinder { .. })
        )));
        let tree = Tree::single(Value::Brep(Arc::new(solid)));
        let report = nodes::persistence::mesh_stats(&[tree]).unwrap();
        assert!(report.is_closed(), "{report:?}");
    }
}

#[test]
fn filleted_box_is_watertight_and_smaller() {
    let b = kb::box_solid(40., 40., 30., &go).unwrap();
    let f = kb::fillet(&b, 3., &[], &go).unwrap();
    assert!(f.is_closed());
    assert!(f.face_count() > 6);
    let v = f.volume().unwrap();
    assert!(
        v < 40. * 40. * 30. && v > 40. * 40. * 30. * 0.9,
        "volume {v}"
    );
}

#[test]
fn step_round_trip_keeps_a_box() {
    let b = kb::box_solid(20., 30., 40., &go).unwrap();
    let text = kb::step_export(&[&b], &go).unwrap();
    assert!(text.starts_with("ISO-10303-21"));
    let back: Vec<BrepValue> = kb::step_import(&text, &go).unwrap();
    assert_eq!(back.len(), 1);
    assert!(back[0].is_closed());
    assert!(rel(back[0].volume().unwrap(), 24_000.) < 1e-6);
}

#[test]
fn tspline_box_cage_refines_to_a_smooth_closed_surface() {
    let cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    let coarse = cage.preview();
    assert!(kb::is_watertight(coarse));
    let fine = cage.subdivide(&go).unwrap().subdivide(&go).unwrap();
    assert!(kb::is_watertight(fine.preview()));
    // Smooth: neighbouring facets turn by a few degrees only, unlike the 90° cage.
    let crease = max_crease(fine.preview());
    assert!(crease < 15f64.to_radians(), "max facet turn {crease}");
    // A crease keeps an edge sharp.
    let sharp = cage.crease(&[0], &go).unwrap();
    assert!(max_crease(sharp.preview()) > crease);
}

#[test]
fn quadball_cage_is_closed_on_the_requested_sphere() {
    let cage = Cage::quadball_cage(25., 4, &go).unwrap();
    assert_eq!(cage.vertices().len(), 6 * 4 * 4 + 2);
    assert_eq!(cage.faces().len(), 6 * 4 * 4);
    for p in cage.vertices() {
        let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((r - 25.).abs() < 1e-9, "radius {r}");
    }
    assert!(kb::is_watertight(cage.preview()));
    let fine = cage.subdivide(&go).unwrap().subdivide(&go).unwrap();
    assert!(kb::is_watertight(fine.preview()));
    let far = fine
        .preview()
        .vertices
        .iter()
        .map(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt())
        .fold(0f64, |m, r| m.max((r - 25.).abs()));
    assert!(
        far < 25. * 0.2,
        "refined surface strays {far} from the sphere"
    );
    assert!(Cage::quadball_cage(25., 1, &go).is_err());
    assert!(Cage::quadball_cage(f64::NAN, 4, &go).is_err());
}

#[test]
fn plane_cage_stays_flat_and_inside_its_footprint() {
    let cage = Cage::plane_cage(60., 40., 3, 2, &go).unwrap();
    assert_eq!(cage.faces().len(), 6);
    assert!(cage.vertices().iter().all(|p| p[2] == 0.));
    let fine = cage.subdivide(&go).unwrap();
    for p in &fine.preview().vertices {
        assert!(p[2].abs() < 1e-9, "z {}", p[2]);
        assert!(
            p[0].abs() <= 30. + 1e-9 && p[1].abs() <= 20. + 1e-9,
            "{p:?}"
        );
    }
    assert!(Cage::plane_cage(60., 40., 0, 2, &go).is_err());
}

#[test]
fn subd_dart_crease_corner_masks_and_child_edges() {
    let cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    let smooth = cage.subdivide(&go).unwrap();
    let dart = cage.crease(&[0], &go).unwrap().subdivide(&go).unwrap();
    let two = cage.crease(&[0, 1], &go).unwrap().subdivide(&go).unwrap();
    let three = cage
        .crease(&[0, 1, 2], &go)
        .unwrap()
        .subdivide(&go)
        .unwrap();
    let near = |actual: [f64; 3], expected: [f64; 3]| {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-12, "{actual:?} vs {expected:?}");
        }
    };
    // A valence-three cube vertex: (F + 2R)/3, including the dart endpoint.
    near(smooth.vertices()[0], [-100. / 9., -100. / 9., 80. / 9.]);
    near(dart.vertices()[0], smooth.vertices()[0]);
    near(dart.vertices()[1], smooth.vertices()[1]);
    // Two sharp edges: (6P + A + B)/8; three: P.
    near(two.vertices()[0], [-15., -15., 0.]);
    near(three.vertices()[0], [-20., -20., 0.]);
    // First edge (0, 1) becomes the first new edge point, at the midpoint.
    near(dart.vertices()[8], [0., -20., 0.]);
    near(smooth.vertices()[8], [0., -15., 5.]);
    assert_eq!(dart.creases().len(), 2);
    assert!(dart.creases().contains(&(0, 8)));
    assert!(dart.creases().contains(&(1, 8)));
    assert_eq!(dart.faces().len(), 24);
    assert_eq!(dart.vertices().len(), 26);
    assert!(kb::is_watertight(dart.preview()));
}

#[test]
fn subd_open_boundary_mask_and_crease_edit_replay() {
    use nodes::subd::{EditOp, edits_text, parse_edits};
    let cage = Cage::cylinder_cage(20., 40., 4, 4, 0., &go).unwrap();
    // An explicit boundary edge switches this grid to general Catmull-Clark.
    let edge = cage.edges().iter().position(|&e| e == (0, 1)).unwrap();
    let edits = vec![EditOp::Crease { edges: vec![edge] }, EditOp::Subdivide];
    let json = edits_text(&edits);
    assert_eq!(parse_edits(&json).unwrap(), edits);
    let refined = cage.apply_edits(&json, &go).unwrap();
    assert_eq!(refined, cage.apply_edits(&json, &go).unwrap());
    assert!(refined.grid().is_none());
    let p = refined.vertices()[0];
    assert!((p[0] - 15.).abs() < 1e-12);
    assert!(p[1].abs() < 1e-12 && p[2].abs() < 1e-12);
    assert!(!kb::is_watertight(refined.preview()));
    assert_eq!(refined.creases().len(), 2);
}

#[test]
fn subd_conversion_rejects_unimplemented_creases_without_losing_cage() {
    let cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    let sharp = cage.crease(&[0], &go).unwrap();
    assert!(matches!(sharp.acc_patches(&go), Err(e) if e.contains("折り目")));
    assert!(matches!(sharp.to_brep(true, &go), Err(e) if e.contains("折り目")));
    assert!(kb::is_watertight(sharp.preview()));
    assert_eq!(sharp.creases().len(), 1);
    let patch = Cage::tspline_patch(80., 60., 6, 5, 12., &go).unwrap();
    assert_eq!(patch, patch.crease(&[], &go).unwrap());
    assert!(patch.crease(&[0], &go).is_err());
    assert!(cage.subdivide(&|| true).is_err());
}

#[test]
fn subd_refinement_converges_to_independent_limit_vertex() {
    // For a closed smooth valence-three quad ring, the limit mask is
    // (n^2 P + 4 sum(edge neighbors) + sum(face diagonals)) / (n(n+5)).
    // On the 40 mm cube, the original vertex 0 therefore tends to (-10,-10,10).
    let mut cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    let target = [-10., -10., 10.];
    let mut previous = f64::INFINITY;
    for level in 0..4 {
        let p = cage.vertices()[0];
        let error = p
            .into_iter()
            .zip(target)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f64::max);
        assert!(error < previous, "error {error}, previous {previous}");
        previous = error;
        assert!(kb::is_watertight(cage.preview()));
        if level < 3 {
            cage = cage.subdivide(&go).unwrap();
        }
    }
    assert!(previous < 0.04, "three-level limit error {previous} mm");
}

#[test]
fn subd_fractional_crease_interpolates_and_decays() {
    let cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    let partial = cage.semi_sharp_crease(&[0, 1], 0.5, &go).unwrap();
    let refined = partial.subdivide(&go).unwrap();
    let near = |actual: [f64; 3], expected: [f64; 3]| {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-12, "{actual:?} vs {expected:?}");
        }
    };
    near(refined.vertices()[0], [-235. / 18., -235. / 18., 40. / 9.]);
    near(refined.vertices()[8], [0., -17.5, 2.5]);
    assert!(refined.semi_sharp_edges().is_empty());
    assert!(refined.creases().is_empty());

    let tagged = cage.semi_sharp_crease(&[0], 1.5, &go).unwrap();
    let first = tagged.subdivide(&go).unwrap();
    near(first.vertices()[8], [0., -20., 0.]);
    assert_eq!(first.semi_sharp_edges().get(&(0, 8)), Some(&0.5));
    assert_eq!(first.semi_sharp_edges().get(&(1, 8)), Some(&0.5));
    assert_eq!(first.semi_sharp_edges().len(), 2);
    let second = first.subdivide(&go).unwrap();
    assert!(second.semi_sharp_edges().is_empty());
    assert!(kb::is_watertight(second.preview()));

    let hard = tagged.crease(&[0], &go).unwrap();
    assert!(hard.semi_sharp_edges().is_empty());
    assert!(hard.creases().contains(&(0, 1)));
    assert_eq!(hard.semi_sharp_crease(&[0], 0., &go).unwrap(), cage);
    for bad in [f64::NAN, f64::INFINITY, -0.1, 10.1] {
        assert!(cage.semi_sharp_crease(&[0], bad, &go).is_err());
    }
    assert!(cage.semi_sharp_crease(&[usize::MAX], 1., &go).is_err());
    assert!(tagged.acc_patches(&go).is_err());
}

#[test]
fn cylinder_cage_refinement_keeps_the_exact_surface() {
    let cage = Cage::cylinder_cage(20., 60., 8, 6, 0.3, &go).unwrap();
    let fine = cage.subdivide(&go).unwrap();
    let (s0, s1) = (cage.grid_surface().unwrap(), fine.grid_surface().unwrap());
    let cols = 8.;
    let mut worst = 0f64;
    for i in 0..16 {
        for j in 0..=6 {
            let u = cols * i as f64 / 16.;
            let v = 3. * j as f64 / 6.;
            let mut u2 = 2. * u + 1.;
            if u2 >= 2. * cols {
                u2 -= 2. * cols;
            }
            let (p, q) = (s0.eval(u, v).unwrap(), s1.eval(u2, 2. * v).unwrap());
            worst = worst.max(p.dist(q));
        }
    }
    assert!(worst < 1e-9, "refined surface moved by {worst}");
}

#[test]
fn tspline_vase_becomes_a_closed_brep() {
    let cage = Cage::cylinder_cage(25., 80., 8, 6, 0.35, &go).unwrap();
    let solid = cage.to_brep(true, &go).unwrap();
    assert!(solid.is_closed(), "T-spline vase is not closed");
    let v = solid.volume().unwrap();
    let mesh_v = kb::mesh_volume(cage.preview()).abs();
    assert!(v > 0. && mesh_v >= 0.);
    let step = kb::step_export(&[&solid], &go).unwrap();
    assert!(step.contains("B_SPLINE_SURFACE"));
}

// ---- Exact intersections, general cages, cage edits, curve tools ----

#[test]
fn exact_intersection_curves_lie_on_both_cylinders() {
    let (r, r2) = (10., 6.);
    let z = kb::cylinder([0., 0., -30.], [0., 0., 1.], r, 60., &go).unwrap();
    let x = kb::cylinder([-30., 0., 0.], [1., 0., 0.], r2, 60., &go).unwrap();
    let curves = nodes::kernel_ops::exact_intersection(&z, &x, &go).unwrap();
    assert!(!curves.is_empty());
    let mut worst = 0f64;
    for c in &curves {
        assert!(
            c.geometry.is_some(),
            "intersection curve is not exact NURBS"
        );
        for p in kb::sample_curve(c, 8, &go).unwrap() {
            let on_z = ((p[0] * p[0] + p[1] * p[1]).sqrt() - r).abs();
            let on_x = ((p[1] * p[1] + p[2] * p[2]).sqrt() - r2).abs();
            worst = worst.max(on_z).max(on_x);
        }
    }
    assert!(
        worst < 1e-4,
        "intersection curve leaves the cylinders by {worst}"
    );
}

#[test]
fn box_cage_becomes_a_closed_nurbs_brep() {
    let cage = Cage::box_cage(40., 40., 40., &go)
        .unwrap()
        .subdivide(&go)
        .unwrap();
    let solid = cage.to_brep(true, &go).unwrap();
    assert!(solid.is_closed(), "ACC B-rep is not closed");
    let v = solid.volume().unwrap();
    // The patches follow the Catmull-Clark limit surface: same volume as its fine mesh.
    let mesh_v = kb::mesh_volume(cage.preview()).abs();
    assert!(
        rel(v, mesh_v) < 2e-2,
        "ACC volume {v} vs subdivision mesh {mesh_v}"
    );
}

#[test]
fn cage_edit_list_replays_moves_with_symmetry() {
    use nodes::subd::{EditOp, edits_text};
    let cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    // Vertex 1 is (20, -20, 0); its X mirror is vertex 0.
    let ops = vec![
        EditOp::Move {
            verts: vec![1],
            d: [5., 0., 0.],
            sym: Some(0),
        },
        EditOp::Extrude {
            faces: vec![1],
            d: 10.,
        },
        EditOp::Crease { edges: vec![0] },
    ];
    let edited = cage.apply_edits(&edits_text(&ops), &go).unwrap();
    assert!((edited.vertices()[1][0] - 25.).abs() < 1e-12);
    assert!((edited.vertices()[0][0] + 25.).abs() < 1e-12);
    assert_eq!(edited.vertices().len(), 12);
    assert!(!edited.creases().is_empty());
    assert!(cage.apply_edits("not json", &go).is_err());
}

#[test]
fn match_and_blend_curves_reach_g2() {
    let pts = |v: &[[f64; 3]]| {
        let n = nodes::curve_geometry::NurbsCurve::uniform(v.to_vec(), 3, false).unwrap();
        kb::curve_value(CurveGeometry::nurbs(n), &go).unwrap()
    };
    let a = pts(&[
        [0., 0., 0.],
        [10., 5., 0.],
        [20., -3., 0.],
        [30., 4., 0.],
        [40., 0., 0.],
    ]);
    let b = pts(&[[45., 3., 0.], [55., 10., 2.], [65., 0., 4.], [75., 6., 0.]]);
    let matched = nodes::kernel_ops::match_curve(&a, &b, 2, &go).unwrap();
    let c = nodes::kernel_ops::continuity(&matched, &b).unwrap();
    assert!(c[0] >= 2., "match: {c:?}");
    let blend = nodes::kernel_ops::blend_curve(&a, &b, true, 1., &go).unwrap();
    let start = nodes::kernel_ops::continuity(&a, &blend).unwrap();
    let end = nodes::kernel_ops::continuity(&blend, &b).unwrap();
    assert!(start[0] >= 2., "blend start: {start:?}");
    assert!(end[0] >= 2., "blend end: {end:?}");
}

#[test]
fn continuity_join_does_not_depend_on_world_origin() {
    let line = |a, b| {
        let curve =
            nodes::curve_geometry::NurbsCurve::bezier(vec![[a, 0., 0.], [b, 0., 0.]]).unwrap();
        kb::curve_value(CurveGeometry::nurbs(curve), &go).unwrap()
    };
    for x in [0., 99_990.] {
        let a = line(x - 1., x);
        for (gap, grade) in [(0., 4.), (5e-7, 4.), (3e-5, -1.)] {
            let b = line(x + gap, x + gap + 1.);
            let result = nodes::kernel_ops::continuity(&a, &b).unwrap();
            assert_eq!(result[0], grade, "x={x}, gap={gap}: {result:?}");
            assert!((result[1] - gap).abs() < 1e-10, "{result:?}");
        }
    }
}

#[test]
fn curved_cup_is_shelled() {
    let cyl = kb::cylinder([0., 0., 0.], [0., 0., 1.], 20., 40., &go).unwrap();
    let cup = kb::shell(&cyl, 2., Some(usize::MAX), &go).unwrap();
    assert!(cup.is_closed());
    let v = cup.volume().unwrap();
    let expected = PI * 400. * 40. - PI * 18. * 18. * 38.;
    assert!(rel(v, expected) < 2e-2, "cup volume {v} vs {expected}");
}

// ---- Constrained sketch, analysis, diagnostics, IGES ----

#[test]
fn constrained_sketch_solves_to_exact_profiles() {
    let text = "長方形 r 0 0 50 30\n固定 r.p0\n長さ r.b 60\n長さ r.l 40\n円 c 30 20 5\n半径 c 8\n";
    let tree = nodes::sketch_nodes::run(text, 0, &go).unwrap();
    let curves: Vec<_> = tree.branches.values().flatten().collect();
    assert!(
        curves.len() >= 2,
        "outer and hole expected, got {}",
        curves.len()
    );
    let nodes::model::Value::Curve(outer) = curves[0] else {
        panic!("not a curve")
    };
    let solid = kb::extrude(outer, &[], 10., &go).unwrap();
    let v = solid.volume().unwrap();
    assert!(
        rel(v, 60. * 40. * 10.) < 1e-6 || rel(v, PI * 64. * 10.) < 1e-6,
        "volume {v}"
    );
    // Unknown commands and conflicts give Japanese errors, not panics.
    assert!(nodes::sketch_nodes::run("ふしぎ x 1", 0, &go).is_err());
    let conflict = "線 l 0 0 10 0\n長さ l 10\n距離 l.start l.end 20\n";
    assert!(nodes::sketch_nodes::run(conflict, 1, &go).is_err());
}

#[test]
fn zebra_and_diagnostics_on_a_filleted_box() {
    let b = kb::fillet(&kb::box_solid(40., 30., 20., &go).unwrap(), 4., &[], &go).unwrap();
    let z = nodes::kernel_ops::zebra(&b, 10., 0, &go).unwrap();
    assert!(!z.triangles.is_empty());
    let d = nodes::kernel_ops::diagnose(&b, &go).unwrap();
    assert_eq!(d[0], 1.);
    assert!(d[1] > 6.);
    let draft = nodes::kernel_ops::draft_analysis(&b, 2., &go).unwrap();
    assert!(!draft.triangles.is_empty());
}

#[test]
fn iges_round_trip_keeps_a_cylinder() {
    let c = kb::cylinder([0., 0., 0.], [0., 0., 1.], 10., 20., &go).unwrap();
    let text = kb::iges_export(&[&c], &go).unwrap();
    let back = kb::iges_import(&text, &go).unwrap();
    assert_eq!(back.len(), 1);
    assert!(back[0].is_closed());
    assert!(rel(back[0].volume().unwrap(), PI * 100. * 20.) < 1e-3);
}

// ---- T-spline patches with T-junctions ----

#[test]
fn tspline_patch_local_refinement_keeps_the_surface_and_converts() {
    use nodes::subd::{EditOp, edits_text};
    let patch = Cage::tspline_patch(80., 60., 6, 5, 12., &go).unwrap();
    let before = patch.tspline().unwrap().clone();
    // Refine one inner face (face 7 of the 6 × 5 net spans s 1..2, t 1..2): points are added
    // (T-junctions), the surface stays the same.
    let inner = 7;
    let refined = patch
        .apply_edits(&edits_text(&[EditOp::Refine { faces: vec![inner] }]), &go)
        .unwrap();
    let after = refined.tspline().unwrap();
    assert!(refined.vertices().len() > patch.vertices().len());
    assert!(
        !after.mesh().is_regular(),
        "a local refinement leaves T-junctions"
    );
    let [[s0, s1], [t0, t1]] = before.domain();
    let mut worst = 0f64;
    for i in 0..=10 {
        for j in 0..=10 {
            let (s, t) = (
                s0 + (s1 - s0) * i as f64 / 10.,
                t0 + (t1 - t0) * j as f64 / 10.,
            );
            worst = worst.max(before.eval(s, t).unwrap().dist(after.eval(s, t).unwrap()));
        }
    }
    assert!(worst < 1e-9, "refinement moved the surface by {worst}");
    // Moving a new point changes the surface locally; the T-spline converts to NURBS faces.
    let moved = refined
        .apply_edits(
            &edits_text(&[EditOp::Move {
                verts: vec![refined.vertices().len() - 1],
                d: [0., 0., 5.],
                sym: None,
            }]),
            &go,
        )
        .unwrap();
    let sheet = moved.to_brep(false, &go).unwrap();
    assert!(!sheet.is_closed());
    assert!(sheet.face_count() >= 1);
    let solid = nodes::kernel_ops::thicken(&sheet, 2., false, &go).unwrap();
    assert!(solid.is_closed(), "thickened patch is not closed");
}

#[test]
fn closed_mesh_volume_is_translation_stable() {
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let corners = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ];
    for side in [1.0_f64, 0.125, 0.015625, 0.001953125] {
        for offset in [0., 500_000., -500_000., 999_999.] {
            let mut vertices = vec![[1_000_000., -1_000_000., 1_000_000.]];
            vertices.extend(corners.map(|p| p.map(|v| offset + side * v)));
            let mut mesh = Mesh {
                vertices,
                triangles: triangles.iter().map(|t| t.map(|i| i + 1)).collect(),
            };
            let expected = side.powi(3);
            assert!(kb::is_watertight(&mesh));
            assert!(
                rel(kb::mesh_volume(&mesh), expected) < 1e-12,
                "side={side}, offset={offset}"
            );
            for t in &mut mesh.triangles {
                t.swap(1, 2);
            }
            assert!(rel(kb::mesh_volume(&mesh), -expected) < 1e-12);
        }
    }
}

#[test]
fn brep_snapshot_sharing_survives_data_tree_clone() {
    use solidcraft_geom::brep::snapshot::{BrepSnapshot, EdgeId, ShellId, VertexId};

    let value = Arc::new(kb::box_solid(10., 20., 30., &go).unwrap());
    let original = solidcraft_kernel::encode_native_body(value.body()).unwrap();
    let tree = Tree {
        branches: std::collections::BTreeMap::from([
            (vec![0], vec![Value::Brep(Arc::clone(&value)); 2048]),
            (vec![1], vec![Value::Brep(Arc::clone(&value)); 2048]),
        ]),
    };
    let copy = tree.clone();
    assert_eq!(copy.item_count(), 4096);
    for item in copy.branches.values().flatten() {
        match item {
            Value::Brep(body) => assert!(Arc::ptr_eq(body, &value)),
            _ => panic!("unexpected Data Tree value"),
        }
    }
    let snapshot = value.body().topology_snapshot().unwrap();
    let id = ShellId::new(0);
    let shell = snapshot.shell(id).unwrap();
    assert_eq!(shell.data().vertices.len(), 8);
    assert_eq!(shell.data().edges.len(), 12);
    assert_eq!(shell.data().faces.len(), 6);
    for i in 0..12 {
        let uses = shell.edge_uses(EdgeId::new(i)).unwrap();
        assert_eq!(uses.len(), 2);
        assert_ne!(uses[0].loop_id.face, uses[1].loop_id.face);
    }
    for i in 0..8 {
        assert_eq!(shell.incident_edges(VertexId::new(i)).unwrap().len(), 3);
    }
    let copies = vec![snapshot.clone(); 4096];
    assert!(copies.iter().all(|other| snapshot.shares_shell(other, id)));

    let bytes = serde_json::to_vec(&snapshot).unwrap();
    let restored: BrepSnapshot = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(snapshot.to_portable(), restored.to_portable());
    assert_eq!(
        original,
        solidcraft_kernel::encode_native_body(value.body()).unwrap()
    );
}

#[test]
fn exchange_export_rejects_oversized_body_lists_before_serialization() {
    let b = kb::box_solid(2., 3., 4., &go).unwrap();
    let bodies = vec![&b; kb::limits::MAX_EXCHANGE_BODIES + 1];
    for export in [kb::step_export, kb::iges_export] {
        let error = export(&bodies, &go).unwrap_err();
        assert!(error.contains("形状数"), "{error}");
        assert_eq!(export(&[&b], &|| true).unwrap_err(), kb::STOPPED);
    }
}

#[test]
fn step_exchange_multiple_bodies_preserves_volume_and_cancellation() {
    let a = kb::box_solid(2., 3., 4., &go).unwrap();
    let b = kb::box_solid(3., 4., 5., &go).unwrap();
    let b = kb::translate(&b, [20., 0., 0.], &go).unwrap();
    let step = kb::step_export(&[&a, &b], &go).unwrap();
    assert_eq!(kb::step_import(&step, &|| true).unwrap_err(), kb::STOPPED);
    let imported = kb::step_import(&step, &go).unwrap();
    assert_eq!(imported.len(), 2);
    assert!(imported.iter().all(BrepValue::is_closed));
    let mut volumes: Vec<_> = imported.iter().map(|b| b.volume().unwrap()).collect();
    volumes.sort_by(f64::total_cmp);
    assert!(rel(volumes[0], 24.) < 1e-6);
    assert!(rel(volumes[1], 60.) < 1e-6);
}

#[test]
#[ignore = "informational exchange benchmark; run explicitly with --ignored --nocapture"]
fn step_exchange_batch_benchmark() {
    use std::time::Instant;

    let seed = kb::box_solid(2., 3., 4., &go).unwrap();
    for count in [1, 8, 32] {
        let bodies: Vec<_> = (0..count)
            .map(|i| kb::translate(&seed, [10. * f64::from(i), 0., 0.], &go).unwrap())
            .collect();
        let refs: Vec<_> = bodies.iter().collect();
        let start = Instant::now();
        let step = kb::step_export(&refs, &go).unwrap();
        let export = start.elapsed();
        let start = Instant::now();
        let imported = kb::step_import(&step, &go).unwrap();
        let import = start.elapsed();
        assert_eq!(imported.len(), count as usize);
        assert!(imported.iter().all(BrepValue::is_closed));
        let triangles: usize = imported.iter().map(|b| b.preview().triangles.len()).sum();
        eprintln!(
            "exchange bodies={count} bytes={} triangles={triangles} export_us={} import_us={}",
            step.len(),
            export.as_micros(),
            import.as_micros()
        );
    }
}

// ---- Trim by any plane, seam analysis, curvature map, blend surface ----

#[test]
fn trim_by_any_plane_keeps_the_chosen_side() {
    let b = kb::box_solid(40., 30., 20., &go).unwrap();
    let zs: Vec<f64> = b.preview().vertices.iter().map(|p| p[2]).collect();
    let (lo, hi) = zs
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), z| (l.min(*z), h.max(*z)));
    let mid = 0.5 * (lo + hi);
    let top =
        nodes::kernel_ops::trim_by_any_plane(&b, [0., 0., mid], [0., 0., 1.], true, &go).unwrap();
    let bottom =
        nodes::kernel_ops::trim_by_any_plane(&b, [0., 0., mid], [0., 0., 1.], false, &go).unwrap();
    let full = b.volume().unwrap();
    assert!(rel(top.volume().unwrap(), full / 2.) < 1e-6);
    assert!(rel(bottom.volume().unwrap(), full / 2.) < 1e-6);
    // A plane that misses the body leaves nothing on one side: a Japanese error, not a panic.
    assert!(
        nodes::kernel_ops::trim_by_any_plane(&b, [0., 0., hi + 5.], [0., 0., 1.], true, &go)
            .is_err()
    );
    assert!(
        nodes::kernel_ops::trim_by_any_plane(&b, [0., 0., 0.], [0., 0., 0.], true, &go).is_err()
    );
}

#[test]
fn seam_report_tells_sharp_from_smooth() {
    let b = kb::box_solid(40., 30., 20., &go).unwrap();
    let r = nodes::kernel_ops::seam_report(&b, 9., [1e-3, 0.5, 0.01], &go).unwrap();
    assert_eq!(r.len(), 10);
    assert!(r[0] >= 12., "seams {}", r[0]);
    assert!(r[3] >= 12., "sharp {}", r[3]);
    assert!(r[6] > 80., "worst angle {}", r[6]);
    let rounded = kb::fillet(&b, 4., &[], &go).unwrap();
    let r2 = nodes::kernel_ops::seam_report(&rounded, 9., [1e-3, 0.5, 0.01], &go).unwrap();
    assert!(r2[1] + r2[2] > 0., "fillet seams are tangent: {r2:?}");
    assert!(r2[6] < 1., "fillet seams share tangent planes: {r2:?}");
    assert!(nodes::kernel_ops::seam_report(&b, 1., [1e-3, 0.5, 0.01], &go).is_err());
}

#[test]
fn curvature_map_of_a_sphere_has_bands() {
    let s = kb::sphere([0., 0., 0.], 10., &go).unwrap();
    let m = nodes::kernel_ops::curvature_map(&s, 4., &go).unwrap();
    assert!(!m.triangles.is_empty());
    assert!(nodes::kernel_ops::curvature_map(&s, 0., &go).is_err());
}

#[test]
fn blend_surface_joins_two_boxes() {
    let a = kb::box_solid(20., 20., 20., &go).unwrap();
    let b = kb::translate(
        &kb::box_solid(20., 20., 20., &go).unwrap(),
        [50., 0., 0.],
        &go,
    )
    .unwrap();
    let mut made = None;
    'search: for ea in 0..12 {
        for eb in 0..12 {
            if let Ok(s) =
                nodes::kernel_ops::blend_surface(&a, ea as f64, &b, eb as f64, (1., 1.), 0., &go)
            {
                made = Some(s);
                break 'search;
            }
        }
    }
    let s = made.expect("no edge pair of two boxes could be blended");
    assert!(s.face_count() >= 1);
    assert!(nodes::kernel_ops::blend_surface(&a, 99., &b, 0., (1., 1.), 0., &go).is_err());
    // A solid is not a sheet that can be matched.
    assert!(nodes::kernel_ops::match_sheet(&a, 0., &b, 0., 1., &go).is_err());
}

#[test]
fn star_point_refinement_approaches_the_limit_surface() {
    let cage = Cage::box_cage(40., 40., 40., &go).unwrap();
    let volume = |levels| {
        cage.to_brep_refined(true, levels, &go)
            .unwrap()
            .volume()
            .unwrap()
    };
    let limit = volume(3);
    assert!((volume(2) - limit).abs() <= (volume(0) - limit).abs());
    assert!(cage.to_brep_refined(true, 1, &go).unwrap().is_closed());
}

#[test]
fn exact_pipe_rejects_the_multi_turn_polyline_before_sweeping() {
    let rail = nodes::model::Curve {
        points: (0..=383)
            .map(|index| {
                let angle = 3_599.999_992_8_f64.to_radians() * f64::from(index) / 383.0;
                [1000.0 * angle.cos(), 1000.0 * angle.sin(), 0.0]
            })
            .collect(),
        closed: false,
        geometry: None,
    };
    let failure = nodes::kernel_ops::pipe(&rail, 0.010_01, &|| false);
    assert!(failure.err().unwrap().contains("自己交差"));
}

/// Regression tests moved from loft_blend_cubic_direction.rs.
mod loft_blend_cubic_direction {
    // A cubic cross-section run must retain the direction of its third derivative near either end.
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::loft_blend::loft_blend;
    use solidcraft_kernel::{Body, Continuity, Frame, sample_grid};

    const STEPS: usize = 990;

    fn cubic_loft(count: usize, reversed: bool) -> Body {
        let sections: Vec<Vec<Frame>> = (0..count)
            .map(|i| {
                let t = i as f64 / (count - 1) as f64;
                let (u, sign) = if reversed { (1.0 - t, -1.0) } else { (t, 1.0) };
                let leave =
                    Vec3::new(3.0 * u * u, 0.0, 30.0) * if i + 1 == count { -sign } else { sign };
                [0.0, 2.0]
                    .into_iter()
                    .map(|y| Frame {
                        p: Vec3::new(u * u * u, y, 30.0 * u),
                        leave,
                        bend: Vec3::ZERO,
                        bend_change: Vec3::ZERO,
                    })
                    .collect()
            })
            .collect();
        loft_blend(&sections, [Continuity::G3, Continuity::G3], [0.0, 0.0], 2).unwrap()
    }

    fn d3x(points: &[Vec<Vec3>], index: usize, backwards: bool) -> f64 {
        // Eight equally spaced samples on the same degree <= 7 polynomial span.
        // These weights differentiate every monomial 1,u,…,u⁷ exactly at u=0.
        let weights = [
            -967.0, 5104.0, -11_787.0, 15_560.0, -12_725.0, 6432.0, -1849.0, 232.0,
        ];
        let delta = if backwards { -8 } else { 8 };
        let x0 = points[index][0].x;
        let sum: f64 = weights
            .into_iter()
            .enumerate()
            .map(|(j, c)| c * (points[(index as isize + delta * j as isize) as usize][0].x - x0))
            .sum();
        sum / (120.0 * (delta as f64 / STEPS as f64).powi(3))
    }

    #[test]
    fn cubic_run_is_positive_at_the_penultimate_section_from_both_sides() {
        for count in [4, 6] {
            for reversed in [false, true] {
                let body = cubic_loft(count, reversed);
                let q = sample_grid(&body, STEPS + 1, 2).unwrap();
                let expected = if reversed { -6.0 } else { 6.0 };
                for i in 1..count - 1 {
                    let j = STEPS * i / (count - 1);
                    let left = d3x(&q, j, true);
                    let right = d3x(&q, j, false);
                    assert!(
                        (left - expected).abs() < 1e-6 && (right - expected).abs() < 1e-6,
                        "count {count} reversed {reversed} section {i}: x''' {left:.6}, {right:.6} versus {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn transposed_surfaces_swap_uv_exactly() {
    use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface};
    // 3 x 4 grid: quadratic in U, cubic in V, with non-uniform weights.
    let ku = vec![0., 0., 0., 1., 1., 1.];
    let kv = vec![0., 0., 0., 0., 1., 1., 1., 1.];
    let (nu, nv) = (3usize, 4usize);
    let points: Vec<[f64; 3]> = (0..nu)
        .flat_map(|i| {
            (0..nv).map(move |j| {
                [
                    i as f64 + 0.25 * j as f64,
                    (j * j) as f64 * 0.1 - i as f64,
                    (i * j) as f64 * 0.5,
                ]
            })
        })
        .collect();
    let weights: Vec<f64> = (0..nu * nv).map(|k| 1. + 0.1 * (k % 5) as f64).collect();
    let grid = NurbsSurface::new(nu, nv, 2, 3, ku, kv, points, weights).unwrap();
    let s = Surface::nurbs(grid);
    let t = s.transposed().unwrap();
    for (u, v) in [(0.1, 0.2), (0.5, 0.9), (0.33, 0.71)] {
        let a = s.evaluate(u, v).unwrap().point;
        let b = t.evaluate(v, u).unwrap().point;
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() < 1e-12, "{a:?} != {b:?}");
        }
    }
    // Plane: origin + u*U + v*V becomes origin + u*V + v*U.
    let plane =
        Surface::from_plane(PlaneSurface::new([1., 2., 3.], [2., 0., 0.], [0., 3., 1.]).unwrap());
    let p = plane
        .transposed()
        .unwrap()
        .evaluate(0.7, 0.2)
        .unwrap()
        .point;
    for (c, want) in [1.4, 4.1, 3.7].into_iter().enumerate() {
        assert!((p[c] - want).abs() < 1e-12, "{p:?}");
    }
}

mod surface_uv_edit_tests {
    use super::go;
    use nodes::model::{NodeKind, Value};
    use nodes::surface_kernel::{ExactSurface, NurbsSurface, Surface, SurfaceValue};
    use std::sync::Arc;

    fn value(surface: Surface) -> Arc<SurfaceValue> {
        Arc::new(SurfaceValue::new(surface, &go).unwrap())
    }

    fn edit(
        kind: NodeKind,
        source: &Arc<SurfaceValue>,
        flags: &[f64],
    ) -> Result<Arc<SurfaceValue>, String> {
        let mut inputs = vec![Value::Surface(source.clone())];
        inputs.extend(flags.iter().copied().map(Value::Number));
        let args: Vec<_> = inputs.iter().collect();
        match nodes::surface_nodes::run(kind, &args, &go)?.as_slice() {
            [Value::Surface(s)] => Ok(s.clone()),
            _ => Err("expected one mathematical surface".into()),
        }
    }

    fn close(a: [f64; 3], b: [f64; 3]) {
        for (a, b) in a.into_iter().zip(b) {
            assert!(
                (a - b).abs() <= 1e-9 * (1. + a.abs().max(b.abs())),
                "{a} != {b}"
            );
        }
    }

    fn rational_surface() -> Surface {
        // Unequal dimensions, repeated end knots and a nonuniform internal
        // U knot. Rational weights ensure a mistaken control-only flip fails.
        let points = (0..4)
            .flat_map(|i| (0..3).map(move |j| [i as f64 * 3., j as f64 * 2., (i * j) as f64 * 0.2]))
            .collect();
        let weights = (0..12).map(|i| 1. + (i % 5) as f64 * 0.15).collect();
        Surface::nurbs(
            NurbsSurface::new(
                4,
                3,
                2,
                2,
                vec![-3., -3., -3., -1., 5., 5., 5.],
                vec![10., 10., 10., 18., 18., 18.],
                points,
                weights,
            )
            .unwrap(),
        )
    }

    #[test]
    fn surface_reverse_uv_preserves_points_tangents_and_orientation() {
        for original in [
            value(Surface::plane(20., 12.).unwrap()),
            value(rational_surface()),
        ] {
            let s = original.geometry();
            for (ru, rv) in [(false, false), (true, false), (false, true), (true, true)] {
                let edited = edit(
                    NodeKind::SurfaceReverseUv,
                    &original,
                    &[if ru { 1. } else { 0. }, if rv { 1. } else { 0. }],
                )
                .unwrap();
                let t = edited.geometry();
                for u in [0., 0.125, 0.25, 0.7, 1.] {
                    for v in [0., 0.4, 0.9, 1.] {
                        let su = if ru { 1. - u } else { u };
                        let sv = if rv { 1. - v } else { v };
                        let a = s.evaluate(su, sv).unwrap();
                        let b = t.evaluate(u, v).unwrap();
                        close(b.point, a.point);
                        close(b.du, a.du.map(|x| if ru { -x } else { x }));
                        close(b.dv, a.dv.map(|x| if rv { -x } else { x }));
                        close(
                            t.normal(u, v).unwrap(),
                            s.normal(su, sv)
                                .unwrap()
                                .map(|x| if ru != rv { -x } else { x }),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reparameterize_keeps_rational_grid_and_normalized_geometry() {
        let original = value(rational_surface());
        let edited = edit(NodeKind::SurfaceReparameterize, &original, &[]).unwrap();
        let ExactSurface::Nurbs {
            points: before_points,
            weights: before_weights,
            ..
        } = original.geometry().exact_form().unwrap()
        else {
            panic!("expected original NURBS");
        };
        let ExactSurface::Nurbs {
            ku,
            kv,
            points,
            weights,
            ..
        } = edited.geometry().exact_form().unwrap()
        else {
            panic!("expected reparameterized NURBS");
        };
        assert_eq!(ku, vec![0., 0., 0., 0.25, 1., 1., 1.]);
        assert_eq!(kv, vec![0., 0., 0., 1., 1., 1.]);
        assert_eq!(points, before_points);
        assert_eq!(weights, before_weights);
        for u in [0., 0.125, 0.25, 0.65, 1.] {
            for v in [0., 0.4, 0.9, 1.] {
                let a = original.geometry().evaluate(u, v).unwrap();
                let b = edited.geometry().evaluate(u, v).unwrap();
                close(b.point, a.point);
                close(b.du, a.du);
                close(b.dv, a.dv);
            }
        }
        let twice = edit(NodeKind::SurfaceReparameterize, &edited, &[]).unwrap();
        assert_eq!(twice.geometry(), edited.geometry());
    }

    #[test]
    fn periodic_surfaces_are_preserved_or_rejected_without_approximation() {
        for surface in [
            Surface::frustum(5., 7., 12.).unwrap(),
            Surface::sphere(5.).unwrap(),
            Surface::torus(10., 2.).unwrap(),
        ] {
            let original = value(surface);
            assert!(edit(NodeKind::SurfaceReverseUv, &original, &[1., 0.]).is_err());
            assert!(edit(NodeKind::SurfaceReverseUv, &original, &[0., 1.]).is_err());
            assert!(edit(NodeKind::SurfaceTranspose, &original, &[]).is_err());
            let edited = edit(NodeKind::SurfaceReparameterize, &original, &[]).unwrap();
            assert_eq!(edited.geometry(), original.geometry());
            for v in [0., 0.25, 0.5, 0.9, 1.] {
                close(
                    edited.geometry().evaluate(0., v).unwrap().point,
                    edited.geometry().evaluate(1., v).unwrap().point,
                );
            }
            let unchanged = edit(NodeKind::SurfaceReverseUv, &original, &[0., 0.]).unwrap();
            assert_eq!(unchanged.geometry(), original.geometry());
        }
        let vase = value(Surface::nurbs(NurbsSurface::vase(5., 7., 4., 15.).unwrap()));
        assert!(edit(NodeKind::SurfaceReverseUv, &vase, &[1., 0.]).is_err());
        assert!(edit(NodeKind::SurfaceReparameterize, &vase, &[]).is_err());
    }

    #[test]
    fn surface_edit_flags_types_and_cancellation_are_checked() {
        let original = value(rational_surface());
        for bad in [-1., 0.5, 2., f64::NAN, f64::INFINITY] {
            assert!(edit(NodeKind::SurfaceReverseUv, &original, &[bad, 0.]).is_err());
            assert!(edit(NodeKind::SurfaceReverseUv, &original, &[0., bad]).is_err());
        }
        assert!(edit(NodeKind::SurfaceReverseUv, &original, &[1.]).is_err());
        let wrong = Value::Number(3.);
        assert!(
            nodes::surface_nodes::run(NodeKind::SurfaceReparameterize, &[&wrong], &go).is_err()
        );
        let surface = Value::Surface(original);
        assert!(
            nodes::surface_nodes::run(NodeKind::SurfaceReparameterize, &[&surface], &|| true)
                .is_err()
        );
        assert!(NodeKind::all().contains(&NodeKind::SurfaceReverseUv));
        assert!(NodeKind::all().contains(&NodeKind::SurfaceReparameterize));
        assert_eq!(
            serde_json::to_string(&NodeKind::SurfaceReverseUv).unwrap(),
            "\"surface_reverse_uv\""
        );
        assert_eq!(
            serde_json::to_string(&NodeKind::SurfaceReparameterize).unwrap(),
            "\"surface_reparameterize\""
        );
// Regression: sew must not alias distinct Bezier boundaries that share endpoints and a mean control point.
mod sew_distinct_edge_shapes {
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{EdgeSpec, FaceSpec, SurfSpec, measure, sew, sew_touching};

    fn lens() -> Vec<FaceSpec> {
        let chain = |a: &[(f64, f64)], z: f64| EdgeSpec::Chain {
            degree: 4,
            ctrl: a.iter().map(|&(x, y)| Vec3::new(x, y, z)).collect(),
        };
        let a = [(0., 0.), (2.5, 2.), (5., 8. / 3.), (7.5, 2.), (10., 0.)];
        let b = [
            (0., 0.),
            (4.5, 2.5),
            (5., 8. / 3. - 1.),
            (5.5, 2.5),
            (10., 0.),
        ];
        let (a0, a1, b0, b1) = (chain(&a, 0.), chain(&a, 3.), chain(&b, 0.), chain(&b, 3.));
        let flat = |edges| FaceSpec {
            loops: vec![edges],
            surface: SurfSpec::Plane,
            probe: None,
        };
        let wall = |bot: EdgeSpec, top: EdgeSpec, w_y, normal: Vec3| {
            let ends = |e: &EdgeSpec| {
                if let EdgeSpec::Chain { ctrl, .. } = e {
                    (ctrl[0], ctrl[ctrl.len() - 1])
                } else {
                    unreachable!()
                }
            };
            let (p0, p1) = ends(&bot);
            let (q0, q1) = ends(&top);
            let l1 = EdgeSpec::Line { a: p1, b: q1 };
            let l2 = EdgeSpec::Line { a: q0, b: p0 };
            FaceSpec {
                loops: vec![vec![bot.clone(), l1, top.reversed(), l2]],
                surface: SurfSpec::Ruled { a: bot, b: top },
                probe: Some((Vec3::new(5., w_y, 1.5), normal)),
            }
        };
        vec![
            flat(vec![a0.clone(), b0.reversed()]),
            flat(vec![b1.clone(), a1.reversed()]),
            wall(a0.reversed(), a1.reversed(), 2., Vec3::Y),
            wall(b0, b1, 1.875, -Vec3::Y),
        ]
    }
    #[test]
    fn sewing_does_not_alias_distinct_quartics_that_share_endpoints_and_mean() {
        // The nonintersecting arcs meet only at the ends. With p=t(1-t),
        // y_upper(x_lower(t)) - y_lower(t) = p*(4.4 - 20.72*p + 20.48*p*p) > 0.
        // Integrating against x_lower'(t)=18-48*p gives a section of 40/21 mm².
        for build in [sew, sew_touching] {
            let solid = build(&lens()).unwrap();
            assert_eq!(solid.face_count(), 4);
            assert!(solid.validity().is_empty(), "{:?}", solid.validity());
            let volume = measure(&solid).unwrap().volume;
            assert!((volume - 40.0 / 7.0).abs() < 0.01, "{volume}");
        }
    }
}

/// Regression tests moved from sweep_clockwise_tangent.rs.
mod sweep_clockwise_tangent {
    // Physically identical clockwise arc encodings must select the same exact CAD sweep.
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::{PathSeg, measure, sweep, sweep_sheet};
    use std::f64::consts::{FRAC_PI_2, PI};

    fn run(axis: Vec3, angle: f64) -> [PathSeg; 3] {
        let from = Vec3::new(0.0, 10.0, 0.0);
        let to = Vec3::new(20.0, 30.0, 0.0);
        [
            PathSeg::Line {
                a: Vec3::ZERO,
                b: from,
            },
            PathSeg::Arc {
                a: from,
                center: Vec3::new(20.0, 10.0, 0.0),
                axis,
                angle,
            },
            PathSeg::Line {
                a: to,
                b: Vec3::new(30.0, 30.0, 0.0),
            },
        ]
    }

    #[test]
    fn line_arc_line_sweeps_do_not_depend_on_arc_sign_encoding() {
        let outer = Loop2::circle(Vec2::ZERO, 1.0);
        let region = Region2 {
            outer,
            holes: vec![],
        };
        let signed = run(Vec3::Z, -FRAC_PI_2);
        let reversed_axis = run(-Vec3::Z, FRAC_PI_2);
        let exact = sweep(&Plane::XZ, &region, &reversed_axis).unwrap();
        let same = sweep(&Plane::XZ, &region, &signed).unwrap();
        assert_eq!(
            same.face_count(),
            exact.face_count(),
            "clockwise sweep should use the same exact segment construction"
        );
        let bounds = same.outline_bounds();
        let reference = exact.outline_bounds();
        assert!(bounds.min.dist(reference.min) < 1e-9 && bounds.max.dist(reference.max) < 1e-9);
        assert!((bounds.min.x + 1.0).abs() < 1e-9 && (bounds.max.y - 31.0).abs() < 1e-9);
        let volume = measure(&same).unwrap().volume;
        let expected = PI * (20.0 + 20.0 * FRAC_PI_2);
        assert!(
            (volume - expected).abs() < expected * 1e-3,
            "{volume} vs {expected}"
        );
        let reference_volume = measure(&exact).unwrap().volume;
        assert!(
            (volume - reference_volume).abs() < 1e-5,
            "arc sign must not affect volume"
        );
    }

    #[test]
    fn clockwise_arc_does_not_replace_sheet_segments_with_a_fitted_wall() {
        let c = [Loop2::circle(Vec2::ZERO, 1.0).segs];
        let positive = sweep_sheet(&Plane::XZ, &c, &run(-Vec3::Z, FRAC_PI_2)).unwrap();
        let negative = sweep_sheet(&Plane::XZ, &c, &run(Vec3::Z, -FRAC_PI_2)).unwrap();
        assert!(positive.is_surface() && negative.is_surface());
        assert_eq!(negative.face_count(), positive.face_count());
        let a = positive.outline_bounds();
        let b = negative.outline_bounds();
        assert!(a.min.dist(b.min) < 1e-9 && a.max.dist(b.max) < 1e-9);
    }
}
