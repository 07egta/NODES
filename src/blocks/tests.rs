use super::*;
use crate::model::{Curve, Mesh};
use std::sync::Arc;

fn never() -> bool {
    false
}

fn point(x: f64) -> BlockMember {
    BlockMember::geometry(Value::Point([x, 0., 0.]))
}

fn nested(definition: DefinitionId, transform: BlockTransform) -> BlockMember {
    BlockMember::Instance {
        definition,
        transform,
    }
}

fn translation(x: f64, y: f64, z: f64) -> BlockTransform {
    BlockTransform::translation([x, y, z]).unwrap()
}

fn world_point(value: &PlacedGeometry) -> [f64; 3] {
    let Value::Point(p) = &value.value else {
        panic!("expected point");
    };
    value.transform.apply_point(*p).unwrap()
}

#[test]
fn nested_transforms_are_composed_in_parent_child_order() {
    let mut store = BlockStore::default();
    let part = store.define("part", vec![point(2.)], &never).unwrap();
    let parent = store
        .define(
            "assembly",
            vec![nested(part, translation(3., 0., 0.))],
            &never,
        )
        .unwrap();
    let rotate =
        BlockTransform::new([[0., -1., 0., 10.], [1., 0., 0., 20.], [0., 0., 2., 30.]]).unwrap();
    let root = store.insert_instance(parent, rotate).unwrap();
    let exploded = store.explode(root, 1, &never).unwrap();
    assert_eq!(world_point(&exploded[0]), [10., 25., 30.]);
    let one = store.explode_one(root, &never).unwrap();
    assert_eq!(
        one,
        vec![nested(
            part,
            rotate.compose(translation(3., 0., 0.)).unwrap()
        )]
    );
    assert_eq!(store.instance(root).unwrap().transform, rotate);
}

#[test]
fn definition_update_reaches_all_instances_but_transform_edit_is_local() {
    let mut store = BlockStore::default();
    let part = store.define("part", vec![point(1.)], &never).unwrap();
    let parent = store
        .define(
            "parent",
            vec![nested(part, translation(2., 0., 0.))],
            &never,
        )
        .unwrap();
    let a = store
        .insert_instance(part, translation(10., 0., 0.))
        .unwrap();
    let b = store
        .insert_instance(parent, translation(20., 0., 0.))
        .unwrap();
    store
        .replace_members(part, vec![point(4.)], &never)
        .unwrap();
    assert_eq!(
        world_point(&store.explode(a, 1, &never).unwrap()[0]),
        [14., 0., 0.]
    );
    assert_eq!(
        world_point(&store.explode(b, 1, &never).unwrap()[0]),
        [26., 0., 0.]
    );
    store.set_transform(a, translation(-2., 0., 0.)).unwrap();
    assert_eq!(
        world_point(&store.explode(a, 1, &never).unwrap()[0]),
        [2., 0., 0.]
    );
    assert_eq!(
        world_point(&store.explode(b, 1, &never).unwrap()[0]),
        [26., 0., 0.]
    );
    store.retarget(a, parent).unwrap();
    assert_eq!(
        world_point(&store.explode(a, 1, &never).unwrap()[0]),
        [4., 0., 0.]
    );
}

#[test]
fn cycles_missing_targets_and_cancelled_edits_are_atomic() {
    let mut store = BlockStore::default();
    let a = store.define("a", vec![point(1.)], &never).unwrap();
    let b = store
        .define("b", vec![nested(a, BlockTransform::IDENTITY)], &never)
        .unwrap();
    let c = store
        .define("c", vec![nested(b, BlockTransform::IDENTITY)], &never)
        .unwrap();
    let stale = store.define("stale", vec![point(2.)], &never).unwrap();
    store.remove_definition(stale, &never).unwrap();
    for target in [a, b, c] {
        assert_eq!(
            store.replace_members(a, vec![nested(target, BlockTransform::IDENTITY)], &never),
            Err(BlockError::Cycle(a))
        );
    }
    assert_eq!(
        store.replace_members(a, vec![nested(stale, BlockTransform::IDENTITY)], &never),
        Err(BlockError::MissingDefinition(stale))
    );
    assert_eq!(
        store.replace_members(a, vec![point(9.)], &|| true),
        Err(BlockError::Cancelled)
    );
    assert_eq!(store.definition(a).unwrap().members(), &[point(1.)]);
    assert_eq!(store.total_members(), 3);
}

#[test]
fn usage_counts_nested_occurrences_and_deduplicates_affected_roots() {
    let mut store = BlockStore::default();
    let a = store.define("a", vec![point(0.)], &never).unwrap();
    let b = store
        .define(
            "b",
            vec![
                nested(a, BlockTransform::IDENTITY),
                nested(a, BlockTransform::IDENTITY),
            ],
            &never,
        )
        .unwrap();
    let c = store
        .define(
            "c",
            vec![
                nested(b, BlockTransform::IDENTITY),
                nested(a, BlockTransform::IDENTITY),
            ],
            &never,
        )
        .unwrap();
    let direct = store.insert_instance(a, BlockTransform::IDENTITY).unwrap();
    let indirect = store.insert_instance(c, BlockTransform::IDENTITY).unwrap();
    let usage = store.usage(a, &never).unwrap();
    assert_eq!(usage.direct_instances, vec![direct]);
    assert_eq!(
        usage.nested_uses,
        vec![
            NestedUse {
                parent: b,
                member_index: 0,
            },
            NestedUse {
                parent: b,
                member_index: 1,
            },
            NestedUse {
                parent: c,
                member_index: 1,
            },
        ]
    );
    assert_eq!(usage.affected_instances, vec![direct, indirect]);
    assert_eq!(store.explode(indirect, 3, &never).unwrap().len(), 3);
    assert_eq!(
        store.remove_definition(a, &never),
        Err(BlockError::DefinitionInUse(a))
    );
    store.remove_instance(direct).unwrap();
    store.remove_instance(indirect).unwrap();
    assert_eq!(
        store.remove_definition(a, &never),
        Err(BlockError::DefinitionInUse(a))
    );
    store.remove_definition(c, &never).unwrap();
    store.remove_definition(b, &never).unwrap();
    store.remove_definition(a, &never).unwrap();
    assert_eq!(store.total_members(), 0);
    let fresh = store.define("a", vec![point(0.)], &never).unwrap();
    assert_ne!(fresh, a);
    let fresh_instance = store
        .insert_instance(fresh, BlockTransform::IDENTITY)
        .unwrap();
    assert_ne!(fresh_instance, direct);
}

#[test]
fn ten_thousand_instances_share_one_mesh_allocation() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    });
    let mut store = BlockStore::default();
    let tree = Tree::single(Value::Mesh(Arc::clone(&mesh)));
    let definition = store.define_from_tree("mesh", &tree, &never).unwrap();
    drop(tree);
    for i in 0..10_000 {
        store
            .insert_instance(definition, translation(f64::from(i), 0., 0.))
            .unwrap();
    }
    assert_eq!(store.total_members(), 1);
    assert_eq!(store.instances().count(), 10_000);
    assert_eq!(Arc::strong_count(&mesh), 2);
    assert_eq!(
        store
            .usage(definition, &never)
            .unwrap()
            .affected_instances
            .len(),
        10_000
    );
    for (id, instance) in store.instances() {
        let leaves = store.explode(id, 1, &never).unwrap();
        let Value::Mesh(shared) = &leaves[0].value else {
            panic!("expected mesh");
        };
        assert!(Arc::ptr_eq(&mesh, shared));
        assert_eq!(leaves[0].transform, instance.transform);
    }
    assert_eq!(Arc::strong_count(&mesh), 2);
}

#[test]
fn exact_nurbs_is_shared_not_converted_to_preview_mesh() {
    use crate::curve_geometry::{CurveGeometry, NurbsCurve};
    let points = vec![[0., 0., 0.], [2., 1., 0.]];
    let nurbs = NurbsCurve::new(1, points.clone(), vec![1., 1.], vec![0., 0., 1., 1.]).unwrap();
    let curve = Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(CurveGeometry::nurbs(nurbs)),
    });
    let mut store = BlockStore::default();
    let id = store
        .define(
            "curve",
            vec![BlockMember::geometry(Value::Curve(Arc::clone(&curve)))],
            &never,
        )
        .unwrap();
    let transform =
        BlockTransform::new([[-2., 0., 0., 5.], [0., 3., 0., 0.], [0., 0., 1., 0.]]).unwrap();
    let instance = store.insert_instance(id, transform).unwrap();
    let leaves = store.explode(instance, 1, &never).unwrap();
    let Value::Curve(shared) = &leaves[0].value else {
        panic!("expected exact curve");
    };
    assert!(Arc::ptr_eq(&curve, shared));
    assert!(shared.geometry.as_ref().unwrap().as_nurbs().is_some());
    assert_eq!(
        leaves[0].transform.apply_point([2., 1., 0.]).unwrap(),
        [1., 3., 0.]
    );
}

#[test]
fn expansion_is_bounded_and_never_removes_the_original() {
    let mut store = BlockStore::default();
    let mut child = store.define("leaf", vec![point(1.)], &never).unwrap();
    for i in 0..20 {
        child = store
            .define(
                &format!("level {i}"),
                vec![nested(child, BlockTransform::IDENTITY); 2],
                &never,
            )
            .unwrap();
    }
    let root = store
        .insert_instance(child, BlockTransform::IDENTITY)
        .unwrap();
    assert_eq!(
        store.explode(root, 128, &never),
        Err(BlockError::ExpansionLimit)
    );
    let calls = std::cell::Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 10
    };
    assert_eq!(
        store.explode(root, 128, &cancel),
        Err(BlockError::Cancelled)
    );
    assert!(store.instance(root).is_some());
    assert_eq!(store.explode_one(root, &never).unwrap().len(), 2);
}

#[test]
fn deep_nesting_and_nonfinite_composition_fail_without_recursion() {
    let mut store = BlockStore::default();
    let leaf = store.define("leaf", vec![point(1.)], &never).unwrap();
    let mut child = leaf;
    for i in 0..MAX_EXPANSION_DEPTH {
        child = store
            .define(
                &format!("deep {i}"),
                vec![nested(child, BlockTransform::IDENTITY)],
                &never,
            )
            .unwrap();
    }
    let root = store
        .insert_instance(child, BlockTransform::IDENTITY)
        .unwrap();
    assert_eq!(
        store.explode(root, 1, &never),
        Err(BlockError::ExpansionLimit)
    );
    let huge = translation(f64::MAX, 0., 0.);
    let large = store
        .define("large", vec![nested(leaf, huge)], &never)
        .unwrap();
    let instance = store.insert_instance(large, huge).unwrap();
    assert_eq!(
        store.explode(instance, 1, &never),
        Err(BlockError::NonFiniteTransform)
    );
    assert_eq!(
        store.explode_one(instance, &never),
        Err(BlockError::NonFiniteTransform)
    );
    assert!(store.instance(instance).is_some());
    assert_eq!(
        BlockTransform::translation([f64::NAN, 0., 0.]),
        Err(BlockError::NonFiniteTransform)
    );
}

#[test]
fn names_invalid_values_and_member_limits_are_checked() {
    let mut store = BlockStore::default();
    let a = store.define(" Bolt ", vec![point(0.)], &never).unwrap();
    assert_eq!(store.find_definition("BOLT"), Some(a));
    assert_eq!(
        store.define("bolt", vec![point(1.)], &never),
        Err(BlockError::DuplicateName)
    );
    let b = store.define("ナット", vec![point(1.)], &never).unwrap();
    assert_eq!(store.rename(b, "Bolt"), Err(BlockError::DuplicateName));
    store.rename(a, "BOLT").unwrap();
    assert_eq!(store.definition(a).unwrap().name(), "BOLT");
    assert_eq!(
        store.define(" ", vec![point(1.)], &never),
        Err(BlockError::InvalidName)
    );
    assert_eq!(
        store.replace_members(a, vec![], &never),
        Err(BlockError::EmptyDefinition)
    );
    assert_eq!(
        store.replace_members(a, vec![BlockMember::geometry(Value::Number(2.))], &never),
        Err(BlockError::UnsupportedGeometry)
    );
    assert_eq!(
        store.replace_members(a, vec![point(f64::INFINITY)], &never),
        Err(BlockError::NonFinitePoint)
    );
    assert_eq!(
        store.replace_members(a, vec![point(0.); MAX_DEFINITION_MEMBERS + 1], &never),
        Err(BlockError::Capacity("members"))
    );
    assert_eq!(store.total_members(), 2);
}

#[test]
fn graph_snapshot_order_and_old_explosion_survive_definition_update() {
    let mut store = BlockStore::default();
    let source = Tree {
        branches: BTreeMap::from([
            (vec![2], vec![Value::Point([3., 0., 0.])]),
            (
                vec![0, 1],
                vec![Value::Point([1., 0., 0.]), Value::Point([2., 0., 0.])],
            ),
        ]),
    };
    let definition = store.define_from_tree("snapshot", &source, &never).unwrap();
    let instance = store
        .insert_instance(definition, BlockTransform::IDENTITY)
        .unwrap();
    let old = store.explode(instance, 3, &never).unwrap();
    assert_eq!(
        old.iter().map(world_point).collect::<Vec<_>>(),
        vec![[1., 0., 0.], [2., 0., 0.], [3., 0., 0.]]
    );
    store
        .replace_members(definition, vec![point(7.)], &never)
        .unwrap();
    assert_eq!(world_point(&old[0]), [1., 0., 0.]);
    assert_eq!(
        world_point(&store.explode(instance, 1, &never).unwrap()[0]),
        [7., 0., 0.]
    );
    assert_eq!(
        store.define_from_tree("cancelled", &source, &|| true),
        Err(BlockError::Cancelled)
    );
    assert!(store.find_definition("cancelled").is_none());
}

#[test]
fn exact_brep_placements_retain_the_original_kernel_value() {
    let brep = Arc::new(crate::kernel_bridge::box_solid(2., 3., 4., &never).unwrap());
    let mut store = BlockStore::default();
    let definition = store
        .define(
            "box",
            vec![BlockMember::geometry(Value::Brep(Arc::clone(&brep)))],
            &never,
        )
        .unwrap();
    for offset in [1., 5.] {
        let instance = store
            .insert_instance(definition, translation(offset, 0., 0.))
            .unwrap();
        let expanded = store.explode(instance, 1, &never).unwrap();
        let Value::Brep(shared) = &expanded[0].value else {
            panic!("expected exact B-rep");
        };
        assert!(Arc::ptr_eq(&brep, shared));
        assert_eq!(
            expanded[0].transform.apply_point([0., 0., 0.]).unwrap(),
            [offset, 0., 0.]
        );
    }
    assert_eq!(Arc::strong_count(&brep), 2);
}

#[test]
fn duplicate_placement_shares_geometry_but_has_independent_transform() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    });
    let mut store = BlockStore::default();
    let definition = store
        .define(
            "mesh",
            vec![BlockMember::geometry(Value::Mesh(Arc::clone(&mesh)))],
            &never,
        )
        .unwrap();
    let original = store
        .insert_instance(definition, BlockTransform::IDENTITY)
        .unwrap();
    let copy = store.duplicate_instance(original).unwrap();
    assert_ne!(original, copy);
    assert_eq!(store.instance(original), store.instance(copy));
    assert_eq!(store.total_members(), 1);
    assert_eq!(Arc::strong_count(&mesh), 2);
    store.set_transform(copy, translation(5., 0., 0.)).unwrap();
    let a = store.explode(original, 1, &never).unwrap();
    let b = store.explode(copy, 1, &never).unwrap();
    for leaf in [&a[0], &b[0]] {
        let Value::Mesh(shared) = &leaf.value else {
            panic!("expected mesh");
        };
        assert!(Arc::ptr_eq(&mesh, shared));
    }
    assert_eq!(a[0].transform, BlockTransform::IDENTITY);
    assert_eq!(b[0].transform, translation(5., 0., 0.));
    store.remove_instance(original).unwrap();
    assert_eq!(
        store.duplicate_instance(original),
        Err(BlockError::MissingInstance(original))
    );
    assert!(store.instance(copy).is_some());
}
