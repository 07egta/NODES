# ローカルLLM HTTP provider 監査（未統合）

基準 main: `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08 JST).

## 監査結果

- main の git tree（2,221 entries）、Cargo.toml、src/bin/nodes-cli.rs、src/remote_nodes.rs、GRAPH_INTEROPERABILITY.md を確認。CLI はオフライン Graph API の入出力であり、RemoteSend/Receive は同一グラフの無線入力。直接の OpenAI 互換 HTTP クライアントは確認できない。
- #945 は未統合の `PlanProvider::generate(&mut self, context_json: &str) -> Result<Vec<u8>, String>`。その仕様書は transport、timeout、cancel を adapter の責任と明示している。HTTP provider が既存という前提は成立しない。
- #1112 は外部クライアント設定・診断、#1162 は MCP、#1467 は外部クライアント接続 fixture。実差分のファイル名を確認し、変更しない。#1040 は外部クライアント経由のローカルLLM利用も選択肢とする。
- 本PRは開発用の独立した loopback HTTP fixture とその自己検証に限定する。製品コード・依存・MCP・AIグラフ生成・外部サービス課金・資格情報保存は変更しない。製品実装が存在しないため provider の合格判定は **BLOCKED / NOT RUN**。実モデルも未確認。

## 作業記録

最初に監査結果と対象範囲を記録。次に再現可能な HTTP mock（外部接続なし）、自己検証、SHA一致の専用CIを追加する。既存 Check の成功と fixture の成功、製品の対応を混同しない。
