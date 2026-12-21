use nodes::gh_box_analysis::{
    AxisDomain, BOX_CORNERS_PORTS, BOX_PROPERTIES_PORTS, BoxInput, BoxSample, BoxTree,
    DECONSTRUCT_BOX_PORTS, EVALUATE_BOX_PORTS, OutputType, box_corners, box_properties,
    deconstruct_boxes, evaluate_boxes,
};
use solidcraft_geom::{Plane, Vec3};
use std::collections::BTreeMap;

fn domain(start: f64, end: f64) -> AxisDomain {
    AxisDomain { start, end }
}

fn one<T>(value: T) -> BoxTree<T> {
    BTreeMap::from([(vec![0], vec![value])])
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn rotated() -> BoxInput {
    // Local X = world Y, local Y = world Z, local Z = world X.
    BoxInput {
        plane: Plane {
            origin: v(10., 20., 30.),
            x: Vec3::Y,
            y: Vec3::Z,
        },
        x: domain(-2., 3.),
        y: domain(-4., -1.),
        z: domain(1., 7.),
    }
}

#[test]
fn public_signatures_are_ordered_and_typed() {
    use OutputType::{Boolean, Domain, Integer, Number, Plane, Point, Vector};
    assert_eq!(
        DECONSTRUCT_BOX_PORTS.map(|p| (p.nickname, p.kind)),
        [("P", Plane), ("X", Domain), ("Y", Domain), ("Z", Domain)]
    );
    assert_eq!(
        BOX_CORNERS_PORTS.map(|p| (p.nickname, p.kind)),
        [
            ("A", Point),
            ("B", Point),
            ("C", Point),
            ("D", Point),
            ("E", Point),
            ("F", Point),
            ("G", Point),
            ("H", Point),
        ]
    );
    assert_eq!(
        BOX_PROPERTIES_PORTS.map(|p| (p.nickname, p.kind)),
        [
            ("C", Point),
            ("D", Vector),
            ("A", Number),
            ("V", Number),
            ("d", Integer),
        ]
    );
    assert_eq!(
        EVALUATE_BOX_PORTS.map(|p| (p.nickname, p.kind)),
        [("Pl", Plane), ("Pt", Point), ("I", Boolean)]
    );
}

#[test]
fn deconstruct_preserves_the_original_frame_and_signed_domains() {
    let result = deconstruct_boxes(&one(rotated())).unwrap();
    assert_eq!(
        result.plane[&vec![0]],
        [Plane {
            origin: v(10., 20., 30.),
            x: v(0., 1., 0.),
            y: v(0., 0., 1.),
        }]
    );
    assert_eq!(result.x[&vec![0]], [domain(-2., 3.)]);
    assert_eq!(result.y[&vec![0]], [domain(-4., -1.)]);
    assert_eq!(result.z[&vec![0]], [domain(1., 7.)]);
}

#[test]
fn rotated_box_has_eight_independent_world_point_outputs() {
    let result = box_corners(&one(rotated())).unwrap();
    let expected = [
        v(11., 18., 26.),
        v(11., 23., 26.),
        v(11., 23., 29.),
        v(11., 18., 29.),
        v(17., 18., 26.),
        v(17., 23., 26.),
        v(17., 23., 29.),
        v(17., 18., 29.),
    ];
    for (port, point) in result.ports.iter().zip(expected) {
        assert_eq!(*port, one(point));
    }
}

#[test]
fn flipped_axes_do_not_relabel_corners_in_world_order() {
    let b = BoxInput {
        plane: Plane {
            origin: v(1., 2., 3.),
            x: -Vec3::X,
            y: Vec3::Y,
        },
        x: domain(-3., -1.),
        y: domain(0., 4.),
        z: domain(-2., 1.),
    };
    let expected = [
        v(4., 2., 5.),
        v(2., 2., 5.),
        v(2., 6., 5.),
        v(4., 6., 5.),
        v(4., 2., 2.),
        v(2., 2., 2.),
        v(2., 6., 2.),
        v(4., 6., 2.),
    ];
    let result = box_corners(&one(b)).unwrap();
    for (port, point) in result.ports.iter().zip(expected) {
        assert_eq!(*port, one(point));
    }
    assert_eq!(deconstruct_boxes(&one(b)).unwrap().plane, one(b.plane));
}

#[test]
fn analytic_properties_and_uvw_extrapolation() {
    let b = rotated();
    let p = box_properties(&one(b)).unwrap();
    assert_eq!(p.center, one(v(14., 20.5, 27.5)));
    assert_eq!(p.diagonal, one(v(6., 5., 3.)));
    assert_eq!(p.area, one(126.));
    assert_eq!(p.volume, one(90.));
    assert_eq!(p.degeneracy, one(0));
    let result = evaluate_boxes(&BTreeMap::from([(
        vec![3, 7],
        vec![
            BoxSample {
                box_input: b,
                uvw: [0., 1., 0.5],
            },
            BoxSample {
                box_input: b,
                uvw: [2., 0., 0.],
            },
        ],
    )]))
    .unwrap();
    assert_eq!(
        result.point[&vec![3, 7]],
        [v(14., 18., 29.), v(11., 28., 26.)]
    );
    assert_eq!(result.include[&vec![3, 7]], [true, false]);
    assert_eq!(
        result.plane[&vec![3, 7]],
        [
            Plane {
                origin: v(14., 18., 29.),
                x: Vec3::Y,
                y: Vec3::Z,
            },
            Plane {
                origin: v(11., 28., 26.),
                x: Vec3::Y,
                y: Vec3::Z,
            },
        ]
    );
}

#[test]
fn flat_line_and_point_boxes_keep_duplicate_corner_slots() {
    let flat = BoxInput {
        plane: Plane::XY,
        x: domain(1., 3.),
        y: domain(2., 5.),
        z: domain(7., 7.),
    };
    let line = BoxInput {
        y: domain(2., 2.),
        ..flat
    };
    let point = BoxInput {
        x: domain(1., 1.),
        ..line
    };
    let expected = [
        [
            v(1., 2., 7.),
            v(3., 2., 7.),
            v(3., 5., 7.),
            v(1., 5., 7.),
            v(1., 2., 7.),
            v(3., 2., 7.),
            v(3., 5., 7.),
            v(1., 5., 7.),
        ],
        [
            v(1., 2., 7.),
            v(3., 2., 7.),
            v(3., 2., 7.),
            v(1., 2., 7.),
            v(1., 2., 7.),
            v(3., 2., 7.),
            v(3., 2., 7.),
            v(1., 2., 7.),
        ],
        [v(1., 2., 7.); 8],
    ];
    let tree = BTreeMap::from([(vec![2], vec![flat, line, point])]);
    let result = box_corners(&tree).unwrap();
    for (i, port) in result.ports.iter().enumerate() {
        assert_eq!(
            port[&vec![2]],
            [expected[0][i], expected[1][i], expected[2][i]]
        );
    }
    let p = box_properties(&tree).unwrap();
    assert_eq!(p.degeneracy[&vec![2]], [1, 2, 3]);
    assert_eq!(p.area[&vec![2]], [12., 0., 0.]);
    assert_eq!(p.volume[&vec![2]], [0., 0., 0.]);
    assert_eq!(
        deconstruct_boxes(&tree).unwrap().z[&vec![2]],
        [domain(7., 7.); 3]
    );
}

#[test]
fn sparse_branches_empty_branches_and_item_order_survive_on_every_port() {
    let b = rotated();
    let other = BoxInput {
        plane: Plane::XY,
        x: domain(0., 1.),
        y: domain(0., 2.),
        z: domain(0., 3.),
    };
    let input = BTreeMap::from([
        (vec![1, 4], vec![other, b]),
        (vec![9], vec![]),
        (vec![12, 0, 8], vec![b]),
    ]);
    let result = box_corners(&input).unwrap();
    let world = [
        v(0., 0., 0.),
        v(1., 0., 0.),
        v(1., 2., 0.),
        v(0., 2., 0.),
        v(0., 0., 3.),
        v(1., 0., 3.),
        v(1., 2., 3.),
        v(0., 2., 3.),
    ];
    let rotated_expected = [
        v(11., 18., 26.),
        v(11., 23., 26.),
        v(11., 23., 29.),
        v(11., 18., 29.),
        v(17., 18., 26.),
        v(17., 23., 26.),
        v(17., 23., 29.),
        v(17., 18., 29.),
    ];
    for (i, port) in result.ports.iter().enumerate() {
        assert_eq!(
            *port,
            BTreeMap::from([
                (vec![1, 4], vec![world[i], rotated_expected[i]]),
                (vec![9], vec![]),
                (vec![12, 0, 8], vec![rotated_expected[i]]),
            ])
        );
    }
    let parts = deconstruct_boxes(&input).unwrap();
    assert_eq!(parts.plane[&vec![1, 4]], [Plane::XY, b.plane]);
    assert_eq!(parts.x[&vec![1, 4]], [domain(0., 1.), domain(-2., 3.)]);
    assert_eq!(parts.y[&vec![1, 4]], [domain(0., 2.), domain(-4., -1.)]);
    assert_eq!(parts.z[&vec![1, 4]], [domain(0., 3.), domain(1., 7.)]);
    assert!(parts.plane[&vec![9]].is_empty());
    for port in [&parts.x, &parts.y, &parts.z] {
        assert_eq!(
            port.keys().collect::<Vec<_>>(),
            input.keys().collect::<Vec<_>>()
        );
        assert!(port[&vec![9]].is_empty());
        assert_eq!(port[&vec![12, 0, 8]].len(), 1);
    }
    let empty = BoxTree::new();
    assert!(
        box_corners(&empty)
            .unwrap()
            .ports
            .iter()
            .all(BTreeMap::is_empty)
    );
    assert!(deconstruct_boxes(&empty).unwrap().plane.is_empty());
}

#[test]
fn invalid_planes_decreasing_domains_nonfinite_values_and_paths_fail() {
    let b = rotated();
    for bad in [
        BoxInput {
            x: domain(3., -2.),
            ..b
        },
        BoxInput {
            y: domain(f64::NAN, 0.),
            ..b
        },
        BoxInput {
            z: domain(0., f64::INFINITY),
            ..b
        },
        BoxInput {
            plane: Plane {
                x: Vec3::ZERO,
                ..b.plane
            },
            ..b
        },
        BoxInput {
            plane: Plane {
                y: b.plane.x,
                ..b.plane
            },
            ..b
        },
    ] {
        let input = BTreeMap::from([(vec![5, 9], vec![b, bad])]);
        assert!(box_corners(&input).unwrap_err().contains("{5;9}[1]"));
        assert!(deconstruct_boxes(&input).is_err());
        assert!(box_properties(&input).is_err());
    }
    assert!(box_corners(&BTreeMap::from([(vec![], vec![b])])).is_err());
    assert!(
        evaluate_boxes(&one(BoxSample {
            box_input: b,
            uvw: [f64::NAN, 0., 0.],
        }))
        .is_err()
    );
    let overflow = BoxInput {
        plane: Plane {
            origin: v(f64::MAX, 0., 0.),
            ..Plane::XY
        },
        x: domain(0., f64::MAX),
        ..b
    };
    assert!(box_corners(&one(overflow)).is_err());
}

#[test]
fn existing_box_generator_is_still_a_mesh_node() {
    use nodes::model::{DataType, NodeKind};
    assert_eq!(NodeKind::Box.spec().output, DataType::Mesh);
}

#[test]
fn oblique_frame_and_limits_are_independently_checked() {
    let b = BoxInput {
        plane: Plane {
            origin: v(10., 20., 30.),
            x: v(0.6, 0.8, 0.),
            y: v(-0.8, 0.6, 0.),
        },
        x: domain(-5., 0.),
        y: domain(0., 10.),
        z: domain(-2., 1.),
    };
    let expected = [
        v(7., 16., 28.),
        v(10., 20., 28.),
        v(2., 26., 28.),
        v(-1., 22., 28.),
        v(7., 16., 31.),
        v(10., 20., 31.),
        v(2., 26., 31.),
        v(-1., 22., 31.),
    ];
    let result = box_corners(&one(b)).unwrap();
    for (port, point) in result.ports.iter().zip(expected) {
        assert!(port[&vec![0]][0].dist(point) < 1e-12);
    }
    assert_eq!(deconstruct_boxes(&one(b)).unwrap().plane, one(b.plane));
    let too_many = BTreeMap::from([(vec![0], vec![b; nodes::model::MAX_ITEMS + 1])]);
    assert!(box_corners(&too_many).unwrap_err().contains("item limit"));
}
