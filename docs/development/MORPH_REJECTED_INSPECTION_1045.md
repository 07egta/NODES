# Rejected .morph document inspection (#1045)

Independent increment on main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. See #1118 for explicit
manual save, backup, copy and reload; #1117 for the ordered native model.
This PR does not change either branch, add a graph, or change the on-disk
schema. #312, #867, #855, #873, #876 were merged when inspected; #746 is an
opt-in experimental editor, not a native ordinary save path.

## Read-only boundary

`MorphInspection::open` and `from_bytes` use the same bounded reader and
strict `PortProject::decode` as existing port documents. A successful
document contains the migrated v1 or exact tagged v2 model. A rejected
but syntactically valid JSON document retains its exact bytes, including
formatting, unknown records, names, types and signed zero. Its canonical
decoder error remains authoritative and it cannot yield an editable graph.
Malformed JSON or over-limit files fail inspection. Neither open nor
inspection writes to disk, evaluates code, or repairs endpoints.

Advisory diagnostics identify unknown node kinds (including nested legacy
cluster graphs), missing nodes, unknown stable output IDs, unknown input
keys, incompatible types, duplicate routes and unsupported same-input
ordered fan-in. The hint scan is bounded to 128 reports and a bounded graph
nesting depth. JSON Value is used only after strict rejection; duplicate
structural fields are never accepted by a fallback decoder. Hints can be
incomplete for malformed structure or future schemas, so they must not be
used to authorize repair. The original byte sequence remains the recovery
source. Copy/save policy remains with the existing manual writer and #1118.

## Acceptance / outstanding integration

Existing v1 stock example migrates and downgrades with stable metadata and
parameter bits. A known v2 XYZ test checks stable IDs, wire order and
registry-derived labels/types, not serialized descriptor records.
A rejected future-node fixture exercises unknown data and ordered fan-in
without pretending that either is supported by the current editable graph.
Tests also cover nested legacy unknown kinds, duplicate fields, malformed
JSON, future version, oversized source, diagnostic truncation, fan-in with
only known nodes, and actual file-open byte preservation.

Native fan-in and declared extra output metadata still require #1117; its
current OutputPort label is static and must gain a lossless owned-label
or registry-resolution contract before arbitrary stored descriptors can
be decoded. Normal GUI save/load and editable unknown placeholders still
require coordinated integration; autosave, evaluator and canvas are untouched.
Unknown documents are read-only, not silently converted to placeholders.
Do not close #1045 or merge as complete until all acceptance checks pass.

Run on the exact PR head:
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test morph_inspection_1045
cargo test --locked --test dispatch_named_ports
cargo test --all-targets --locked
```

Local cargo/rustc/rustfmt and direct Git network were unavailable; tests
were added but not executed locally. Verify exact-head CI, including Windows.
