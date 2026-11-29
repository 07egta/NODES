# Ω091 — 版付き拡張SDK

着手: 2026-11-29 JST。基点: `ab17547975373da0faecff34fb2eb3cfb9d5b12a`。
担当: Ω091（ChatGPT）。本変更はドラフト。共有モデル・保存形式・評価器の改変を避ける。

## 現行実装と調整

- `src/model.rs`: compile-time NodeKind、静的 NodeSpec、単一出力。
- `src/node_package.rs`: 既存の安全な cluster package（PR #6）。データ共有のまま維持。
- `src/script.rs`: 制限付き Rhai。今回は任意コード実行を増やさない。
- `docs/development/MULTI_OUTPUT_MIGRATION.md`、PR #14/#17: グラフの出力 endpoint と未知ノード移行。Ω091 は独立した契約だけ追加し、それらの変更を先取りしない。
- PR #48 / SolidCraft の既存 geometry kernel bridge は変更不要。新規幾何実装なし。
- 着手時の open PR 一覧および plugin/multi-output 検索では同一 SDK の進行中 PR を確認できなかった。main の combined status と PR-triggered workflow run は空で、CI 成功を意味しない。

## 参照（独立実装）

- https://developer.rhino3d.com/guides/grasshopper/simple-component/ — GH1 の永続識別子、入出力登録という考え方。API・文言・コードはコピーしない。
- https://developer.rhino3d.com/guides/grasshopper2/getting-started/ — GH2 (Rhino 9) の immutable inputs、cancel、access contract、明示的 migration。GH1 とのバイナリ互換は主張しない。
- https://www.rhino3d.com/stories/grasshopper-2/ — GH1/GH2 の区別、並列評価・metadata。GH2 component index https://www.rhino3d.com/docs/grasshopper2/specs/ は機能調査の入口であり SDK 互換の証明ではない。
- https://doc.rust-lang.org/reference/items/external-blocks.html — Rust native ABI の安定保証がないため、永続契約は versioned JSON とする。

## 最初の実装単位

1. 厳格 JSON、独立の API version / package version、名前空間付き ID、入力/出力 key、型と access の明示。
2. 実行可能な命令を有限・固定の数値演算に制限し、入力は不変、キャンセル・非有限・ゼロ除算・予算超過を拒否。ファイル、ネットワーク、プロセス、ネイティブ DLL、任意スクリプトは提供しない。権限は既定拒否。
3. Registry は明示登録・削除・重複拒否。正確な package version で検索。複数出力を名前で返す。失敗時は部分出力を公開しない。
4. 独立した instance envelope は未知 extension でも元バイト列を保持。読み込みでは実行せず、明示的に互換版が登録された場合だけ評価。native .morph の未知ノード保持とは区別する。
5. 状態は v1 で実行しない。汎用状態・geometry・Data Tree・UI/CLI 統合は endpoint/opaque-node migration と協調して別途追加。

## 検証・環境

この環境では cargo/rustc が PATH に存在せず、GitHub への直接 git 接続も DNS で失敗。許可された GitHub connector の focused branch で保全する。fmt/check/clippy/test/release/GUI を実行したとは記録しない。GitHub CI の正確な head を確認するまでマージ禁止。
