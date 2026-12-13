# Table interchange and session data contracts (#1330, #694, #695)

Base inspected: `29305e2b9b9015ac1143966cab004438eed03623`. This is an independent draft against main, not a closure of the three issues.

## Existing work and coordination

- #895 (`da08099034dae8803154a4b740372590d2eb20e0`) adds actual display/gradient nodes using exact packed ARGB in Number, not a new Value variant. Its patch has RGB/HSV, interpolation and ARGB encode/decode. The recorded Check run 47643979546 failed. This PR does not add a competing color type, gradient node, or renderer. An independent fixture verifies the existing linear-sRGB/OKLab utility. Native color semantics and actual gradient-node parity remain with #895.
- #1150 (`0ee3b7781d4a720bd120e0547d9bece64333d93f`) adds a session-local whole-tree Data Dam with a binary pass gate and retained tree. Its Check run 47844901020 reported success. The actual patch handles closed-gate upstream errors, initial empty hold, and reopening. Do not duplicate its held-tree storage. The new ReleaseClock policy must be integrated into that node's staged commit path: compute plan from mode, logical time, and button counter, call the existing pass/hold resolver, adopt the candidate clock only when the corresponding hold/evaluation is accepted. No wall clock or worker scheduling is introduced here; #402 owns actual timer scheduling. A separate gate pulse would lose releases on downstream error, so we deliberately do not advertise a connected automatic Data Dam before integration.
- #1160 (`69e916af5c2e7ba2ac067578f5ecea0ef448d870`) records a selected diagnostic numeric value in the UI, not a graph output. Its Check run 47844542185 failed. The native Data Recorder here uses separate whole-tree session state. Shared app/model/engine/access files need merge reconciliation with #1150 and other pending evaluation/UI PRs.

## Table schema

`Workbook {version:1, sheets:[{name, rows:[[Cell,...],...]},...]}`. Cells are tagged JSON objects with kind and, when present, value. Kinds are missing, text, number (original decimal string), boolean, error and formula (expression plus optional typed cache). No native Text/Null Value was added because that would require coordinated model, scripts, persistence, geometry dispatch and UI changes. Text/Null must never be converted into zero.

- CSV/TSV: UTF-8 with optional BOM, CRLF/LF/CR, quoted delimiters and escaped quotes, embedded newlines. Unquoted empty = missing; quoted empty = text. Quoted numeric text remains text. Finite unquoted numeric strings become Number; whitespace and formatting are preserved as Text where not recognized. No automatic type/header inference beyond that rule. CSV/TSV is one sheet only; sheet name is not stored in CSV. Boolean, errors, formula cells, zero-column rows and spreadsheet-injection-like Text are refused on delimited export, rather than silently converted. CP932/Shift-JIS is not yet supported.
- JSON workbook: preserves sheets, ragged rows and typed cells, including formula expression/cache and numeric spelling. This is a versioned NODES schema, not an arbitrary JSON-object importer.
- XLSX: bounded ZIP central-directory reader (existing 3MF implementation, visibility change only) and existing XML parser, deterministic stored ZIP writer. Workbook relationship order, multiple worksheets, sparse rows/cells, inline/shared strings, plain/rich text runs (text only), numeric lexemes, Boolean, errors, simple formula plus optional cache. No formula is executed. Export of actual formula cells is refused (JSON retains them); ordinary text beginning with '=' is emitted as inlineStr, not formula. External workbook relationships, traversal, XML DTD/entity declarations, malformed ZIP, unsupported formula forms, escaped UTF-16 spelling and unknown cell kinds are rejected. Dates/styles/formatting/merged cells/chart/macros/Excel-specific metadata are not retained; formatted dates are numeric serials. Strict OOXML, XLS/XLSB, password encryption and ZIP64 are not supported. Excel/LibreOffice real-runtime round trips are not yet verified.
- Limits: 4 MiB compressed/input/output; XML extracted aggregate 8 MiB and 4 MiB per part; 64 sheets; 32 KiB per cell text; rows + cell slots <= existing MAX_ITEMS (16,384); expanded shared-string payload <= 4 MiB. Do not allocate sparse gaps or repeated shared text before checking budgets. Existing baked data and project size ceilings also apply.

## Native numeric projection and CLI

Each source cell maps to {sheet;row;column}, zero-based; missing and explicitly skipped non-numeric cells become explicit empty branches. Empty rows map to {sheet;row}. Original workbook remains separate; sheet names and text are not retained inside numeric graph. Default strict projection refuses text, Boolean, error and formula cells. Explicit skip reports every skipped path. Numeric decimal lexeme remains in workbook; graph uses finite binary64 and rejects unsafe large integer magnitudes and underflow. Binary64 cannot preserve arbitrary decimal exactness. For arbitrary numeric graph branches the separate tree JSON format stores exact paths and finite binary64 decimal round trips (including signed zero).

Existing Graph::bake_node is reused; file I/O is never invoked during evaluation. A fixed Number node is generated with its entire tree, compatible with old project schema. It is a snapshot, not a new live external reference node. Removing fixed status returns the ordinary Number node. The user explicitly imports/exports through CLI; no auto-refresh, native Text/Null ports, GUI file chooser, schema-column selector, or automatic file permission policy is claimed. Current graph API deliberately rejects executable/unsupported nodes, including a live session recorder; export such recorder data through the adopted-tree Recorder API's publish_fixed or manually fix the output in the desktop.

Examples from the repository root:

```sh
nodes-cli table-convert examples/data/measurement.csv measurement.xlsx
nodes-cli table-convert measurement.xlsx measurement.json
nodes-cli table-import-skip-text examples/data/measurement.csv measurement.morph
nodes-cli tree-export measurement.morph 0 exact-tree.json
nodes-cli tree-import exact-tree.json restored.morph
nodes-cli table-export restored.morph 0 report.xlsx
```

The numeric graph-to-table exporter emits one row per original branch, path as a text field followed by values. This table layout is not the exact tree inverse; use tree-export/tree-import for exact paths. Output is written via existing atomic persistence, only to explicitly chosen files and never to the input itself. Restricted CLI graph evaluation policy remains unchanged.

## Data Recorder node

The registered `data_recorder` node accepts a whole Tree plus scalar capacity and reset epoch. It records changed input only (bitwise equality for Number/Point and immutable shared geometry identity), keeps empty branches, and prepends a sample index to each original path. Empty tree is recorded as an empty branch. The indices are relative to retained history and are renumbered after eviction; they are not stable external IDs. Per-recorder caps: 1–1024 samples, 32,768 logical weight, MAX_ITEMS branches/items, one reserved path depth. At most 16 active native recorders in an evaluator. No claim about measured heap bytes or wall-clock performance.

Session history commits only after evaluation accepts the result within the output budget; cancelled evaluation discards staged states. The worker checkpoints state before evaluation and restores it for abandoned/cancelled diagnostic results. New/open/recovery documents reset history; disabled/deleted/fixed node histories are pruned on a successful evaluation. A changed data wire or reset epoch starts a fresh history. This is runtime state, not Undo or persisted document history. Native recorder in a Cluster explicitly fails, and restricted graph API does not permit it. The general Recorder API also accepts caller-adopted monotonic serials and can publish a fixed tree snapshot atomically using the existing graph codec.

## ReleaseClock contract

Manual: release only when explicit press counter increases. Automatic: release immediately on entry or interval change, then at or after interval elapsed; explicit press overrides and restarts interval. No catch-up loops. Non-monotonic time/counter and zero interval are rejected. plan returns a candidate next state and release bool, and must be committed only after the actual Data Dam hold succeeds. This is intentionally a pure deterministic policy, not an actual auto-updating Data Dam node yet.

## Verification / remaining

`cargo test --locked --test tabular_session_contracts` includes Japanese, BOM/quotes, malformed and oversized input, sparse XLSX, multiple sheets, inert formula/cache, traversal, numeric precision, fixed graph serialization, recorder limits/reset/cancellation, deterministic release boundaries, and color references. Existing Check workflow builds/tests Linux and Windows; develop branch triggers push CI on the head SHA. No local Rust compiler, Cargo, rustfmt, direct repository clone or Excel/GH installation is available in this environment. Actual CI and manual desktop/file interoperability remain required. Do not label these authored tests as passing without corresponding CI evidence. No new Cargo dependencies or dependency/license changes.

Outstanding: live table nodes and GUI chooser, column schema/types and legacy Japanese code pages, arbitrary JSON mapping and native Text/Null, real Excel parity (including external/metadata/date/format handling), gradient node merge and CI, and integration of the release policy with #1150 and timer #402. Do not close #1330/#694/#695 or merge until the remaining acceptance criteria are reviewed.
