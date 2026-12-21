use solidcraft_kernel::history::FaceOrigin;
use solidcraft_kernel::persistent_topology::{
    Entity, MAX_ENTITIES, Reference, Resolution, RetiredObject, SnapshotId, TrackedBody,
};
use solidcraft_kernel::{
    Body, BoolOp, FaceSource, KernelError, Result, SplitTool, boolean, box_solid, fillet,
    split_faces_with_map,
};
use std::collections::BTreeSet;

fn invalid(message: &str) -> KernelError {
    KernelError::Invalid(message.into())
}
use solidcraft_geom::{Plane, Vec3};

const START: SnapshotId = SnapshotId {
    object: 19,
    revision: 1,
};

fn cube() -> Result<Body> {
    box_solid(Vec3::ZERO, Vec3::new(40.0, 30.0, 20.0))
}

fn certified_box(size: Vec3, producer: u64) -> Result<Body> {
    box_solid(Vec3::ZERO, size)?.with_box_certificate(producer)
}

fn top(body: &Body) -> Result<usize> {
    body.face_sources()
        .and_then(|sources| {
            sources.iter().position(|source| {
                matches!(
                    source,
                    Some(FaceSource::Box {
                        axis: 2,
                        high: true,
                        ..
                    })
                )
            })
        })
        .ok_or_else(|| invalid("test box top absent"))
}

fn vertex_at(body: &Body, point: Vec3) -> Result<usize> {
    solidcraft_kernel::nodes_topology::vertices(body, MAX_ENTITIES)?
        .iter()
        .position(|p| *p == point)
        .ok_or_else(|| invalid("test vertex absent"))
}

fn edge_at(body: &Body, point: Vec3) -> Result<usize> {
    body.nearest_edge(point, 0.05)?
        .map(|(index, _)| index)
        .ok_or_else(|| invalid("test edge absent"))
}

#[test]
fn dimension_edit_preserves_all_box_roles_and_stable_names() -> Result<()> {
    let old = certified_box(Vec3::new(40.0, 30.0, 20.0), 71)?;
    let face = top(&old)?;
    let edge = edge_at(&old, Vec3::new(20.0, 30.0, 20.0))?;
    let vertex = vertex_at(&old, Vec3::new(40.0, 30.0, 20.0))?;
    let mut tracked = TrackedBody::new(START, old)?;
    let face_name = tracked.capture(START, Entity::Face(face))?;
    let edge_name = tracked.capture(START, Entity::Edge(edge))?;
    let vertex_name = tracked.capture(START, Entity::Vertex(vertex))?;
    let object_name = tracked.capture(START, Entity::Object)?;

    // Capture every entity, not just the example pick.
    let mut all = Vec::new();
    for (count, kind) in [
        (6, Entity::Face as fn(usize) -> Entity),
        (12, Entity::Edge),
        (8, Entity::Vertex),
    ] {
        for index in 0..count {
            all.push(tracked.capture(START, kind(index))?);
        }
    }
    let rebuilt = certified_box(Vec3::new(55.0, 45.0, 35.0), 71)?;
    let expected_face = Entity::Face(top(&rebuilt)?);
    let expected_edge = Entity::Edge(edge_at(&rebuilt, Vec3::new(27.5, 45.0, 35.0))?);
    let expected_vertex = Entity::Vertex(vertex_at(&rebuilt, Vec3::new(55.0, 45.0, 35.0))?);
    let mut edited = tracked.regenerate_box(2, rebuilt)?;
    assert_eq!(
        edited.resolve(face_name),
        Resolution::Resolved(expected_face)
    );
    assert_eq!(
        edited.resolve(edge_name),
        Resolution::Resolved(expected_edge)
    );
    assert_eq!(
        edited.resolve(vertex_name),
        Resolution::Resolved(expected_vertex)
    );
    assert_eq!(
        edited.resolve(object_name),
        Resolution::Resolved(Entity::Object)
    );
    let mut targets = BTreeSet::new();
    for name in all {
        let entity = edited.resolve(name).require_unique()?;
        assert!(targets.insert(entity));
        assert_eq!(edited.capture(edited.snapshot(), entity)?, name);
    }
    assert_eq!(targets.len(), 26);
    assert!(edited.capture(START, expected_face).is_err());
    assert!(edited.resolve_for_edit(START, face_name).is_err());
    assert_eq!(
        edited.resolve_for_edit(edited.snapshot(), face_name)?,
        expected_face
    );
    assert!(
        tracked
            .regenerate_box(1, certified_box(Vec3::new(55.0, 45.0, 35.0), 71)?)
            .is_err()
    );
    assert!(
        tracked
            .regenerate_box(2, certified_box(Vec3::new(55.0, 45.0, 35.0), 72)?)
            .is_err()
    );
    assert_eq!(
        tracked.resolve(face_name),
        Resolution::Resolved(Entity::Face(face))
    );
    Ok(())
}

#[test]
fn boolean_split_edge_never_picks_one_piece() -> Result<()> {
    let old = cube()?;
    let edge = edge_at(&old, Vec3::new(20.0, 30.0, 20.0))?;
    let mut tracked = TrackedBody::new(START, old)?;
    let name = tracked.capture(START, Entity::Edge(edge))?;
    let notch = box_solid(Vec3::new(15.0, 25.0, -5.0), Vec3::new(25.0, 35.0, 25.0))?;
    let cut = tracked.edit(2, &[&notch], |body, tools| {
        boolean(body, tools[0], BoolOp::Cut)?.ok_or_else(|| invalid("empty test Boolean"))
    })?;
    // Independent coordinates in the two remaining pieces, never used by
    // the resolver itself.
    let mut expected = vec![
        Entity::Edge(edge_at(cut.body(), Vec3::new(5.0, 30.0, 20.0))?),
        Entity::Edge(edge_at(cut.body(), Vec3::new(35.0, 30.0, 20.0))?),
    ];
    expected.sort_unstable();
    assert_ne!(expected[0], expected[1]);
    assert_eq!(cut.resolve(name), Resolution::Ambiguous(expected));
    assert!(cut.resolve(name).require_unique().is_err());

    let next = cut.edit(3, &[], |body, _| Ok(body.clone()))?;
    assert_eq!(next.resolve(name), cut.resolve(name));
    assert!(next.resolve(name).require_unique().is_err());
    Ok(())
}

#[test]
fn split_face_candidates_match_the_existing_exact_split_map() -> Result<()> {
    let old = cube()?;
    let index = top(&old)?;
    let mut tracked = TrackedBody::new(START, old)?;
    let name = tracked.capture(START, Entity::Face(index))?;
    let plane = Plane::new(Vec3::new(10.0, 0.0, 0.0), Vec3::Y, Vec3::Z)
        .ok_or_else(|| invalid("test split plane"))?;
    let mut expected = Vec::new();
    let mut edited = tracked.edit(2, &[], |body, _| {
        let (result, map) = split_faces_with_map(body, &[index], &SplitTool::Plane(plane))?;
        expected = map
            .iter()
            .enumerate()
            .filter(|(_, source)| **source == index)
            .map(|(i, _)| Entity::Face(i))
            .collect();
        Ok(result)
    })?;
    assert_eq!(expected.len(), 2);
    assert_eq!(
        edited.resolve(name),
        Resolution::Ambiguous(expected.clone())
    );
    // An explicit choice creates a new name, leaving the old pick ambiguous.
    let chosen = edited.capture(edited.snapshot(), expected[0])?;
    assert_ne!(chosen, name);
    assert_eq!(edited.resolve(chosen), Resolution::Resolved(expected[0]));
    assert!(edited.resolve(name).require_unique().is_err());
    Ok(())
}

#[test]
fn fillet_does_not_retarget_removed_edge_to_new_blend_face() -> Result<()> {
    let old = cube()?;
    let at = Vec3::new(20.0, 30.0, 20.0);
    let edge = edge_at(&old, at)?;
    let face = top(&old)?;
    let mut tracked = TrackedBody::new(START, old)?;
    let edge_name = tracked.capture(START, Entity::Edge(edge))?;
    let face_name = tracked.capture(START, Entity::Face(face))?;
    let edited = tracked.edit(2, &[], |body, _| fillet(body, &[at], 5.0))?;
    let history = edited
        .body()
        .history()
        .ok_or_else(|| invalid("test fillet history absent"))?;
    assert!(
        history
            .faces
            .iter()
            .any(|f| f.origins.contains(&FaceOrigin::Edge { operand: 0, edge }))
    );
    assert_eq!(edited.resolve(edge_name), Resolution::Deleted);
    assert!(edited.resolve(edge_name).require_unique().is_err());
    let target = edited.resolve(face_name).require_unique()?;
    let Entity::Face(i) = target else {
        return Err(invalid("face changed kind"));
    };
    assert!(
        history.faces[i]
            .origins
            .contains(&FaceOrigin::Face { operand: 0, face })
    );
    Ok(())
}

#[test]
fn legacy_snapshot_mismatch_and_replacement_fail_closed() -> Result<()> {
    let original = cube()?;
    let face = Entity::Face(top(&original)?);
    let mut tracked = TrackedBody::new(START, original.clone())?;
    let name = tracked.migrate_legacy(START, &original, face)?;
    let regenerated = cube()?;
    assert!(tracked.migrate_legacy(START, &regenerated, face).is_err());
    assert!(
        tracked
            .migrate_legacy(
                SnapshotId {
                    object: 20,
                    revision: 1
                },
                &original,
                face
            )
            .is_err()
    );
    assert!(
        tracked
            .capture(START, Entity::Vertex(MAX_ENTITIES))
            .is_err()
    );
    let replaced = tracked.replace_unverified(2, regenerated)?;
    assert_eq!(replaced.resolve(name), Resolution::Unverified);
    let next = replaced.edit(3, &[], |body, _| Ok(body.clone()))?;
    assert_eq!(next.resolve(name), Resolution::Unverified);
    let unrelated = Reference {
        birth: SnapshotId {
            object: 20,
            revision: 1,
        },
        entity: face,
    };
    assert_eq!(next.resolve(unrelated), Resolution::Unverified);
    let tombstone = next.retire(4)?;
    assert_eq!(tombstone.resolve(name), Resolution::Deleted);
    assert_eq!(tombstone.resolve(unrelated), Resolution::Unverified);
    let encoded = serde_json::to_vec(&tombstone).map_err(|_| invalid("test tombstone encode"))?;
    let restored: RetiredObject =
        serde_json::from_slice(&encoded).map_err(|_| invalid("test tombstone decode"))?;
    assert_eq!(restored, tombstone);
    Ok(())
}

#[test]
fn native_save_reload_keeps_names_and_rejects_corrupt_order_or_revision() -> Result<()> {
    let body = certified_box(Vec3::new(40.0, 30.0, 20.0), 71)?;
    let face = top(&body)?;
    let mut tracked = TrackedBody::new(START, body)?;
    let name = tracked.capture(START, Entity::Face(face))?;
    let vertex = tracked.capture(START, Entity::Vertex(0))?;
    let rebuilt = certified_box(Vec3::new(55.0, 45.0, 35.0), 71)?;
    let edited = tracked.regenerate_box(2, rebuilt)?;
    let saved = edited.save()?;
    assert_eq!(saved, edited.save()?);
    let mut restored = TrackedBody::load(&saved)?;
    assert_eq!(restored.snapshot(), edited.snapshot());
    assert_eq!(restored.resolve(name), edited.resolve(name));
    assert_eq!(restored.resolve(vertex), edited.resolve(vertex));
    let target = restored.resolve(name).require_unique()?;
    assert_eq!(restored.capture(restored.snapshot(), target)?, name);
    assert_eq!(restored.save()?, saved);

    let decode = || {
        serde_json::from_slice::<serde_json::Value>(&saved)
            .map_err(|_| invalid("test payload decode"))
    };
    let encode = |value: &serde_json::Value| {
        serde_json::to_vec(value).map_err(|_| invalid("test payload encode"))
    };
    let mut corrupt = decode()?;
    let vertices = corrupt["layout"]["vertices"]
        .as_array_mut()
        .ok_or_else(|| invalid("test vertex layout"))?;
    vertices.swap(0, 1);
    assert!(TrackedBody::load(&encode(&corrupt)?).is_err());
    let mut corrupt = decode()?;
    corrupt["records"][0]["name"]["birth"]["revision"] = serde_json::json!(99);
    assert!(TrackedBody::load(&encode(&corrupt)?).is_err());
    let mut corrupt = decode()?;
    corrupt["version"] = serde_json::json!(1);
    assert!(TrackedBody::load(&encode(&corrupt)?).is_err());
    Ok(())
}

#[test]
fn same_native_snapshot_preserves_every_kind_without_using_history() -> Result<()> {
    let body = cube()?;
    let mut tracked = TrackedBody::new(START, body)?;
    let names = [
        Entity::Object,
        Entity::Face(0),
        Entity::Edge(0),
        Entity::Vertex(0),
    ]
    .into_iter()
    .map(|entity| tracked.capture(START, entity))
    .collect::<Result<Vec<_>>>()?;
    let edited = tracked.edit(2, &[], |body, _| Ok(body.clone()))?;
    for name in names {
        assert_eq!(edited.resolve(name), Resolution::Resolved(name.entity));
    }
    Ok(())
}

#[test]
fn boolean_merge_is_explicit_and_round_trips_as_non_actionable() -> Result<()> {
    let old = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0))?;
    let tool = box_solid(Vec3::new(10.0, 0.0, 0.0), Vec3::new(20.0, 10.0, 10.0))?;
    let index = top(&old)?;
    let mut tracked = TrackedBody::new(START, old)?;
    let name = tracked.capture(START, Entity::Face(index))?;
    let merged = tracked.edit(2, &[&tool], |body, tools| {
        boolean(body, tools[0], BoolOp::Union)?.ok_or_else(|| invalid("empty test union"))
    })?;
    assert_eq!(merged.body().face_count(), 6);
    let Resolution::Merged(entity) = merged.resolve(name) else {
        return Err(invalid("the two top faces must be explicitly merged"));
    };
    assert!(merged.resolve_for_edit(merged.snapshot(), name).is_err());
    let saved = merged.save()?;
    let mut restored = TrackedBody::load(&saved)?;
    assert_eq!(restored.resolve(name), Resolution::Merged(entity));
    assert!(
        restored
            .resolve_for_edit(restored.snapshot(), name)
            .is_err()
    );
    let picked = restored.capture(restored.snapshot(), entity)?;
    assert_ne!(name, picked);
    assert_eq!(
        restored.resolve_for_edit(restored.snapshot(), picked)?,
        entity
    );
    Ok(())
}
