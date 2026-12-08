# CAD typed reference operation (stacked draft)

Starting main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Main lacks the independent CAD scene; this change depends on #1134 and #1222, pinned to #1222 head `98a684a8be438ce9e5f8871564aedf6338bb83ae`. #1464 is a persistence/lifecycle fixture sibling, #1155 owns topology IDs, #1471 owns CAD layer/object presentation. No changes to those branches, scene, geometry, Bake codec, topology, or persistence.

- Select one node, inspect an unconnected explicit geometry input, and choose CAD 参照を設定…; object name and stable scene object number are listed without decoding every geometry per frame.
- Point/Curve/Mesh parameter nodes are present. No standalone ParamSurface exists on the pinned base; existing Surface ports (e.g. SurfaceArea) are supported without introducing a node kind.
- The existing CAD snapshot Reroute and ordinary wire are created in a detached candidate Project. The original node and its other inputs are preserved. Existing connected/frozen inputs are not overwritten. Unsupported or missing selection, cancellation, and a possible explicit-refresh cycle do not modify the document.
- The CAD API is explicit-refresh, not a live viewport association. Disconnecting a wire retains the reference node; its lifecycle remains the scene owner's contract. The picker shows objects by ID, not by screen hit; a native viewport picker and integrated CAD workspace are outside this draft.
- Verify `cargo test --locked --test cad_parameter_reference` and Windows interactive Inspector: select four supported input types, cancel/open elsewhere, disconnect, attempt wrong/missing object and inspect history/undo. Local cargo/rustfmt absent and direct GitHub clone failed DNS; no local execution or Windows GUI claims.
