# Independent external AI config regression audit (#1030 / #1040)

Base: PR #1112 head `f645310315fe1827040b8fe20eef64d9f67c33a8` (not main). Stacked review only: no commits to the original branch, no changes to transport, individual operation API, menus, dependencies or file-write implementation.

## Exact base CI

[Check 47843025686](https://github.com/07egta/NODES/actions/runs/47843025686): Linux formatting failed; cargo check, strict Clippy and tests skipped; Windows skipped. Applied all three rustfmt differences reported by [job 146711396072](https://github.com/07egta/NODES/actions/runs/47843025686/job/146711396072). Current main at audit time: 29305e2b9b9015ac1143966cab004438eed03623 (49 commits ahead of the shared ancestor, not included in this isolated follow-up).

## Independent fixture

- Parse all five generated configurations as JSON/TOML and compare the actual executable and literal argv values (empty string, embedded double quote, single quote, Unicode, UNC, trailing backslash). Windows-only fixture checks absolute UNC and rejects quotation marks in an executable path.
- Independently authored synthetic TOML includes root keys, inline features, multiline text, other MCP, env, project table, literal Windows path, fake secret. Check LF, CRLF and no final newline; preserve original bytes on registration/removal, preserve other entries, idempotence, no fake secret in summary. Reject conflicting and unextendable inline tables.
- Exercise actual preview/apply/backup/remove and stale-preview refusal in an isolated temporary directory; never touch a real user's config or home.
- PowerShell copy is intentionally unavailable for potentially lossy arguments. Structured config remains available without altering literal argv. Windows PowerShell 5.1 and PowerShell 7.3+ native/legacy modes differ (see [Microsoft parsing reference](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_parsing?view=powershell-7.6)); batch wrappers can reinterpret metacharacters. Safe single-quoted examples retain doubled ASCII apostrophes. No actual PowerShell/client invocation is claimed.
- Legacy unmarked exact-match Codex generated-file behavior is unchanged, as is fail-closed behavior for inline tables and edited/moved managed blocks.

## Run

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin nodes-ai-connect config::regression
cargo test --all-targets --locked
```

Local environment: no Rust toolchain or PowerShell, direct GitHub clone DNS failure. These Rust tests have not been executed locally. Actual Windows clients, native argv execution, cross-scope configuration, ACL preservation and concurrent external writers remain unverified. Record the new exact-head CI separately; do not close the issues or merge until the owner reviews and quality gates pass.
