# Rhino 9 の曲面 B-rep を 3DM から読み込む

Rhino 9 は曲面 B-rep の面を `RevSurface` として保存する。NODES が固定している
`cadmpeg-codec-rhino 0.6.12` は `REV_SURFACE` を**厳密な有理 NURBS 面**（1 回転で
u 方向 degree 2・9 極・12 ノット、重みは `1, cos(π/4), 1, ...`）に変換する。キャップは
degree 1 の平面 NURBS のまま。本変更は、平面経路で読めなかったボディを
`solidcraft_geom::brep::Brep` に対応付け、`solidcraft_kernel::from_portable_brep` へ渡す。

## 対応付け

| 3DM / IR | 移植可能 B-rep |
|---|---|
| `PlaneSurface` | `Surface::PlaneThrough`（原点・u 点・v 点） |
| `NurbsSurface`（非有理） | `Surface::Spline` |
| `NurbsSurface`（有理） | `Surface::RationalSpline`（重みを保持） |
| 直線の稜線 | `Curve::Line` |
| 円・楕円の稜線 | `Curve::CircleArc` / `EllipseArc` |
| NURBS 稜線（非有理／有理） | `Curve::Spline` / `RationalSpline` |

- Face の `sense` は `Face::forward` に、coedge の `sense` は `EdgeUse::forward` に保存する。
  有理 NURBS 面の `normal_reversed` は `forward` に畳み込む。
- 球の極や円錐の頂点にある**長さ 0 の特異トリム**は曲線を持たず、Rhino 自身も稜線として
  数えないため、ループから取り除く。前後の coedge は同じ頂点でつながるのでループは閉じる。
- シェルは 1 つのみ、配置（インスタンス）付き・線のみ・線と面の混在・ブロックは従来どおり
  拒否する。表示メッシュへの置き換えは行わない。

## 稜線の範囲（EdgeCarrier::Bounded）

Rhino の稜線は常にプロキシ範囲を持つ。範囲が曲線自身の定義域と一致する場合は曲線全体を
そのまま使う。**一部だけの範囲**は、次に限り厳密に表現する。

- degree 1・2 極の非有理 NURBS（直線）: B-spline のアフィンパラメータで範囲端を評価し、
  その 2 点を結ぶ `Curve::Line`。範囲端が稜線の頂点と一致しない場合は拒否する。
- 円・楕円: 範囲開始角だけフレームを回し、`[0, 範囲幅]` の円弧・楕円弧にする。

それ以外の部分範囲（曲がった NURBS の途中など）は、厳密な切り詰め表現がないため日本語の
警告で拒否する。曲線全体での代用はしない。

## 球の 1 面分割

球は Rhino では「1 面・1 稜線（両極を通る継ぎ目）・2 頂点」の閉曲面である。NODES の
テッセレーション計画は、1 つのループが極を 2 回通る面（継ぎ目を往復するだけのループ）を
面積 0 とみなし、表示メッシュを作れない。そこで球のような閉じた 1 面は、**反対側の経線**
（元の母線を軸まわりに 180° 回転した厳密な曲線）で 2 面へ分割する。同じ NURBS 面を共有し、
面積・体積は変わらない。この場合だけ面・稜線の数が「2 面・2 稜線・2 頂点」に細分される。

## 検証フィクスチャ

`tests/fixtures/rhino/` に Rhino 9.0.26300.09401 が
`File3dm.Write(path, 8)` で書き出した archive 80 のバイナリをそのまま置く。Rhino 実行環境は
テストに不要。単位は mm。

| file | 形状 | sha256 |
|---|---|---|
| `cylinder_r5_h20_a80.3dm` | `Cylinder(Circle(Plane.WorldXY, 5), 20).ToBrep(True, True)` | `6A1C2F2C2627FA1709D9576855F9DBDD3827BFF6166ECDC0E40C9F9CA45332B8` |
| `cone_r5_h20_a80.3dm` | `Cone(Plane.WorldXY, 20, 5).ToBrep(True)` | `A0F5535EB616D100BE6284ED603D75FA5A3376963FD726AC948904935F20422F` |
| `sphere_r5_a80.3dm` | `Sphere((0,0,5), 5).ToBrep()` | `F1D835631386D95A024A6BD1A25358C595579BC42BF33C3626938E506328D066` |
| `torus_major10_minor2_a80.3dm` | `Torus(Plane.WorldXY, 10, 2).ToBrep()` | `F3E69C8DE2EE181710807CC41273540B746F3214C86E762EE4DF020701B85CCB` |

元レポート: `%LOCALAPPDATA%\Temp\opencode\nodes-rhino9-native-smoke\curved-fixtures-20261207\CURVED_FIXTURES_REPORT.md`。

## 期待値と実測

面積・体積の基準値は解析値。`solidcraft_kernel::measure` は細かいテッセレーションによる
推定値で、厳密な求積ではない。今回の実測で最も大きい相対誤差はトーラス体積の約 2.9e-3
だったため、テストは相対 5e-3 で比較し、面・稜線数、閉性、バウンディングボックスは
より厳しく確認する。

| fixture | 面/稜線/頂点 | 面積（解析値） | 体積（解析値） |
|---|---|---|---|
| cylinder r5 h20 | 3 / 3 / 2 | 785.3981633974483 | 1570.7963267948966 |
| cone r5 h20 | 2 / 2 / 2 | 402.36777589434917 | 523.59877559829033 |
| sphere r5 | 2 / 2 / 2（1 面を厳密分割） | 314.1592653589793 | 523.5987755982989 |
| torus R10 r2 | 1 / 2 / 1 | 789.56835208714813 | 789.56835208714836 |

## 検証コマンド

```powershell
$env:CARGO_TARGET_DIR='...\_wt\target-curved-import'; $env:CARGO_INCREMENTAL='0'
cargo fmt --all -- --check
cargo test --lib import::rhino_brep
cargo test --test import_3dm_brep_tests
cargo clippy --lib --test import_3dm_brep_tests -- -D warnings -A clippy::needless_range_loop -A unused_mut
```

## 制限

- 球のような閉じた 1 面は、カーネルのメッシュ化の都合で 2 面に細分される。
- 曲がった NURBS 稜線の部分範囲、周期的な NURBS 稜線、複合曲線、配置付き曲面は未対応。
- 平面経路（`PlanarBodyInput`）は従来どおりで、本変更は曲面経路を追加するだけ。
- 3DM 書き出し側は、構造的に確認できた単一の直円柱だけを別経路で対応する（[3DM_CYLINDER_EXPORT.md](3DM_CYLINDER_EXPORT.md)）。archive 90 コンテナは対象外。
