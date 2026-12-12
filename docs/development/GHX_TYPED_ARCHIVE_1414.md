# GHX typed defaults and opaque archive verification — #1414 / #1048 / #261

Pinned base: `29305e2b9b9015ac1143966cab004438eed03623`. Partial migration improvement; do not close the parent issues.

## Product change
The legacy scalar importer treated all recognized number type names as f64 text, ignored type_code, and accepted fractional or out-of-range serialized integers. The GH_IO type enum distinguishes int32 (3), int64 (4), single (5), double (6), decimal (7). The importer now rejects contradictory/unknown codes, checks integer syntax and range, checks exact int64-to-f64 conversion, parses single precision before promotion, and refuses decimal rather than silently changing its precision/type. Untyped legacy numeric defaults remain supported. The existing native parameter range still applies; native numbers do not retain GH_IO storage tags. Inspect/prepare_import retains original XML and typed attributes when inspection succeeds; strict conversion supplies the refusal reason. This is not a general typed GH data-tree converter.

## Independent tests
- Six scalar cases compare independently specified XYZ values before and after normal persistence encode/decode. No codec change.
- Twelve malformed/unsupported type cases assert refusal and exact source retention.
- The self-authored typed-cluster-opaque-1414.ghx uses synthetic GUIDs and a synthetic opaque cluster payload, with distinct output indices (including unused Z), two ordered fan-ins, missing GUID, sparse paths, an empty branch, Boolean/int64/text and byte payloads. It tests inspection -> inert JSON -> exact original GHX -> inspection and compares all serialized metadata. It is **not** a real GH Cluster serialization fixture and does not claim runnable native clusters, XYZ/Sort List/Dispatch equivalence, GHX export or binary GH support.

## Official references (GH1; not a complete GHX format specification)
- https://developer.rhino3d.com/api/gh1/type/gh-io.types.gh-types/ — separate serialization types.
- https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.igh-param/ — ordered source list and indexed insertion.
- https://developer.rhino3d.com/en/guides/grasshopper/simple-parameters/ — persistent values are distinct from volatile evaluation data.
- https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.special.gh-cluster/ — clusters expose parameter connections; not proof of private archive layout.

## Coordination and remaining work
- #1123 owns reviewed native wire mappings, explicit endpoint GUIDs and licensed Speckle sample; exact head cb178c9df29889212f956597a129d229b5a8f3b9 failed Linux formatting (run 47938727639; Windows skipped).
- #1234 owns export golden checker and licensed sample; exact head 8e6c5de7b7e302e8f9b24c7b0eb4489f1964143f Check 47938888628 and fixture 47938888744 succeeded. It has no production exporter.
- #857 owns identity/modifier handling in ghx.rs; #1100 owns the migration-report CLI; #1117 owns native ordered fan-in. This change is confined to scalar_default plus independent tests and docs; no changes to their branches, registry, native evaluator, common codec, workflow, or other CAD formats.
- Real permitted XYZ/Dispatch/Sort List/Cluster archives, GH1/GH2 runtime comparison, automatic native multiport/cluster migration, GHX writer and semantic roundtrip remain unverified or unimplemented. Do not mark issues complete or merge without integration and exact-head CI.
- Local Rust toolchain/direct git DNS unavailable; require GitHub Check. Run cargo test --locked --test ghx_typed_archive_1414, cargo fmt --all -- --check, cargo check --all-targets --locked, cargo clippy --all-targets --locked -- -D warnings and cargo test --all-targets --locked.
