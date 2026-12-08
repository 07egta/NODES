# Canvas background grid

Draft work declaration: display-only adaptive dot lattice. Base `54b8034b38e25038460ccc14e0ae30952ddf6565`. The existing 24-world-unit snap lattice, layout commands, canvas coordinate conversion, input navigation and shared render infrastructure remain unchanged. Keep the existing dot appearance rather than introducing thin continuous lines. Add scale-transition, theme, DPI, clipping and work-count fixtures; measure headless CPU paint/tessellation separately from native GPU presentation. No merge requested.
