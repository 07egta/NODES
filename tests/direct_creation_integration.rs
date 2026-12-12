use nodes::cad_scene::CadMetadata;
use nodes::direct_creation_input::{PointInput, PrimitiveInput};
use nodes::kernel_ops;
use nodes::model::{DataType, Graph, Value};
use nodes::persistence::{self, History, Project};
use nodes::work_plane::WorkPlane;

fn num(s: &str) -> PointInput {
    PointInput::numeric(s).unwrap()
}

fn frame() -> WorkPlane {
    WorkPlane::from_axes([10., 20., 30.], [0., 1., 0.], [0., 0., 1.]).unwrap()
}

fn close(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-8, "{actual:?} != {expected:?}");
    }
}

#[test]
fn absolute_local_world_picked_and_relative_share_one_coordinate_path() {
    let plane = frame();
    let reference = Some([10., 22., 33.]);
    for input in [
        num("2,3"),
        num("w10,22,33"),
        num("r0,0,0"),
        PointInput::Picked([10., 22., 33.]),
    ] {
        let prepared = PrimitiveInput::Point(input)
            .prepare(plane, reference, &|| false)
            .unwrap();
        assert_eq!(prepared.preview(), &Value::Point([10., 22., 33.]));
        assert_eq!(prepared.into_value(), Value::Point([10., 22., 33.]));
    }

    let prepared = PrimitiveInput::Line([num("2,3"), num("@3,4")])
        .prepare(plane, None, &|| false)
        .unwrap();
    let Value::Curve(c) = prepared.preview() else {
        panic!("expected native curve");
    };
    let g = c.geometry.as_ref().unwrap();
    close(g.point(0.).unwrap(), [10., 22., 33.]);
    close(g.point(1.).unwrap(), [10., 25., 37.]);
    assert!((g.length_value(&|| false).unwrap() - 5.).abs() < 1e-8);

    let prepared = PrimitiveInput::Polyline {
        points: vec![num("0,0"), num("r3,0"), num("rw0,0,4")],
        closed: false,
    }
    .prepare(plane, None, &|| false)
    .unwrap();
    let Value::Curve(c) = prepared.into_value() else {
        panic!("expected native polyline");
    };
    let g = c.geometry.as_ref().unwrap();
    close(g.point(0.).unwrap(), [10., 20., 30.]);
    close(g.point(1.).unwrap(), [10., 23., 34.]);
    assert!((g.length_value(&|| false).unwrap() - 7.).abs() < 1e-8);
}

#[test]
fn oriented_shapes_use_the_same_plane_as_coordinate_entry() {
    let plane = frame();
    let request = PrimitiveInput::Arc {
        center: num("2,3"),
        radius: 2.,
        start_deg: 0.,
        sweep_deg: -90.,
    };
    let prepared = request.prepare(plane, None, &|| false).unwrap();
    let Value::Curve(c) = prepared.into_value() else {
        panic!("expected native arc");
    };
    let g = c.geometry.as_ref().unwrap();
    close(g.point(0.).unwrap(), [10., 24., 33.]);
    close(g.point(1.).unwrap(), [10., 22., 31.]);

    let prepared = PrimitiveInput::PlaneSurface {
        corner: num("2,3"),
        width: 3.,
        depth: 4.,
    }
    .prepare(plane, None, &|| false)
    .unwrap();
    let Value::Surface(s) = prepared.into_value() else {
        panic!("expected bounded plane surface");
    };
    close(
        s.geometry().evaluate(0., 0.).unwrap().point,
        [10., 22., 33.],
    );
    close(
        s.geometry().evaluate(1., 1.).unwrap().point,
        [10., 25., 37.],
    );

    let prepared = PrimitiveInput::Box {
        corner: num("2,3"),
        width: 3.,
        depth: 4.,
        height: 5.,
    }
    .prepare(plane, None, &|| false)
    .unwrap();
    let Value::Brep(b) = prepared.preview() else {
        panic!("expected native box");
    };
    assert!(b.native_is_closed());
    let mass = kernel_ops::mass_properties(b, &|| false).unwrap();
    assert!((mass.volume - 60.).abs() < 1e-6);
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in &b.preview().vertices {
        for i in 0..3 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    close(min, [10., 22., 33.]);
    close(max, [15., 25., 37.]);
}

#[test]
fn remaining_primitives_use_existing_exact_types() {
    let plane = frame();
    let origin = num("0,0");
    let cases = [
        (
            PrimitiveInput::Rectangle {
                corner: origin,
                width: 3.,
                depth: 4.,
            },
            DataType::Curve,
        ),
        (
            PrimitiveInput::Circle {
                center: origin,
                radius: 2.,
            },
            DataType::Curve,
        ),
        (
            PrimitiveInput::ArcThreePoints([num("2,0"), num("0,2"), num("-2,0")]),
            DataType::Curve,
        ),
        (
            PrimitiveInput::Spline {
                points: vec![origin, num("1,2"), num("3,0")],
                degree: 2,
            },
            DataType::Curve,
        ),
        (
            PrimitiveInput::BilinearSurface([origin, num("0,4"), num("3,0"), num("3,4,1")]),
            DataType::Surface,
        ),
        (
            PrimitiveInput::Sphere {
                center: origin,
                radius: 2.,
            },
            DataType::Brep,
        ),
        (
            PrimitiveInput::Cylinder {
                base: origin,
                radius: 2.,
                height: 4.,
            },
            DataType::Brep,
        ),
        (
            PrimitiveInput::Cone {
                base: origin,
                radius: 2.,
                height: 4.,
            },
            DataType::Brep,
        ),
    ];
    for (request, kind) in cases {
        let prepared = request.prepare(plane, None, &|| false).unwrap();
        assert_eq!(prepared.preview().kind(), kind);
        if let Value::Brep(body) = prepared.preview() {
            assert!(!body.body().is_mesh());
            assert!(body.native_is_closed());
        }
    }
}

#[test]
fn preview_confirmation_undo_redo_and_normal_copy_use_independent_scene() {
    let mut project = Project::new("直接作図", Graph::default());
    let mut history = History::default();
    let metadata = CadMetadata {
        name: "曲線".into(),
        layer: "部品/基準".into(),
        ..CadMetadata::default()
    };
    let prepared = PrimitiveInput::Line([num("0,0"), num("@3,4")])
        .prepare(frame(), None, &|| false)
        .unwrap();
    assert!(project.graph.nodes.is_empty());
    assert!(project.cad_scene.objects().is_empty());
    let Value::Curve(preview) = prepared.preview() else {
        panic!("expected native curve");
    };
    let preview = std::sync::Arc::clone(preview);
    let value = prepared.into_value();
    let Value::Curve(committed) = &value else {
        panic!("expected native curve");
    };
    assert!(std::sync::Arc::ptr_eq(&preview, committed));
    history.checkpoint(&project);
    let id = project
        .cad_insert(&value, metadata.clone(), &|| false)
        .unwrap();
    assert!(project.graph.nodes.is_empty());
    assert_eq!(project.cad_scene.objects().len(), 1);
    assert!(history.undo(&mut project));
    assert!(project.cad_scene.objects().is_empty());
    assert!(history.redo(&mut project));
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let reopened = persistence::decode_project(&bytes).unwrap();
    let object = reopened.cad_scene.get(id).unwrap();
    assert_eq!(object.metadata(), &metadata);
    let Value::Curve(reloaded) = object.local_value(&|| false).unwrap() else {
        panic!("expected native curve");
    };
    assert_eq!(reloaded.geometry, preview.geometry);
    assert!(reopened.graph.nodes.is_empty());
}

#[test]
fn invalid_or_cancelled_preview_does_not_change_scene() {
    let mut project = Project::new("CAD", Graph::default());
    let before = project.clone();
    assert!(PointInput::numeric("NaN,0").is_err());
    for request in [
        PrimitiveInput::Point(num("@1,2")),
        PrimitiveInput::Point(PointInput::Picked([f64::INFINITY, 0., 0.])),
        PrimitiveInput::Line([num("0,0"), num("r0,0")]),
        PrimitiveInput::Circle {
            center: num("0,0"),
            radius: 0.,
        },
    ] {
        assert!(request.prepare(frame(), None, &|| false).is_err());
    }
    assert!(
        PrimitiveInput::Point(num("0,0"))
            .prepare(frame(), None, &|| true)
            .is_err()
    );
    let prepared = PrimitiveInput::Point(num("0,0"))
        .prepare(frame(), None, &|| false)
        .unwrap();
    let metadata = CadMetadata {
        layer: String::new(),
        ..CadMetadata::default()
    };
    assert!(
        project
            .cad_insert(prepared.preview(), metadata, &|| false)
            .is_err()
    );
    assert_eq!(project, before);
}
