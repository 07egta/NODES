//! Object-local lock regression across non-point independent CAD shapes.
//! Uses the existing selection reducer and Project mutators, not a GUI picker.

use nodes::cad_scene::{
    CadMetadata, CadSelectionFilter, CadSelectionKind, CadSelectionOperation, IDENTITY_TRANSFORM,
};
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge;
use nodes::model::{Graph, Mesh, Value};
use nodes::persistence::{self, Project};
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::collections::BTreeSet;
use std::sync::Arc;

fn shapes() -> [(CadSelectionKind, Value); 5] {
    let curve = kernel_bridge::curve_value(
        CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 3.).unwrap(),
        &|| false,
    )
    .unwrap();
    let surface = Surface::from_exact_form(ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., 1.]],
        weights: vec![1.; 4],
    })
    .unwrap();
    let surface = SurfaceValue::new(surface, &|| false).unwrap();
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    };
    let body = kernel_bridge::box_solid(2., 3., 4., &|| false).unwrap();
    let cage = Cage::box_cage(3., 4., 5., &|| false).unwrap();
    [
        (CadSelectionKind::Curve, Value::Curve(Arc::new(curve))),
        (CadSelectionKind::Surface, Value::Surface(Arc::new(surface))),
        (CadSelectionKind::Mesh, Value::Mesh(Arc::new(mesh))),
        (CadSelectionKind::Solid, Value::Brep(Arc::new(body))),
        (CadSelectionKind::SubD, Value::Cage(Arc::new(cage))),
    ]
}

#[test]
fn object_local_lock_rejects_stale_selection_and_mutation_for_nonpoint_shapes() {
    let filter = CadSelectionFilter::default();
    let mut moved = IDENTITY_TRANSFORM;
    moved[0][3] = 7.;
    moved[1][3] = -3.;
    moved[2][3] = 2.;

    for (kind, value) in shapes() {
        let mut p = Project::new("Object lock", Graph::default());
        let target = p
            .cad_insert(
                &value,
                CadMetadata {
                    name: kind.label().into(),
                    layer: "Default".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        // Same layer, so a local lock must never affect this sibling.
        let other = p
            .cad_insert(
                &Value::Point([4., 5., 6.]),
                CadMetadata {
                    layer: "Default".into(),
                    ..Default::default()
                },
                &|| false,
            )
            .unwrap();
        let original = p.cad_scene.get(target).unwrap().clone();
        let sibling = p.cad_scene.get(other).unwrap().clone();
        assert_eq!(original.selection_kind(), Some(kind));

        let mut selected = BTreeSet::new();
        assert!(filter.apply_operation(
            &p.cad_scene,
            &mut selected,
            CadSelectionOperation::SelectAll,
        ));
        assert_eq!(selected, BTreeSet::from([target, other]));

        let mut presentation = original.presentation().clone();
        presentation.locked = true;
        p.cad_set_object_properties(target, original.metadata().clone(), presentation)
            .unwrap();
        let before = p.clone();
        let bytes = persistence::encode_normal_copy(&p).unwrap();

        // A delayed click from before locking must prune the now-ineligible
        // target without clearing the still-eligible sibling.
        assert!(filter.apply_operation(
            &p.cad_scene,
            &mut selected,
            CadSelectionOperation::Click(Some(target)),
        ));
        assert_eq!(selected, BTreeSet::from([other]));
        for operation in [
            CadSelectionOperation::Click(Some(target)),
            CadSelectionOperation::Add(Some(target)),
            CadSelectionOperation::Toggle(Some(target)),
            CadSelectionOperation::SelectAll,
        ] {
            assert!(!filter.apply_operation(&p.cad_scene, &mut selected, operation));
            assert_eq!(selected, BTreeSet::from([other]));
            assert_eq!(p, before);
        }

        // A caller retaining the old ID cannot bypass the current lock.
        let error = p.cad_set_transform(target, moved, &|| false).unwrap_err();
        assert!(error.contains("ロック"), "{kind:?}: {error}");
        assert_eq!(p, before);
        let error = p
            .cad_replace_geometry(target, &value, &|| false)
            .unwrap_err();
        assert!(error.contains("ロック"), "{kind:?}: {error}");
        assert_eq!(p, before);
        let error = p.cad_remove(target).unwrap_err();
        assert!(error.contains("ロック"), "{kind:?}: {error}");
        assert_eq!(p, before);
        assert_eq!(persistence::encode_normal_copy(&p).unwrap(), bytes);

        // Unlock is an explicit management operation. It restores eligibility
        // but does not recreate the selection or alter the original geometry.
        p.cad_set_object_properties(
            target,
            original.metadata().clone(),
            original.presentation().clone(),
        )
        .unwrap();
        assert_eq!(p.cad_scene.get(target), Some(&original));
        assert!(!filter.apply_operation(
            &p.cad_scene,
            &mut selected,
            CadSelectionOperation::Toggle(None),
        ));
        assert_eq!(selected, BTreeSet::from([other]));
        assert!(filter.apply_operation(
            &p.cad_scene,
            &mut selected,
            CadSelectionOperation::Click(Some(target)),
        ));
        assert_eq!(selected, BTreeSet::from([target]));

        p.cad_set_transform(target, moved, &|| false).unwrap();
        let object = p.cad_scene.get(target).unwrap();
        assert_eq!(object.transform(), moved);
        assert_eq!(object.revision(), original.revision() + 1);
        assert_eq!(object.selection_kind(), Some(kind));
        if kind == CadSelectionKind::Mesh {
            let Value::Mesh(mesh) = object.world_value(&|| false).unwrap() else {
                panic!("mesh changed kind");
            };
            assert_eq!(
                mesh.vertices,
                vec![[7., -3., 2.], [8., -3., 2.], [7., -2., 2.]]
            );
            assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
        }
        p.cad_remove(target).unwrap();
        assert!(p.cad_scene.get(target).is_none());
        assert!(filter.apply_operation(
            &p.cad_scene,
            &mut selected,
            CadSelectionOperation::Click(Some(target)),
        ));
        assert!(selected.is_empty());
        assert_eq!(p.cad_scene.get(other), Some(&sibling));
    }
}
