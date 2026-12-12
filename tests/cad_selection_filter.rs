use nodes::cad_scene::{
    CadLayerStyle, CadMetadata, CadObjectPresentation, CadSelectionFilter, CadSelectionKind,
    ObjectId,
};
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge;
use nodes::model::{Graph, Mesh, Value};
use nodes::persistence::{self, Project};
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn project() -> Project {
    Project::new("CAD 選択フィルター", Graph::default())
}

fn metadata(name: &str, layer: &str) -> CadMetadata {
    CadMetadata {
        name: name.into(),
        layer: layer.into(),
        color: [180, 180, 180, 255],
        attributes: BTreeMap::new(),
    }
}

#[test]
fn point_filters_hidden_locked_mismatched_and_missing_candidates() {
    let mut p = project();
    let point = p
        .cad_insert(
            &Value::Point([1., 2., 3.]),
            metadata("点", "設計/表示"),
            &|| false,
        )
        .unwrap();
    let hidden = p
        .cad_insert(
            &Value::Point([2., 3., 4.]),
            metadata("非表示", "設計/隠す"),
            &|| false,
        )
        .unwrap();
    let locked = p
        .cad_insert(
            &Value::Point([3., 4., 5.]),
            metadata("ロック", "設計/固定"),
            &|| false,
        )
        .unwrap();

    let mut filter = CadSelectionFilter::default();
    assert_eq!(
        p.cad_scene.get(point).unwrap().selection_kind(),
        Some(CadSelectionKind::Point)
    );
    assert!(filter.accepts(&p.cad_scene, point));
    filter.deny_all();
    assert!(!filter.accepts(&p.cad_scene, point));
    filter.set_allowed(CadSelectionKind::Curve, true);
    assert!(!filter.accepts(&p.cad_scene, point));
    filter.set_allowed(CadSelectionKind::Point, true);

    p.cad_set_layer_style(
        "設計/隠す",
        CadLayerStyle {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    p.cad_set_layer_style(
        "設計",
        CadLayerStyle {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!filter.accepts(&p.cad_scene, point));
    assert!(!filter.accepts(&p.cad_scene, hidden));
    assert!(!filter.accepts(&p.cad_scene, locked));
    p.cad_clear_layer_style("設計").unwrap();
    p.cad_set_layer_style(
        "設計/固定",
        CadLayerStyle {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(filter.accepts(&p.cad_scene, point));
    assert!(!filter.accepts(&p.cad_scene, hidden));
    assert!(!filter.accepts(&p.cad_scene, locked));

    let missing = ObjectId(u64::MAX);
    let hits = filter.eligible_hits(&p.cad_scene, [missing, hidden, point, locked, point]);
    assert_eq!(hits, vec![point, point]); // No hit-order changes or accidental dedup.
    let mut selection = BTreeSet::from([point, hidden, locked, missing]);
    filter.retain_eligible(&p.cad_scene, &mut selection);
    assert_eq!(selection, BTreeSet::from([point]));
    let original = p.clone();
    p.cad_clear_layer_style("設計/固定").unwrap();
    assert!(filter.accepts(&p.cad_scene, locked));
    assert!(!filter.accepts(&original.cad_scene, locked));
}

#[test]
fn object_local_flags_and_document_round_trip_preserve_session_only_filter() {
    let mut p = project();
    let id = p
        .cad_insert(
            &Value::Point([0., 0., 0.]),
            metadata("編集対象", "Default"),
            &|| false,
        )
        .unwrap();
    let mut filter = CadSelectionFilter::default();
    filter.set_allowed(CadSelectionKind::Point, false);
    assert!(!filter.accepts(&p.cad_scene, id));

    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let restored = persistence::decode_project(&bytes).unwrap();
    assert_eq!(p, restored); // Filter does not modify persistence.
    assert!(!filter.accepts(&restored.cad_scene, id));
    assert!(CadSelectionFilter::default().accepts(&restored.cad_scene, id));

    let metadata = p.cad_scene.get(id).unwrap().metadata().clone();
    filter.allow_all();
    p.cad_set_object_properties(
        id,
        metadata.clone(),
        CadObjectPresentation {
            visible: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!filter.accepts(&p.cad_scene, id));
    p.cad_set_object_properties(
        id,
        metadata.clone(),
        CadObjectPresentation {
            locked: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!filter.accepts(&p.cad_scene, id));
    p.cad_set_object_properties(id, metadata, CadObjectPresentation::default())
        .unwrap();
    assert!(filter.accepts(&p.cad_scene, id));
    p.cad_remove(id).unwrap();
    assert!(!filter.accepts(&p.cad_scene, id));
    let mut selected = BTreeSet::from([id]);
    filter.retain_eligible(&p.cad_scene, &mut selected);
    assert!(selected.is_empty());
}

#[test]
fn all_supported_kind_labels_and_empty_filter_are_explicit() {
    let expected = ["点", "曲線", "曲面", "メッシュ", "ソリッド (B-rep)", "SubD"];
    for (kind, label) in CadSelectionKind::ALL.into_iter().zip(expected) {
        assert_eq!(kind.label(), label);
    }
    let mut filter = CadSelectionFilter::default();
    for kind in CadSelectionKind::ALL {
        assert!(filter.allows(kind));
    }
    filter.deny_all();
    for kind in CadSelectionKind::ALL {
        assert!(!filter.allows(kind));
    }
    filter.allow_all();
    for kind in CadSelectionKind::ALL {
        assert!(filter.allows(kind));
    }
    assert!(filter.eligible_hits(&project().cad_scene, []).is_empty());
}

#[test]
fn mixed_real_geometry_filters_preserve_hit_order_and_document() {
    let mut p = project();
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
    let cases = [
        (CadSelectionKind::Point, Value::Point([1., 2., 3.])),
        (CadSelectionKind::Curve, Value::Curve(Arc::new(curve))),
        (CadSelectionKind::Surface, Value::Surface(Arc::new(surface))),
        (CadSelectionKind::Mesh, Value::Mesh(Arc::new(mesh))),
        (CadSelectionKind::Solid, Value::Brep(Arc::new(body))),
        (CadSelectionKind::SubD, Value::Cage(Arc::new(cage))),
    ];
    let mut ids = Vec::new();
    for (kind, value) in &cases {
        let id = p
            .cad_insert(value, metadata(kind.label(), "Default"), &|| false)
            .unwrap();
        assert_eq!(
            p.cad_scene.get(id).unwrap().selection_kind(),
            Some(*kind)
        );
        ids.push(id);
    }

    let before = p.clone();
    let restored =
        persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    let hits: Vec<_> = ids.iter().rev().copied().collect();
    for scene in [&p.cad_scene, &restored.cad_scene] {
        let mut filter = CadSelectionFilter::default();
        assert_eq!(filter.eligible_hits(scene, hits.iter().copied()), hits);

        for ((kind, _), &id) in cases.iter().zip(&ids) {
            filter.deny_all();
            filter.set_allowed(*kind, true);
            assert_eq!(filter.eligible_hits(scene, hits.iter().copied()), vec![id]);
            let mut selected: BTreeSet<_> = ids.iter().copied().collect();
            filter.retain_eligible(scene, &mut selected);
            assert_eq!(selected, BTreeSet::from([id]));
        }

        filter.deny_all();
        assert!(filter.eligible_hits(scene, hits.iter().copied()).is_empty());
        filter.allow_all();
        assert_eq!(filter.eligible_hits(scene, hits.iter().copied()), hits);
    }
    assert_eq!(p, before);
}
