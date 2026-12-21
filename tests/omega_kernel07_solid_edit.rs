//! Advanced solid editing node contracts (KERNEL EVOLUTION omega 07).
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::node_access::{InputAccess, for_input};
use nodes::nurbs_nodes;
use std::sync::Arc;

#[test]
fn offset_box_expands_and_contracts() {
    let stop = &|| false;
    let b = kb::box_solid(10., 20., 30., stop).unwrap();
    for (distance, expected) in [(1., 8448.), (-1., 4032.)] {
        let edited = ko::offset_solid_edit(&b, None, distance, stop).unwrap();
        assert!(edited.is_closed());
        assert_eq!(edited.face_count(), 6);
        assert!((edited.volume().unwrap() - expected).abs() < 0.01);
    }
    let moved = ko::offset_solid_edit(&b, Some(0.), 1., stop).unwrap();
    assert!(moved.is_closed());
    assert!(moved.volume().unwrap() > b.volume().unwrap());
    assert_eq!(b.face_count(), 6);
    assert!((b.volume().unwrap() - 6000.).abs() < 0.01);
    assert!(ko::offset_solid_edit(&b, None, -100., stop).is_err());
}

#[test]
fn invalid_selection_size_and_cancel_are_errors() {
    let stop = &|| false;
    let b = kb::box_solid(10., 20., 30., stop).unwrap();
    assert!(ko::offset_solid_edit(&b, Some(0.5), 1., stop).is_err());
    assert!(ko::offset_solid_edit(&b, Some(99.), 1., stop).is_err());
    assert!(ko::offset_solid_edit(&b, None, f64::NAN, stop).is_err());
    assert!(ko::offset_solid_edit(&b, None, 1., &|| true).is_err());
    assert!(ko::advanced_chamfer(&b, 1., 180., 0., 0., true, stop).is_err());
    assert!(ko::advanced_fillet(&b, -1., 0., true, stop).is_err());
    assert!(ko::fillet_each_edit(&b, &[0., 0.], &[1., 2.], stop).is_err());
    assert!(ko::fillet_each_edit(&b, &[0., 1.], &[1.], stop).is_err());
    assert!(ko::delete_face_healed(&b, -1., stop).is_err());
    assert!(ko::extend_surface_edit(&b, 0., 1., 0., stop).is_err());
    assert!(ko::stitch_surfaces(&b, &b, 0.0001, stop).is_err());
}

#[test]
fn new_nodes_are_registered_and_list_contract_is_explicit() {
    for kind in [
        K::ExactFilletG2,
        K::ExactFilletChord,
        K::ExactFilletEach,
        K::ExactChamferAngle,
        K::ExactChamferUnequal,
        K::ExactOffsetSolid,
        K::ExactMoveFaceNormal,
        K::ExactDeleteFace,
        K::ExactExtendSurface,
        K::ExactStitch,
        K::ExactOffsetSelectedSurface,
    ] {
        assert!(K::all().contains(&kind));
        assert!(nurbs_nodes::is_kind(kind));
        assert_ne!(kind.spec().label, "不明なノード");
    }
    assert_eq!(
        for_input(K::ExactFilletEach, 0),
        Some(InputAccess::SingleItem)
    );
    assert_eq!(for_input(K::ExactFilletEach, 1), Some(InputAccess::List));
    assert_eq!(for_input(K::ExactFilletEach, 2), Some(InputAccess::List));
    let body = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &|| false).unwrap()));
    let output =
        nurbs_nodes::run(K::ExactOffsetSolid, &[&body, &Value::Number(1.)], &|| false).unwrap();
    assert!(matches!(output.as_slice(), [Value::Brep(b)] if b.is_closed()));
    let bodies = [body.clone(), body];
    let edges = [Value::Number(0.)];
    let radii = [Value::Number(1.)];
    assert!(
        nurbs_nodes::run_list(K::ExactFilletEach, &[&bodies, &edges, &radii], &|| false).is_err()
    );
}

#[test]
fn legacy_heal_face_shares_the_delete_face_core() {
    let stop: &(dyn Fn() -> bool + Sync) = &|| false;
    let b = kb::box_solid(10., 20., 30., stop).unwrap();
    let value = Value::Brep(Arc::new(b.clone()));
    for face in 0..b.face_count() {
        let index = Value::Number(face as f64);
        let old = nodes::brep_edit_nodes::run(K::ExactHealFace, &[&value, &index], stop);
        let new = ko::delete_face_healed(&b, face as f64, stop);
        assert_eq!(old.is_ok(), new.is_ok(), "face {face}");
        if let (Ok(old), Ok(new)) = (old, new) {
            let [Value::Brep(old)] = old.as_slice() else {
                panic!("expected one B-rep")
            };
            assert_eq!(old.face_count(), new.face_count());
            assert_eq!(old.volume(), new.volume());
        }
    }
    // Invalid indices stay errors through the alias.
    for bad in [-1., 0.5, f64::NAN, 1e9] {
        let index = Value::Number(bad);
        assert!(nodes::brep_edit_nodes::run(K::ExactHealFace, &[&value, &index], stop).is_err());
    }
}

/// Regression tests moved from delete_face_multi_shell.rs.
mod delete_face_multi_shell {
    // Heal a fillet on one assembly piece without joining or dropping the other closed shell.
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::history::{Change, FaceOrigin};
    use solidcraft_kernel::{Body, box_solid, delete_faces, fillet, measure, union_apart};

    fn rounded_and_spare() -> (Body, Body) {
        let cube = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
        let rounded = fillet(&cube, &[Vec3::new(10.0, 10.0, 5.0)], 2.0).unwrap();
        let spare = box_solid(Vec3::new(20.0, 0.0, 0.0), Vec3::new(24.0, 4.0, 4.0)).unwrap();
        (rounded, spare)
    }

    fn round_faces(b: &Body) -> Vec<usize> {
        let selected: Vec<_> = (0..b.face_count())
            .filter(|&i| b.planar_face(i).is_none())
            .collect();
        assert_eq!(selected.len(), 1);
        selected
    }

    #[test]
    fn healing_one_lump_preserves_the_other_shell_and_its_face_order() {
        let (rounded, spare) = rounded_and_spare();
        let first_count = rounded.face_count();
        let body = union_apart(&[rounded, spare]).unwrap().unwrap();
        assert_eq!(body.shell_count(), 2);
        let result = delete_faces(&body, &round_faces(&body)).unwrap();
        assert_eq!(result.shell_count(), 2);
        assert_eq!(result.face_count(), 12);
        assert!(result.contains(Vec3::new(22.0, 2.0, 2.0)));
        assert!(result.contains(Vec3::new(9.9, 9.9, 5.0)));
        assert!((measure(&result).unwrap().volume - 1064.0).abs() < 1e-7);

        let history = result.history().expect("kernel records retained faces");
        let spare_faces = &history.faces[6..];
        for (i, face) in spare_faces.iter().enumerate() {
            assert_eq!(face.change, Change::Kept);
            assert_eq!(
                face.origins,
                [FaceOrigin::Face {
                    operand: 0,
                    face: first_count + i
                }]
            );
        }
    }

    #[test]
    fn single_lump_heals_and_an_entire_disjoint_lump_by_itself_is_still_refused() {
        let (rounded, spare) = rounded_and_spare();
        let result = delete_faces(&rounded, &round_faces(&rounded)).unwrap();
        assert_eq!(result.shell_count(), 1);
        assert!((measure(&result).unwrap().volume - 1000.0).abs() < 1e-7);
        let first_count = rounded.face_count();
        let body = union_apart(&[rounded, spare]).unwrap().unwrap();
        let empty_piece: Vec<_> = (first_count..body.face_count()).collect();
        assert!(delete_faces(&body, &empty_piece).is_err());
    }

    #[test]
    fn healing_an_outer_fillet_does_not_fill_the_separate_inner_void() {
        let (rounded, _) = rounded_and_spare();
        let cavity = box_solid(Vec3::new(4.0, 4.0, 4.0), Vec3::new(6.0, 6.0, 6.0)).unwrap();
        let body = solidcraft_kernel::boolean(&rounded, &cavity, solidcraft_kernel::BoolOp::Cut)
            .unwrap()
            .unwrap();
        assert_eq!(body.shell_count(), 2);
        let result = delete_faces(&body, &round_faces(&body)).unwrap();
        assert_eq!(result.shell_count(), 2);
        assert!(!result.contains(Vec3::new(5.0, 5.0, 5.0)));
        assert!((measure(&result).unwrap().volume - 992.0).abs() < 1e-7);
    }
}

/// Signed offset contracts for a single, already-open native face.
mod single_open_surface_offset {
    use solidcraft_geom::{Vec3, brep::Surface, bspline::NurbsSurface, tspline::TSpline};
    use solidcraft_kernel::{
        Body, FaceSurface, KernelError, box_solid, cylinder, face_surface,
        nodes_topology::{copy_face, vertices},
        offset_surface, reverse_faces, tspline_sheet,
    };

    const EXACT_TOL: f64 = 1e-6;
    const FIT_TOL: f64 = 0.01;

    fn near(actual: f64, expected: f64, tol: f64) {
        assert!(
            actual.is_finite() && (actual - expected).abs() <= tol,
            "{actual:.12e} vs {expected:.12e} (tol {tol:e})"
        );
    }

    fn open_face(body: &Body) {
        assert!(body.is_surface());
        assert!(!body.is_mesh());
        assert_eq!(body.face_count(), 1);
        assert_eq!(body.shell_count(), 1);
    }

    // Native vertices must map bijectively to the analytic displaced vertices.
    fn mapped_corners(source: &Body, result: &Body, map: impl Fn(Vec3) -> Vec3) {
        let source = vertices(source, 32).unwrap();
        let mut result = vertices(result, 32).unwrap();
        assert!(!source.is_empty());
        assert_eq!(source.len(), result.len());
        for p in source {
            let expected = map(p);
            let i = result
                .iter()
                .position(|q| q.dist(expected) <= EXACT_TOL)
                .expect("missing displaced native corner");
            result.swap_remove(i);
        }
    }

    #[test]
    fn planar_offset_signed_distance_and_reversed_normal() {
        let solid = box_solid(Vec3::new(3., -4., 7.), Vec3::new(9., 1., 10.)).unwrap();
        let top = (0..solid.face_count())
            .find(|&i| {
                matches!(
                    face_surface(&solid, i),
                    Some(FaceSurface::Plane { normal, point })
                        if normal.dot(Vec3::Z) > 0.999 && (point.z - 10.).abs() < EXACT_TOL
                )
            })
            .expect("top plane");
        let sheet = copy_face(&solid, top).unwrap();
        let reversed = reverse_faces(&sheet, &[]).unwrap();
        for (source, sign) in [(&sheet, 1.), (&reversed, -1.)] {
            open_face(source);
            for d in [-2., 0., 1.25] {
                let result = offset_surface(source, &[0], d, FIT_TOL).unwrap();
                open_face(&result);
                assert_eq!(result.edge_count(), source.edge_count());
                let Some(FaceSurface::Plane { normal, point }) = face_surface(&result, 0) else {
                    panic!("offset must retain an analytic plane");
                };
                near(normal.dot(Vec3::Z), sign, EXACT_TOL);
                near(point.z, 10. + sign * d, EXACT_TOL);
                mapped_corners(source, &result, |p| p + Vec3::Z * (sign * d));
                let mesh = result.tessellate(0.001).unwrap();
                assert!(!mesh.triangles.is_empty());
                let mut worst = 0.0_f64;
                for p in &mesh.positions {
                    let error = (p.z - (10. + sign * d)).abs();
                    near(error, 0., EXACT_TOL);
                    worst = worst.max(error);
                }
                eprintln!("plane sign={sign}, d={d}, sampled max error={worst:e} mm");
            }
        }
    }

    #[test]
    fn cylindrical_offset_radius_sign_and_local_collapse() {
        let base = Vec3::new(3., -4., 7.);
        let radius = 5.;
        let solid = cylinder(base, Vec3::Z, radius, 8.).unwrap();
        let side = (0..solid.face_count())
            .find(|&i| matches!(face_surface(&solid, i), Some(FaceSurface::Cylinder { .. })))
            .expect("cylinder side");
        let sheet = copy_face(&solid, side).unwrap();
        let reversed = reverse_faces(&sheet, &[]).unwrap();
        for (source, sign) in [(&sheet, 1.), (&reversed, -1.)] {
            open_face(source);
            for d in [-1.5, 0., 2.] {
                let expected = radius + sign * d;
                let result = offset_surface(source, &[0], d, FIT_TOL).unwrap();
                open_face(&result);
                assert_eq!(result.edge_count(), source.edge_count());
                let Some(FaceSurface::Cylinder { radius: actual, .. }) = face_surface(&result, 0)
                else {
                    panic!("offset must retain an analytic cylinder");
                };
                near(actual, expected, EXACT_TOL);
                mapped_corners(source, &result, |p| {
                    let radial = Vec3::new(p.x - base.x, p.y - base.y, 0.);
                    p + radial * (sign * d / radius)
                });
                let mesh = result.tessellate(0.001).unwrap();
                assert!(!mesh.triangles.is_empty());
                let mut worst = 0.0_f64;
                for p in &mesh.positions {
                    let r = (p.x - base.x).hypot(p.y - base.y);
                    let error = (r - expected).abs();
                    near(error, 0., EXACT_TOL);
                    worst = worst.max(error);
                    assert!(p.z >= base.z - EXACT_TOL && p.z <= base.z + 8. + EXACT_TOL);
                }
                eprintln!("cylinder sign={sign}, d={d}, sampled max error={worst:e} mm");
            }
            // With an outward normal the signed circumferential curvature is -1/R;
            // reversing the normal reverses it. 1 - d*k reaches zero at the axis.
            for d in [-sign * radius, -sign * (radius + 0.5)] {
                assert!(matches!(
                    offset_surface(source, &[0], d, FIT_TOL),
                    Err(KernelError::Invalid(reason)) if reason.contains("fold")
                ));
            }
        }
    }

    fn saddle() -> Body {
        // Exact bicubic representation of S(x,y)=(x,y,xy/4), -1<=x,y<=1.
        // Linear Bernstein control coordinates reproduce x and y, so their
        // products reproduce the bilinear height without numerical fitting.
        let coords = [-1., -1. / 3., 1. / 3., 1.];
        let mut points = Vec::new();
        for y in coords {
            for x in coords {
                points.push(Vec3::new(x, y, x * y / 4.));
            }
        }
        let knots = vec![0., 0., 0., 0., 1., 1., 1., 1.];
        let s = NurbsSurface::new([3, 3], [knots.clone(), knots], &points, &[1.; 16]).unwrap();
        tspline_sheet(&TSpline::from_nurbs(&s).unwrap()).unwrap()
    }

    fn fitted_carrier(body: &Body) -> NurbsSurface {
        // Inspect the actual native control net, not a mesh or the fitter's
        // own acceptance samples. Portable rows are U-major; the evaluator
        // takes U-fastest controls.
        let (brep, _) = body.inspection_topology().unwrap();
        let Surface::Spline {
            u_knots,
            v_knots,
            points,
        } = &brep.shells[0].faces[0].surface
        else {
            panic!("a nonanalytic saddle offset must use the fitted spline path");
        };
        let (nu, nv) = (points.len(), points[0].len());
        let mut controls = Vec::with_capacity(nu * nv);
        for j in 0..nv {
            for row in points {
                let [x, y, z] = row[j];
                controls.push(Vec3::new(x, y, z));
            }
        }
        NurbsSurface::new(
            [u_knots.len() - nu - 1, v_knots.len() - nv - 1],
            [u_knots.clone(), v_knots.clone()],
            &controls,
            &vec![1.; controls.len()],
        )
        .unwrap()
    }

    #[test]
    fn saddle_offset_matches_independent_signed_normal_samples() {
        let source = saddle();
        open_face(&source);
        for d in [-0.2, 0.2] {
            let result = offset_surface(&source, &[0], d, FIT_TOL).unwrap();
            open_face(&result);
            let fit = fitted_carrier(&result);
            let [[u0, u1], [v0, v1]] = fit.domain();
            for (actual, expected) in [(u0, 0.), (u1, 1.), (v0, 0.), (v1, 1.)] {
                near(actual, expected, 1e-6);
            }
            let mut worst = 0.0_f64;
            // Include boundaries and off-grid interior probes (19 and 23 are
            // coprime to the fitter's 12/24/48/96 subdivisions).
            for i in 0..=19 {
                for j in 0..=23 {
                    let (a, b) = (f64::from(i) / 19., f64::from(j) / 23.);
                    let (x, y) = (2. * a - 1., 2. * b - 1.);
                    let p = Vec3::new(x, y, x * y / 4.);
                    let n = Vec3::new(-y / 4., -x / 4., 1.);
                    let n = n / (1. + (x * x + y * y) / 16.).sqrt();
                    let q = fit.eval(u0 + (u1 - u0) * a, v0 + (v1 - v0) * b).unwrap();
                    let error = q.dist(p + n * d);
                    near(error, 0., FIT_TOL);
                    worst = worst.max(error);
                }
            }
            eprintln!("saddle d={d}, 480 probes, sampled max error={worst:e} mm");
        }
        // At x=y=0, principal curvatures are +/-1/4 mm^-1.
        // Both signs reach a focal singularity at |d|=4 mm.
        for d in [-4.5, 4.5] {
            assert!(matches!(
                offset_surface(&source, &[0], d, FIT_TOL),
                Err(KernelError::Invalid(reason)) if reason.contains("fold")
            ));
        }
    }
}
