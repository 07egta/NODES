use nodes::{
    curve_geometry::{CurveGeometry, NurbsCurve},
    engine::Evaluator,
    model::{Curve, Graph, Mesh, NodeKind, Value},
    nodes_shape::deformation::{AxialKind, AxialMap, CageBoundary, CageMap, Frame, Profile},
};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

fn near(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() <= tolerance, "{actual:?} != {expected:?}");
    }
}

fn axial(kind: AxialKind, profile: Profile) -> AxialMap {
    AxialMap::new(Frame::world(), 0., 10., kind, profile, 1.).unwrap()
}

#[test]
fn bend_matches_signed_analytic_arc_and_small_angles() {
    let radius = 10. / FRAC_PI_2;
    for sign in [-1., 1.] {
        let map = axial(
            AxialKind::Bend {
                radians: sign * FRAC_PI_2,
            },
            Profile::Linear,
        );
        near(
            map.map_point([0., 0., 10.]).unwrap(),
            [sign * radius, 0., radius],
            1e-12,
        );
        near(
            map.map_point([1., 2., 10.]).unwrap(),
            [sign * radius, 2., radius - sign],
            1e-12,
        );
        // Near side fixed; far side follows the tangent, without further bend.
        assert_eq!(map.map_point([0., 2., -5.]).unwrap(), [0., 2., -5.]);
        near(
            map.map_point([0., 2., 15.]).unwrap(),
            [sign * (radius + 5.), 2., radius],
            1e-12,
        );
        let eps = 1e-6;
        let before = map.map_point([0., 0., 10. - eps]).unwrap();
        let after = map.map_point([0., 0., 10. + eps]).unwrap();
        assert!((after[0] - before[0] - sign * 2. * eps).abs() < 1e-11);
        assert!((after[2] - before[2]).abs() < 1e-11);
    }

    let tiny = axial(AxialKind::Bend { radians: 1e-12 }, Profile::Linear);
    near(
        tiny.map_point([0., 0., 10.]).unwrap(),
        [5e-12, 0., 10.],
        1e-20,
    );
}

#[test]
fn arbitrary_frame_twist_preserves_radius_and_fixed_side() {
    let frame = Frame::new([10., 20., 30.], [1e300, 0., 0.], [0., 1e-300, 0.]).unwrap();
    let map = AxialMap::new(
        frame,
        0.,
        10.,
        AxialKind::Twist { radians: PI },
        Profile::Linear,
        0.5,
    )
    .unwrap();
    near(
        map.map_point([20., 22., 30.]).unwrap(),
        [20., 20., 32.],
        1e-12,
    );
    near(
        map.map_point([30., 22., 30.]).unwrap(),
        [30., 20., 32.],
        1e-12,
    );
    assert_eq!(map.map_point([5., 22., 30.]).unwrap(), [5., 22., 30.]);
    let mid = map.map_point([15., 22., 30.]).unwrap();
    let radial = (mid[1] - 20.).hypot(mid[2] - 30.);
    assert!((radial - 2.).abs() < 1e-12);
}

#[test]
fn taper_and_stretch_have_expected_endpoints_and_smooth_boundaries() {
    let taper = axial(
        AxialKind::Taper {
            start_scale: 1.,
            end_scale: 2.,
        },
        Profile::Smooth,
    );
    assert_eq!(taper.map_point([2., 3., -1.]).unwrap(), [2., 3., -1.]);
    near(taper.map_point([2., 3., 5.]).unwrap(), [3., 4.5, 5.], 1e-12);
    near(
        taper.map_point([2., 3., 11.]).unwrap(),
        [4., 6., 11.],
        1e-12,
    );
    let eps = 1e-5;
    let a = taper.map_point([2., 0., eps]).unwrap();
    let b = taper.map_point([2., 0., 10. - eps]).unwrap();
    assert!((a[0] - 2.).abs() < 1e-10);
    assert!((b[0] - 4.).abs() < 1e-10);

    let stretch = axial(AxialKind::Stretch { factor: 2. }, Profile::Smooth);
    for (z, expected) in [(-5., -5.), (0., 0.), (5., 10.), (10., 20.), (15., 25.)] {
        near(
            stretch.map_point([2., 3., z]).unwrap(),
            [2., 3., expected],
            1e-12,
        );
    }
    let a = stretch.map_point([0., 0., eps]).unwrap()[2];
    let b = stretch.map_point([0., 0., 10. - eps]).unwrap()[2];
    assert!((a - eps).abs() < 1e-9);
    assert!((b - (20. - eps)).abs() < 1e-9);
    let compression = axial(AxialKind::Stretch { factor: 0.2 }, Profile::Linear);
    near(
        compression.map_point([0., 0., 5.]).unwrap(),
        [0., 0., 1.],
        1e-12,
    );
}

#[test]
fn cage_interpolates_corners_and_supports_fixed_exterior() {
    let mut offsets = [[0.; 3]; 8];
    offsets[7] = [1., 0., 0.];
    let clamp = CageMap::new(
        Frame::world(),
        [0.; 3],
        [10.; 3],
        offsets,
        1.,
        CageBoundary::Clamp,
    )
    .unwrap();
    assert_eq!(clamp.map_point([0.; 3]).unwrap(), [0.; 3]);
    near(clamp.map_point([10.; 3]).unwrap(), [11., 10., 10.], 1e-12);
    near(clamp.map_point([5.; 3]).unwrap(), [5.125, 5., 5.], 1e-12);
    near(
        clamp.map_point([12., 10., 10.]).unwrap(),
        [13., 10., 10.],
        1e-12,
    );

    let fixed = CageMap::new(
        Frame::world(),
        [0.; 3],
        [10.; 3],
        [[0.1, 0., 0.]; 8],
        1.,
        CageBoundary::Fixed,
    )
    .unwrap();
    assert_eq!(fixed.map_point([-1., 5., 5.]).unwrap(), [-1., 5., 5.]);
    assert_eq!(fixed.map_point([0., 5., 5.]).unwrap(), [0., 5., 5.]);
    near(fixed.map_point([5.; 3]).unwrap(), [5.1, 5., 5.], 1e-12);
    let eps = 1e-5;
    assert!((fixed.map_point([eps, 5., 5.]).unwrap()[0] - eps).abs() < 1e-10);
}

#[test]
fn invalid_axes_intervals_and_foldovers_are_errors() {
    assert!(Frame::new([0.; 3], [0., 0., 1.], [0., 0., 2.]).is_err());
    assert!(Frame::new([0.; 3], [f64::NAN, 0., 0.], [1., 0., 0.]).is_err());
    let checked =
        |kind, profile, strength| AxialMap::new(Frame::world(), 0., 10., kind, profile, strength);
    assert!(checked(AxialKind::Bend { radians: TAU }, Profile::Linear, 1.).is_err());
    assert!(checked(AxialKind::Stretch { factor: 0.2 }, Profile::Smooth, 1.).is_err());
    assert!(checked(AxialKind::Twist { radians: PI }, Profile::Linear, f64::NAN).is_err());
    assert!(
        checked(
            AxialKind::Taper {
                start_scale: 1.,
                end_scale: -1.,
            },
            Profile::Linear,
            1.,
        )
        .is_err()
    );
    let bend = axial(AxialKind::Bend { radians: PI }, Profile::Linear);
    assert!(bend.map_point([4., 0., 5.]).is_err());
    assert!(bend.map_point([f64::INFINITY, 0., 5.]).is_err());
    assert!(
        AxialMap::new(
            Frame::world(),
            1.,
            1.,
            AxialKind::Twist { radians: 1. },
            Profile::Linear,
            1.,
        )
        .is_err()
    );

    // Squaring the offset would underflow, hiding an enormous local gradient.
    let mut tiny_offsets = [[0.; 3]; 8];
    tiny_offsets[1] = [1e-180, 0., 0.];
    assert!(
        CageMap::new(
            Frame::world(),
            [0.; 3],
            [1e-200, 1., 1.],
            tiny_offsets,
            1.,
            CageBoundary::Clamp,
        )
        .is_err()
    );

    let mut offsets = [[0.; 3]; 8];
    offsets[1] = [-20., 0., 0.];
    assert!(
        CageMap::new(
            Frame::world(),
            [0.; 3],
            [10.; 3],
            offsets,
            1.,
            CageBoundary::Clamp,
        )
        .is_err()
    );
}

#[test]
fn topology_precision_and_determinism_are_explicit() {
    let vertices = vec![[1., 0., 0.], [1., 1., 10.], [0., 0., 10.]];
    let mesh = Arc::new(Mesh {
        vertices: vertices.clone(),
        triangles: vec![[0, 1, 2]],
    });
    let source = Value::Mesh(mesh.clone());
    let twist = axial(AxialKind::Twist { radians: PI }, Profile::Smooth);
    let first = twist.apply(&source, &|| false).unwrap();
    assert_eq!(first, twist.apply(&source, &|| false).unwrap());
    let Value::Mesh(deformed) = first else {
        panic!("mesh expected");
    };
    assert_eq!(deformed.triangles, mesh.triangles);
    assert_ne!(deformed.vertices, vertices);
    assert_eq!(mesh.vertices, vertices);

    let points = vec![[1., 0., 0.], [1., 1., 5.], [1., 0., 10.]];
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), true).unwrap());
    let original = Arc::new(Curve {
        points,
        closed: true,
        geometry: Some(geometry),
    });
    let value = Value::Curve(original.clone());
    let zero = axial(AxialKind::Twist { radians: 0. }, Profile::Linear);
    let Value::Curve(unchanged) = zero.apply(&value, &|| false).unwrap() else {
        panic!("curve expected");
    };
    assert!(Arc::ptr_eq(&unchanged, &original));
    assert!(unchanged.geometry.is_some());
    let Value::Curve(changed) = twist.apply(&value, &|| false).unwrap() else {
        panic!("curve expected");
    };
    assert!(changed.closed);
    assert!(changed.geometry.is_none());
    assert_eq!(changed.points.len(), original.points.len());
    assert!(original.geometry.is_some());
}

#[test]
fn mesh_failures_and_cancellation_are_atomic() {
    let twist = axial(AxialKind::Twist { radians: PI }, Profile::Linear);
    let invalid = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[1., 0., 0.], [1., 1., 10.], [0., 0., 10.]],
        triangles: vec![[0, 1, 99]],
    }));
    assert!(twist.apply(&invalid, &|| false).is_err());
    let degenerate = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[1., 0., 0.], [1., 0., 5.], [1., 0., 10.]],
        triangles: vec![[0, 1, 2]],
    }));
    assert!(twist.apply(&degenerate, &|| false).is_err());
    let curve = Value::Curve(Arc::new(Curve {
        points: (0..1024).map(|i| [1., 0., f64::from(i) / 102.4]).collect(),
        closed: false,
        geometry: None,
    }));
    let original = curve.clone();
    let calls = Cell::new(0);
    assert!(
        twist
            .apply(&curve, &|| {
                calls.set(calls.get() + 1);
                calls.get() >= 3
            })
            .is_err()
    );
    assert!(calls.get() >= 3);
    assert_eq!(curve, original);
    assert!(twist.apply(&Value::Number(1.), &|| false).is_err());
}

#[test]
fn existing_graph_nodes_keep_legacy_ports_and_mesh_connectivity() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let mut ids = Vec::new();
    for (kind, key, parameter) in [
        (NodeKind::Twist, "angle", 45.),
        (NodeKind::Bend, "angle", 20.),
        (NodeKind::Taper, "factor", 0.75),
        (NodeKind::TaperScale, "top", 0.75),
    ] {
        let id = graph.add(kind, [0., 0.]).unwrap();
        graph.connect(source, id, "geometry").unwrap();
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert(key.into(), parameter);
        ids.push(id);
    }
    let mut evaluator = Evaluator::default();
    let evaluation = evaluator.evaluate(&graph, &|| false);
    let mesh = |id| {
        let tree = evaluation.outputs[&id].as_ref().unwrap();
        match &tree.branches.values().next().unwrap()[0] {
            Value::Mesh(m) => m.clone(),
            other => panic!("mesh expected: {other:?}"),
        }
    };
    let original = mesh(source);
    for id in ids {
        let deformed = mesh(id);
        assert_eq!(deformed.triangles, original.triangles);
        assert_ne!(deformed.vertices, original.vertices);
    }
}

#[test]
#[ignore = "manual release-mode timing; no wall-clock assertion"]
fn spatial_maps_100k_sample_benchmark() {
    let points: Vec<_> = (0..100_000)
        .map(|i| [0.25, 0.5, f64::from(i) / 10_000.])
        .collect();
    let cases = [
        axial(AxialKind::Bend { radians: FRAC_PI_2 }, Profile::Linear),
        axial(AxialKind::Twist { radians: TAU }, Profile::Smooth),
        axial(
            AxialKind::Taper {
                start_scale: 1.,
                end_scale: 0.5,
            },
            Profile::Smooth,
        ),
        axial(AxialKind::Stretch { factor: 2. }, Profile::Smooth),
    ];
    for map in cases {
        let start = std::time::Instant::now();
        let mut sum = 0.;
        for &p in &points {
            sum += std::hint::black_box(map.map_point(std::hint::black_box(p)).unwrap())[0];
        }
        println!("{map:?}: {:?}, checksum {sum}", start.elapsed());
        assert!(sum.is_finite());
    }
    let cage = CageMap::new(
        Frame::world(),
        [0.; 3],
        [10.; 3],
        [[0.1, 0., 0.]; 8],
        1.,
        CageBoundary::Fixed,
    )
    .unwrap();
    let start = std::time::Instant::now();
    let mut sum = 0.;
    for p in points {
        sum += std::hint::black_box(cage.map_point(std::hint::black_box(p)).unwrap())[0];
    }
    println!("cage: {:?}, checksum {sum}", start.elapsed());
    assert!(sum.is_finite());
}
