# Independent AI read client contract audit

Refs #1029, #1032, #1034, #1037 (partial; do not close).

## Scope and dependency isolation

Main at `b6e148016e1a7a6c5827b76f21647addb8bc2685` contains graph_api
and nodes-cli, not the live GUI IPC or ai_read library. No new read endpoint,
capability catalog, MCP tool, CAD command, serialization, evaluator or GUI
implementation is introduced here. Existing candidates remain separate drafts:

- #1138, exact `19531bb034d51d3fd1e478b7ced1d4f19ab3e8f4`:
  library snapshot inspection, existing per-method fixtures and benchmark.
- #1468, exact `69eabcb798b176bad2ff49edfea5b3920a064b98`:
  existing GUI IPC inspect with current document, selection and evaluation.
- #1467: synthetic client launch/connect smoke, not actual read inspection.
- #1566: permission and edit rollback matrix, not observational equivalence.
- #1110/#1129: authorization, inspection and transaction ownership; #809/#943:
  separate MCP adapters. No host integration or permission logic is added.

This audit targets the client-consumed JSON and stability across calls,
rather than reimplementing those PRs' APIs or repeating their pagination,
topology, transport security, edit or permission suites.

## Automated candidate fixture

CI checks out this audit's exact PR head and #1138's pinned SHA into separate
directories. It copies only a new integration test into the candidate and runs
the real Graph API evaluation and existing Snapshot methods with cargo test.
The graph contains a Number connected to a Box, and a Japanese-named Point;
the selection is supplied by the fixture host (not by a physical GUI).

Independent expected values: three nodes, one link, two selected nodes
(including the node owning the selected item), one selected item, and an
axis-aligned 6 x 10 x 14 mm mesh. Its bounding box is (-3,-5,0)..(3,5,14),
surface area 568 mm2, volume 840 mm3. Mesh volume retains the API's approximate
label. Unknown lightweight volume remains JSON null, not zero. JSON revision
is a decimal string above 2^53. The consumer resolves a serialized shape
reference and compares endpoint identity, selected status, unit and numeric
values. A stale revision and cancellation are also exercised.

Read-after-read output equality and byte-for-byte native project encoding
(including graph, connections, parameters, names, controls and presentation)
are checked before/after all operations. This is a borrowed snapshot in a
controlled test process; it is not proof that a GUI history, evaluator cache,
or every possible hidden runtime state remains unchanged. No new production
dependency is used. CI's Python tests use synthetic responses only.

## Optional actual GUI verification (Windows or Linux)

Use the exact #1468 candidate, with its existing nodes-gui-ipc client built
from the same checkout. Do NOT use a real unsaved document: create a
disposable project containing a few ordinary supported nodes with known IDs
and names. Save it to a temporary directory. Select a known subset in the GUI
and let evaluation complete. Do not edit, switch document, evaluate or change
selection during the probe.

Prepare an independent expected JSON file, not a copy of the inspect response.
For example, if the test project contains nodes 0 and 1 named 数値 and 箱, selects
1, and is saved under the project name 読み取り試験:

    {"nodes":{"0":"数値","1":"箱"},"selected_nodes":[1],"name":"読み取り試験","dirty":false}

Replace IDs/name with the actual independently prepared fixture values. The
existing client accepts the GUI connection descriptor on stdin only. On
Windows, after explicit local AI connection opt-in and copying the secret
descriptor in the GUI:

    Get-Clipboard -Raw | python scripts/ai_gui_read_contract.py --client <candidate>/target/debug/nodes-gui-ipc.exe --expected <expected.json> --saved-project <disposable.morph>

Clear the clipboard after the probe; do not paste the descriptor into chats,
files, command history, PRs or logs. The script calls only op=inspect twice,
without shell expansion, retry or mutation requests. It checks both complete
responses match, expected node ID/name/selection, document name and dirty flag,
idle current evaluation revisions, and optional saved-file SHA256 equality.
A pending or concurrent GUI change is an inconclusive failure, not proof of
read mutation. No raw response, credentials or paths are printed.

A real run on the GUI candidate is not claimed unless this live mode succeeds
on the intended disposable document. Synthetic self-tests only exercise the
client comparator and negative detection. A saved-file hash does not by
itself prove unsaved memory, Undo/Redo or autosave invariance. Observe those
separately in a real GUI acceptance session.

## Unmet contract

The #1138 shape reference describes evaluated node output, not an independent
baked CAD object or persistent topology ID. #1468 inspect does not support
baked/unsafe graphs. A unified live endpoint supplying both GUI selection and
standalone CAD object identity is not present on the inspected main. Do not
invent a field or mark this requirement passed. The two candidate surfaces
are checked separately; no unified live GUI/MCP integration, standalone CAD
object read, physical Windows session, OpenCode/Codex connection, or user
document has been verified here. Keep the audit Draft and issues open.

The local execution environment has no cargo/rustc/rustfmt; direct Git clone
DNS fails. The targeted hosted workflow must be inspected on the exact audit
head, not an earlier candidate's Check. Never use candidate-only CI as proof
that this fixture or main has passed.
