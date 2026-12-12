# Import file-path node UI fixture

Base main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

Scope: `src/app.rs` inspector for ImportMesh, ExactStepImport, and Exact3dmImport. Existing `FilePicker::new` and `PickerEvent::Chosen/Cancelled` remain the only interaction channel. The existing `set_import_file` persists selected text; no file access, MCP permission, import codec, or shared picker changes.

| Case | Action | Expected |
| --- | --- | --- |
| Windows drive path | Persist `C:\\CAD Projects\\部品 A.step` | Full string remains untouched; basename is shown; reopening uses existing parent when present |
| Japanese filename and whitespace | Choose an actual `試作品 01.stl` from a folder with spaces | Inspector shows the whole basename; hover contains the exact stored full path |
| Missing file | Point node to a path whose file is removed | Warning is shown only for `try_exists() == Ok(false)`; no automatic node mutation |
| Missing parent | Reopen selection for a stale parent | Picker starts in the ordinary app fallback directory |
| Cancel | Click choose, then cancel/escape | No `set_import_file` call; old node.script, node ID, connections are unchanged |
| Existing or unknown metadata | Valid file or `try_exists` error | No false missing warning; evaluator/import errors stay outside this UI |
| Change selection | Choose another supported file | Existing picker validates extension/existence and app updates target through `set_import_file` |

Run: `cargo test --bin NODES import_path_ui_tests -- --nocapture` (or `cargo test --all-targets --locked`).
No on-disk fixtures are committed; Rust tests create disposable Unicode paths. Real Windows Explorer/IME, locked files, and filesystem permission errors require separate manual smoke testing.
