# Adaptive desktop UI (GOOD DESIGN Ω08)

The node shelf has a separate local recommendation region. The ordinary category and favourite tabs keep their order. Recommendations prefer explicit favourites. An explicitly chosen task workspace prioritizes relevant frequent and recent nodes, then task-specific catalog candidates, before global frequency and recent additions. When exactly one node is selected, every candidate must accept its output on the first input. Nothing is added or connected until the user clicks a candidate.

## Controls

- 表示 → ローカル推薦: toggle recommendations and frequency tracking. Existing explicit favourites and recent-node lists remain independent.
- 表示 → 推薦の使用頻度を消去: reset learned counts without altering graphs, favourites or workspace choices.
- 表示 → ノード編集に集中: temporarily hide the shelf and side panels. Exit from the same menu or the status bar; opening a panel explicitly or selecting a workspace also exits focus mode.
- The inspector shows the count of linked inputs and allows navigating to an upstream node by clicking its connected-source label.
- Narrow windows keep category and recommendation lists horizontally scrollable. The existing workspace panel preferences remain unchanged when the library is temporarily hidden.

## Local state and limits

The existing local settings file stores `adaptive_nodes=on;add:3,multiply:5`. Only successful explicit node additions through the shelf, palette or regular add/placement command increment counts. Opening a file, automatic evaluation, undo/redo, copy/paste and selection do not train this count. No geometry, project names, network requests or cloud inference are involved. The parser bounds the input length and ignores unknown kinds and malformed counts; counters saturate instead of overflowing. Ranking is refreshed only when counts change.

The previous workspace mode and per-mode visibility settings are reused. Focus is deliberately session-transient so reopening the program does not unexpectedly hide its tools. This change does not add per-workspace panel-width persistence.

## Verification

Unit tests cover ranking, compatibility, missing and malformed history, saturation, disabling/clearing, and visibility under focus and narrow display. The GUI should also be manually verified at 1100 and 1380 logical pixels, at high DPI, and after a restart. Check category tab scrolling, stable ordinary toolbar positions, selection of connected sources, drag placement and recovery from focus. No benchmark or manual Windows run is claimed.
