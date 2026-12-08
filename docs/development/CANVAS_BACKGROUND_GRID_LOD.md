# Canvas background grid LOD

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

Scope: existing dot-grid display only. Preserve the snap lattice (`GRID`), coordinate conversion, arrangement, gestures, and shared renderer. Plan: nested powers-of-two display spacing, fade fine dots toward the theme background, align display-only marks to physical pixels, batch marks into one mesh, bound the number of marks, add deterministic display fixtures and informational CPU timings. Physical GUI review remains required.
