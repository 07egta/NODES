# Gumball direct edit

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`.

Scope: dedicated interaction state and viewport overlay, with existing Move / Rotate / ScaleXyz graph nodes for non-destructive editing. No change to snapping, history, renderer, transform algorithms or saved schema. Select one visible, evaluated node; reject stale results and unsupported exact shape types rather than tessellating silently. A terminal Output may be reconnected to a new transform chain; other nodes get a new downstream branch. Existing upstream nodes and unrelated wires remain unchanged.

Reviewed the Gumball issue searches (no exact matches), and open viewport PRs #925, #924, #922, #898, #697, #702, #617 and app history #919. Shared integration files are not exclusive; keep hooks narrowly scoped and review conflicts before integration. Local Rust toolchain and native GUI are unavailable; record CI results separately.
