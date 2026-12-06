# AI graph planning / 自然言語設計

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422` (main, 2026-12-07 JST).

## 設計・利用方法

自然言語から直接コードや任意のツールを実行するのではなく、既存の `graph_api::Request` (API v1) に限定した提案を取得する。 `nodes::ai_plan` はデスクトップ・CLI・ローカルモデル・外部 API の共通利用を想定した独立した Rust ライブラリ。追加依存なし。

1. ホストが `PlanProvider` を実装して選択する。`generate(&mut self, context_json: &str) -> Result<Vec<u8>, String>` で受け取る JSON は、自然言語要求、現在の安全なノードカタログ、作品のノード ID・種類・位置・数値パラメータ・接続・固定状態、ポリシー、プロトコル説明。
2. `propose(&project, instruction, &mut provider, policy)` は応答を厳密にデシリアライズし、既存ノードと順次追加した別名を検査する。別途取得済みの応答には `prepare(&original_project_snapshot, response_bytes, policy)` を利用できる。非同期利用では要求生成時点のスナップショットを保持すること。
3. `PreparedPlan::request()` で型付き操作、`diff()` で変更と下流影響、`candidate()` で追加ノードを含む全候補、`aliases()` で新規ノードの ID 対応を読み取る。既存の diff は追加ノードについて種類だけを報告するので、詳細な追加パラメータ・配線は候補または操作列も表示する。
4. ユーザーが確認した場合のみ `plan.commit(&mut project)`。元作品の完全な JSON スナップショットと照合し、一致しなければ stale エラーを返す。未承認の提案を破棄するには単に drop する。評価・保存・Undo 履歴登録はホストが別途明示的に行う。

### 操作例

```json
{"api_version":1,"edits":[
  {"op":"add","alias":"vase","kind":"vase","position":[20,30]},
  {"op":"set","node":"vase","input":"height","value":104},
  {"op":"add","alias":"output","kind":"output","position":[290,30]},
  {"op":"connect","from":"vase","to":"output","input":"geometry"}
]}
```

`cargo run --locked --example ai_planning` はネットワーク不要の固定応答モデルで、ねじれた花器生成、プレビュー、インメモリ承認、高さ120への部分編集、明示的な形状評価を行う実用サンプル。固定応答は本物の自然言語モデルではない。

### 安全性・仕様

- 許可された7操作 (add / connect / set / reset / move / disconnect / remove) のみ。既存 ID は u64 の十進文字列、追加は別名。未知フィールド、無効バージョン、未知のノード・端子、異なる型、循環、無効数値を拒否する。最終検査は既存 `graph_api::apply` と Project の検証を利用。
- 未知のノードや端子には編集距離や日本語ラベルによる候補（最大3件）を返す。不適合ポートの場合は同じノードの型互換端子を候補にする。自動置換しない。予約された Data Tree 設定など、カタログにない数値キーの編集も認めない。
- `PlanPolicy::default()` は削除・接続解除・既存ワイヤ置換を拒否する。ホストが明示的に `allow_destructive: true` を選択したときだけ許可する。固定ノードの編集や固定時の配線履歴に影響する削除は拒否する。接続済み数値の見えない fallback 値を AI が変更することも拒否する。
- `editable_existing_ids: Some(BTreeSet<NodeId>)` で既存ノードの編集範囲を選択できる。新規別名の追加、範囲外ノードを読み取り専用接続元にする操作は許可する。削除で範囲外ノードの配線が変わる場合は拒否する。評価結果は下流にも伝播し得るため差分の影響範囲を確認する。
- 応答256KiB、256操作、自然言語16KiB、コンテキスト8MiB、作品スナップショット8MiB。入力上限は native Graph API に加えて設定する。応答取得前の通信量制限・キャンセル・タイムアウトは adapter の責任。
- 作品名、ノード名、自由記述注釈、スクリプト、固定形状データ、ファイル内容、資格情報は自動送信しない。ただし自然言語要求と設計の数値・配線自体は adapter に渡るため、外部 API 接続にはホスト側で明示的な同意を取得すること。プロバイダーエラー本文は表示しない。
- モデル応答にはファイル・ネットワーク・評価・コード実行の呼び出し口がない。標準 API の許可リストに従い、スクリプト・外部ファイル等を含む既存作品は安全に拒否する。プロバイダーの実装自体は信頼するホストコードであり、サンドボックスではない。
- 既存 v1 の primary output のみ。多出力、クラスタ、自由記述パラメータ、既存の unsafe graph の部分編集は別課題。静的妥当性は幾何演算成功・印刷可能性・設計意図を保証しない。空の操作列は無変更であり、要求の解決を意味しない。

## 調整と検証

- 最新 main の `graph_api.rs`, `model.rs`, `persistence.rs`, `project_diff.rs`, AGENTS、Architecture、Status、既存 interop JSON を確認。
- #809 は read-only MCP preview、#943 は revision-bound MCP transaction server、#819 は baked/control diff 修正。各 PR の範囲と実ファイルを分離し、依存・編集なし。共通評価器、登録基盤、保存形式、MCP、Cargo 依存は変更しない。ライブラリ公開のため `src/lib.rs` に1行追加。
- AI/LLM/MCP/自然言語の Issue 検索と Open Issue タイトル確認では直接対応する Issue を特定できなかったため、無関係な Issue は閉じない。
- 決定的なモック回帰10件: 花器生成と形状評価、加算グラフ部分変更、符号付きゼロを含む stale 拒否、候補提示、厳格 JSON・危険操作、入力範囲・型・循環・別名、破壊的操作 opt-in、unsafe base・不正 prompt、provider エラー非露出、選択範囲と削除波及拒否。
- ローカル環境は Rust/Cargo/rustfmt 未搭載、直接 clone は DNS エラー。コード・テストを GitHub に保存したが、コンパイル、fmt、clippy、テスト実行、実モデル・GUI との統合は未確認。必須 Check の正確な head を確認し、緑になるまで Draft を維持する。
- 再現: `cargo fmt --all -- --check`、`cargo test --locked --test ai_plan_tests`、`cargo run --locked --example ai_planning`、通常の全ワークスペース Check。実サービス用 adapter とデスクトップの承認 UI は別スコープ。
