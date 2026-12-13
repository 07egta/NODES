# Object metadata contract

Refs [#1062](https://github.com/07egta/NODES/issues/1062),
[#1052](https://github.com/07egta/NODES/issues/1052),
[#403](https://github.com/07egta/NODES/issues/403). These parent issues are not
closed by this increment.

## Scope

Current main uses `NodeId -> Tree` in `engine::Evaluation`, and the separate
multi-port adapter uses `PortRef -> Tree`. Preview items are node-scoped.
`Graph::bake_node` fixes the evaluated tree on the same node and unbake
restores its inputs. Neither a tree item index nor the address of a shared
geometry allocation is a durable object identifier. Issue #1062 is the owner
of the independent scene and its storage, and #1052 owns topology reference
resolution. PR #941 changes Gumball in app/viewport; #1016 concerns layers.
No scene, viewport, inspector, material engine, geometry, evaluator, import,
file parser or project persistence code is changed here.

## API and semantics

Use one `object_metadata::Store<K>` per document, where K is a stable ID
allocated by the scene owner. Use compact ordered IDs, not a node ID alone
when a node produces multiple objects. Never recycle an ID with retained
metadata. This store contains no geometry.

- `AttributeKey::new(namespace, name)` validates exact namespaces and names.
  Namespace segments start with lowercase ASCII letters, separated by dots;
  remaining characters may also be digits, underscores or hyphens. Attribute
  names and tags support Unicode (including Japanese). Case and Unicode code
  sequences are exact; visually similar strings are not normalized.
- Conventional keys are `design:part_number`, `design:material_name`, and
  `manufacturing:process`. Additional keys such as
  `manufacturing:lot`, `manufacturing:revision` or
  `supplier.jp:製造番号` are ordinary user-defined strings. Part numbers are
  not assumed unique; multiple instances may have the same number. Material
  name is descriptive, not an assignment to the rendering/material system.
- `Patch` sets/removes individual keys and adds/removes exact tags. A present
  empty string is distinct from absence. `Store::apply` stages all selected
  records before mutation, deduplicates selections and rejects conflicting
  tag instructions. Other keys are not overwritten.
- Search is an AND of up to 16 predicates: key presence, exact value,
  substring, namespace, tag, current evaluation revision or direct status.
  Results have deterministic ID order and an exclusive ID cursor; the
  caller can pass a current revision to exclude unresolved generated items.
  This is a bounded scan, not a full-text index, and pages are consistent only
  while the caller keeps the store unchanged.

## Identity and inheritance

Register generated items using an accepted evaluation with a caller-supplied
monotonically increasing document revision, node/port, branch path and item
index. Only present geometry values in non-cancelled successful outputs are
accepted. The revision and location form a binding, not a permanent ID.
The caller must supply the correct document/snapshot pairing; the API does not
infer revision numbers from geometry or authenticate evaluation ownership.

For a confirmed one-to-one correspondence from the scene/reference resolver,
call `remap` with the old expected binding and the new destination.
It rejects duplicate IDs, destination collisions, stale expected bindings,
missing/non-geometry slots and non-increasing revisions before any mutation.
Unmapped entries remain at their old revision, discoverable and intact:
a new item occupying the same path/index cannot inherit them implicitly.
If correspondence is ambiguous, present the unresolved entry to the user.
Splits/merges require a separate explicit policy; do not infer an attribute
merge or propagate a part number to unrelated objects.

For Bake into an independent object, first prepare the geometry and validate
the scene operation, then `copy_to_direct` under a new stable ID. All keys and
tags are copied; subsequent edits are independent. For an explicit conversion
of the same identity, `detach` keeps its attributes and ID, clears the live
binding and retains the old source as provenance only. A stale detach is
refused. Direct edits that preserve the scene identity need no metadata change.
When fixed/unfixed values stay at the same node, pass an explicit confirmed
remap for the new accepted revision (not an automatic index match).

The scene owner must coordinate metadata, geometry, and Undo as one
transaction (the store is cloneable for staging); do not publish an attribute
copy if geometry creation fails. Deletion is explicit via `remove`, not an
effect of a temporarily failed evaluation. Keep the metadata store alive
across reevaluations, not in the temporary preview/evaluator cache.

## Limits

32,768 records; 128 keys and 128 tags per object; 16 KiB UTF-8 payload per
object and 32 MiB aggregate payload (not a precise heap-use ceiling);
4,096 bytes per value; 128 bytes per name/tag; 64 bytes per namespace;
32 path elements; 1,024 records per bulk operation or page.
Insertion and binding lookup use ordered maps; a bulk patch stages only
selected records, and remapping validates its complete batch. Search scans
records after the cursor and stops at the requested page size. No dependencies.

## Validation and remaining integration

`cargo test --locked --test object_metadata` exercises namespace separation,
Japanese values/tags, deduplication, pagination, atomic rollback, value and
payload limits, invalid/cancelled outputs, primary/secondary port separation,
explicit swaps, stale bindings, orphan retention and the existing real
Graph/Evaluator Bake/unbake API. Test code is authored, not executed in the
authoring environment (Rust toolchain and direct clone unavailable).

This is a public runtime API, **not yet a user-visible CAD feature**. In
particular, scene lifetime, actual direct geometry commands, persistent IDs,
undo, save/reopen, import/export mapping and inspector actions need to call
this API from their owning implementations. No .morph schema is altered; the
store is not automatically saved and cannot survive a process restart yet.
No automatic upstream metadata inheritance or split/merge reconciliation is
claimed. Verify fmt, strict Clippy, Linux/Windows tests and then the scene
integration before claiming production readiness.
