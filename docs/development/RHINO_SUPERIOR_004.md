# RHINO SUPERIOR Ω004 — Data Tree

開始: 2026-11-29 JST。基準 main: e0ba6a0db6947954963824bd88fcb2312ec690fe。
担当: ChatGPT。サブエージェントなし。main への直接 push / merge はしない。

## 調整
- #212: Sets/Trees ノード追加。既存の src/gh_sets.rs、registry、tests/data_tree_tests.rs は変更しない。
- #201: Prune Tree。src/data_tree_nodes.rs の変更を回避する。
- #202: 複数出力・fan-in の移行。公開 API で照合出力を準備するが、保存 schema・port ID・registry は変更しない。
- #28 / #78 / #207: 残る Tree ノードと UI、#210: GH 実測 oracle。
- AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS、ARCHITECTURE、DATA_TREE_ENGINE、REFERENCE_NOTES を基準 SHA で確認。SolidCraft の幾何処理は本担当に不要。

## 参照
- GH1: https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/ (§2.4)
- GH1: https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/ (§3.3–3.6)
- GH2: https://www.rhino3d.com/docs/grasshopper2/terms/data-tree.html (9.3.26329.6001, 2026-11-25 export)
- GH2: https://www.rhino3d.com/docs/grasshopper2/specs/
- GH2 移行: https://developer.rhino3d.com/en/guides/grasshopper2/migrating-components-to-gh2/
- Shift Paths の方向の参考（GH1 利用者報告、oracle ではない）: https://discourse.mcneel.com/t/trim-tree-vs-shift-paths/99329

## 実装計画
既存の ordinal branch matching と ItemMatches の仕様を維持し、複数ストリームの Shortest/Longest/Cross 参照を共通化する。疎な枝、空枝、最後の枝の再利用、順序、件数と重量の上限、独立した期待値を検証する。既存の Path Mapper 限定文法・単一枝 Simplify・legacy same-path を黙って変更しない。

## 環境
GitHub API 読み書き可。ローカル cargo/rustc は PATH 上になく、git ls-remote は DNS 解決失敗。基準 SHA の commit status / PR workflow 照会に結果なし（CI 緑とはみなさない）。Rust の実行・実 GUI・GH1/GH2 実機・ベンチマークは未検証。変更を draft PR に保全し CI で確認する。
