# Windows 再配布：同梱素材・ローカルコードの独立監査（Draft）
 
基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。法的な配布承認ではない。既存コード・依存・配布設定は変更しない。

## 重複回避
- #1487: Rust target SBOM/NOTICE、RustSec、upstream review。既存 `scripts/audit_dependencies.py` と既存台帳を利用する側を尊重。本PRは別の素材・ローカル本文・実パッケージへの同梱検証。
- #1271: Rust lock/依存健全性とMSRV。#1116、#870: 配布・起動、#1446: Windows lifecycle QA。これらの変更ファイルは触らない。最終統合時には新しい出力との整合を確認。
- root manifest / lock / vendor / product / existing CI and installer files unchanged.

## 基準SHAで確認した内容
- Cargo.lock: 441 package records、431 registry、10 path/workspace（本体含む）。これは Windows の実リンク集合ではない。2つの歴史的台帳（114+8）の name/version/registry checksum と基準 lock の照合は122/431一致、309はこの2台帳で未カバー。未カバーは直ちにライセンス欠落・Windowsリンクを意味しない。実本文照合とWindows targetは #1271 / #1487 と既存 auditor で別途検証。
- 既存 static candidate の `scripts/windows_distribution.py:154-162` は root 2本の LICENSE、docs 3件、examples/interop/ai-vase.json と全 .morph、licenses/ 全件を採用。通常 Check の `.github/workflows/windows.yml:164-165` は docs/examples/licenses 全体をコピー。したがって vendor/crates 側だけにある本文は、そのままでは含まれない。新しい licenses/local-code/ は元blobの再利用で自動同梱される。
- SolidCraft geom/kernel/sketch の MIT 本文は同一blob、3件の Apache本文と Truck 4件の Apache本文も同一blob。重複保存を避けて各1ファイルで保持し、個別出典は監査コードの対応表で照合する。matext4cgmath/Monstertruck の別本文と変更記録は個別保持。
- cadmpeg-codec-rhino の path patch は `licenses/crates/cadmpeg-codec-rhino-0.6.12/SOURCE.txt` に出典・Apache本文・変更4件がある。registry checksum のみでは帰属できないことも明記済み。smartstring の MPL は既存 source archive URL と本文を保持する。対象Windowsでの有効性と全ソース義務は未確認。
- 既存 `assets/FONT-LICENSE.txt` と `licenses/fonts/Noto-Sans-JP-OFL.txt` の Git blob は同じ `1c9f43281b8f216c5461fe9ac729afbade7724e4`。フォントはNoto Sans JP改変、OFL-1.1。TTF実バイト（5,766,880 bytes、SHA-256 f22a262ff47f85a483d460de5dbd5d03133964f805f19fac23c1efd8149b2c9b）の name table を独立検査。実際の family/typographic family は Morphlet JP、full name は Morphlet JP Regular、PostScript name は MorphletJP-Regular。Adobe copyright・OFL-1.1表示あり、family 名に予約名 Source は見当たらず、fvar テーブルなし。既存文書の内部名称 NODES JP と不一致。配布表示は実体と製品上の呼称を区別する。元font の正確な pin と改変履歴は未再検証。eguiの同梱フォント4種の原文は既存ディレクトリにある。画像・生成アイコン・作例の出典を一律承認しない。

## Fixture / asset の権利状態
| 対象 | 確認した証拠 | 判定 |
| --- | --- | --- |
| tests/fixtures/opennurbs/v7_my_mesh.3dm | McNeel upstream eb92af3ba1806b0a34a99aba0d3bda83e3d46083 の example_files/V7/v7_my_mesh.3dm の Git blob 2005fa39bbed5dace1dba3db5c494557289331c3 と一致。上流 LICENSE blob 101db5f8f5b99e27d7142bc1074c8159924e68de をそのまま tests 用証拠として保存 | 出典一致、サンプルに適用する再配布許諾は未確定。上流ソフトの表示をモデルデータへの許諾に読み替えない |
| tests/fixtures/rhino/*.3dm (3件) | tests/import_3dm_brep_tests.rs と docs/development/3DM_PLANAR_NURBS_IMPORT.md に Rhino 9 で単純形状を生成した説明・SHA-256。3件の実バイトを再取得しすべて記録SHA-256と一致 | 生成由来記録あり。作者・生成スクリプト・再配布条件の確認要。 |
| tests/fixtures/step/foreign-{full,tilted}-cylinder.step | ヘッダに Open CASCADE STEP processor 7.8 | 生成器名は証拠だがモデルの権利やライブラリ組込みの証拠ではない |
| その他 examples、fixtures、docs 画像 | README や Git tree の個別 blob | 未確認を既定とし、公開/同梱前に作者、出典、許諾条件、改変、hashを記録する |
| scripts/windows_distribution.py の NODES.ico | ローカルのピクセル生成関数 | 外部画像ファイル参照なし。作者・商標・生成バイトの確認は別途必要 |

上流表示: https://github.com/mcneel/opennurbs/blob/eb92af3ba1806b0a34a99aba0d3bda83e3d46083/LICENSE
および https://developer.rhino3d.com/guides/opennurbs/what-is-opennurbs/ 。保存した原文は `license-evidence/opennurbs-LICENSE.txt`。ソフトウェア表示は fixture に適用可能な許諾の独立証明ではない。
既存素材を勝手に削除・置換しない。未解決は公開配布HOLDとし、権利者/担当者の確認を求める。

## 次の検証
`scripts/audit_redistribution_assets.py` は独立した開発補助として、対象SHAの Git tree と配布候補の実バイトを検査する。CI・コマンド・未確認の詳細はPR本文を参照。配布版の release gate は別担当と合意してから統合する。

## 再現コマンド（Python 3.11+ / Git、追加実行時依存なし）

    git checkout <exact PR head or artifact checkout SHA>
    git config core.autocrlf false
    python scripts/audit_redistribution_assets.py --self-test
    python scripts/audit_redistribution_assets.py --stage-test --output redistribution-evidence.json
    python scripts/audit_redistribution_assets.py --zip /path/to/NODES-Windows.zip --output package-notice-evidence.json

合成検査では、配布対象の `NODES`・`nodes-cli`・`nodes-agent` を同じワークスペース内のバイナリとして宣言した最小のテスト用メタデータを渡す。通常の対象判定を通し、3件が ZIP と schema 2 の `MANIFEST.json` で一致することを確認する。これは開発用の合成入力で、実際にビルドしたターゲットの証拠ではない。実配布では同じビルドの Cargo metadata を使用する。`docs/SOLIDCRAFT_CHANGES.md` を更新したら、`licenses/local-code/SOLIDCRAFT-CHANGES.md` も同じ Git blob になるよう同期する。

既存の static packer の synthetic_pe を使う CI は、本物の製品バイナリ・NSIS・Windows GUI を実行しない。Git blob と notice の完全一致、既存 ZIP staging、生成 NSIS inclusion の検証であり、再配布許可を出すCIではない。実 ZIP は MANIFEST.json / BUILD-MANIFEST.json が checkout SHA と一致するものだけ受け付ける。CRLF 差のみは明示し、原文同一バイトと区別する。全 manifest/PE/署名/インストールの検証は #1446 と既存配布検査で行う。

Registryの実グラフ・宣言は既存監査で別途再現する（対象feature/host/targetを記録）:

    cargo tree --locked --target x86_64-pc-windows-msvc --edges normal,build
    cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc > nodes-cargo-metadata.json
    python scripts/audit_dependencies.py --help

既存 auditor の schema と #1487 の対象グラフ/NOTICE を参照し、build-only, dev, optional, path, registry, native/CRT, embedded fonts を分離する。cargo metadata の全 packages が実際のリンク集合とは限らない。native候補名一覧は調査入口のみ。Windows配布のリリースHOLDを解除するには、実ビルドの compiler/SDK/NSIS version、静的リンク/PE import/動的ロード、実 ZIP/installed payload、素材の権利確認、対象グラフに対する全ライセンス本文と義務を確認する。未確認素材の削除や置換は今回行わない。

生成 JSON は source SHA、Cargo.lock hash、追跡素材の Git blob、出典状態、想定/実パッケージ候補、配布用コピーの対応を記録する。候補探索はパス/拡張子ベースで、生成物や任意の Rust ソースに埋め込まれた素材の完全検出ではない。CI が緑でも release_ready は false のまま。

追補: `r-efi 6.0.0` は歴史的台帳に MIT OR Apache-2.0 OR LGPL-2.1-or-later と既存 MIT 選択記録があり、GNU 系選択肢が存在することと現在のリンクへの適用は別。smartstring は MPL-2.0+ で、covered source の案内を維持する。実 ZIP 内の追跡済み素材のバイト差分を分類し、未追跡生成物や未確認素材を承認済みと扱わない。

## 基準SHAの機械可読スナップショット

[asset-inventory-29305e2.json](license-evidence/asset-inventory-29305e2.json) は CI を待たず、基準SHAの非 truncated Git tree と実取得した個別ファイルに基づき保存した。候補169件（example 102、fixture 42、media 17、その他 model/data 7、font 1）、うち162件の個別権利状態は未確認。static candidate のコピー対象93件、通常 development のコピー対象126件はパッケージ実行前の想定であり、実ZIPの検証結果ではない。生成アイコンは別行。font と Rhino fixture 3件は実バイトSHA-256を再計算、openNURBSは上流とGit blobを照合した。残りの各素材は追跡 blob ID と出典状態を保持し、公開配布の承認は0件。コード・配布対象・依存に変更が入ったらCIで最新SHAの JSON を再生成する。
