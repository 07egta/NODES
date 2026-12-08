# Canvas background grid (display only)

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

Scope: preserve the existing dot grid and its world lattice; adapt only the painted density, fade between nested powers of two, align marks to physical pixels, and batch the visible marks. Preserve the theme tokens, hide-grid switch, GRID snap constant, camera/coordinate transforms, alignment, minimap and shared renderer. No new dependency or persisted state.

Validation plan: analytic lattice, threshold continuity, DPI/pan, contrast, hidden/invalid inputs and bounded primitive count fixtures; optional CPU mesh/shape construction timing; exact-head Check and manual Windows GUI review. No measured result yet. Keep Draft until review; do not merge.

Coordination: #891/#1132 own layout/snap; #1214 owns HiDPI coordinate/zoom regression, #1194 owns virtualization, #1517 owns interactive shading/performance. No changes to their code paths.
