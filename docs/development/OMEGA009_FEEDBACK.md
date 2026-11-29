# Ω009 — 反復評価の安全な基盤

起点: e0ba6a0db6947954963824bd88fcb2312ec690fe (main を確認した時点)。
担当: ChatGPT / Ω009。Issue #41（反復クラスタ）への第一段階。#203 のタイマー・トリガー、#202 の複数出力・保存移行、#164 / PR #182 の GPU 適応スケジューラは対象外。着手時点の open PR に loop 専用 PR は見つからなかった。並列担当 Ω008 の変更と競合を避けるため engine.rs・model.rs・persistence.rs を編集しない。

## 現状と根拠
- main の Evaluator は既にトポロジカルレベル並列 (1〜8 threads)、安定順の結果、キャンセルのラッチを実装。XPBD の step は一フレームを原子的に確定する。二重実装しない。
- GH2 (Rhino 9) はクラスタの結果フィードバック、固定回数または条件停止、独立コンポーネント反復の並列・キャンセルを公式に説明。GH1 のプラグイン互換とは区別する。 https://www.rhino3d.com/stories/grasshopper-2/
- 公式仕様索引: https://www.rhino3d.com/docs/grasshopper2/specs/
- Houdini SOP の独立ピース並列と依存する feedback の区別、初期状態、上限、停止の考え方: https://www.sidefx.com/docs/houdini/nodes/sop/block_begin.html / https://www.sidefx.com/docs/houdini/nodes/sop/block_end.html
- 独立実装。単一の反復は前回結果に依存するので逐次実行する。独立する反復の並列化は既存 scheduler と協調して後続で行う。

## 第一段階
通常グラフの DAG を維持したまま既存クラスタ定義を明示的に反復する Rust API。初期 Tree・入力スロット・回数上限・状態条件・一回分のステップ・共通ノード予算・履歴/状態重量・キャンセルの検証。共有 schema・registry は触らない。ユーザー向けノード、GUI、保存、CLI 統合、複数出力は後続（#41 をまだ閉じない）。

## 検証
この実行環境では git の直接通信が DNS で失敗し、cargo/rustc は PATH にない。GitHub connector でブランチを保全し、CI で検証する。ローカルでコンパイルしたとは扱わない。
