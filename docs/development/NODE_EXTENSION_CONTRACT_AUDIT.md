# ノード登録・ローカル部品の型契約監査 (#267, #1353, #408)

対象 main: `29305e2b9b9015ac1143966cab004438eed03623`。既存 #97 のデータ専用 .nodespkg、#669 の UI alias を再利用。
#1107 の Rust SDK/JSON protocol、#1143 のハッシュ承認・バージョン付きローカル市場、
#1131 の能力カタログ、#1324 のヘルプは別担当。各PRは未統合のため本差分は依存しない。
既存 ID、保存形式、評価器、package codec、shelf、Cargo依存は変更しない。

## 実行方法

```sh
cargo run --locked --bin nodes-contract-audit -- registry
cargo run --locked --bin nodes-contract-audit -- inspect example.nodespkg
cargo run --locked --bin nodes-contract-audit -- verify example.nodespkg reviewed-contract.json
cargo test --locked --test node_extension_contract
cargo test --locked --lib extension_contract::tests
```

stdout は単一 JSON。ok=false は終了1。registry は compiled NodeKind の重複 ID、
保存 ID 往復、メタデータ、ポートキー、数値既定値、アクセス、登録時初期値、明示 UI alias
を確認。同一カテゴリ・同一正規化ラベルは重複候補として報告するのみ。演算同等性ではない。
registry の登録数と picker 数は区別し、評価済みとは表示しない。既存の inventory JSON
は古いスナップショットのため件数の oracle に使わない。

## 型契約 v1（意図的な部分実装）

Package::load/from_part は既存のサイズ制限・形式・許可ノードの検証を行う。
inspect は単一定義の静的な入力型・対象アクセス・順序・共通既定値のビット列・単一出力型を
取得する。Any/Geometry/DisplayGeometry、入れ子、混合型/アクセス、無効・固定ノードは
この厳格モードで未解決として拒否。既存通常のインポートは変更しない。
verify は別途レビューした宣言との一致を検査し、import_checked は明示呼び出し時のみ
既存の原子的インポータで Graph の定義を登録する。同一 ID/version の永続管理は #1143
に任せ、同じ定義の複数インスタンスを禁止しない。inspect の出力をそのまま正解として
扱わず、独立したレビュー/期待値を必要とする。サンプル 17.0 は IEEE-754 4031000000000000。
数値の単位、出力件数/データツリー、実行時の型、署名、権限、依存解決、
OS サンドボックス、実行時間制限はこの静的契約では保証しない。
外部コード起動や自動インストールは実装しない。ハッシュ承認/署名は別工程。

## #408: 表示上の統合だけ

| 保存名 | 新規作成用 UI | 互換性の注意 |
|---|---|---|
| implicit_schwarz_p / implicit_schwarz_d | tpms_lattice | 旧 extent/cell/band と新幅/高さ/傾斜・原点・正規化は異なる |
| implicit_smooth_union | implicit_blend | 旧対称球配置と新形状・片側オフセット、平滑化設定が異なる |
| opt_pareto_indices | scientific_pareto_indices | 旧 a/b 2リスト＋time_ms、新 row-major objectives＋cols |
| implicit_smooth_difference / implicit_smooth_intersection | そのまま | 和と同等ではない |

旧保存ID/パラメータ/演算を保持する。既存作品をcanonicalへ自動変換しない。
テストは固定の旧キー・独立数値17・不正契約拒否・失敗時の不変性・旧陰関数メッシュ往復を確認。
Pareto は旧2リストと新行優先入力を別々に接続し、非支配候補 [0,1,2,4] を手計算 oracle と比較。
枝の不一致・不正な行列も拒否する。CLI JSON/終了コードも検査する。
TPMS の独立幾何精度、完全な SDK/市場統合、Windows GUI は未完了。
mainへマージせず、Issueを閉じない。
