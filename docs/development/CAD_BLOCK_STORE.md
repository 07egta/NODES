# CAD block store (session API)

Related: #1056 (shared definitions and instances), #1062 (scene object integration), #1050 (direct CAD). Inspected main `b6adb9e7688104acc1971ac87c617ca8b9fc0699`, existing `model::Value`, Bake in `src/baked.rs`, and layer PR #1016. No dedicated block-definition module or matching title PR was found in the inspected tree/searches. The current graph/preview model is node-ID based; independent scene objects remain #1062. Node clusters are graph templates, not geometry block instances.

## API contract

- `nodes::blocks::BlockStore`: one store per scene. Stable typed session IDs; names trimmed and Unicode-lowercase unique (not full Unicode normalization).
- `define`, `define_from_tree` (explicit deterministic graph-output snapshot), `replace_members`, `rename`, `insert_instance`, `set_transform`, `retarget`, `usage`, `remove_instance`, `remove_definition`.
- Members can be point, curve, mesh, exact surface, solid, B-rep or cage values, or nested block references. Numeric/G-code values are not CAD objects. Shape validity beyond finite point coordinates is the existing shape producer's responsibility. A definition is an explicit snapshot of a value, not a hidden live graph connection.
- Each instance stores only an ID and a finite affine matrix. Geometry is not duplicated; existing Arc-backed values are shared. Replacing a definition changes all placements on subsequent resolution. Previous exploded descriptors remain independent snapshots.
- Coordinates are definition-local. Compose parent * child, with the rightmost transform applied first. Base points may be represented through local member offsets. Reflections and nonuniform scales are retained, not approximated; singular finite matrices can be represented but exact materializers may refuse them.
- `explode_one` returns one-level placements; `explode` returns recursively flattened exact geometry + world affine placements. These operations do not mutate the store. The scene adapter should assign new IDs, insert all results and remove the original placement in one transaction. This is not world-coordinate kernel baking, nor a renderer implementation.
- Mutation rejects missing references, cycles, duplicate names and excessive counts before altering the store. Referenced definitions cannot be deleted. Usage reports direct instance IDs, individual nested member positions, and all affected top-level instances.
- Expansion is iterative and bounded by count, work and depth, with cancellation and no partial result. Definitions can have deeper chains than the expansion budget; such expansions return an explicit error. The store bounds reference/member counts, not bytes of externally supplied geometry.

## Minimal use

```rust
use nodes::blocks::{BlockMember, BlockStore, BlockTransform};
use nodes::model::Value;

let mut blocks = BlockStore::default();
let part = blocks.define("part", vec![BlockMember::geometry(Value::Point([1., 0., 0.]))], &|| false)?;
let placement = blocks.insert_instance(part, BlockTransform::translation([10., 0., 0.])?)?;
let flat = blocks.explode(placement, 100, &|| false)?;
# Ok::<(), nodes::blocks::BlockError>(())
```

## Verification and remaining integration

Eleven focused unit tests cover noncommuting transforms, updates, local edits, missing references, atomic cycle rejection, nested usage, 10,000 mesh placements with Arc identity and reference-count assertions, exact NURBS and B-rep preservation, graph-output snapshot order, cancellation, depth/expansion limits and name/value validation.

Run `cargo fmt --check`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --lib blocks::tests`, and the repository CI. No measured memory/RSS or speed comparison with Rhino is claimed. The local editing environment lacks Rust tooling and direct Git checkout; authored tests are not yet verified.

Deliberately no changes to GPU instancing, layers, external references, node clusters, or the .morph schema. GUI commands, persistent scene integration, global undo, actual world-coordinate kernel transforms, file round trips and Windows UI verification remain follow-up integration with #1062/#1056; this is a session-only block API and does not close those issues.

`duplicate_instance` allocates a fresh placement ID without cloning the definition or its geometry, and leaves transform and retarget edits independent. Added a regression with Arc identity, transform isolation, and removed-ID rejection. This is not a persistent scene or a measured RSS benchmark.
