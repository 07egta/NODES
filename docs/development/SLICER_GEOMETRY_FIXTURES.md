# 3Dプリント向け形状出力の互換性 fixture

現行の `stl_export::prepare_bodies` と `write_bodies` のみを使用する。入力は意図的に整数 mm の閉じた解析メッシュとし、ノード評価・曲面分割・修復・変換の正しさとは分離する。配置変更・色・分割出力なし。製品コード、依存関係、既存 CI、Bambu 連携には変更を加えない。

| 入力 | 期待外寸 mm | 三角形 | 体数 | 期待体積 mm³ |
|---|---|---:|---:|---:|
| 非対称三角柱 | 12 × 8 × 5 | 8 | 1 | 240 |
| 三角柱＋分離四面体 | 28 × 9 × 5 | 12 | 2 | 252 |

四面体単体は 6 × 4 × 3 mm、体積 12 mm³。各体は底面 Z=0。二体間の位置は保存される。STLは単位フィールドを持たないため読み込み時 mm として扱う。3MFは millimeter 指定の非着色 Core メッシュのみ（現行UIでは試験的）。OBJ/PLY は補助的な形状交換形式として同様に計測するが、各スライサーの受理を保証しない。

## 再現方法（Windows / Linux）

    cargo run --locked --example slicer_geometry_fixtures -- slicer-fixtures
    python scripts/validate_slicer_geometry_fixtures.py slicer-fixtures

出力先は存在してはならない。生成した10ファイルをPython標準ライブラリで独立に読み取る。NODESの読込codecを使わない。STLレコード/文法/法線、3MF ZIP CRC/Content Types/Relationship/XML/単位/オブジェクト/build参照、OBJ/PLY頂点・索引・レコード長を検証する。各体の頂点集合・支持平面・辺の二面共有と逆方向・正の解析体積・面数・境界を計測する。切り詰めSTLと面反転の負例も実行。完全な3MFスキーマ検証ではない。

専用CIはPR headを明示checkoutし、SHA・生成物・実測JSONをOS別artifactに保存する。数表は解析期待値であり、CI成功前は実測値ではない。

## 外部スライサーでの手動確認（未実施）

Bambu Studio、OrcaSlicer、PrusaSlicer、UltiMaker Cura は未起動・未検証。ソフト名・バージョン、OS、読み込みファイル、単位/スケール、修復警告、各体の形状/寸法、スライスの可否を記録する。複数体では自動配置・結合・センタリングを無効にできる場合は無効にし、変換の有無を記録する。STLとOBJには規格として保証されるmm指定がない。PLYへの対応はソフト依存。

AMF、一般G-code/プリンタ固有G-code、Bambu .gcode.3mf、色・材料・AMS・拡張3MF、印刷実機はこのfixtureの対象外。対応済み形式であるとは主張しない。通常CADのSTEP/IGES/3DMも対象外。ファイル形状の検証だけでは造形成功・精度・スライス互換性は保証しない。
