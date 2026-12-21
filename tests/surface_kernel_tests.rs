use nodes::{
    engine::Evaluator,
    model::{Graph, NodeId, NodeKind as K, Value},
    persistence,
};
use std::path::PathBuf;

fn node(g: &mut Graph, k: K, p: &[(&str, f64)]) -> NodeId {
    let id = g.add(k, [0., 0.]).unwrap();
    for &(key, value) in p {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}
fn link(g: &mut Graph, from: NodeId, to: NodeId, key: &str) {
    g.connect(from, to, key).unwrap();
}
fn first(e: &nodes::engine::Evaluation, id: NodeId) -> &Value {
    e.outputs[&id]
        .as_ref()
        .unwrap_or_else(|x| panic!("node {id}: {x}"))
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
}
fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-8 * (1. + y.abs()), "{x} != {y}");
}
fn xyz(x: [f64; 3], y: [f64; 3]) {
    for i in 0..3 {
        near(x[i], y[i]);
    }
}
fn number(e: &nodes::engine::Evaluation, id: NodeId) -> f64 {
    first(e, id).number().unwrap()
}
#[test]
fn precise_geometry_graph_recomputes_and_keeps_typed_values() {
    let mut g = Graph::default();
    let w = node(&mut g, K::Number, &[("value", 4.)]);
    let p = node(&mut g, K::PlaneSurface, &[("depth", 6.)]);
    let a = node(&mut g, K::SurfaceArea, &[]);
    let q = node(&mut g, K::EvaluateSurface, &[("u", 1.), ("v", 1.)]);
    let out = node(&mut g, K::Output, &[]);
    let mesh = node(&mut g, K::SurfaceMesh, &[]);
    link(&mut g, w, p, "width");
    link(&mut g, p, a, "surface");
    link(&mut g, p, q, "surface");
    link(&mut g, p, out, "geometry");
    link(&mut g, p, mesh, "surface");
    let legacy = node(&mut g, K::Twist, &[]);
    assert!(g.connect(p, legacy, "geometry").is_err());
    g.remove(legacy);
    let mut eval = Evaluator::default();
    let e = eval.evaluate(&g, &|| false);
    near(number(&e, a), 24.);
    let Value::Point(point) = first(&e, q) else {
        panic!("expected point")
    };
    xyz(*point, [2., 3., 0.]);
    assert!(matches!(first(&e, out), Value::Surface(_)));
    assert!(matches!(first(&e, mesh), Value::Mesh(_)));
    g.node_mut(w).unwrap().params.insert("value".into(), 8.);
    let e = eval.evaluate(&g, &|| false);
    near(number(&e, a), 48.);
    let Value::Point(point) = first(&e, q) else {
        panic!("expected point")
    };
    xyz(*point, [4., 3., 0.]);
    let cached = eval.evaluate(&g, &|| false);
    assert_eq!(cached.computed, 0);
    assert_eq!(cached.cached, g.nodes.len());
}
#[test]
fn box_graph_extracts_topology_and_exports_only_explicit_mesh() {
    let mut g = Graph::default();
    let a = node(
        &mut g,
        K::BrepBox,
        &[("width", 4.), ("depth", 6.), ("height", 8.)],
    );
    let b = node(&mut g, K::BrepMove, &[("x", 2.)]);
    let intersection = node(&mut g, K::BrepIntersection, &[]);
    let volume = node(&mut g, K::BrepVolume, &[]);
    let faces = node(&mut g, K::BrepFaces, &[]);
    let edges = node(&mut g, K::BrepEdges, &[]);
    let verts = node(&mut g, K::BrepVertices, &[]);
    let mesh = node(&mut g, K::BrepMesh, &[]);
    link(&mut g, a, b, "solid");
    link(&mut g, a, intersection, "solid");
    link(&mut g, b, intersection, "other");
    for id in [volume, faces, edges, verts, mesh] {
        link(&mut g, intersection, id, "solid");
    }
    let e = Evaluator::default().evaluate(&g, &|| false);
    near(number(&e, volume), 96.);
    for (id, count) in [(faces, 6), (edges, 12), (verts, 8)] {
        assert_eq!(e.outputs[&id].as_ref().unwrap().item_count(), count);
    }
    assert!(matches!(first(&e, intersection), Value::Solid(_)));
    let report = persistence::mesh_stats(&[e.outputs[&mesh].as_ref().unwrap().clone()]).unwrap();
    assert_eq!(report.open_edges, 0);
    assert_eq!(report.inconsistent_edges, 0);
    assert_eq!(report.non_manifold_edges, 0);
    near(report.signed_volume_mm3, 96.);
    assert!(
        persistence::mesh_stats(&[e.outputs[&intersection].as_ref().unwrap().clone()]).is_err()
    );
}
#[test]
fn saved_examples_roundtrip_and_evaluate_after_edits() {
    for (name, key, value) in [
        ("surface-vase.morph", "radius", 32.),
        ("surface-panel.morph", "rise", 45.),
        ("surface-box-intersection.morph", "width", 45.),
        ("surface-ruled.morph", "height", 36.),
    ] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut project = persistence::load(&root.join("examples").join(name)).unwrap();
        let mut evaluator = Evaluator::default();
        let before = evaluator.evaluate(&project.graph, &|| false);
        assert!(
            before.outputs.values().all(Result::is_ok),
            "{name}: {:?}",
            before.outputs
        );
        let id = project.graph.nodes[0].id;
        project
            .graph
            .node_mut(id)
            .unwrap()
            .params
            .insert(key.into(), value);
        let after = evaluator.evaluate(&project.graph, &|| false);
        assert!(
            after.outputs.values().all(Result::is_ok),
            "{name}: {:?}",
            after.outputs
        );
        assert_ne!(first(&before, id), first(&after, id));
        let path =
            std::env::temp_dir().join(format!("nodes-surface-{}-{name}", std::process::id()));
        persistence::save(&path, &project).unwrap();
        let loaded = persistence::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.graph, project.graph);
        let e = Evaluator::default().evaluate(&loaded.graph, &|| false);
        assert_eq!(after.outputs, e.outputs);
    }
}
#[test]
fn surface_measurement_nodes_report_cylinder_directions_and_umbilics() {
    let mut g = Graph::default();
    let cylinder = node(
        &mut g,
        K::CylinderSurface,
        &[("radius", 3.), ("height", 8.)],
    );
    let sphere = node(&mut g, K::SphereSurface, &[("radius", 2.)]);
    let lines = node(
        &mut g,
        K::SurfacePrincipalLines,
        &[("u", 0.), ("length", 2.)],
    );
    let umbilic = node(&mut g, K::SurfacePrincipalLines, &[]);
    link(&mut g, cylinder, lines, "surface");
    link(&mut g, sphere, umbilic, "surface");
    let curvature: Vec<_> = [0., 45., 90., -315.]
        .into_iter()
        .map(|angle| {
            let id = node(
                &mut g,
                K::SurfaceNormalCurvature,
                &[("u", 0.), ("angle", angle)],
            );
            link(&mut g, cylinder, id, "surface");
            id
        })
        .collect();
    let uv = node(&mut g, K::SurfaceUvCondition, &[]);
    link(&mut g, cylinder, uv, "surface");

    let e = Evaluator::default().evaluate(&g, &|| false);
    let curves: Vec<_> = e.outputs[&lines]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .collect();
    assert_eq!(curves.len(), 2);
    for (line, direction) in curves.into_iter().zip([[0., 4., 0.], [0., 0., 4.]]) {
        let Value::Curve(line) = line else {
            panic!("expected a principal line");
        };
        let [a, b] = line.points.as_slice() else {
            panic!("expected two endpoints");
        };
        assert!(line.geometry.is_some());
        xyz(std::array::from_fn(|i| (a[i] + b[i]) / 2.), [3., 0., 4.]);
        xyz(std::array::from_fn(|i| (b[i] - a[i]).abs()), direction);
    }
    for (id, expected) in curvature
        .into_iter()
        .zip([-1. / 3., -1. / 6., 0., -1. / 6.])
    {
        near(number(&e, id), expected);
    }
    near(number(&e, uv), 3. * std::f64::consts::TAU / 8.);
    assert!(
        e.outputs[&umbilic]
            .as_ref()
            .unwrap_err()
            .contains("方向が定まりません")
    );
}

#[test]
fn surface_measurements_handle_mixed_derivatives_and_reject_singular_uv() {
    use nodes::surface_curvature::uv_condition;
    use nodes::surface_kernel::{NurbsSurface, Surface};

    let saddle = Surface::nurbs(
        NurbsSurface::bilinear([-1., -1., 1.], [-1., 1., -1.], [1., -1., -1.], [1., 1., 1.])
            .unwrap(),
    );
    let jet = saddle.derivatives2(0.5, 0.5, &|| false).unwrap();
    let [low, high] = jet.principal_directions().unwrap();
    near(low[0] * low[1], -0.5);
    near(high[0] * high[1], 0.5);
    near(jet.normal_curvature(45.).unwrap(), 1.);
    near(uv_condition(jet.first).unwrap(), 1.);
    assert!(jet.normal_curvature(f64::NAN).is_err());

    let plane = Surface::plane(4., 2.).unwrap();
    let sample = plane.evaluate(0.5, 0.5).unwrap();
    near(uv_condition(sample).unwrap(), 2.);
    let mut skew = sample;
    skew.du = [2., 0., 0.];
    skew.dv = [1., 1., 0.];
    near(uv_condition(skew).unwrap(), (3. + 5.0_f64.sqrt()) / 2.);
    let mut singular = sample;
    singular.dv = singular.du;
    assert!(uv_condition(singular).is_err());
    let sphere = Surface::sphere(2.).unwrap();
    assert!(sphere.uv_condition(0.37, 0.).is_err());
    assert!(sphere.uv_condition(0.37, 1.).is_err());
    assert!(sphere.uv_condition(0.37, 1e-4).unwrap() > 1000.);
}

#[test]
fn all_precise_nodes_have_stable_specs_and_evaluate_on_examples() {
    use K::*;
    let mut g = Graph::default();
    let plane = node(&mut g, PlaneSurface, &[]);
    let cylinder = node(&mut g, CylinderSurface, &[]);
    let solid = node(&mut g, BrepBox, &[]);
    let shifted = node(&mut g, BrepMove, &[]);
    link(&mut g, solid, shifted, "solid");
    let points = [
        node(&mut g, Point, &[("x", 0.), ("y", 0.), ("z", 0.)]),
        node(&mut g, Point, &[("x", 0.), ("y", 10.), ("z", 0.)]),
        node(&mut g, Point, &[("x", 10.), ("y", 0.), ("z", 0.)]),
        node(&mut g, Point, &[("x", 10.), ("y", 10.), ("z", 5.)]),
    ];
    let curve = node(&mut g, Rectangle, &[]);
    let raised = node(&mut g, Move, &[("z", 20.)]);
    link(&mut g, curve, raised, "geometry");
    let mut ids = Vec::new();
    for &kind in nodes::surface_nodes::KINDS {
        let id = node(&mut g, kind, &[]);
        assert!(K::all().contains(&kind));
        let encoded = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<K>(&encoded).unwrap(), kind);
        for s in kind.spec().inputs.iter().filter(|s| s.default.is_none()) {
            let from = match s.key {
                // Principal directions are undefined on a plane (umbilic everywhere).
                "surface"
                    if matches!(
                        kind,
                        SurfacePrincipalLines
                            | SurfacePrincipalDirection
                            | SurfaceCurvatureDirections
                            | SurfacePrincipalTrace
                    ) =>
                {
                    cylinder
                }
                "surface" => plane,
                "solid" => solid,
                "other" => shifted,
                // SurfaceFrameAt reads a normalized UV from the point's X/Y.
                "point" | "p00" | "uv" => points[0],
                "p01" => points[1],
                "p10" => points[2],
                "p11" => points[3],
                "a" | "curve" => curve,
                "b" => raised,
                _ => panic!("unexpected input {}", s.key),
            };
            link(&mut g, from, id, s.key);
        }
        ids.push((id, kind));
    }
    let e = Evaluator::default().evaluate(&g, &|| false);
    for (id, kind) in ids {
        assert!(
            e.outputs[&id].as_ref().is_ok_and(|t| t.item_count() > 0),
            "{kind:?}: {:?}",
            e.outputs[&id]
        );
    }
}
#[test]
fn tree_matching_and_safe_unsupported_operations() {
    let mut g = Graph::default();
    let range = node(
        &mut g,
        K::Range,
        &[("start", 10.), ("end", 20.), ("count", 3.)],
    );
    let graft = node(&mut g, K::Graft, &[]);
    link(&mut g, range, graft, "geometry");
    let plane = node(&mut g, K::PlaneSurface, &[("depth", 2.)]);
    link(&mut g, graft, plane, "width");
    let area = node(&mut g, K::SurfaceArea, &[]);
    link(&mut g, plane, area, "surface");
    let e = Evaluator::default().evaluate(&g, &|| false);
    let t = e.outputs[&area].as_ref().unwrap();
    assert_eq!(t.branches.len(), 3);
    let values: Vec<_> = t
        .branches
        .values()
        .flatten()
        .map(|v| v.number().unwrap())
        .collect();
    assert_eq!(values, vec![20., 30., 40.]);
    let sphere = node(&mut g, K::SphereSurface, &[]);
    let p = node(&mut g, K::Point, &[]);
    let closest = node(&mut g, K::SurfaceClosestPoint, &[]);
    link(&mut g, sphere, closest, "surface");
    link(&mut g, p, closest, "point");
    let e = Evaluator::default().evaluate(&g, &|| false);
    assert!(matches!(first(&e, closest), Value::Point(_)));
    let panel = node(&mut g, K::NurbsPanel, &[]);
    let nurbs_closest = node(&mut g, K::SurfaceClosestPoint, &[]);
    link(&mut g, panel, nurbs_closest, "surface");
    link(&mut g, p, nurbs_closest, "point");
    assert!(Evaluator::default().evaluate(&g, &|| false).outputs[&nurbs_closest].is_ok());
}

#[test]
fn adaptive_closed_surfaces_refine_and_preserve_seams_and_poles() {
    use nodes::{mesh_fabrication as mf, surface_kernel::Surface};
    use std::f64::consts::PI;
    let sphere = Surface::sphere(10.).unwrap();
    let coarse = sphere
        .tessellate_adaptive(4, 4, 1., 30., &|| false)
        .unwrap();
    let fine = sphere
        .tessellate_adaptive(4, 4, 0.1, 12., &|| false)
        .unwrap();
    assert!(fine.mesh.triangles.len() > coarse.mesh.triangles.len());
    assert!(fine.sampled_deviation <= 0.1);
    assert!(fine.sampled_normal_angle_degrees.unwrap() <= 12.);
    assert!(fine.evaluations > fine.mesh.vertices.len());
    for result in [&coarse, &fine] {
        let audit = mf::audit(&result.mesh, &|| false).unwrap();
        assert!(audit.closed_oriented(), "{audit:?}");
        assert_eq!(audit.duplicate_vertices, 0);
        assert_eq!(audit.isolated_vertices, 0);
        for z in [-10., 10.] {
            assert_eq!(
                result
                    .mesh
                    .vertices
                    .iter()
                    .filter(|p| **p == [0., 0., z])
                    .count(),
                1
            );
        }
    }
    let (area, _) = mf::area_center(&fine.mesh, &|| false).unwrap();
    assert!((area / (400. * PI) - 1.).abs() < 0.02);
    assert!(mf::signed_volume(&fine.mesh, &|| false).unwrap() > 0.);
    // Independent analytic oracle: radial distance of triangle centroids to
    // the sphere. Not a proof of the supremum over the entire mesh.
    for t in &fine.mesh.triangles {
        let p = t.map(|i| fine.mesh.vertices[i as usize]);
        let center: [f64; 3] = std::array::from_fn(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.);
        let radius = center.iter().map(|x| x * x).sum::<f64>().sqrt();
        assert!(10. - radius <= 0.1 + 1e-9);
    }
    let torus = Surface::torus(12., 3.).unwrap();
    let mesh = torus
        .tessellate_adaptive(4, 4, 0.2, 15., &|| false)
        .unwrap();
    let audit = mf::audit(&mesh.mesh, &|| false).unwrap();
    assert!(audit.closed_oriented(), "{audit:?}");
    assert_eq!(audit.duplicate_vertices, 0);
    let (area, _) = mf::area_center(&mesh.mesh, &|| false).unwrap();
    assert!((area / (144. * PI * PI) - 1.).abs() < 0.03);
    assert!(mf::signed_volume(&mesh.mesh, &|| false).unwrap() > 0.);
}

#[test]
fn adaptive_nurbs_panel_matches_independent_polynomial_and_keeps_crease() {
    use nodes::surface_kernel::{NurbsSurface, Surface};
    let surface = Surface::nurbs(NurbsSurface::panel(20., 12., 20.).unwrap());
    let coarse = surface
        .tessellate_adaptive(4, 4, 0.5, 0., &|| false)
        .unwrap();
    let fine = surface
        .tessellate_adaptive(4, 4, 0.05, 0., &|| false)
        .unwrap();
    assert!(fine.mesh.triangles.len() > coarse.mesh.triangles.len());
    // For this equal-weight quadratic panel, x/y are affine in UV and
    // z = 80*u*(1-u)*v*(1-v). Independently sample each planar triangle.
    for t in &fine.mesh.triangles {
        let p = t.map(|i| fine.mesh.vertices[i as usize]);
        for a in 0..=8 {
            for b in 0..=8 - a {
                let w = [a as f64 / 8., b as f64 / 8., (8 - a - b) as f64 / 8.];
                let [x, y, z] =
                    std::array::from_fn(|k| w[0] * p[0][k] + w[1] * p[1][k] + w[2] * p[2][k]);
                let (u, v) = (x / 20. + 0.5, y / 12. + 0.5);
                assert!((z - 80. * u * (1. - u) * v * (1. - v)).abs() < 0.055);
            }
        }
    }
    let points = vec![
        [0., 0., 0.],
        [0., 1., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [2., 0., 1.],
        [2., 1., 1.],
    ];
    let crease = Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![0., 0., 0.37, 1., 1.],
            vec![0., 0., 1., 1.],
            points,
            vec![1.; 6],
        )
        .unwrap(),
    );
    let m = crease
        .tessellate_adaptive(4, 4, 0.00001, 0.1, &|| false)
        .unwrap();
    assert!(m.mesh.vertices.iter().any(|p| (p[0] - 1.).abs() < 1e-10));
    assert_eq!(m.u_intervals, 5);
    assert_eq!(m.v_intervals, 4);
}

#[test]
fn adaptive_surface_mesh_opt_in_roundtrip_and_legacy_defaults() {
    let mut g = Graph::default();
    let sphere = node(&mut g, K::SphereSurface, &[("radius", 10.)]);
    let mesh = node(&mut g, K::SurfaceMesh, &[("u_steps", 4.), ("v_steps", 4.)]);
    link(&mut g, sphere, mesh, "surface");
    let params = &mut g.node_mut(mesh).unwrap().params;
    params.remove("chord_tolerance");
    params.remove("normal_angle");
    let old = Evaluator::default().evaluate(&g, &|| false);
    let Value::Mesh(legacy) = first(&old, mesh) else {
        panic!("expected mesh")
    };
    let expected = nodes::surface_kernel::Surface::sphere(10.)
        .unwrap()
        .tessellate(4, 4, &|| false)
        .unwrap();
    assert_eq!(legacy.as_ref(), &expected);
    let params = &mut g.node_mut(mesh).unwrap().params;
    params.insert("chord_tolerance".into(), 0.1);
    params.insert("normal_angle".into(), 12.);
    let project = persistence::Project::new("adaptive fixture", g);
    let path = std::env::temp_dir().join(format!("nodes-adaptive-{}.morph", std::process::id()));
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(loaded, project);
    let e = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let Value::Mesh(refined) = first(&e, mesh) else {
        panic!("expected mesh")
    };
    assert!(refined.triangles.len() > legacy.triangles.len());
    let Value::Surface(s) = first(&e, sphere) else {
        panic!("expected precise surface")
    };
    let Value::Surface(old_s) = first(&old, sphere) else {
        panic!("expected precise surface")
    };
    assert_eq!(s.preview(), old_s.preview());
}

#[test]
fn adaptive_tessellation_invalid_cancel_and_budget() {
    use nodes::surface_kernel::Surface;
    let plane = Surface::plane(20., 12.).unwrap();
    let m = plane
        .tessellate_adaptive(4, 4, 0.0001, 1., &|| false)
        .unwrap();
    assert_eq!(m.mesh.triangles.len(), 2);
    assert!(m.sampled_deviation < 1e-10);
    assert!(
        plane
            .tessellate_adaptive(4, 4, f64::NAN, 1., &|| false)
            .is_err()
    );
    assert!(plane.tessellate_adaptive(4, 4, 0., 0., &|| false).is_err());
    assert!(
        plane
            .tessellate_adaptive(4, 4, 1., 100., &|| false)
            .is_err()
    );
    assert!(
        plane
            .tessellate_adaptive(4, 4, 1., 1., &|| true)
            .unwrap_err()
            .contains("停止")
    );
    let sphere = Surface::sphere(10.).unwrap();
    assert!(
        sphere
            .tessellate_adaptive(128, 128, 1e-10, 0., &|| false)
            .is_err()
    );
}

#[test]
#[ignore = "manual timing, run with --ignored --nocapture --test-threads=1"]
fn benchmark_adaptive_surface_density_and_sampled_deviation() {
    let sphere = nodes::surface_kernel::Surface::sphere(10.).unwrap();
    for tolerance in [1., 0.2, 0.05] {
        let start = std::time::Instant::now();
        let mesh = sphere
            .tessellate_adaptive(4, 4, tolerance, 0., &|| false)
            .unwrap();
        eprintln!(
            "sphere r=10 tol={tolerance} u={} v={} triangles={} deviation={} evaluations={} elapsed_ms={}",
            mesh.u_intervals,
            mesh.v_intervals,
            mesh.mesh.triangles.len(),
            mesh.sampled_deviation,
            mesh.evaluations,
            start.elapsed().as_secs_f64() * 1000.
        );
    }
}

#[test]
fn adaptive_rational_cylinder_normal_only_has_shared_seam() {
    use nodes::{
        mesh_fabrication as mf,
        surface_kernel::{NurbsSurface, Surface},
    };
    use std::f64::consts::PI;
    let s = Surface::nurbs(NurbsSurface::vase(10., 10., 10., 20.).unwrap());
    let m = s.tessellate_adaptive(4, 4, 0., 10., &|| false).unwrap();
    assert!(m.u_intervals > 4);
    assert!(m.sampled_normal_angle_degrees.unwrap() <= 10.);
    assert_eq!(m.mesh.vertices.len(), m.u_intervals * (m.v_intervals + 1));
    let audit = mf::audit(&m.mesh, &|| false).unwrap();
    assert_eq!(audit.boundary_edges, 2 * m.u_intervals);
    assert_eq!(audit.non_manifold_edges, 0);
    assert_eq!(audit.orientation_conflicts, 0);
    assert_eq!(audit.duplicate_vertices, 0);
    assert_eq!(audit.isolated_vertices, 0);
    let (area, _) = mf::area_center(&m.mesh, &|| false).unwrap();
    assert!((area / (400. * PI) - 1.).abs() < 0.02);
    for p in &m.mesh.vertices {
        assert!((p[0].hypot(p[1]) - 10.).abs() < 1e-9);
    }
    let calls = std::cell::Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 4
    };
    assert!(
        s.tessellate_adaptive(4, 4, 0., 10., &stop)
            .unwrap_err()
            .contains("停止")
    );
}

// Regression: a region pick on an uneven trim piece keeps the region it lies on.
mod trim_region_pick {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::{Body, SplitTool, TrimKeep, measure, patch_region, trim_keep};

    fn sheet() -> Body {
        let outer = Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(100., 0.),
            Vec2::new(100., 100.),
            Vec2::new(0., 100.),
        ]);
        patch_region(
            &Plane::XY,
            &Region2 {
                outer,
                holes: vec![],
            },
        )
        .unwrap()
    }

    fn cut_at(x: f64) -> SplitTool<'static> {
        SplitTool::Plane(Plane::new(Vec3::new(x, 0., 0.), Vec3::Y, Vec3::Z).unwrap())
    }

    fn check_area(b: &Body, expected: f64) {
        let area = measure(b).unwrap().area;
        assert!(
            (area - expected).abs() < 1e-8,
            "kept {area} mm² instead of {expected} mm²"
        );
    }

    #[test]
    fn region_pick_uses_triangle_interiors_on_uneven_trim_pieces() {
        let sheet = sheet();
        for x in [1., 3., 30., 99.] {
            let tool = cut_at(x);
            for (delta, expected) in [(-0.1, 100. * x), (0.1, 100. * (100. - x))] {
                for height in [0., 0.25] {
                    let p = Vec3::new(x + delta, 50., height);
                    let trimmed = trim_keep(&sheet, &tool, TrimKeep::Regions(&[p])).unwrap();
                    assert_eq!(trimmed.face_count(), 1);
                    check_area(&trimmed, expected);
                }
            }
        }
    }

    #[test]
    fn region_picks_keep_both_pieces_and_side_pick_still_works() {
        let sheet = sheet();
        let tool = cut_at(1.);
        let points = [Vec3::new(0.9, 50., 0.), Vec3::new(1.1, 50., 0.)];
        let both = trim_keep(&sheet, &tool, TrimKeep::Regions(&points)).unwrap();
        assert_eq!(both.face_count(), 2);
        check_area(&both, 10000.);
        let right = trim_keep(&sheet, &tool, TrimKeep::Side(points[1])).unwrap();
        check_area(&right, 9900.);
    }
}

// Regression: a translated rational NURBS patch keeps stable CPU normals and partials.
mod tess_rational_local_frame {
    use solidcraft_geom::Vec3;
    use solidcraft_geom::tess::{EvalSurface, FacePlan, TessPlan};

    #[test]
    fn translated_weighted_bilinear_patch_keeps_cpu_normals_and_partials() {
        let d = 2_f64.powi(-22);
        let s = EvalSurface::Nurbs {
            degree: [1, 1],
            knots: [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
            count: [2, 2],
            // Cartesian controls (0,0,0), (d,d,0), (d,0,d), (2d,d,d); tensor weights.
            ctrl: vec![
                [0., 0., 0., 1.],
                [2. * d, 2. * d, 0., 2.],
                [4. * d, 0., 4. * d, 4.],
                [16. * d, 8. * d, 8. * d, 8.],
            ],
            closed: [false, false],
        };
        let uv = vec![[1. / 3., 0.37], [0.7, 0.42], [0.0, 0.0]];
        let plan = TessPlan {
            surfaces: vec![s],
            faces: vec![FacePlan {
                surface: Some(0),
                uv: uv.clone(),
                triangles: vec![[0, 1, 2]],
                flip: true,
                ..FacePlan::default()
            }],
            ..TessPlan::default()
        };
        let expected_normal = Vec3::new(-1., 1., 1.) * (1. / 3_f64.sqrt());
        for o in [0., 950272., -950272.] {
            let shifted = plan.transformed(&[
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [o, -o, o, 1.],
            ]);
            let mesh = shifted.evaluate();
            assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
            for (i, &[u, v]) in uv.iter().enumerate() {
                let (p, du, dv) = shifted.surfaces[0].derivs(u, v).unwrap();
                // Separable rational fractions x_s=2u/(1+u) and x_t=4v/(1+3v).
                let (x_s, x_t) = (2. * u / (1. + u), 4. * v / (1. + 3. * v));
                let p_expected = Vec3::new(o + d * (x_s + x_t), -o + d * x_s, o + d * x_t);
                assert!(p.dist(p_expected) <= 3e-10);
                assert!(mesh.positions[i].dist(p_expected) <= 3e-10);
                assert!(
                    mesh.normals[i].dist(expected_normal) < 1e-12,
                    "origin {o}, vertex {i}, wrong normal {:?}",
                    mesh.normals[i]
                );
                assert!(du.dist(Vec3::new(1., 1., 0.) * (2. * d / (1. + u).powi(2))) < 1e-20);
                assert!(dv.dist(Vec3::new(1., 0., 1.) * (4. * d / (1. + 3. * v).powi(2))) < 1e-20);
            }
        }
    }

    #[test]
    fn unrepresentable_local_shift_preserves_original_finite_partials() {
        let s = EvalSurface::Nurbs {
            degree: [1, 1],
            knots: [vec![0., 0., 10., 10.], vec![0., 0., 1., 1.]],
            count: [2, 2],
            ctrl: vec![
                [1e308, 0., 0., 1.],
                [-1e308, 0., 0., 1.],
                [1e308, 10., 0., 1.],
                [-1e308, 10., 0., 1.],
            ],
            closed: [false, false],
        };
        let (p, du, dv) = s.derivs(5., 0.5).unwrap();
        assert_eq!(p, Vec3::new(0., 5., 0.));
        assert!((du.x / -2e307 - 1.).abs() < 1e-15);
        assert_eq!(dv, Vec3::new(0., 10., 0.));
    }
}

#[test]
fn divide_surface_grouped_native_grid_correspondence() {
    use nodes::{
        surface_kernel::{NurbsSurface, Surface},
        surface_nodes::divide_surface::{GridParameters, divide},
    };

    // Bilinear skew plane with different native ranges in both axes.
    let surface = Surface::nurbs(
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![2., 2., 6., 6.],
            vec![-5., -5., 1., 1.],
            vec![[2., 3., 4.], [5., 11., 4.], [8., 3., 4.], [11., 11., 4.]],
            vec![1.; 4],
        )
        .unwrap(),
    );
    let native = divide(&surface, 2., 3., GridParameters::Native, &|| false).unwrap();
    let unit = divide(&surface, 2., 3., GridParameters::Normalized, &|| false).unwrap();
    assert_eq!(native.points.len(), 12);
    assert_eq!(native.normals.len(), 12);
    assert_eq!(native.parameters.len(), 12);
    assert_eq!(unit.points, native.points);
    assert_eq!(unit.normals, native.normals);
    let expected_u = [2., 4., 6.];
    let expected_v = [-5., -3., -1., 1.];
    for (i, &u) in expected_u.iter().enumerate() {
        for (j, &v) in expected_v.iter().enumerate() {
            let k = i * 4 + j;
            let a = (u - 2.) / 4.;
            let b = (v + 5.) / 6.;
            xyz(native.parameters[k], [u, v, 0.]);
            xyz(unit.parameters[k], [a, b, 0.]);
            xyz(native.points[k], [2. + 6. * a + 3. * b, 3. + 8. * b, 4.]);
            xyz(native.normals[k], [0., 0., 1.]);
        }
    }
    assert_eq!(native.parameters[0], [2., -5., 0.]);
    assert_eq!(native.parameters[11], [6., 1., 0.]);
}

#[test]
fn divide_surface_grouped_seams_and_sphere_poles_keep_indices() {
    use nodes::{
        surface_kernel::Surface,
        surface_nodes::divide_surface::{GridParameters, divide},
    };
    use std::f64::consts::TAU;

    let cylinder = Surface::frustum(2., 2., 6.).unwrap();
    let grid = divide(&cylinder, 4., 2., GridParameters::Native, &|| false).unwrap();
    assert_eq!(grid.points.len(), 15);
    for i in 0..=4 {
        for j in 0..=2 {
            let k = i * 3 + j;
            let u = i as f64 / 4.;
            let v = j as f64 / 2.;
            let (sin, cos) = (TAU * u).sin_cos();
            xyz(grid.parameters[k], [u, v, 0.]);
            xyz(grid.points[k], [2. * cos, 2. * sin, 6. * v]);
            xyz(grid.normals[k], [cos, sin, 0.]);
        }
    }
    for j in 0..3 {
        assert_eq!(grid.points[j], grid.points[12 + j]);
        assert_eq!(grid.normals[j], grid.normals[12 + j]);
        assert_ne!(grid.parameters[j], grid.parameters[12 + j]);
    }

    let sphere = Surface::sphere(3.).unwrap();
    let grid = divide(&sphere, 3., 1., GridParameters::Normalized, &|| false).unwrap();
    assert_eq!(grid.points.len(), 8);
    for i in 0..=3 {
        xyz(grid.points[2 * i], [0., 0., -3.]);
        xyz(grid.normals[2 * i], [0., 0., -1.]);
        xyz(grid.points[2 * i + 1], [0., 0., 3.]);
        xyz(grid.normals[2 * i + 1], [0., 0., 1.]);
    }
}

#[test]
fn divide_surface_grouped_invalid_counts_and_cancellation_are_atomic() {
    use nodes::{
        surface_kernel::Surface,
        surface_nodes::divide_surface::{GridParameters, divide},
    };
    use std::cell::Cell;

    let surface = Surface::plane(4., 6.).unwrap();
    let mode = GridParameters::Normalized;
    for invalid in [
        0.,
        -1.,
        1.5,
        33.,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(divide(&surface, invalid, 2., mode, &|| false).is_err());
        assert!(divide(&surface, 2., invalid, mode, &|| false).is_err());
    }
    let smallest = divide(&surface, 1., 1., mode, &|| false).unwrap();
    assert_eq!(smallest.points.len(), 4);
    let largest = divide(&surface, 32., 32., mode, &|| false).unwrap();
    assert_eq!(largest.points.len(), 1089);
    assert_eq!(largest.normals.len(), 1089);
    assert_eq!(largest.parameters.len(), 1089);
    assert!(divide(&surface, 2., 3., mode, &|| true).is_err());
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 5
    };
    assert!(
        divide(&surface, 2., 3., mode, &stop)
            .unwrap_err()
            .contains("停止")
    );
}

#[test]
fn divide_surface_grouped_legacy_point_count_is_unchanged() {
    use nodes::{
        surface_kernel::{Surface, SurfaceValue},
        surface_nodes::{
            self,
            divide_surface::{GridParameters, divide},
        },
    };
    use std::sync::Arc;

    let surface = Surface::plane(4., 6.).unwrap();
    let grouped = divide(&surface, 1., 2., GridParameters::Normalized, &|| false).unwrap();
    let value = Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap()));
    let legacy = surface_nodes::run(
        K::DivideSurface,
        &[&value, &Value::Number(2.), &Value::Number(3.)],
        &|| false,
    )
    .unwrap();
    assert_eq!(legacy.len(), 6);
    for (value, expected) in legacy.iter().zip(grouped.points) {
        let Value::Point(actual) = value else {
            panic!("expected legacy point");
        };
        xyz(*actual, expected);
    }
}
