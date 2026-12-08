//! Independent analytic fixtures: do not calculate expected poses with the
//! assembly module under test. Angles use radians, distances model units.
use nodes::assembly::{
    Anchor, ContactStatus, Frame, Limits, Mate, MateKind, Motion, Part, Tolerance, analyze, contact,
    plan_placements,
};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{box_solid, nodes_topology};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};

const TOL: Tolerance = Tolerance {
    linear: 1e-7,
    angular: 1e-8,
};

fn frame(origin: Vec3, x: Vec3, z: Vec3) -> Frame {
    Frame::new(origin, x, z).unwrap()
}

fn origin() -> Frame {
    frame(Vec3::ZERO, Vec3::X, Vec3::Z)
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-7, "{actual} != {expected}");
}

fn vector_near(actual: Vec3, expected: Vec3) {
    near(actual.x, expected.x);
    near(actual.y, expected.y);
    near(actual.z, expected.z);
}

fn limit(min: f64, max: f64) -> Limits {
    Limits { min, max }
}

#[test]
fn bolt_axis_and_plate_seating_are_distinct_constraints() {
    let plate = origin();
    // Axis aligned, but 3 mm above its seating plane and a quarter turn.
    let bolt = frame(Vec3::new(0.0, 0.0, 3.0), Vec3::Y, Vec3::Z);
    let coaxial = MateKind::Concentric.residual(plate, bolt, TOL).unwrap();
    assert!(coaxial.satisfied);
    near(coaxial.linear, 0.0);

    let seated = MateKind::Revolute {
        limits: limit(-PI, PI),
    };
    let error = seated.residual(plate, bolt, TOL).unwrap();
    assert!(!error.satisfied);
    near(error.linear, 3.0);
    near(error.coordinate.unwrap(), FRAC_PI_2);

    // A known lateral offset of (3,4) is a radial error of 5, not 13.
    let displaced = frame(Vec3::new(3.0, 4.0, 12.0), Vec3::X, Vec3::Z);
    let error = MateKind::Concentric
        .residual(plate, displaced, TOL)
        .unwrap();
    near(error.linear, 5.0);
    assert!(!error.satisfied);
    let flipped = frame(Vec3::ZERO, Vec3::X, -Vec3::Z);
    near(
        MateKind::Concentric
            .residual(plate, flipped, TOL)
            .unwrap()
            .angular,
        PI,
    );
}

#[test]
fn plane_alignment_allows_in_plane_motion_and_explicit_opposition() {
    let mate = MateKind::Plane {
        offset: 2.0,
        opposed: true,
    };
    let actual = frame(Vec3::new(8.0, -4.0, 2.0), Vec3::Y, -Vec3::Z);
    assert!(mate.residual(origin(), actual, TOL).unwrap().satisfied);
    let wrong = frame(Vec3::new(8.0, -4.0, 2.5), Vec3::Y, Vec3::Z);
    let error = mate.residual(origin(), wrong, TOL).unwrap();
    near(error.linear, 0.5);
    near(error.angular, PI);
    assert!(!error.satisfied);

    let target = mate
        .target(
            origin(),
            Motion::Plane {
                u: 8.0,
                v: -4.0,
                radians: FRAC_PI_2,
            },
        )
        .unwrap();
    vector_near(target.origin(), actual.origin());
    vector_near(target.x(), Vec3::Y);
    vector_near(target.z(), -Vec3::Z);
    vector_near(target.y(), Vec3::X);
}

#[test]
fn hinge_signed_angles_boundaries_and_axis_error() {
    let hinge = MateKind::Revolute {
        limits: limit(-FRAC_PI_2, FRAC_PI_2),
    };
    let positive = frame(Vec3::ZERO, Vec3::Y, Vec3::Z);
    let negative = frame(Vec3::ZERO, -Vec3::Y, Vec3::Z);
    for (pose, expected) in [(positive, FRAC_PI_2), (negative, -FRAC_PI_2)] {
        let residual = hinge.residual(origin(), pose, TOL).unwrap();
        assert!(residual.satisfied);
        near(residual.coordinate.unwrap(), expected);
        near(residual.limit_error.unwrap(), 0.0);
    }
    let outside = frame(Vec3::ZERO, -Vec3::X, Vec3::Z);
    let residual = hinge.residual(origin(), outside, TOL).unwrap();
    assert!(!residual.satisfied);
    near(residual.limit_error.unwrap(), FRAC_PI_2);
    assert!(
        hinge
            .target(origin(), Motion::Revolute { radians: PI })
            .is_err()
    );

    let tilted = frame(Vec3::ZERO, Vec3::X, Vec3::Y);
    let residual = hinge.residual(origin(), tilted, TOL).unwrap();
    near(residual.angular, FRAC_PI_2);
    assert_eq!(residual.coordinate, None);
    assert!(!residual.satisfied);

    let seam_lock = MateKind::Revolute {
        limits: limit(-PI, -PI),
    };
    assert!(
        seam_lock
            .residual(origin(), outside, TOL)
            .unwrap()
            .satisfied
    );
}

#[test]
fn slider_preserves_orientation_and_reports_axial_and_lateral_error() {
    let slider = MateKind::Prismatic {
        limits: limit(-2.0, 10.0),
    };
    for distance in [-2.0, 0.0, 10.0] {
        let target = slider
            .target(origin(), Motion::Prismatic { distance })
            .unwrap();
        vector_near(target.origin(), Vec3::new(0.0, 0.0, distance));
        assert!(slider.residual(origin(), target, TOL).unwrap().satisfied);
    }
    let displaced = frame(Vec3::new(3.0, 4.0, 12.0), Vec3::Y, Vec3::Z);
    let error = slider.residual(origin(), displaced, TOL).unwrap();
    near(error.linear, 5.0);
    near(error.angular, FRAC_PI_2);
    near(error.coordinate.unwrap(), 12.0);
    near(error.limit_error.unwrap(), 2.0);
    assert!(!error.satisfied);
    assert!(
        slider
            .target(origin(), Motion::Prismatic { distance: 10.01 })
            .is_err()
    );
}

#[test]
fn fixed_residual_and_frame_validation_are_fail_closed() {
    let moved = frame(Vec3::new(1.0, 2.0, 2.0), Vec3::Y, Vec3::Z);
    let residual = MateKind::Fixed.residual(origin(), moved, TOL).unwrap();
    near(residual.linear, 3.0);
    near(residual.angular, FRAC_PI_2);
    assert!(!residual.satisfied);
    assert!(Frame::new(Vec3::ZERO, Vec3::X, Vec3::X).is_err());
    assert!(Frame::new(Vec3::ZERO, Vec3::X * 2.0, Vec3::Z).is_err());
    assert!(Frame::new(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::X, Vec3::Z).is_err());
    let invalid = MateKind::Prismatic {
        limits: limit(10.0, 0.0),
    };
    assert!(invalid.residual(origin(), origin(), TOL).is_err());
    assert!(
        MateKind::Fixed
            .target(origin(), Motion::Prismatic { distance: 0.0 })
            .is_err()
    );
    assert!(
        MateKind::Fixed
            .residual(
                origin(),
                origin(),
                Tolerance {
                    angular: f64::NAN,
                    ..TOL
                },
            )
            .is_err()
    );
}

fn part(object: u64, grounded: bool) -> Part {
    Part { object, grounded }
}

fn mate(parent: u64, child: u64, kind: MateKind) -> Mate<String> {
    Mate {
        parent: Anchor {
            object: parent,
            reference: format!("anchor-{parent}"),
        },
        child: Anchor {
            object: child,
            reference: format!("anchor-{child}"),
        },
        kind,
    }
}

fn resolve(anchor: &Anchor<String>) -> Result<Frame, String> {
    if anchor.reference != format!("anchor-{}", anchor.object) {
        return Err("persistent reference missing or ambiguous".into());
    }
    Ok(origin())
}

#[test]
fn forest_mobility_and_floating_roots_use_independent_counts() {
    let parts = [
        part(1, true),
        part(2, false),
        part(3, false),
        part(4, false),
        part(5, false),
        part(6, false),
        part(7, false),
    ];
    let mates = [
        mate(1, 2, MateKind::Concentric),
        mate(
            2,
            3,
            MateKind::Plane {
                offset: 0.0,
                opposed: false,
            },
        ),
        mate(
            3,
            4,
            MateKind::Revolute {
                limits: limit(-1.0, 1.0),
            },
        ),
        mate(
            4,
            5,
            MateKind::Prismatic {
                limits: limit(0.0, 10.0),
            },
        ),
        mate(5, 6, MateKind::Fixed),
    ];
    let report = analyze(&parts, &mates, TOL, resolve, &|| false).unwrap();
    // 2 coaxial + 3 planar + 1 revolute + 1 prismatic + 0 fixed + 6 free.
    assert_eq!(report.nominal_dof, 13);
    assert_eq!(report.floating_roots, vec![7]);
    assert!(report.current_satisfied);

    let locked = [mate(
        1,
        2,
        MateKind::Prismatic {
            limits: limit(0.0, 0.0),
        },
    )];
    let report = analyze(&parts[..2], &locked, TOL, resolve, &|| false).unwrap();
    assert_eq!(report.nominal_dof, 0);
    assert!(report.current_satisfied);
}

#[test]
fn unsupported_overconstraint_and_missing_ids_are_not_rank_results() {
    let grounded = [part(1, true), part(2, false), part(3, false)];
    let free = [part(1, false), part(2, false), part(3, false)];
    let duplicate = [
        mate(1, 2, MateKind::Fixed),
        mate(3, 2, MateKind::Concentric),
    ];
    assert!(analyze(&grounded, &duplicate, TOL, resolve, &|| false).is_err());
    let cycle = [
        mate(1, 2, MateKind::Fixed),
        mate(2, 3, MateKind::Fixed),
        mate(3, 1, MateKind::Fixed),
    ];
    assert!(analyze(&free, &cycle, TOL, resolve, &|| false).is_err());
    for bad in [
        mate(2, 1, MateKind::Fixed),
        mate(1, 1, MateKind::Fixed),
        mate(1, 9, MateKind::Fixed),
    ] {
        assert!(analyze(&grounded, &[bad], TOL, resolve, &|| false).is_err());
    }
    assert!(
        analyze(
            &[part(1, true), part(1, false)],
            &[] as &[Mate<String>],
            TOL,
            resolve,
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn record_roundtrip_and_deleted_reference_never_satisfy() {
    let parts = [part(1, true), part(2, false)];
    let mates = vec![mate(
        1,
        2,
        MateKind::Revolute {
            limits: limit(-0.5, 0.5),
        },
    )];
    let json = serde_json::to_string(&(parts, &mates)).unwrap();
    let (reloaded_parts, mut reloaded): ([Part; 2], Vec<Mate<String>>) =
        serde_json::from_str(&json).unwrap();
    assert_eq!(parts, reloaded_parts);
    assert_eq!(mates, reloaded);
    let before = analyze(&parts, &mates, TOL, resolve, &|| false).unwrap();
    let after = analyze(&reloaded_parts, &reloaded, TOL, resolve, &|| false).unwrap();
    assert_eq!(before, after);
    reloaded[0].child.reference = "deleted".into();
    let report = analyze(&parts, &reloaded, TOL, resolve, &|| false).unwrap();
    assert!(!report.current_satisfied);
    assert!(report.mates[0].residual.is_none());
    assert!(report.mates[0].error.is_some());
    let value = serde_json::to_value(&report).unwrap();
    assert_eq!(value["current_satisfied"], false);
    assert!(value["mates"][0]["residual"].is_null());
    assert!(analyze(&parts, &mates, TOL, resolve, &|| true).is_err());
}

#[test]
fn native_placement_maps_off_origin_local_anchor_without_editing_definition() {
    let body = box_solid(Vec3::ZERO, Vec3::new(2.0, 1.0, 1.0)).unwrap();
    let local = frame(Vec3::new(1.0, 0.0, 0.0), Vec3::X, Vec3::Z);
    let target = frame(Vec3::new(10.0, 20.0, 30.0), Vec3::Y, Vec3::Z);
    let matrix = target.placement_from(local).unwrap();
    // Independent transform: (x,y,z) -> (10-y,19+x,30+z).
    near(matrix[3][0], 10.0);
    near(matrix[3][1], 19.0);
    near(matrix[3][2], 30.0);
    let old_vertices = nodes_topology::vertices(&body, 64).unwrap();
    let placed = target.place(local, &body, &|| false).unwrap();
    let actual = nodes_topology::vertices(&placed, 64).unwrap();
    assert_eq!(actual.len(), 8);
    for p in old_vertices.iter().copied() {
        let expected = Vec3::new(10.0 - p.y, 19.0 + p.x, 30.0 + p.z);
        assert!(actual.iter().any(|q| q.dist(expected) < 1e-7));
    }
    assert_eq!(nodes_topology::vertices(&body, 64).unwrap(), old_vertices);
    assert!(target.place(local, &body, &|| true).is_err());
}

#[test]
fn native_contact_separated_touching_overlapping_and_contained_boxes() {
    let a = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let b = box_solid(Vec3::new(15.0, 2.0, 2.0), Vec3::new(20.0, 8.0, 8.0)).unwrap();
    let separated = contact(&a, &b, &|| false).unwrap();
    assert_eq!(separated.status, ContactStatus::NoContactReported);
    near(separated.clearance.unwrap().distance, 5.0);
    assert!(separated.contact_gap > 0.0);

    for min_x in [10.0, 9.0, 2.0] {
        let b = box_solid(
            Vec3::new(min_x, 2.0, 2.0),
            Vec3::new(min_x + 1.0, 8.0, 8.0),
        )
        .unwrap();
        let result = contact(&a, &b, &|| false).unwrap();
        assert_eq!(result.status, ContactStatus::ContactOrOverlap);
        assert!(result.clearance.is_none());
    }
    assert!(contact(&a, &b, &|| true).is_err());
}

#[test]
fn chained_hinge_slider_placement_plan_is_order_independent_and_atomic() {
    let parts = [part(1, true), part(2, false), part(3, false)];
    // Deliberately list the second joint first, and use different local
    // anchors on part 2 for each end of the two joints.
    let mut slider = mate(
        2,
        3,
        MateKind::Prismatic {
            limits: limit(0.0, 5.0),
        },
    );
    slider.parent.reference = "out".into();
    let hinge = mate(
        1,
        2,
        MateKind::Revolute {
            limits: limit(0.0, FRAC_PI_2),
        },
    );
    let local = |anchor: &Anchor<String>| {
        let p = match (anchor.object, anchor.reference.as_str()) {
            (1, "anchor-1") => Vec3::new(2.0, 0.0, 0.0),
            (2, "anchor-2") => Vec3::new(1.0, 0.0, 0.0),
            (2, "out") => Vec3::new(0.0, 3.0, 0.0),
            (3, "anchor-3") => Vec3::new(0.0, 0.0, 1.0),
            _ => return Err("reference missing".into()),
        };
        Frame::new(p, Vec3::X, Vec3::Z)
    };
    let root = frame(Vec3::new(10.0, 0.0, 0.0), Vec3::Y, Vec3::Z);
    let roots = BTreeMap::from([(1, root)]);
    let mut motions = BTreeMap::from([
        (2, Motion::Revolute { radians: FRAC_PI_2 }),
        (3, Motion::Prismatic { distance: 4.0 }),
    ]);
    let mates = [slider, hinge];
    let plan = plan_placements(&parts, &mates, &roots, &motions, local, &|| false).unwrap();
    assert_eq!(plan[&1], root);
    vector_near(plan[&2].origin(), Vec3::new(11.0, 2.0, 0.0));
    vector_near(plan[&2].x(), -Vec3::X);
    vector_near(plan[&3].origin(), Vec3::new(11.0, -1.0, 3.0));
    vector_near(plan[&3].x(), -Vec3::X);
    let resolved_world = |anchor: &Anchor<String>| {
        plan[&anchor.object].transform_frame(local(anchor)?)
    };
    let report = analyze(&parts, &mates, TOL, resolved_world, &|| false).unwrap();
    assert_eq!(report.nominal_dof, 2);
    assert!(report.current_satisfied);
    near(report.mates[0].residual.unwrap().coordinate.unwrap(), 4.0);
    near(report.mates[1].residual.unwrap().coordinate.unwrap(), FRAC_PI_2);

    let json = serde_json::to_string(&motions).unwrap();
    let roundtrip: BTreeMap<u64, Motion> = serde_json::from_str(&json).unwrap();
    assert_eq!(motions, roundtrip);
    motions.insert(3, Motion::Prismatic { distance: 6.0 });
    assert!(plan_placements(&parts, &mates, &roots, &motions, local, &|| false).is_err());
    assert_eq!(roots, BTreeMap::from([(1, root)]));
    motions.remove(&3);
    assert!(plan_placements(&parts, &mates, &roots, &motions, local, &|| false).is_err());
    assert!(plan_placements(&parts, &mates, &roots, &roundtrip, local, &|| true).is_err());
}
