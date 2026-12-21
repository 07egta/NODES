# 地形・GIS・日照解析（実験的、#1339 / #273）

基準: `29305e2b9b9015ac1143966cab004438eed03623`。#297 はmainに統合済みの太陽位置・影点・日長を提供。
#1173 の実差分には画像の閉じた高さ場・熱抵抗・構造計算があり、地理座標/DEM/日照遮蔽とは別。
#1085 の実差分は手動太陽方向を含むビューポート照明設定であり、物理的な影や日照時間は未実装。本PRはこれらを再登録しない。

## オフラインCLI

```powershell
nodes-cli site-analysis examples/site_analysis/plane.json terrain.stl
```

入力は UTF-8 JSON（最大1 MiB）で、実ファイルのDEMやGeoJSONを文字列として埋め込む。
Windows PowerShell では Get-Content -Raw で読み、ConvertTo-Json でリクエストを生成できる。
外部URL・埋め込みファイルパスを解決しない。入力と出力を同一パスにしない。
出力は既存メッシュライターを使う OBJ（開いた地形も可）または STL（欠損なし、底面必須）。
`--timeout-ms` を付けると解析ループで協調キャンセルする。ファイル読み書き自体は対象外。
STLは出力前にf32座標で既存位相監査と正の体積を確認し、頂点丸めの最大誤差と体積をJSONで報告する。
標高基準と利用条件を入力者が必ず記述し、JSON結果にも保持する。出力JSONには等高線・地物境界・日照サンプル結果を含む。
既存 .morph、NodeKind、Data Tree、IFC、有限要素、GPU、GUIへの変更はない。

- Esri ASCII raster: セル中心または角の原点、北から南への行順、NoData既定 -9999。2×2以上、65536標本以内。
  4点すべてが有効な四角のみ2三角形にする。穴を勝手に埋めない。点の標高はNW-SE対角の区分線形。
- CRS: LocalMetres は東・北のメートル、原点XY。Crs84 はWGS84経度・緯度（度、経度先）、
  WebMercator はEPSG:3857の正方形タイル範囲（メートル）から経緯度へ逆変換。
  地理CRSの原点は経緯度（度）。WGS84楕円体高さ0のECEF差をENUの水平成分へ投影。
  標高は宣言された共通の基準面からのメートル差をそのままZにする（ジオイド変換なし）。
  原点から弦長100 km超は拒否。測地距離、測量、任意EPSG、UTM、国土地理院平面直角、GeoTIFFは未対応。
  mm_per_m=1 は実長1 m→模型1 mm（1:1000）。1000は1:1。
- 等高線: 上面三角形と標高面の交線分（最大16水準、計65536線分）。
  平坦面内部は省略し、共有辺の重複を抑える半開区間規則。連結・平滑化、地形外への補間なし。
- GeoJSON: RFC 7946の2D LineString / MultiLineString / Polygon / MultiPolygon、
  Feature / FeatureCollection の境界のみ。穴は別経路。最大1024地物・4096座標。
  旧crs指定・3D座標・日付変更線を横切る未分割経路・欠損や範囲外の点を拒否。
  標高はDEMから頂点でサンプル。APIは既存Curveへの変換も提供する。
  辺の連続ドレープ、面の妥当性・交差検証、属性保存、点/GeometryCollectionは未対応。
- 日照: 既存SolarDirectionをUTC秒で呼ぶ（ローカル日時からは既存Date/Timeノードで固定UTC offsetを適用）。
  経度は東正、緯度北正、模型座標は東・北・上。地理CRSでは座標原点の太陽位置を用いる。
  各偶数秒刻み区間の中点の方向を求め、地平線より上のみ既存mesh ray-triangleで遮蔽を検査。
  最大1440サンプル、24時間、400万ray-triangle候補。欠損DEMは日照結果を拒否。
  API solar_exposure は建物を含む任意の供給メッシュを受け取る。CLIでは地形上面のみ。
  「供給メッシュで非遮蔽」は実際の日照保証ではない（領域外、自己接触許容差、地球曲率、気象、屈折、
  太陽円盤、材質、法線受光、熱/風、連続時間の境界誤差は対象外）。時刻ごとの中点近似。
- STLの底面は標高サンプル範囲内のみを閉じる（境界外側半セルを延長しない）。
  実印刷・自己交差・肉厚・模型寸法の製造適合は未検証。

## 公開資料と期待値
- [Esri ASCII raster](https://desktop.arcgis.com/en/arcmap/latest/manage-data/raster-and-images/esri-ascii-raster-format.htm)
- [RFC 7946](https://www.rfc-editor.org/rfc/rfc7946.html)
- [PROJ geographic/topocentric](https://proj.org/en/stable/operations/conversions/topocentric.html)
- [EPSG:3857](https://epsg.io/3857)
- [NOAA solar equations](https://gml.noaa.gov/grad/solcalc/solareqns.PDF)
- [NREL SPA example A.5](https://midcdmz.nlr.gov/spa/): 2003-10-17 19:30:30 UTC, lat 39.742476, lon -105.1786,
  azimuth 194.34024°, apparent altitude 39.88838°. Existing NOAA approximation and lack of refraction mean the
  fixture allows 0.5° only for this instant; no general SPA accuracy claim.
- Independent pyproj pipeline with WGS84 cart + topocentric, origin (139,35,0) and input (139.01,35.01,0):
  E=912.7706175344889 m, N=1109.4523428210298 m. Vertical retained separately.
- Synthetic plane z=x+2y with sample center origin: sample (10,10) in source grid → 15 m,
  contour at 15 m has length 15√1.25 mm at 1:1000. Full 3×2 surface 6 vertices/4 triangles;
  closed model 12 vertices/20 triangles, analytic volume 5000 mm³ (base=-5 m).

CI: existing Check runs fmt, check, Clippy, tests, Linux/Windows builds.
Local Rust/Cargo/rustfmt unavailable; direct clone DNS unavailable.
Python/PROJ and NOAA-formula reference computations are not Rust execution.
Keep as Draft until exact-head CI and manual Windows GUI/model import validation.
