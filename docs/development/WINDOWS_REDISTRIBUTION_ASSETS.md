# Windows 再配布：同梱素材・ローカルコードの独立監査（Draft）
 
基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。法的な配布承認ではない。既存コード・依存・配布設定は変更しない。

## 重複回避
- #1487: Rust target SBOM/NOTICE、RustSec、upstream review。既存 `scripts/audit_dependencies.py` と既存台帳を利用する側を尊重。本PRは別の素材・ローカル本文・実パッケージへの同梱検証。
- #1271: Rust lock/依存健全性とMSRV。#1116、#870: 配布・起動、#1446: Windows lifecycle QA。これらの変更ファイルは触らない。最終統合時には新しい出力との整合を確認。
- root manifest / lock / vendor / product / existing CI and installer files unchanged.

## 基準SHAで確認した内容
- Cargo.lock: 441 package records、431 registry、10 path/workspace（本体含む）。これは Windows の実リンク集合ではない。既存 historical ledger の一致件数は #1271 / #1487 側で再集計する。
- 既存 static candidate の `scripts/windows_distribution.py:154-162` は root 2本の LICENSE、docs 3件、examples/interop/ai-vase.json と全 .morph、licenses/ 全件を採用。通常 Check の `.github/workflows/windows.yml:164-165` は docs/examples/licenses 全体をコピー。したがって vendor/crates 側だけにある本文は、そのままでは含まれない。新しい licenses/local-code/ は元blobの再利用で自動同梱される。
- SolidCraft geom/kernel/sketch の MIT 本文は同一blob、3件の Apache本文と Truck 4件の Apache本文も同一blob。重複保存を避けて各1ファイルで保持し、個別出典は監査コードの対応表で照合する。matext4cgmath/Monstertruck の別本文と変更記録は個別保持。
- cadmpeg-codec-rhino の path patch は `licenses/crates/cadmpeg-codec-rhino-0.6.12/SOURCE.txt` に出典・Apache本文・変更4件がある。registry checksum のみでは帰属できないことも明記済み。smartstring の MPL は既存 source archive URL と本文を保持する。対象Windowsでの有効性と全ソース義務は未確認。
- 既存 `assets/FONT-LICENSE.txt` と `licenses/fonts/Noto-Sans-JP-OFL.txt` の Git blob は同じ `1c9f43281b8f216c5461fe9ac729afbade7724e4`。フォントはNoto Sans JP改変、OFL-1.1。TTFの名称フィールドと元fontのpinは未再検証。eguiの同梱フォント4種の原文は既存ディレクトリにある。画像・生成アイコン・作例の出典を一律承認しない。

## Fixture / asset の権利状態
| 対象 | 確認した証拠 | 判定 |
| --- | --- | --- |
| tests/fixtures/opennurbs/v7_my_mesh.3dm | McNeel upstream eb92af3ba1806b0a34a99aba0d3bda83e3d46083 の example_files/V7/v7_my_mesh.3dm の Git blob 2005fa39bbed5dace1dba3db5c494557289331c3 と一致。上流 LICENSE blob 101db5f8f5b99e27d7142bc1074c8159924e68de をそのまま tests 用証拠として保存 | 出典一致、サンプルに適用する再配布許諾は未確定。上流ソフトの表示をモデルデータへの許諾に読み替えない |
| tests/fixtures/rhino/*.3dm (3件) | tests/import_3dm_brep_tests.rs と docs/development/3DM_PLANAR_NURBS_IMPORT.md に Rhino 9 で単純形状を生成した説明・SHA-256 | 生成由来記録あり。作者・生成スクリプト・再配布条件の確認要。 |
| tests/fixtures/step/foreign-{full,tilted}-cylinder.step | ヘッダに Open CASCADE STEP processor 7.8 | 生成器名は証拠だがモデルの権利やライブラリ組込みの証拠ではない |
| その他 examples、fixtures、docs 画像 | README や Git tree の個別 blob | 未確認を既定とし、公開/同梱前に作者、出典、許諾条件、改変、hashを記録する |
| scripts/windows_distribution.py の NODES.ico | ローカルのピクセル生成関数 | 外部画像ファイル参照なし。作者・商標・生成バイトの確認は別途必要 |

上流表示: https://github.com/mcneel/opennurbs/blob/eb92af3ba1806b0a34a99aba0d3bda83e3d46083/LICENSE
および https://developer.rhino3d.com/guides/opennurbs/what-is-opennurbs/ 。保存した原文は `license-evidence/opennurbs-LICENSE.txt`。ソフトウェア表示は fixture に適用可能な許諾の独立証明ではない。
既存素材を勝手に削除・置換しない。未解決は公開配布HOLDとし、権利者/担当者の確認を求める。

## 次の検証
`scripts/audit_redistribution_assets.py` は独立した開発補助として、対象SHAの Git tree と配布候補の実バイトを検査する。CI・コマンド・未確認の詳細はPR本文を参照。配布版の release gate は別担当と合意してから統合する。
