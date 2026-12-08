# Output port metadata display (2026-12-08)

Pinned main: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Independent draft; no merge.

The ordinary canvas continues to expose its existing primary socket; the typed
wire beta exposes its existing coordinate buttons; the experimental inspector
adds a separate collapsed declaration panel for existing named rows. Available
outputs and wire/evaluation contracts do not change.

## Provenance and language

- `src/multi_port.rs`: exact kind-scoped declared output ID, label, type,
  primary and coordinate projection declarations. Invalid IDs never resolve to
  the primary slot. A/B are not X/Y.
- `src/model.rs`: DataType labels and Point and Reroute NodeSpec descriptions.
  Point explicitly documents mm; that does not establish units for every
  Point-typed producer (including vectors). Other output units remain unknown.
- `src/gh_sets.rs`: Dispatch's documented true/nonzero and false/zero pattern
  and legacy side selector. Conditions are declared semantics, not a claim
  that a particular evaluation has succeeded.
- Japanese/English field headings and translations of these explicit facts
  are displayed together; Japanese-only node descriptions are retained as
  separately labelled original source text on primary output. This is not a
  global locale preference or an exhaustive translation catalog.
- Missing facts are explicitly "未定義 / Not specified". Generic primary
  "Result" is a declared label, not a fabricated output-specific meaning.
  No evaluated-data access, node IDs, SDK, schema, compatibility mapping or
  persistence changes.

## Checks and GUI reproduction

- `cargo test --locked --bin NODES output_port_metadata::tests` (four unit
  fixtures; authored, not run locally).
- `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo test --all-targets --locked` (existing Check workflow).
- Ordinary editor: hover Number, Point, Dispatch primary and (with type hints
  enabled) reroute. Check both languages, declared vs observed values, unknown
  fields and unchanged probe and right-click behavior.
- Experimental typed-port editor: hover X/Y/Z on Point and Construct Vector;
  check distinct component labels, mm only for declared Point, unchanged
  click and keyboard selection. In the experimental port inspector expand
  Output metadata on A/B and on an unwired named output, without computing.
  Ensure only the existing output's declaration is shown.
- The container has no Rust toolchain and cannot resolve GitHub for direct
  cloning; GUI/Windows physical verification and CI result are not yet proven.
  Use the exact push HEAD check; PR checks can test a synthetic merge commit.

## Coordination

Reviewed shared-file patches in #1578 (evaluated probe result), #1451
(inspector evaluated-data and heading), #1115 (keyboard accessibility), #703
(hover type hints). This patch adds only declaration display calls and a
separate inspector section; #1578 and #1451 retain evaluation ownership.
Shared canvas/editor files can still require merge conflict resolution.
No new dependency or workflow file.
