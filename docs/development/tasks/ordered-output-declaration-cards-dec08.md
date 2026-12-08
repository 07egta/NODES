# Ordered output declaration cards (2026-12-08)

- Baseline: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Scope: the existing opt-in `--edit-ports` UI, read-only declaration cards. Normal canvas remains legacy primary-only; XYZ wire buttons, disconnect, fold and filter semantics remain unchanged.
- Existing owners: #1607 (hover metadata), #1606 (output disconnect), #1659 (fold), #1610 (canvas wire anchors), #1451/#1612 (inspector), #1117/#1130 (native graph/evaluation). No changes to their implementations or branches. The new component is separate from their row-rendering hunks; shared-file integration still needs review.
- Open “宣言順の出力一覧（表示のみ）” at the end of the existing scroll area. When no editable node matches, the disclosure also appears after the existing empty-state message. Each multi-output node shows all registered declarations, including Result and unused endpoints, in the vector order. A single pass over wires obtains exact node/port connection membership only while the disclosure is open. The existing filter applies; 256 cards maximum.
- Synthetic long name and nonmonotonic ID fixture exercises the same row renderer; real Point and Dispatch fixtures exercise the current declaration API, mixed types, connected and unconnected ports, compact logical widths, and unchanged encoded document.
- No real long output name is registered in the current fixed declaration catalog. No normal-canvas native port support or actual zoom/Windows display validation is claimed.
- Local Rust execution unavailable in the chat environment. Branch uses develop/** so the existing Check workflow has an exact-head push run in addition to PR CI. Do not merge until verified.
