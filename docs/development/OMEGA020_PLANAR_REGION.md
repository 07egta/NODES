# Ω020 平面領域・輪郭トポロジー

着手: 2026-11-29 JST。基点: `e0ba6a0db6947954963824bd88fcb2312ec690fe`（main）。担当: ChatGPT（AI生成）。
main CI: [46223150981](https://github.com/07egta/NODES/actions/runs/46223150981) は着手時 in_progress。

## 既存資産と競合回避

- [PR #48](https://github.com/07egta/NODES/pull/48) で統合された SolidCraft 0.26.0 (MIT OR Apache-2.0) の sc-sketch profiles.rs は線/円弧/円の分割・有界面・穴を扱い、free-form は交差位置の近似を経る。merge_regions は共有辺の結合で一般 Boolean ではない。現行の固定面積 cutoff と無エラー Vec 戻り値を精密 Boolean の証明とはしない。
- [PR #193](https://github.com/07egta/NODES/pull/193) の robust_geometry::orient2d / segment_contact を再利用し、表現された binary64 の正確な符号と接触分類を使う。
- polygon_triangulation は単一単純輪郭の三角形化。gh_gaps.rs の CurveArea / CurveAreaCentroid は表示点列を測る。まずここを改善し、ノード ID と port key を維持する。
- open PR #213 (Vector/Point), #215 (Params/Display/Mesh), #99 (mesh topology), #153 (NURBS intersection) と型・registry・mesh・曲線交差の変更は重ねない。新依存・schema 変更なし。

## 公開資料

- Rhino 8 CurveBoolean: https://docs.mcneel.com/rhino/8/help/en-us/commands/curveboolean.htm — 重なり領域の分割と境界作成。
- Rhino 8 PlanarUnion/Difference/Intersection: https://docs.mcneel.com/rhino/8/help/en-us/commands/booleanunion.htm — 平面曲面に対する集合演算。
- RhinoCommon Curve: https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.curve/ — Contains, ClosedCurveOrientation（単純閉曲線）、CreateBooleanRegions（v7）、CreateBooleanUnion の indexMap overload（v9）。NODES は非平面を暗黙投影しない。
- GH2 component index: https://www.rhino3d.com/docs/grasshopper2/specs/ — Region From Curves / Containment / Region Union / Difference / Intersection の存在のみ確認。GH1/2 port や照合の等価性は未確認。
- Shewchuk, Robust adaptive floating-point geometric predicates (1996): https://doi.org/10.1145/237218.237337 — 近退化で符号の誤判定を避ける根拠。既存 NODES の述語を使用し、論文や他製品のコードは複製しない。

## 実装単位

1. 単純折れ線輪郭の平面性・接触・退化の検査、向き・巻き数・面積。既存面積ノードとの接続。
2. 交差しない輪郭の親子関係、穴・島、限定 Boolean。交差、重複辺、接触の処理は明示拒否から始める。
3. 一般交差の分割と半辺構造、曲線を保持した Boolean、GH 版付き oracle、GUI/CLI 検証は別の実装単位。

ローカル container は github.com の DNS 解決不可、cargo/rustc は PATH に無し。GitHub connector のみで変更保全する。CI 未完了のものは merge しない。