# Local Node Marketplace (#267, #408)

着手記録: 2026-12-07、main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`。  
既存 #97 の .nodespkg を再利用。#1107 の Rust SDK、#1121 の function graph は別担当。#669 は main に統合済みで、旧 ID と演算は維持する。評価器、GPU、codec、NodeKind、SDK 本体は変更しない。

## 開発者向け使用方法

Rust のサンプル `examples/local_marketplace.rs` は既存 API から v1 の数値 Cluster を生成する。標準出力は UTF-8 のパッケージ bytes のみ。

```text
cargo build --locked --bin nodes-marketplace --example local_marketplace
```

サンプルの出力を UTF-8 のまま example.nodespkg に保存する（Windows PowerShell 旧版のテキスト再エンコードには注意）。配布元が別経路で提示した SHA-256 を照合する。

```text
nodes-marketplace init library.json
nodes-marketplace inspect example.nodespkg
nodes-marketplace install library.json example.nodespkg <approved-sha256> MIT
nodes-marketplace search library.json math
nodes-marketplace select library.json example.number 1.0.0
nodes-marketplace export library.json example.number 1.0.0 restored.nodespkg
nodes-cli unpack-part restored.nodespkg restored.morphpart
nodes-marketplace uninstall library.json example.number 1.0.0
```

既存 GUI の部品読み込みに restored.morphpart を使える。CLI は追加バイナリとして build できるが、既存インストーラー/配布 ZIP への同梱は別途調整が必要。

Rust API: `nodes::node_package::marketplace::{Marketplace, ReleaseInfo, sha256}`。
`inspect` はメタデータ、権限、ライセンス可否、正確な digest を返す。
`install` は承認済み digest とライセンスを必須とし、同じ ID/version の上書きを拒む。
`search` は日本語を保持し、ID・名前・作者・説明・ライセンス・タグ（カテゴリ）を検索する。
`select` は明示的な更新・ロールバック。`package_bytes` / `import_into` は exact ID/version を指定する。
`uninstall` は選択済み版の削除で別版が残る場合に拒む。最後の版は削除可能。既存 graph に import した定義は独立コピーであり、更新・削除で書き換えない。
API v1 は別版の数学的同等性やポート互換性を自動保証しない。

## 保存・権限境界

- ライブラリは独立した version 1 JSON、最大 16 MiB / 64 releases。個別は既存の 4 MiB / part 1 MiB 上限。元 package の UTF-8 bytes、ID、version、SHA-256、選択状態を保存。読込時に全 entry を再検査し、重複/破損/未対応 schema を拒否。
- .nodespkg/.morphpart/.morph を変更しない。v1 パッケージの依存 Cluster は元から同梱。外部パッケージ依存解決や別版への自動移行は未実装。
- 既存の全定義の Graph API allowlist、script 禁止、循環・サイズ検査を再利用。登録、検索、export、import は評価・外部アクセスを行わない。読み込み権限と評価時の安全性は別。実行時サンドボックスを提供するわけではない。
- ライセンスは MIT / Apache-2.0 / BSD-2-Clause / BSD-3-Clause / 0BSD / MIT OR Apache-2.0 の明示的な申告のみ許可。宣言が正しいことや著作者の権利は検証しない。
- SHA-256 は承認した bytes の一致確認であり、作者署名ではない。信頼できる別経路で digest を入手する。攻撃者がローカル DB と digest の両方を書き換えられる場合は検出できない。署名・信頼ストアは別課題。
- 依存追加: cadmpeg が既に利用している lock 済み sha2 0.11.2 を直接参照。新規 crate/version は導入しない。Cargo.lock は nodes の直接依存行のみ追加。ライセンス・feature・locked build は CI の metadata と監査で確認する。
- 既存 atomic_write により更新を staging して置換。CLI は .lock の create_new で協調的な同名パス writer を直列化し、競合時は拒む。クラッシュで stale lock が残れば他 writer がいないことを確認して手動除去。ハードリンク・異なる親パス・非協調プロセス・悪意のある同時差し替えまでは防がない。Rust API は呼び出し側で直列化する。init/export は既存ファイルを拒む。
- 外部AIや GUI に自動導入の入口は追加しない。CLI/API 利用側は明示的に利用者の承認を取得する。CLI の引数自体は人間の承認を暗号学的に保証しない。

## #408 互換性監査

#669 が main に存在し、NodeKind::library() が ImplicitSchwarzP/D、ImplicitSmoothUnion、OptParetoIndices を候補から外す。保存 enum、計算、all() は維持。
TPMS 格子と旧 Schwarz P/D の厚みや引数の意味は同一ではないので自動変換しない。SmoothDifference/Intersection は同等演算の統合先がなく候補に残す。
既存 model の名前単体テストに加え、旧4種を含む完全な Project encode/decode 回帰を tests/node_package_tests.rs に追加した。既存作品の計算を変更しないが、評価結果の同一性をこのテストだけで実証するものではない。

## 検証・引き継ぎ

追加テスト: SHA-256 の独立既知値、誤った承認・非対応ライセンス、同一版の改変拒否、日本語検索と数値順の版比較、更新/ロールバック、削除後も import 済み project を読めること、破損/重複/未来 schema、容量上限、旧4種の Project 往復、専用 CLI の子プロセステスト（日本語パス、保存・誤承認・出力上書き拒否・ロック競合）。
ローカルに cargo/rustfmt がなく GitHub への直接 DNS も失敗。GitHub connector で保存し、テストは記述済みだが実行していない。
対象 SHA で cargo fmt --all --check、cargo check --all-targets --locked、cargo clippy --all-targets --locked -- -D warnings、cargo test --all-targets --locked、および Windows/Linux CI を確認すること。
未完了: #1107 の SDK 統合、GUI 市場、外部パッケージの依存解決、署名、型登録、スクリプト/任意コードの実行隔離、CAD コマンド・テンプレート共有、配布同梱。#267 を閉じない。#408 は既存 PR と追加テストの CI を確認してから完了判断。
