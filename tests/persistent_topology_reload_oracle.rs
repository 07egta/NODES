//! Independent geometric oracle for native persistent names.
//! Stacked on #1155; the ordinary .morph scene integration (#1134) is not present.
//! The analytic box roles below are not read from FaceSource, History or saved records.

use solidcraft_geom::{Plane, Vec3};
use solidcraft_kernel::nodes_topology::vertices;
use solidcraft_kernel::persistent_topology::{
    Entity, Reference, Resolution, RetiredObject, SnapshotId, TrackedBody,
};
use solidcraft_kernel::{
    Body, BoolOp, KernelError, Result, SplitTool, boolean, box_solid, fillet, split_faces_with_map,
};
use std::collections::BTreeSet;

const START: SnapshotId = SnapshotId {
    object: 701,
    revision: 1,
};
const SIZE: [f64; 3] = [40., 30., 20.];
const TOL: f64 = 1e-6;

fn invalid(message: &str) -> KernelError {
    KernelError::Invalid(message.into())
}

fn make_box(size: [f64; 3]) -> Result<Body> {
    box_solid(Vec3::ZERO, Vec3::new(size[0], size[1], size[2]))
}

fn certified(size: [f64; 3]) -> Result<Body> {
    make_box(size)?.with_box_certificate(710)
}

fn point(size: [f64; 3], role: [f64; 3]) -> Vec3 {
    Vec3::new(size[0] * role[0], size[1] * role[1], size[2] * role[2])
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).len() < TOL
}

fn face_at(body: &Body, p: Vec3) -> Result<Entity> {
    let matches: Vec<_> = body
        .faces(0.001)?
        .into_iter()
        .filter(|face| face.area > TOL && near(face.centroid, p))
        .collect();
    assert_eq!(matches.len(), 1, "expected unique face at {p:?}");
    Ok(Entity::Face(matches[0].index))
}

fn edge_at(body: &Body, p: Vec3) -> Result<Entity> {
    let matches: Vec<_> = body
        .edges(0.001)?
        .into_iter()
        .filter(|edge| edge.length > TOL && near(edge.mid, p))
        .collect();
    assert_eq!(matches.len(), 1, "expected unique edge at {p:?}");
    Ok(Entity::Edge(matches[0].index))
}

fn vertex_at(body: &Body, p: Vec3) -> Result<Entity> {
    let matches: Vec<_> = vertices(body, 100)?
        .into_iter()
        .enumerate()
        .filter(|(_, v)| near(*v, p))
        .collect();
    assert_eq!(matches.len(), 1, "expected unique vertex at {p:?}");
    Ok(Entity::Vertex(matches[0].0))
}

// A box has 6 face centers, 12 edge midpoints and 8 corners.
// 2, 1, or 0 half coordinates respectively identify the kind.
fn entity_at(body: &Body, size: [f64; 3], role: [f64; 3]) -> Result<Entity> {
    let p = point(size, role);
    match role.iter().filter(|&&v| v == 0.5).count() {
        2 => face_at(body, p),
        1 => edge_at(body, p),
        0 => vertex_at(body, p),
        _ => Err(invalid("invalid box boundary role")),
    }
}

fn capture_all(tracked: &mut TrackedBody) -> Result<Vec<([f64; 3], Reference)>> {
    let mut picks = Vec::new();
    let mut unique = BTreeSet::new();
    for x in [0., 0.5, 1.] {
        for y in [0., 0.5, 1.] {
            for z in [0., 0.5, 1.] {
                let role = [x, y, z];
                if role == [0.5; 3] {
                    continue;
                }
                let entity = entity_at(tracked.body(), SIZE, role)?;
                assert!(unique.insert(entity));
                picks.push((role, tracked.capture(tracked.snapshot(), entity)?));
            }
        }
    }
    assert_eq!(picks.len(), 26);
    Ok(picks)
}

fn reload(body: &TrackedBody) -> Result<TrackedBody> {
    TrackedBody::load(&body.save()?)
}

fn assert_roles(body: &TrackedBody, size: [f64; 3], picks: &[([f64; 3], Reference)]) -> Result<()> {
    let mut targets = BTreeSet::new();
    for &(role, name) in picks {
        let expected = entity_at(body.body(), size, role)?;
        assert_eq!(body.resolve(name), Resolution::Resolved(expected));
        assert_eq!(body.resolve_for_edit(body.snapshot(), name)?, expected);
        assert!(targets.insert(expected));
    }
    assert_eq!(targets.len(), 26);
    Ok(())
}

#[test]
fn all_box_roles_survive_save_then_two_dimension_regenerations() -> Result<()> {
    let mut start = TrackedBody::new(START, certified(SIZE)?)?;
    let picks = capture_all(&mut start)?;
    let mut restored = reload(&start)?;
    assert_roles(&restored, SIZE, &picks)?;
    for &(role, name) in &picks {
        let expected = entity_at(restored.body(), SIZE, role)?;
        assert_eq!(restored.capture(restored.snapshot(), expected)?, name);
    }

    for (revision, size) in [(2, [55., 45., 35.]), (3, [21., 64., 17.])] {
        let previous = restored.snapshot();
        let edited = restored.regenerate_box(revision, certified(size)?)?;
        assert_roles(&edited, size, &picks)?;
        restored = reload(&edited)?;
        assert_roles(&restored, size, &picks)?;
        for &(_, name) in &picks {
            assert!(restored.resolve_for_edit(previous, name).is_err());
        }
    }
    Ok(())
}

#[test]
fn coincident_unproven_replacement_does_not_retarget_any_subentity() -> Result<()> {
    let mut start = TrackedBody::new(START, certified(SIZE)?)?;
    let picks = capture_all(&mut start)?;
    let object = start.capture(START, Entity::Object)?;
    let restored = reload(&start)?;
    // Same shape and local counts are insufficient evidence of lineage.
    let replacement = restored.replace_unverified(2, make_box(SIZE)?)?;
    let restored = reload(&replacement)?;
    let evaluated = restored.edit(3, &[], |body, _| Ok(body.clone()))?;
    let mut evaluated = reload(&evaluated)?;
    assert_eq!(
        evaluated.resolve(object),
        Resolution::Resolved(Entity::Object)
    );
    for &(role, name) in &picks {
        assert_eq!(evaluated.resolve(name), Resolution::Unverified);
        assert!(
            evaluated
                .resolve_for_edit(evaluated.snapshot(), name)
                .is_err()
        );
        let expected = entity_at(evaluated.body(), SIZE, role)?;
        let selected = evaluated.capture(evaluated.snapshot(), expected)?;
        assert_ne!(selected, name);
        assert_eq!(evaluated.resolve(selected), Resolution::Resolved(expected));
        assert_eq!(evaluated.resolve(name), Resolution::Unverified);
    }

    let tombstone = evaluated.retire(4)?;
    let bytes = serde_json::to_vec(&tombstone).map_err(|_| invalid("tombstone encode"))?;
    let tombstone: RetiredObject =
        serde_json::from_slice(&bytes).map_err(|_| invalid("tombstone decode"))?;
    let other = TrackedBody::new(
        SnapshotId {
            object: 702,
            revision: 1,
        },
        certified(SIZE)?,
    )?;
    for &(_, name) in &picks {
        assert_eq!(tombstone.resolve(name), Resolution::Deleted);
        assert_eq!(other.resolve(name), Resolution::Unverified);
    }
    assert_eq!(tombstone.resolve(object), Resolution::Deleted);
    Ok(())
}

#[test]
fn split_face_stays_ambiguous_across_reload_and_identity_evaluation() -> Result<()> {
    let mut start = TrackedBody::new(START, make_box(SIZE)?)?;
    let Entity::Face(index) = face_at(start.body(), Vec3::new(20., 15., 20.))? else {
        return Err(invalid("expected top face"));
    };
    let name = start.capture(START, Entity::Face(index))?;
    let plane = Plane::new(Vec3::new(10., 0., 0.), Vec3::Y, Vec3::Z)
        .ok_or_else(|| invalid("split plane"))?;
    let split = start.edit(2, &[], |body, _| {
        split_faces_with_map(body, &[index], &SplitTool::Plane(plane)).map(|(body, _)| body)
    })?;
    let restored = reload(&split)?;
    let evaluated = restored.edit(3, &[], |body, _| Ok(body.clone()))?;
    let mut evaluated = reload(&evaluated)?;
    let mut expected = vec![
        face_at(evaluated.body(), Vec3::new(5., 15., 20.))?,
        face_at(evaluated.body(), Vec3::new(25., 15., 20.))?,
    ];
    expected.sort_unstable();
    assert_ne!(expected[0], expected[1]);
    assert_eq!(
        evaluated.resolve(name),
        Resolution::Ambiguous(expected.clone())
    );
    assert!(
        evaluated
            .resolve_for_edit(evaluated.snapshot(), name)
            .is_err()
    );
    let new_pick = evaluated.capture(evaluated.snapshot(), expected[1])?;
    assert_ne!(new_pick, name);
    let evaluated = reload(&evaluated)?;
    assert_eq!(
        evaluated.resolve(new_pick),
        Resolution::Resolved(expected[1])
    );
    assert_eq!(evaluated.resolve(name), Resolution::Ambiguous(expected));
    Ok(())
}

#[test]
fn split_edge_stays_ambiguous_after_reload_without_nearest_fallback() -> Result<()> {
    let mut start = TrackedBody::new(START, make_box(SIZE)?)?;
    let edge = edge_at(start.body(), Vec3::new(20., 30., 20.))?;
    let name = start.capture(START, edge)?;
    let notch = box_solid(Vec3::new(15., 25., -5.), Vec3::new(25., 35., 25.))?;
    let cut = start.edit(2, &[&notch], |body, tools| {
        boolean(body, tools[0], BoolOp::Cut)?.ok_or_else(|| invalid("empty Boolean"))
    })?;
    let restored = reload(&cut)?;
    let evaluated = restored.edit(3, &[], |body, _| Ok(body.clone()))?;
    let evaluated = reload(&evaluated)?;
    let mut expected = vec![
        edge_at(evaluated.body(), Vec3::new(7.5, 30., 20.))?,
        edge_at(evaluated.body(), Vec3::new(32.5, 30., 20.))?,
    ];
    expected.sort_unstable();
    assert_ne!(expected[0], expected[1]);
    assert_eq!(evaluated.resolve(name), Resolution::Ambiguous(expected));
    assert!(
        evaluated
            .resolve_for_edit(evaluated.snapshot(), name)
            .is_err()
    );
    Ok(())
}

#[test]
fn removed_fillet_edge_never_becomes_a_blend_face_after_reload() -> Result<()> {
    let mut start = TrackedBody::new(START, make_box(SIZE)?)?;
    let at = Vec3::new(20., 30., 20.);
    let edge = edge_at(start.body(), at)?;
    let name = start.capture(START, edge)?;
    let edited = start.edit(2, &[], |body, _| fillet(body, &[at], 5.))?;
    let restored = reload(&edited)?;
    let evaluated = restored.edit(3, &[], |body, _| Ok(body.clone()))?;
    let evaluated = reload(&evaluated)?;
    assert_eq!(evaluated.resolve(name), Resolution::Deleted);
    assert!(
        evaluated
            .resolve_for_edit(evaluated.snapshot(), name)
            .is_err()
    );
    Ok(())
}
