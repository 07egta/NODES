# Cross-reader check: trimmed quarter-hyperboloid STEP files

The optional fixture emitter creates six files in a **new** directory: a
handwritten source and actual NODES writer output for both an axis-aligned and
a rigidly tilted/translated open face and an inward-oriented open face. The external check reads the three NODES
outputs. The handwritten inputs intentionally exercise a minimal shell-root
import; OCCT 7.8.1.1 did not transfer their unlinked representations as product
roots, so they are not reader-compatibility evidence.

From the repository root, with the optional `OCP` Python module installed:

```sh
NODES_QUARTER_STEP_FIXTURE_DIR=quarter-step-out cargo test --locked -p solidcraft-kernel --lib emit_quarter_hyperboloid_step_for_external_reader -- --ignored
python -B crates/sc-kernel/tests/fixtures/quarter_hyperboloid/check_occt.py quarter-step-out
```

The check uses adaptive surface integration, validates topology (one open
shell, one face, one boundary wire, four edges, zero solids), and checks
analytic surface positions, outside points and the authored normal direction. Verified in
Linux with OCP 7.8.1.1. This does not require OCP for ordinary Rust tests and
does not establish compatibility for other faces, other readers or Windows.
