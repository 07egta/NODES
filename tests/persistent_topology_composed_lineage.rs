//! Composed public-API topology regression fixtures, independent of history indices.
//! The expected locations below follow from the analytic axis-aligned boxes.

use serde_json::Value;
use solidcraft_geom::{Plane, Vec3};
use solidcraft_kernel::persistent_topology::{
    Entity, Reference, Resolution, SnapshotId, TrackedBody,
};
use solidcraft_kernel::{
    Body, BoolOp, KernelError, Result, SplitTool, boolean, box_solid, split_faces_with_map,
};
use std::cell::Cell;

const START: SnapshotId = SnapshotId {
    object: 830,
    revision: 1,
};

fn invalid(message: &str) -> KernelError {
    KernelError::Invalid(message.into())
}

fn cube() -> Result<Body> {
    box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.))
}

fn face_at(body: &Body, point: Vec3) -> Result<Entity> {
    let matches: Vec<_> = body
        .faces(0.001)?
        .into_iter()
        .filter(|face| face.area > 1e-6 && (face.centroid - point).len() < 1e-6)
        .collect();
    assert_eq!(matches.len(), 1, "unique face at {point:?}");
    Ok(Entity::Face(matches[0].index))
}

fn reload(body: &TrackedBody) -> Result<TrackedBody> {
    TrackedBody::load(&body.save()?)
}

fn refused(body: &TrackedBody, name: Reference) {
    assert!(body.resolve_for_edit(body.snapshot(), name).is_err());
}

#[test]
fn merged_then_split_face_keeps_both_old_names_non_actionable() -> Result<()> {
    let mut start = TrackedBody::new(START, cube()?)?;
    let top = face_at(start.body(), Vec3::new(5., 5., 10.))?;
    let left = face_at(start.body(), Vec3::new(0., 5., 5.))?;
    let shared = face_at(start.body(), Vec3::new(10., 5., 5.))?;
    let top_name = start.capture(START, top)?;
    let left_name = start.capture(START, left)?;
    let shared_name = start.capture(START, shared)?;
    let tool = box_solid(Vec3::new(10., 0., 0.), Vec3::new(20., 10., 10.))?;
    let mut merged = reload(&start.edit(2, &[&tool], |body, tools| {
        boolean(body, tools[0], BoolOp::Union)?.ok_or_else(|| invalid("empty union"))
    })?)?;
    let full_top = face_at(merged.body(), Vec3::new(10., 5., 10.))?;
    let left = face_at(merged.body(), Vec3::new(0., 5., 5.))?;
    assert_eq!(merged.resolve(top_name), Resolution::Merged(full_top));
    assert_eq!(merged.resolve(shared_name), Resolution::Deleted);
    assert_eq!(merged.resolve(left_name), Resolution::Resolved(left));
    refused(&merged, top_name);
    refused(&merged, shared_name);

    // The user explicitly chooses the new, larger region.
    let full_name = merged.capture(merged.snapshot(), full_top)?;
    assert_ne!(full_name, top_name);
    let index = match merged.resolve_for_edit(merged.snapshot(), full_name)? {
        Entity::Face(index) => index,
        _ => return Err(invalid("expected face")),
    };
    let plane = Plane::new(Vec3::new(5., 0., 0.), Vec3::Y, Vec3::Z)
        .ok_or_else(|| invalid("split plane"))?;
    let split = reload(&merged.edit(3, &[], |body, _| {
        split_faces_with_map(body, &[index], &SplitTool::Plane(plane)).map(|(body, _)| body)
    })?)?;

    // Replay an unchanged evaluation after persistence. Both old selections
    // still require explicit action; the surviving end face remains usable.
    let mut next = reload(&split.edit(4, &[], |body, _| Ok(body.clone()))?)?;
    let mut expected = vec![
        face_at(next.body(), Vec3::new(2.5, 5., 10.))?,
        face_at(next.body(), Vec3::new(12.5, 5., 10.))?,
    ];
    expected.sort_unstable();
    assert_ne!(expected[0], expected[1]);
    for name in [top_name, full_name] {
        assert_eq!(
            next.resolve(name),
            Resolution::Ambiguous(expected.clone())
        );
        refused(&next, name);
    }
    assert_eq!(next.resolve(shared_name), Resolution::Deleted);
    refused(&next, shared_name);
    assert_eq!(
        next.resolve(left_name),
        Resolution::Resolved(face_at(next.body(), Vec3::new(0., 5., 5.))?)
    );
    let fresh = next.capture(next.snapshot(), expected[0])?;
    assert_ne!(fresh, top_name);
    assert_ne!(fresh, full_name);
    let next = reload(&next)?;
    let resolved = next.resolve_for_edit(next.snapshot(), fresh)?;
    assert_eq!(resolved, expected[0]);
    for name in [top_name, full_name, shared_name] {
        refused(&next, name);
    }
    Ok(())
}

#[test]
fn failed_and_stale_edits_do_not_change_names_or_call_stale_operations() -> Result<()> {
    let mut tracked = TrackedBody::new(START, cube()?)?;
    let face = face_at(tracked.body(), Vec3::new(5., 5., 10.))?;
    let name = tracked.capture(START, face)?;
    let before = tracked.save()?;
    let invoked = Cell::new(false);
    assert!(
        tracked
            .edit(START.revision, &[], |body, _| {
                invoked.set(true);
                Ok(body.clone())
            })
            .is_err()
    );
    assert!(!invoked.get(), "stale revision reached the edit callback");
    assert!(
        tracked
            .edit(2, &[], |_, _| Err(invalid("injected kernel failure")))
            .is_err()
    );
    assert_eq!(tracked.snapshot(), START);
    assert_eq!(tracked.resolve(name), Resolution::Resolved(face));
    assert_eq!(tracked.save()?, before);
    let mut restored = TrackedBody::load(&before)?;

    // A legacy index must be tied to the actual restored native allocation,
    // not merely to identical coordinates and a matching revision number.
    let wrong_snapshot = restored.migrate_legacy(START, tracked.body(), face);
    assert!(wrong_snapshot.is_err());
    let restored_body = restored.body().clone();
    let migrated = restored.migrate_legacy(START, &restored_body, face)?;
    assert_eq!(migrated, name);
    let foreign = SnapshotId {
        object: START.object + 1,
        revision: START.revision,
    };
    assert!(restored.resolve_for_edit(foreign, name).is_err());
    Ok(())
}

fn json_error(_: serde_json::Error) -> KernelError {
    invalid("fixture JSON")
}

#[test]
fn malformed_reference_records_are_rejected_without_retargeting() -> Result<()> {
    let mut start = TrackedBody::new(START, cube()?)?;
    let face = face_at(start.body(), Vec3::new(5., 5., 10.))?;
    let name = start.capture(START, face)?;
    let edited = start.edit(2, &[], |body, _| Ok(body.clone()))?;
    let valid = edited.save()?;
    let payload: Value = serde_json::from_slice(&valid).map_err(json_error)?;
    let serialized_name = serde_json::to_value(name).map_err(json_error)?;
    let record_index = payload["records"]
        .as_array()
        .ok_or_else(|| invalid("missing records"))?
        .iter()
        .position(|record| record["name"] == serialized_name)
        .ok_or_else(|| invalid("missing picked face"))?;

    // Each mutation is independent of the others. The native geometry is
    // untouched, so its valid layout cannot excuse an invalid name record.
    for bad in [
        Resolution::Resolved(Entity::Edge(0)),
        Resolution::Resolved(Entity::Face(100_000)),
        Resolution::Merged(Entity::Vertex(0)),
        Resolution::Ambiguous(vec![face, face]),
        Resolution::Ambiguous(vec![Entity::Face(1), Entity::Face(0)]),
        Resolution::Ambiguous(vec![]),
    ] {
        let mut corrupt = payload.clone();
        corrupt["records"][record_index]["resolution"] =
            serde_json::to_value(bad).map_err(json_error)?;
        let bytes = serde_json::to_vec(&corrupt).map_err(json_error)?;
        assert!(TrackedBody::load(&bytes).is_err());
    }

    let mut corrupt = payload;
    let duplicate = corrupt["records"][record_index].clone();
    corrupt["records"]
        .as_array_mut()
        .ok_or_else(|| invalid("missing mutable records"))?
        .push(duplicate);
    let duplicate_bytes = serde_json::to_vec(&corrupt).map_err(json_error)?;
    assert!(TrackedBody::load(&duplicate_bytes).is_err());

    let restored = TrackedBody::load(&valid)?;
    assert_eq!(restored.resolve(name), Resolution::Resolved(face));
    Ok(())
}
