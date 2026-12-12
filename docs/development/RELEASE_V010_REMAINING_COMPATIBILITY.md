# 旧公開版 Morphlet v0.1.0 残り3作例の互換性監査

開始時 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。
旧公開版タグ v0.1.0: `857307537096a86340f55dd8bed47bca8bffd87b`。
対象は既存の通常 v1 デコーダーと別ファイル用エンコーダー。新規スキーマ・製品コードの変更なし。

## 出典と分担

| 旧公開版作例 | 元の Git blob SHA | 検証範囲 |
| --- | --- | --- |
| 01 花器 | bedbd8a92801293b48def739aebfdbc66c7222fe | #1118 の実在 vase fixture と同一。今回追加しない |
| 02 光のリング | 4cacafba27cb9f3fcc704921ec38ede0cc1fe451 | #1962 の凍結 fixture と同一。今回追加しない |
| 03 星のトーテム | 4009faf2c45de2d840c5c0ab4b7e6776471f6a8d | #1962 の凍結 fixture と同一。今回追加しない |
| [04 螺旋](https://github.com/07egta/NODES/blob/857307537096a86340f55dd8bed47bca8bffd87b/examples/04.morph) | 310cc8702706b188f2ec080ed3d23df216a5dd5c | 2ノード、1配線。凍結原本から読込・コピー・再読込・再評価 |
| [05 波打つブロック](https://github.com/07egta/NODES/blob/857307537096a86340f55dd8bed47bca8bffd87b/examples/05.morph) | f830411edc6cea835b14ffccd5866c4a86a0ca87 | 4ノード、3配線。配列・変形・数値を保持 |
| [06 ロフト](https://github.com/07egta/NODES/blob/857307537096a86340f55dd8bed47bca8bffd87b/examples/06.morph) | 0a9737f3ddb4243f78d762bf4a079dc20817ec5a | 6ノード、5配線。半径入力の切断・再接続と固定値の復帰 |

04〜06 は調査対象 main の examples/04〜06.morph と blob SHA が完全一致。内容を改変・再生成せず、元 blob をテスト専用の場所に固定。main の作例が将来更新されても旧版データを再現できる。
先行 #1962 の実差分は旧02/03および4件の開発版 fixture。#939 は正規化・入れ子整合性、#1209 は異常入力、#1118/#1448 は複数出力形式、#1179 は合成 merge gate、#1598 は複数出力の固定値。本PRは残り3作品の通常v1コピーと同一現行エンジンの再評価・旧06の単一出力入力編集のみ。これらのPRに依存しない。

## 保存データの互換表

| 項目 | 旧04〜06の実データ | 現行の期待値・境界 |
| --- | --- | --- |
| v1 schema、作品名、ノードID・種類・名前・順番、next_id | 全3件 | 保存後も同一。完全JSON比較 |
| パラメータ、配線キー・接続元ID、preview | 全3件 | 値と配線を保持。f64のbits比較 |
| pan、zoom、position | 全3件 | f32のbitsで比較。JSONの小数表記は不問 |
| 06の円の半径 | 入力元0、保存値30 mm | 配線時14,17,20,23,26,29 mm。切断時30 mm、再接続で復帰 |
| controls / groups / notes / clusters / baked / script / off | 旧3件では未記録 | 現行の既定値。旧データが失われた扱いにはしない |
| 旧入力名、旧list matching | 旧3件に該当なし | 旧aliasは正規化、無効な旧matching設定は削除しうる。#939 / #1962参照 |
| 未知フィールド・未知ノード・未対応schema | 旧3件に該当なし | 通常v1 readerは明示拒否。無損失編集を保証しない |
| 空白、JSONキー順、数値の字面 | テキスト表現 | 保存コピーで変わりうる。原本はinclude_bytesから読み、書かない |
| 評価結果・Data Tree | 作品は編集可能なグラフのみを保存 | 現行エンジンの再読込前後を全ノードで比較。旧実行バイナリとの幾何同等性は未検証 |

## 再現

```sh
cargo test --locked --test release_v010_remaining
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

追加fixtureは旧タグの原本バイト、Rustテストは本体の公開 decode_project / encode_normal_copy を使用する。物理ディスクへの保存・GUI読込・旧バイナリ起動は今回の境界外。旧04〜06の原本のJSON構造とGit blob比較は確認済みだが、ローカルRustなし、直接GitのDNS解決失敗のためRust実行は未確認。対象headのWindows専用CIと既存Checkは別々に記録する。全互換を保証しない。
