# STL / OBJ bounded I/O

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`. Related issue: #261. Existing open PRs #471 (OBJ object welding), #541 (ASCII solid welding), #588 (binary degenerate facets), #595 (ASCII line endings), #704 (export contact diagnostics), #898 (topology audit) retain their own responsibilities. Their changed paths were inspected; this task avoids those algorithm changes. Shared files require renewed diff checks before merge.

Scope: reduce allocation/copying in import finalization and export serialization; preserve public limits, geometry validation, ordering, atomic writes and existing format semantics. Add focused regression and scale benchmark. No mesh repair, simplification, renderer, PLY, 3MF, graph or saved-schema changes.

Native Rust execution is unavailable in the current chat container (no rustc/cargo; GitHub DNS unavailable); use GitHub connector for source and commits. Do not claim measured native performance or merge before exact-head CI.
