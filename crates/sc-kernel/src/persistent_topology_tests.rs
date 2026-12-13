use super::*;
use crate::history::{EdgeProv, FaceProv};

#[test]
fn exact_merge_aliases_and_sticky_split_ambiguity() -> Result<()> {
    let a = Entity::Face(0);
    let b = Entity::Face(1);
    let origin = |face| FaceOrigin::Face { operand: 0, face };
    let history = History {
        operands: 1,
        faces: vec![FaceProv { origins: vec![origin(1), origin(0), origin(0)], change: Change::Merged }],
        edges: vec![EdgeProv { faces: vec![0], origins: vec![] }],
    };
    let links = history_links(&history)?;
    assert_eq!(links.resolve(a), Resolution::Merged(a));
    assert_eq!(links.resolve(b), Resolution::Merged(a));
    assert!(links.resolve(a).require_unique().is_err());
    assert!(links.resolve(b).require_unique().is_err());
    assert_eq!(links.resolve(Entity::Face(2)), Resolution::Deleted);
    assert_eq!(links.carry(&Resolution::Ambiguous(vec![a, b])), Resolution::Ambiguous(vec![a]));
    assert_eq!(links.carry(&Resolution::Deleted), Resolution::Deleted);
    assert_eq!(links.carry(&Resolution::Unverified), Resolution::Unverified);
    Ok(())
}

#[test]
fn real_glue_reports_merge_until_explicit_reselection() -> Result<()> {
    use solidcraft_geom::Vec3;

    let a = crate::box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0))?;
    let b = crate::box_solid(Vec3::new(10.0, 0.0, 0.0), Vec3::new(20.0, 10.0, 10.0))?;
    let start = SnapshotId { object: 1, revision: 1 };
    let mut tracked = TrackedBody::new(start, a)?;
    let names = (0..6).map(|i| tracked.capture(start, Entity::Face(i))).collect::<Result<Vec<_>>>()?;
    let edited = tracked.edit(2, &[&b], |body, tools| crate::coplanar::glue(body, tools[0]).ok_or_else(|| invalid("test glue"))?)?;
    // Two coplanar boxes share one end face: four merged side faces, one
    // surviving end face, and one removed shared face of the first box.
    let mut merged = Vec::new();
    let mut kept = 0;
    let mut deleted = 0;
    for name in names {
        match edited.resolve(name) {
            Resolution::Merged(entity) => {
                assert!(edited.resolve_for_edit(edited.snapshot(), name).is_err());
                merged.push((name, entity));
            }
            Resolution::Resolved(_) => kept += 1,
            Resolution::Deleted => deleted += 1,
            other => return Err(invalid(&format!("unexpected glue resolution {other:?}"))),
        }
    }
    assert_eq!((merged.len(), kept, deleted), (4, 1, 1));
    let mut next = edited.edit(3, &[], |body, _| Ok(body.clone()))?;
    for (old, entity) in merged {
        assert_eq!(next.resolve(old), Resolution::Merged(entity));
        let picked = next.capture(next.snapshot(), entity)?;
        assert_ne!(old, picked);
        assert_eq!(next.resolve_for_edit(next.snapshot(), picked)?, entity);
        assert!(next.resolve_for_edit(next.snapshot(), old).is_err());
    }
    Ok(())
}

#[test]
fn returned_operand_cannot_reuse_its_older_history() -> Result<()> {
    use solidcraft_geom::Vec3;

    let a = crate::box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0))?;
    let b = crate::box_solid(Vec3::new(20.0, 0.0, 0.0), Vec3::new(30.0, 10.0, 10.0))?;
    let mut old_history = History::identity(&b);
    old_history.operands = 2;
    let tool = b.clone().with_history(old_history, &[&b, &a])?;
    let start = SnapshotId { object: 1, revision: 1 };
    let mut tracked = TrackedBody::new(start, a)?;
    let face = tracked.capture(start, Entity::Face(0))?;
    let edge = tracked.capture(start, Entity::Edge(0))?;
    // Counts match the new operands but this is the tool's pre-existing history.
    let edited = tracked.edit(2, &[&tool], |_, tools| Ok(tools[0].clone()))?;
    assert_eq!(edited.resolve(face), Resolution::Unverified);
    assert_eq!(edited.resolve(edge), Resolution::Unverified);
    Ok(())
}

#[test]
fn edge_merge_distinguishes_duplicate_and_distinct_predecessors() -> Result<()> {
    let origin = |operand, edge| EdgeOrigin::Edge { operand, edge };
    let history = History {
        operands: 2,
        faces: vec![],
        edges: vec![
            EdgeProv { faces: vec![], origins: vec![origin(0, 0), origin(0, 0)] },
            EdgeProv { faces: vec![], origins: vec![origin(0, 1), origin(1, 1)] },
        ],
    };
    let links = history_links(&history)?;
    assert_eq!(links.resolve(Entity::Edge(0)), Resolution::Resolved(Entity::Edge(0)));
    assert_eq!(links.resolve(Entity::Edge(1)), Resolution::Merged(Entity::Edge(1)));
    assert!(links.resolve(Entity::Edge(1)).require_unique().is_err());
    Ok(())
}
