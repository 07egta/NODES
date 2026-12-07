# CAD object metadata

Base main: b6adb9e7688104acc1971ac87c617ca8b9fc0699.

Refs #1062, #1050 and #403. This work implements a runtime metadata API, not an
independent scene, persistence or inspector. Current model::Value and Tree have
no general-purpose object attributes. Existing baked::bake_node fixes values,
not independently editable scene objects. Kernel native metadata describes
geometry history/paint, not manufacturing data. #1016 (layers), #1005 (mesh
vertex/triangle attributes), #1021 (inspector) and #941 (Gumball) are separate.

Design: caller-owned stable object identities, namespaced text fields, standard
part/material/manufacturing keys, exact tags, bounded transactional bulk edits
and explicit copy/merge with conflict rejection. A selected Tree item is a
snapshot, not a persistent identity. A direct edit or confirmed regeneration
must preserve the existing identity or explicitly transfer metadata. Never infer
correspondence from index or geometric equality.

No changes to inspector, layer/material systems, parser, graph schema, baked
codec or persistence. No new dependencies. Local GitHub DNS and Rust toolchain
unavailable; exact-head CI required. This is the initial scope declaration.
