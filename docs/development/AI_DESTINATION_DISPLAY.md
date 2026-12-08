# AI connection destination display — independent integration handoff

Draft only. Do not merge or close issues. Base main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Audit and boundary

At this revision the main tree and Cargo manifest contain no AI client setup
binary, provider configuration or native AI connection settings screen.
`src/app.rs` contains no such settings. `src/remote_nodes.rs` is graph-local
wireless data flow, not a network client. The existing local graph API and CLI
are not evidence of a connected AI provider.

The actual setup screen and config ownership are in open Draft #1112
(head recorded in its PR body as `f645310315fe1827040b8fe20eef64d9f67c33a8`).
Its OpenCode V1/V2 snippets declare local MCP; Claude/Cursor use stdio,
and Codex uses command/args. None of these determines the model provider.
The existing guide explicitly warns that even local stdio can transmit
project information via an external client. #1431 owns config regressions,
#1111 owns live GUI IPC, #1467 owns connection smoke fixtures and #1568 owns a
synthetic loopback HTTP fixture, not a shipped model provider. Do not duplicate
or change those implementations.

This main-based companion introduces only a typed, pure label mapping and
a read-only egui label renderer, with seven display fixture states. It does
not create an AI settings screen, add settings, read configuration files,
launch a process, connect, send, copy or store data. Actual screen integration
and model-provider detection are blocked by the prerequisite. The external
client may use a local model or a remote provider; both remain unknown to NODES
until an actual existing model configuration supplies that evidence. Do not
add a guess based on localhost, a client brand or an executable path.

## Integrate after #1112, without reimplementing its parser

In the existing setup screen call
`nodes::ai_connection_display::show_destination_notice(ui, evidence)` with
evidence derived only from the existing explicit preview. The mapping uses
the existing `Action` and `Plan::changed()` contract:

| Existing adapter state | SettingsEvidence |
| --- | --- |
| Not integrated | Unavailable |
| No preview; edited client/path/scope/launch; applied or invalidated | NotInspected |
| Successful register preview, changed | RegisterPreview { changed: true } |
| Successful register preview, unchanged | RegisterPreview { changed: false } |
| Successful remove preview, changed | RemovePreview { changed: true } |
| Successful remove preview, unchanged | RemovePreview { changed: false } |
| Failed preview, invalid input, ambiguous scope or collision | Unresolved |

Do not derive evidence from localized status strings. Keep it alongside the
existing preview action, clear it in the existing invalidation path, and
display it as a **snapshot of the selected file**, not as an effective
configuration or live connection. An unchanged removal only establishes that
the selected file had no managed registration at preview time. An unchanged
registration establishes a matching entry only in the selected file.
Do not re-read configuration each frame or start a probe to display labels.
Existing probe success still does not verify downstream data transmission.

## Validation

`cargo test --locked --lib ai_connection_display::tests` exercises the display
fixture and invalidation label mapping. The latter tests the pure display
contract, not the prerequisite screen's event handling. Integrate screen event
tests after #1112. Run the normal Check workflow on this exact head; do not
use an older SHA as evidence. Native Windows operation and real local/cloud
model classification remain unverified; no real client or model is contacted.
The authoring runtime has no Rust toolchain and git DNS lookup failed.
