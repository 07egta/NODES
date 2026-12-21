# Variable output ports: main-boundary audit

Refs #1403 (audit only; do not close), #1042, #1044, #1045, #1046.

Audited main: `54b8034b38e25038460ccc14e0ae30952ddf6565`. This is a negative compatibility
fixture against the existing experimental tagged port graph, not a new dynamic
port implementation or a claim that the normal desktop supports it.

## Source findings

- [Node / NodeSpec](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/model.rs#L2664-L2687)
  has per-node parameters and legacy inputs, but no runtime output declarations.
- [declared_outputs](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L17-L81)
  derives fixed typed IDs from NodeKind: primary, point XYZ, and Dispatch A/B.
  PortRef is the pair (NodeId, PortId), not a label or display index.
- [PortProject](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L89-L110)
  has no mutable output declaration collection. Its
  [validator](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L397-L439)
  resolves the exact declared ID and rejects unknown IDs.
- [PortSession](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port/session.rs#L148-L214)
  checks declared output identity and validates an edit before publishing bytes,
  history and lease. It exposes wire edits, not declaration edits.
- [ClusterDef](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/cluster.rs#L93-L105)
  has variable exposed inputs but a single output NodeId; it is not evidence of
  variable output ports.
- The tagged format is experimental; ordinary desktop storage, UI, evaluator,
  graph layout and fixed port contracts are deliberately unchanged.

## Executable baseline fixture

`cargo test --locked --test variable_output_main_boundary`

Two public-API tests extend the existing invalid-rewire and session tests with
cross-kind ID rejection, an out-of-range ID, preservation of Redo and the
current edit lease after failed changes, and strict rejection of a hypothetical
declaration or invalid endpoint when reopening an existing document. A valid
rewire followed by Undo/Redo is the positive control. No synthetic implementation
of variable ports is tested.

## Reproduction matrix for future native integration

The following is a proposed NODES safety contract, not a statement of implemented
or verified GH behavior. Use a dynamic-capable node N with independent values
and logical IDs 11, 41, 93 (not array offsets); downstream nodes A, B, C, D
have their own stable input keys. Starting wires are ordered:
N:11 -> A:a, N:41 -> B:a, N:41 -> C:a, N:93 -> D:a.
Each output should have distinguishable numeric or typed sentinel data.

| Operation | Expected ordered IDs | Expected wire effect |
| --- | --- | --- |
| Add unwired ID 125 between 11 and 41 | 11,125,41,93 | All four original wires unchanged |
| Reorder after add | 93,41,125,11 | All four original wires unchanged |
| Rename 41 to same label as 11 | 93,41,125,11 | Identity and four wires unchanged |
| Attempt delete connected 41, cancel | 93,41,125,11 | Four wires, history and revision unchanged |
| Delete 41 with exact confirmed affected wires | 93,125,11 | Only B:a and C:a disconnected; A:a and D:a preserved |
| Re-add same label using fresh ID 126 | 93,125,11,126 | B/C remain disconnected; retired 41 cannot bind to 126 |
| Reconnect using retired ID 41 | 93,125,11,126 | Explicit error; no mutation, no fallback |
| Delete unwired 125 | 93,11,126 | Remaining wires unchanged; 125 cannot silently be reused |
| Undo/redo confirmed deletion | snapshot-specific | Exact prior/post IDs, wires and history; stale gestures rejected |
| Save/reopen | snapshot-specific | Exact ID ownership and wire mapping; unsupported formats refuse explicitly |

Also exercise stale confirmations (new fan-out added after preview), type change,
duplicate ID, fixed-port deletion, ordered fan-in, ID/resource exhaustion,
legacy/GHX unsupported output handling, and node deletion. All invalid
operations must be atomic. No UI action may infer identity from ordinal or
label. Confirmed removal policy is a proposed integration acceptance condition;
until supported, refuse it rather than guessing or reconnecting.

## Coordination

- [#1117](https://github.com/07egta/NODES/pull/1117) owns native PortGraph and
  ordered graph primitives.
- [#1447](https://github.com/07egta/NODES/pull/1447) already owns dynamic
  declaration editing, exact affected-wire confirmation and retired ID ledger;
  inspected head `3e0f2a34dcb2ea6a7554d48e1f85fd63e9dce082`. Its six
  authored tests cover sparse/middle deletion, rollback, non-reuse, handoff,
  limits and allocator. Push Check 48038165408 cancelled; PR Check
  48038175530 queued at inspection. Do not duplicate this implementation.
- #1237/#1235/#1119 own specific node output contracts; #1115/#1118/#1130
  own canvas/codec/evaluator handoff. This draft does not edit any of their
  source files or tests, require any unmerged branch, or claim their CI passed.
- This fixture intentionally targets the old tagged boundary, even if native
  integration later adds a separate format. If the tagged contract itself is
  deliberately changed, review these explicit refusals as part of migration.

## Verification limits

Local Rust toolchain unavailable and direct GitHub DNS failed. Source review
only at authoring time. The existing Check workflow runs fmt, check, strict
Clippy and all-target tests on Linux and Windows. Record the actual head SHA,
workflow run and conclusion in the PR; a PR merge checkout is not identical
to a standalone branch SHA. No compile/test pass, actual variable-output UI,
native persistence, Undo/Redo integration, Windows desktop or Rhino GH1/GH2
runtime verification is claimed.
