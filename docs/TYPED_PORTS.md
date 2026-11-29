# Typed port contracts (Ω03)

The existing project and evaluator still store `Value::Number(f64)`, point coordinates and geometry in `Tree`. This change deliberately does not alter saved project files, introduce new runtime Value variants, or declare single-output node definitions migrated to multiple outputs.

## Compatibility policy

| Source → target | Verdict | Runtime behavior |
| --- | --- | --- |
| Same concrete legacy type | Exact | Preserve value |
| Concrete → Any / supported geometry union | Lossless | Preserve value |
| Any or geometry union → narrower compatible legacy type | Checked | Validate every actual item |
| Number → integer-constrained input | Checked | Require finite integral value and existing port bounds; no rounding |
| Future i64 → f64 | Checked | Use exact round-trip helper; reject inexact values |
| f64 → future i64 | Checked | Require finite integral in-range value; reject negative zero |
| Point ↔ Vector | Explicit | Require an explicit origin/position interpretation; not an automatic cast |
| Same-dimension distinct quantity units | Explicit | Explicit scale conversion; warn that rounding may occur |
| Different dimensions / incompatible geometry / list ↔ tree | Incompatible | Do not silently convert |

Integer descriptors on current ports describe a constraint, not an i64 storage guarantee. DataType::Number represents the legacy f64 item; DataType::Cage is the current SubD representation. Atom reuses existing DataType rather than duplicating it. The new descriptors add Boolean, Integer, String, Vector, Plane, Domain, Matrix, Quaternion, Transform, Field, Graph, Function, Color, List, DataTree, Tuple, Union, Optional, Quantity and Generic for subsequent runtime migration. A target union accepts an alternative; a source union must satisfy the target for every alternative. Optional narrowing requires an explicit operation. Generic binding is structural, exact and transactional; ambiguous union inference is unsupported.

## Integration

Graph connect/validation, evaluator item validation, node suggestion filtering and canvas wire highlighting share the compatibility contract. Checked sockets are amber and include textual warnings. Integer-constrained ports have a distinct color and label. The local JSON catalog exposes additive port_type and output_port_type descriptors while retaining the old kind/output fields and API version. Input access (Item/List/Tree etc.) remains separate from the item type. infer_tree_type can inspect actual mixed runtime trees without altering them.

This foundation intentionally does not implicitly reinterpret Point as Vector, install an external dependency, or introduce unchecked conversion. New runtime variants, propagation of generic bindings through graph edges, persisted units, actual multi-output IDs and per-output metadata remain follow-up work. Explicit conversion helpers are tested as standalone APIs, not wired into old Value evaluation until their real runtime types exist.
