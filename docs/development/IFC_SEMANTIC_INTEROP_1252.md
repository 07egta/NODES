# CAD 相互運用監査 — #1252 / #261（部分対応）

基準 main: 29305e2b9b9015ac1143966cab004438eed03623。GHX・ストリーミング・既存 STEP/IGES/3DM/mesh codec の変更は担当外。
関連未統合 PR: #1108 (STEP metadata), #864 (STEP lexical), #1097 (IGES records),
#1109 (DXF), #1166 (PLY), #1123/#1234 (GHX)。各 PR の変更ファイルを確認し、同じ codec を再実装しない。

## IFC4 の限定 API

- solidcraft_kernel::ifc::parse_ifc4 は既存 ISO 10303-21 parser を使用し、IFC4 のみ受理。
- 建物、階、空間、壁、柱、梁、床、プロジェクト、敷地の識別子、名称、説明、空間階層、配置参照、形状参照、型参照、単一値プロパティセットを取得。型が共有されても各 occurrence の識別子・配置を分離する。
- SI 長さ単位の限定セットを mm に変換。未対応単位は mm とみなさない。3D ローカル配置チェーンと正の Z 方向の矩形押出しのみ解析的な8隅座標を計算する。
- 地理参照、地図座標、IfcMappedItem、開口、付加形状、複合形状、B-rep、複数表現、IFC2x3/IFC4.3、IFC writer、GUI/CAD シーン連携は未対応。開口・付加関係がある要素は未修飾の矩形に置換しない。原文の完全保持は同一テキストの再取得に限る。編集済み IFC の出力ではない。
- 未対応型は型別件数および原文、未対応配置・形状は診断を返す。JSON は原文を含まないため原本の保管が必要。
- 8 MiB の入力制限、既存パーサーの深さ制限、解析後の10万レコード制限、64段の階層・配置チェーン制限、既存 watch の協調キャンセル。共有パーサー内での巨大な単一レコード処理は即時中断できない。全 IFC schema の検証ではない。
- cargo run --locked --bin nodes-ifc -- tests/fixtures/interop/semantic-box.ifc で JSON を標準出力へ表示。
- cargo test --locked --test ifc_semantic_interop で手計算 fixture を比較。fixture はこの PR 用に独自作成、リポジトリ同様 MIT OR Apache-2.0。外部 IFC ファイルの転載なし。
- 独立パーサー（IfcOpenShell）と BIM 実機検証は未実施。Rhino/Revit/Blender 等との完全互換は主張しない。

仕様参照（IFC4 ADD2 TC1）:
https://standards.buildingsmart.org/IFC/RELEASE/IFC4/ADD2_TC1/HTML/schema/ifcsharedbldgelements/lexical/ifcwall.htm
https://standards.buildingsmart.org/IFC/RELEASE/IFC4/ADD2_TC1/HTML/schema/ifcproductextension/lexical/ifcspace.htm

## 既存形式の監査（ソース・既存テストの所在、今回の実測ではない）

| 形式 | 現 main で確認した入口 / fixture | 限界と引継ぎ |
| --- | --- | --- |
| 3DM | src/import/rhino_brep.rs, src/export_3dm.rs, tests/import_3dm_brep_tests.rs, tests/export_3dm_tests.rs, tests/trimmed_3dm_oblique_roundtrip.rs | planar B-rep 限定・配置付き body や block を拒否。#261 の実機コメントに archive 90・トリム課題あり。属性/階層の完全保持は未確認。 |
| STEP | crates/sc-kernel/src/step_in/, step_out.rs, tests/step_declared_unit_dimensions.rs, tests/step_opacity_interop.rs, tests/fixtures/step/mapped-occurrences.step | 形状/単位/色の独立 fixture がある。#1108 の製品・assembly metadata、#864 の数値字句修正を重複変更しない。 |
| IGES | crates/sc-kernel/src/iges_in.rs, iges_out.rs, tests/cad_exchange_regressions.rs | unit fixture と assembly 実装あり。#1097 の固定長レコード・freeform 往復差分の統合待ち。 |
| IFC | この PR の限定 inspector | 形状編集/IFC export は未対応。未知型の原文保持と限定形状寸法・配置を検証対象とする。 |
| DXF | main のファイル一覧には専用 codec がなく、#1109 に src/dxf.rs / tests/dxf_interop.rs | main での利用可能性を宣言しない。 |
| glTF/GLB | main の src/import.rs、src/stl_export.rs の対応形式にない | 入出力・座標系・material・node graph の対応は未確認。 |
| 3MF | src/threemf_import.rs, src/stl_export.rs, tests/threemf_import_tests.rs | 既存 fixture は unit/反転/複数build item/geometry を比較。import は mesh flattening、name・base material・色・instance 定義は戻らない。 |
| OBJ/STL | src/import.rs, src/stl_export.rs, tests/import_tests.rs | unit をファイルから確定できず、mesh weld、OBJ material/UV/階層を保持しない。 |

既存往復テストの成功と外部アプリの意味的互換は区別する。
CI: 既存 Check workflow の fmt/check/strict Clippy/test を PR の対象 SHA で確認する。
この作成環境では cargo/rustfmt と Git の直接接続が利用できないためローカルコンパイル未実施。

## 再監査
- IFC4 AxisAndRefDirProvision に従い Axis / RefDirection の片側のみ指定された配置を診断する。
- Body/SweptSolid の矩形は 3D geometric representation context の参照を保持し、その座標系に対する数値を報告する。地理変換は行わない。
- 型共有、異なる occurrence の位置、開口、座標参照の失効、CLI JSON を独立テストに追加。
- 任意外部パーサー比較: tools/verify_ifc_interop.py（IfcOpenShell と NumPy が既に利用可能な環境で実行。NODES の依存には追加しない）。未実行。

追加仕様:
https://standards.buildingsmart.org/MVD/RELEASE/IFC4/ADD2_TC1/RV1_2/HTML/schema/ifcgeometryresource/lexical/ifcaxis2placement3d.htm
https://standards.buildingsmart.org/MVD/RELEASE/IFC4/ADD2_TC1/RV1_2/HTML/schema/ifcproductextension/lexical/ifcrelvoidselement.htm
https://standards.buildingsmart.org/IFC/RELEASE/IFC4/ADD2_TC1/HTML/schema/ifcgeometricmodelresource/lexical/ifcextrudedareasolid.htm
