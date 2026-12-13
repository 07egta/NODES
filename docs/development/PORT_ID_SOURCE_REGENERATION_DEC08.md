# Port identity during source regeneration — #1396 (supplement)

Pinned main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

#1605 owns duplicate declared-ID rejection and catalog/display-order/recreated-node fixtures. This independent supplement exercises **source regeneration while the authored NodeId stays the same**: live → frozen → live vector, and frozen → live Dispatch. The current tagged contract is not a native dynamic-port schema. Each endpoint is (NodeId, PortId); display labels, order and availability are not identity.

Observed by source inspection: the lowering path already rejects named A/B requests from a baked Dispatch because a fixed node stores only one primary tree. The gesture-start path accepts them anyway (checks only the kind-level declarations). Reject these unavailable gestures immediately, preserving declaration IDs and primary access. This is not the duplicate-ID fix in #1605; both guards must be retained if integrated. No change to lowerer, save codec, registry, evaluator or UI.

Independent fixture uses literal port numbers, asymmetric exact expected values, same authored identity, duplicate Japanese names, regenerated source values, and a fresh tagged reopen. It verifies that A/B are not silently mapped to primary while baked, refusal leaves bytes/lease/history unchanged, and the same A/B IDs work again after unbake. Freezing is done on sources without incoming typed wires, not a new typed bake command.

Local cargo/rustfmt unavailable and direct Git DNS failed. No compile, fmt, execution, GUI, GH1/GH2 or native dynamic-port certification claimed. Standard Check runs Linux formatting/Clippy/all targets and Windows all targets; confirm on candidate SHA. Focused command: `cargo test --locked --test port_identity_source_regeneration_dec08`.

Keep Draft; do not merge or close #1396. Shared `session.rs::begin_wire` with #1605 has adjacent but different checks; reconcile at integration, never cherry-pick over its duplicate-ID guard.
