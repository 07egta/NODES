# 一時同梱 cadmpeg-codec-rhino 0.6.12（Rhino 9 互換）

確認日: **2026-12-06**

## 結論

`cadmpeg-codec-rhino 0.6.12` は crates.io の公開版をそのまま使い、Rhino 9
(archive 90) の空の V9 テーブルと、平面 NURBS B-rep の trim ISO 値を書くための
検証済みパッチだけを一時的に同梱する。上流リポジトリへの変更、公開投稿、
crates.io への再公開、バージョン更新は行わない。

- パッケージ名 / バージョン: `cadmpeg-codec-rhino` / `0.6.12`
- ライセンス: `Apache-2.0`
- 公開パッケージの VCS commit: `9d7592c64b11bd8dcdac7794087f050506619b75`
- 公開パッケージ内の path: `crates/cadmpeg-codec-rhino`
- 公開 Cargo.toml SHA-256: `5773a14b348620078dffc904534ad2144051c89d7f9803266958665323cb31e2`
- 変更前の Cargo.lock registry checksum:
  `dc9f134b98b6cb4aa9b32237596d4db9ad657c1b81c05265841447b4d164ba83`
- 同梱先: `vendor/cadmpeg-codec-rhino`
- 接続: workspace `Cargo.toml` の `[patch.crates-io]`

`cadmpeg-core` / `cadmpeg-ir` は manifest で `=0.6.12` に固定し、
`cadmpeg-container` は `cadmpeg-codec-rhino` の caret 要件 `0.6.12` を
Cargo.lock が 0.6.12 に固定している。名前、バージョン、依存バージョンは
変えない。

## 上流に LICENSE が無い場合の扱い

公開 crate には上流の LICENSE ファイルが含まれていない。
`licenses/crates/cadmpeg-codec-rhino-0.6.12/LICENSE` は、公開パッケージの VCS
commit にある公式 LICENSE をそのまま保存したもので、再構成ではない。

- URL: <https://raw.githubusercontent.com/cadmpeg/cadmpeg/9d7592c64b11bd8dcdac7794087f050506619b75/LICENSE>
- Git blob: `581cf5ee9346df3f54aad81657f6f723cbaaac41`
- 保存ファイル SHA-256:
  `db7332814a00615b025608278dc1cc53148209baaa4d71073e5f67cac82f979e`
- 出典・パッケージ checksum・変更ファイル一覧:
  `licenses/crates/cadmpeg-codec-rhino-0.6.12/SOURCE.txt`

## 変更したファイル（公開 0.6.12 との差）

```text
src/container.rs
src/writer.rs
src/writer/model.rs
src/writer/tests/planar.rs
```

内容（canonical LF）の SHA-256（Apache-2.0 §4(b) の変更告知を含む）:

```text
src/container.rs             97e4cf99236b1c9a70614d1c0e5747ac404abe8ca59eb346400c6c28d3b379c0
src/writer.rs                d781b7e5fc77d622b49dd70e300d48ced4de2d8b7de27ce83666c00de2848083
src/writer/model.rs          4a47936c40d7cb49739790a827fd2e913c551a5fba2d04d9f03f1d72b5486135
src/writer/tests/planar.rs   a67c90513ffd4f0bdda43b07c09043f499aa7dba77c52d11527d164709875f8f
```

公開 `.crate` は110ファイルを含み、vendor tree も同じ110ファイルです。
106ファイルは byte-identical、上記4ファイルは変更、extra は0です。nested
`Cargo.lock` (SHA-256
`d26fb8b637d8b9c23b39deaf4e4f0c1ba3891bcbdd02a316b4e70b02e304c935`)
は保持します。`.cargo-ok` は registry cache marker であり `.crate` に
含まれないため、vendor tree には含めません。

- `src/container.rs`: archive 90 の V9 専用テーブル `0x10000027`
  (`SECTION_STYLE`), `0x10000028` (`MARKUP`), `0x10000029`
  (`PAGEVIEW_GROUP`) を table rank に登録する。受け入れるのは
  `ArchiveVersion::V9` (archive 90) だけで、archive 80 以下および
  archive 100 などの後続 archive では拒否する。archive 90 でも中身が空で
  end-of-table marker で終わる場合だけ受け入れる。
- `src/writer.rs`, `src/writer/model.rs`: 平面 NURBS 面の軸平行 trim
  pcurve に `ON_Surface::ISO` の値（West/East/South/North/X/Y）を書く。
  境界近傍は U/V それぞれの全軸 span/32。境界許容差は NURBS carrier では
  active domain の境界に隣接する knot span（min は domain start から次の
  大きい knot、max は domain end の前の小さい knot まで）を使い、unclamped
  軸の外側 knot span は使わない。Plane などその他の carrier は全 domain を
  使う（openNURBS `IsIsoparametric` / `ON_NurbsSurface::GetParameterTolerance`
  と同じ考え方）。
- `src/writer/tests/planar.rs`: 等span・不等span（U=[0,1], V=[0,1e9]）の
  ISO 値の単体テスト。

これらは既に分離 scratch でビルド・デコード・負例・strict を確認した
combined patch の内容と一致する。scratch の元ファイルは
`%LOCALAPPDATA%\Temp\opencode\rhino9-combined-trial-20261206` にあり、
本リポジトリには含めない。

## 適用範囲（今回のパッチで変えないもの）

- tag table `0x1000002A` は引き続き未知テーブルとして拒否する。
- 生成された平面 pcurve（明示 pcurve を持たない coedge）の ISO は 0 のまま。
  この修正は #854 が使う明示 pcurve の trim に適用される。

## 依存監査上の制約（ポリシー変更はしない）

`[patch.crates-io]` で path 同梱すると、Cargo.lock の
`cadmpeg-codec-rhino` から registry source と checksum が消える。
`scripts/audit_dependencies.py` は checked-in license text を
「name + version + registry checksum」で照合するため、この path
パッケージには LICENSE 本文を checksum で紐付けられない。監査は失敗せず、
次の review reason を記録する（実際の出力はPRに貼る）。

- `no_checksum_attributed_checked_in_license_text`

また、`licenses/additional-dependency-audit.json` は過去の Rhai 回収記録
(8 package) であり、この一時同梱のために scope を書き換えない。元の
registry checksum と上流 commit は `SOURCE.txt` とこの文書に保持する。
監査スクリプトの仕様をこのPRで変更しない。

## テスト

新規 `tests/rhino9_codec_compat.rs`:

- archive 90 の既知の空 V9 テーブルを strict mode で受け入れる。
- V9 テーブルが非空なら `must be empty` で拒否する。
- V9 テーブルに end-of-table marker が無ければ拒否する。
- archive 80 に V9 テーブルがあれば `not valid in archive 80` で拒否する。
- 未知テーブル、順序違い、重複を拒否する。
- 通常の archive 70 / 80 は変更前どおり通る。
- 書いた Brep の trim array から ISO 値を読み、`[4, 5, 6, 3, 1, 2, 1, 2]`
  を確認する。

同梱 crate の `src/writer/tests/planar.rs` にも ISO 単体テストがある。
NODES の workspace は `vendor` を exclude しているため、この単体テストは
NODES CI の `cargo test --all-targets` では実行されない。NODES 側の
`tests/rhino9_codec_compat.rs` が公開 API 経由で同じ契約を確認する。

## 他のPRとの関係

- #852 (`fix/rhino9-archive-import-guidance`) の `src/import/rhino.rs` は
  変更しない。この同梱により、既知の空 V9 テーブルだけを持つ genuine
  archive 90 は読み込めるようになる。非空・未知・順序違いなど、codec が
  依然拒否する archive 90 では #852 の案内が引き続き必要になる。統合時に
  #852 の適用範囲を再確認する。
- #853 / #854 / #848 が触る `src/import/rhino_brep.rs`,
  `src/export_3dm.rs`, `tests/export_3dm_tests.rs` などは変更しない。
- このPRは依存メンテナンスの判断材料であり、マージ許可ではない。

## 解除条件

上流 `cadmpeg-codec-rhino` の公開版が archive 90 の空 V9 テーブルと
trim ISO の両方を取り込んだら、次を行う。

1. `Cargo.toml` の `[patch.crates-io]` から
   `cadmpeg-codec-rhino` を外す。
2. `vendor/cadmpeg-codec-rhino` を削除する。
3. `Cargo.lock` を上流版に戻し、registry checksum を再記録する。
4. この文書、`vendor/README.md`、`docs/THIRD_PARTY_NOTICES.md` の
   一時同梱の記述を更新する。
