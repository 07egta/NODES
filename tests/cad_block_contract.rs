use nodes::blocks::{BlockError, BlockMember, BlockStore, BlockTransform, DefinitionId};
use nodes::model::{Mesh, Value};
use std::sync::Arc;

fn never() -> bool {
    false
}

fn point(x: f64) -> BlockMember {
    BlockMember::geometry(Value::Point([x, 0.0, 0.0]))
}

fn nested(definition: DefinitionId, x: f64) -> BlockMember {
    BlockMember::Instance {
        definition,
        transform: BlockTransform::translation([x, 0.0, 0.0]).unwrap(),
    }
}

fn translation(x: f64) -> BlockTransform {
    BlockTransform::translation([x, 0.0, 0.0]).unwrap()
}

fn world_point(value: &nodes::blocks::PlacedGeometry) -> [f64; 3] {
    let Value::Point(point) = &value.value else {
        panic!("expected point geometry");
    };
    value.transform.apply_point(*point).unwrap()
}

#[test]
fn repeated_placements_share_geometry_and_keep_independent_transforms() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        triangles: vec![[0, 1, 2]],
    });
    let mut store = BlockStore::default();
    let definition = store
        .define(
            "shared plate",
            vec![BlockMember::geometry(Value::Mesh(Arc::clone(&mesh)))],
            &never,
        )
        .unwrap();
    let first = store
        .insert_instance(definition, translation(10.0))
        .unwrap();
    let second = store
        .insert_instance(definition, translation(20.0))
        .unwrap();

    let first_leaf = store.explode(first, 1, &never).unwrap().remove(0);
    let second_leaf = store.explode(second, 1, &never).unwrap().remove(0);
    let (Value::Mesh(first_mesh), Value::Mesh(second_mesh)) =
        (&first_leaf.value, &second_leaf.value)
    else {
        panic!("expected shared mesh geometry");
    };
    assert!(Arc::ptr_eq(&mesh, first_mesh));
    assert!(Arc::ptr_eq(&mesh, second_mesh));
    assert_eq!(
        first_leaf.transform.apply_point([1.0, 2.0, 3.0]).unwrap(),
        [11.0, 2.0, 3.0]
    );
    assert_eq!(
        second_leaf.transform.apply_point([1.0, 2.0, 3.0]).unwrap(),
        [21.0, 2.0, 3.0]
    );

    store.set_transform(first, translation(-4.0)).unwrap();
    let first_after = store.explode(first, 1, &never).unwrap().remove(0);
    let second_after = store.explode(second, 1, &never).unwrap().remove(0);
    assert_eq!(
        first_after.transform.apply_point([1.0, 0.0, 0.0]).unwrap(),
        [-3.0, 0.0, 0.0]
    );
    assert_eq!(
        second_after.transform.apply_point([1.0, 0.0, 0.0]).unwrap(),
        [21.0, 0.0, 0.0]
    );
}

#[test]
fn definition_replacement_updates_direct_and_nested_placements() {
    let mut store = BlockStore::default();
    let part = store.define("part", vec![point(1.0)], &never).unwrap();
    let assembly = store
        .define("assembly", vec![nested(part, 2.0)], &never)
        .unwrap();
    let direct = store.insert_instance(part, translation(10.0)).unwrap();
    let nested_root = store.insert_instance(assembly, translation(20.0)).unwrap();

    store
        .replace_members(part, vec![point(4.0)], &never)
        .unwrap();
    assert_eq!(
        world_point(&store.explode(direct, 1, &never).unwrap()[0]),
        [14.0, 0.0, 0.0]
    );
    assert_eq!(
        world_point(&store.explode(nested_root, 1, &never).unwrap()[0]),
        [26.0, 0.0, 0.0]
    );

    store.set_transform(direct, translation(-3.0)).unwrap();
    assert_eq!(
        world_point(&store.explode(direct, 1, &never).unwrap()[0]),
        [1.0, 0.0, 0.0]
    );
    assert_eq!(
        world_point(&store.explode(nested_root, 1, &never).unwrap()[0]),
        [26.0, 0.0, 0.0]
    );
}

#[test]
fn deleted_or_retargeted_references_never_leave_a_dangling_definition() {
    let mut store = BlockStore::default();
    let leaf = store.define("leaf", vec![point(1.0)], &never).unwrap();
    let parent = store
        .define("parent", vec![nested(leaf, 2.0)], &never)
        .unwrap();
    let root = store
        .insert_instance(parent, BlockTransform::IDENTITY)
        .unwrap();
    let before = store.instance(root).unwrap();

    let stale = store.define("stale", vec![point(9.0)], &never).unwrap();
    store.remove_definition(stale, &never).unwrap();
    assert_eq!(
        store.insert_instance(stale, BlockTransform::IDENTITY),
        Err(BlockError::MissingDefinition(stale))
    );
    assert_eq!(
        store.retarget(root, stale),
        Err(BlockError::MissingDefinition(stale))
    );
    assert_eq!(store.instance(root), Some(before));

    let original_members = store.definition(parent).unwrap().members().to_vec();
    assert_eq!(
        store.replace_members(parent, vec![nested(stale, 0.0)], &never),
        Err(BlockError::MissingDefinition(stale))
    );
    assert_eq!(
        store.definition(parent).unwrap().members(),
        original_members.as_slice()
    );
    assert_eq!(
        store.remove_definition(leaf, &never),
        Err(BlockError::DefinitionInUse(leaf))
    );

    store.remove_instance(root).unwrap();
    assert_eq!(
        store.remove_instance(root),
        Err(BlockError::MissingInstance(root))
    );
    assert_eq!(
        store.remove_definition(leaf, &never),
        Err(BlockError::DefinitionInUse(leaf))
    );
    store.remove_definition(parent, &never).unwrap();
    store.remove_definition(leaf, &never).unwrap();
}

#[test]
fn handles_from_another_store_are_rejected_instead_of_aliasing_local_ids() {
    let mut source = BlockStore::default();
    let foreign_definition = source
        .define("source definition", vec![point(1.0)], &never)
        .unwrap();
    let foreign_instance = source
        .insert_instance(foreign_definition, BlockTransform::IDENTITY)
        .unwrap();

    let mut target = BlockStore::default();
    let local_definition = target
        .define("target definition", vec![point(2.0)], &never)
        .unwrap();
    let local_instance = target
        .insert_instance(local_definition, BlockTransform::IDENTITY)
        .unwrap();

    // Both stores start their local counters at zero; namespace identity must
    // still distinguish their handles.
    assert_eq!(foreign_definition.get(), local_definition.get());
    assert_ne!(foreign_definition, local_definition);
    assert_ne!(foreign_instance, local_instance);
    assert!(target.definition(foreign_definition).is_none());
    assert!(target.instance(foreign_instance).is_none());
    assert_eq!(
        target.insert_instance(foreign_definition, BlockTransform::IDENTITY),
        Err(BlockError::MissingDefinition(foreign_definition))
    );
    assert_eq!(
        target.retarget(local_instance, foreign_definition),
        Err(BlockError::MissingDefinition(foreign_definition))
    );
    assert_eq!(
        target.define(
            "invalid foreign reference",
            vec![BlockMember::Instance {
                definition: foreign_definition,
                transform: BlockTransform::IDENTITY,
            }],
            &never,
        ),
        Err(BlockError::MissingDefinition(foreign_definition))
    );
    assert_eq!(
        target.remove_instance(foreign_instance),
        Err(BlockError::MissingInstance(foreign_instance))
    );
    assert_eq!(
        target.instance(local_instance).unwrap().definition,
        local_definition
    );
}
