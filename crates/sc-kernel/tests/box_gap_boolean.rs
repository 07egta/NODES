use solidcraft_geom::Vec3;
use solidcraft_kernel::{Body, BoolOp, Result, boolean, box_solid, measure_mass};

fn cube(origin: Vec3) -> Result<Body> {
    box_solid(origin, origin + Vec3::new(10., 10., 10.))
}

#[test]
fn clear_cube_gap_preserves_cut_identity_and_both_operands_in_history() -> Result<()> {
    for origin in [Vec3::ZERO, Vec3::new(100_000., -100_000., 80_000.)] {
        let a = cube(origin)?;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let b = cube(origin + axis * 12.)?;
            for (target, tool) in [(&a, &b), (&b, &a)] {
                let cut = boolean(target, tool, BoolOp::Cut)?.expect("disjoint cut keeps target");
                assert_eq!(cut.solid_id(), target.solid_id());
                assert_eq!((cut.shell_count(), cut.face_count(), cut.edge_count()), (1, 6, 12));
                assert!((measure_mass(&cut)?.volume - 1000.).abs() < 1e-7);
                let history = cut.history().expect("the target retains provenance");
                assert_eq!((history.operands, history.faces.len(), history.edges.len()), (2, 6, 12));
                assert!(boolean(target, tool, BoolOp::Intersect)?.is_none());
            }
        }
    }
    Ok(())
}

#[test]
fn touching_and_overlapping_boxes_keep_original_boolean_semantics() -> Result<()> {
    let a = cube(Vec3::ZERO)?;
    let touching = cube(Vec3::X * 10.)?;
    let b = cube(Vec3::X * 5.)?;
    assert!(boolean(&a, &touching, BoolOp::Intersect)?.is_none());
    let cut = boolean(&a, &b, BoolOp::Cut)?.expect("partial cut has material");
    let intersection = boolean(&a, &b, BoolOp::Intersect)?.expect("overlap has material");
    assert!((measure_mass(&cut)?.volume - 500.).abs() < 1e-7);
    assert!((measure_mass(&intersection)?.volume - 500.).abs() < 1e-7);
    Ok(())
}
