# 現行 Path Mapper の制限構文監査（2026-12-09）

対象 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。この監査は既存の
`data_tree::path_mapper` と既存ノードアダプターのソース確認・回帰期待値であり、
新規パーサー、評価器、Data Tree 基盤、保存形式の変更は含まない。

## 対応構文表

| 構文・操作 | 現行 main の静的判定 | GH1 公開仕様との関係 |
|---|---|---|
| `{A;B}->{A;B}` | 対応、恒等変換 | Null Mapping に相当 |
| `{A;B}->{B;A;7}` | 対応、順序変更・固定階層追加 | Primer の階層交換例に相当 |
| `{A;B}->{A}` / `{A;B}->{0}` | 対応、同じ行先は元パス順に連結 | Trim / Flatten に相当、詳細順序は GH 実機未確認 |
| `{02;Z}->{7;Z;Z}` | 対応、整数リテラル・変数の複製 | NODES の制限文法、GH の字句同一性は未確認 |
| `{A;A}->{A}` | 対応、同一変数は同じ数値のときだけ一致 | GH 実機未確認 |
| `{0;A}->{1;A} \| {A;7}->{2;A}` | 対応、最初の一致だけ適用。未一致はそのまま | NODES 独自の複数規則表現、GH と同一とは主張しない |
| `{A;B}->{A+1;B}` | 未対応、構文エラー | GH1 の対象式に対する差 |
| `{A;B}->{item_count}`、`{path_count}`、`{path_index}` | 未対応、構文エラー | McNeel 公式の3定数との差 |
| `{A;B}(i)->{A;B;i}` | 未対応、構文エラー | GH1 Graft 型の項目インデックス移動との差 |
| `{A;B}(i)->{A;i}(B)` | 未対応、構文エラー | GH1 パスと項目インデックス交換との差 |
| `{A;B}->{A;B}(0)` | 未対応、構文エラー | 項目位置指定は未実装 |
| ワイルドカード、複数文字変数、小文字、負数、空パス、未宣言変数 | 拒否 | Split Tree のマスク文法と混同しない。GH1 での各受理範囲は未確認 |
| 32 規則、深さ 1～32、パス番号 0～2147483647、文字列 1024 UTF-8 バイト | NODES 固有制約 | GH1 の限界とは主張しない |

NODES の式記入欄では ASCII の `->` を使い、各パスは波括弧、成分は
セミコロンで区切る。各トークンは A–Z の1文字または ASCII 数字のみ。
前後・トークン周囲の空白は許容する。規則全体を先に構文検査するため、
入力が空でも未使用の規則が不正でも失敗する。有効な規則だがマッチしない
場合は成功・元パス保持であり、不正構文の成功とは異なる。

## 順序の根拠と期待値

`src/data_tree.rs` の `path_mapper` は各元パスを一度だけ処理し、
`remap_paths` は枝を数値辞書順で列挙して Builder に元の項目順で追加する。
出力枝も数値辞書順。単なる枝の格納順・文字列順ではない。既存の
`src/data_tree_nodes.rs` の PathMapper 分岐はノードの script を同関数へ渡す。

新規 `tests/path_mapper_subset_audit.rs` は既存 fixture の単純な複製を避け、
次の5テストを追加する。

1. 数字リテラルのフィルター、ゼロ埋め、変数の繰返しによる階層追加、
   同じ深さで不一致のパスと異なる深さのパスを保持、出力の数値順。
2. 交換後のツリーを再度フラット化したときと、直接フラット化した
   ときで、各段の入力順に対応した異なる期待値となること。
   例: 直接は 10,11,20,21,100,101、交換後は 10,11,100,101,20,21。
3. 空ツリーでの有効な規則と不正な規則を区別。非空ツリーでも同じ
   10種類の不正構文を拒否すること。
4. GH1 で公表されている式、定数、項目インデックスの7例が、現在の
   制限文法で成功しないこと。将来の意図的な拡張を禁止するテストではない。
5. 1024/1025 UTF-8 バイト境界（ASCII 空白付きの規則）を確認。

既存 `tests/data_tree_tests.rs` の mapper テスト（階層交換、衝突、規則順、
空枝、未使用規則、32規則、キャッシュ・保存）および
`tests/data_tree_contracts.rs` の repeated-variable fixture も参照する。
これらを新規ファイルにコピーしない。

## 並行 PR

- [#1552](https://github.com/07egta/NODES/pull/1552) は構文拡張を担当。
  専用パーサー、既存アダプター、拡張 fixture、文書を変更している。
  監査の対象は現在の main であり、拡張を導入・再実装しない。
  head `e14da05117f8f0d835e81b779caa69dd4e3dfe64` は開始時 main に
  対して 2 ahead / 157 behind。 [Check 48021377093](https://github.com/07egta/NODES/actions/runs/48021377093)
  は Linux の fmt 失敗、以降の Rust 検査は skipped、Windows も skipped。
  さらに拡張側 fixture の規則 `{0;A}->{1;A}|{A;7}->{2;A}` に対する
  元パス `{2;0}` はどちらにも一致せず、期待値 `{2;2}` ではなく
  `{2;0}` のはずである（静的レビュー指摘、実行未確認）。
  #1552 統合時には現在の未対応を示すテスト・文書を新仕様に合わせて更新する。
- [#1206](https://github.com/07egta/NODES/pull/1206) の実差分には
  単一のマッピングの数値順衝突テストあり。これを重複追加しない。
- [#865](https://github.com/07egta/NODES/pull/865) は広範な Data Tree
  conformance と性能評価。 #829 は照合・Flatten、#1721 は Shift Paths、
  #888 は Sets。これらの実装や共有テストファイルには触れない。

## 検証手順と限界

```text
cargo fmt --all -- --check
cargo test --locked --test path_mapper_subset_audit
cargo test --locked --test data_tree_tests --test data_tree_contracts
cargo clippy --locked --all-targets -- -D warnings
```

ローカル実行環境では cargo/rustc/rustfmt がなく、GitHub への git transport
も DNS 解決不可。Rust の実行結果は未取得。Draft PR の exact-head Actions
結果を別途 PR 本文に記録する。GH1 ライセンス実機による差分実行はしていない。
公開資料は次の通り。

- [McNeel 公式 §3.6.3 Path Mapper](https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/)
- [Grasshopper Primer §1.5.3.5](https://grasshopperprimer.com/en/1-foundations/1-5/3_creating-data-trees.html)
- [AppliCraft Path Mapper の例](https://www.applicraft.com/tips/rhinoceros/pathmapper/)

全例の GH1 実機互換を認定しない。現在の制限を記録する独立監査であり、
#1552 が拡張を導入する際は対応表を再確認する。
