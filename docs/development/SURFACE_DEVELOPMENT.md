# 曲面展開 / Surface development

基準 main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`。関連 #259。#897 の B-rep 円柱トリム面積認定とは別機能。先行作業 PR #1069 に対し、後発 #1075 は同じ本体ファイルを変更しているため統合前に調整が必要。

## API と精度契約

`nodes::surface_development` に新しい純 Rust API を追加。依存関係なし。

| API | 内容 | 精度 |
| --- | --- | --- |
| `unroll(&Surface, Patch, stop)` | 解析平面・円筒・円錐台 | 連続等長写像、浮動小数点丸めあり |
| `unroll_frustum(r0, r1, height, Patch, stop)` | 上記回転面、片側半径0の真の円錐を含む | 同上。頂点は一つの点に収束 |
| `approximate(&Surface, Patch, ApproximationOptions, stop)` | 球・トーラス・一般の正則 NURBS などの矩形パッチ | 三角形メッシュの離散近似、厳密性を主張しない |
| `point(uv)`, `map_samples(uv, stop)` | 点・マーキング曲線の標本を同一写像で転写 | 解析写像またはメッシュ内の重心座標 |
| `boundary(...)` | パッチ外周の閉じた点列 | 曲線の標本。厳密なスプラインではない |

厳密モードが未対応ならエラー。暗黙の近似フォールバックなし。
UV 範囲は正規化された `[0,1]^2` の部分矩形。周期境界の両端は切断辺として別扱いし、シームを横切るマーキング曲線は呼び出し側で分割する。円錐頂点の縮退側は境界点列で重複を除く。正の高さ・少なくとも片側正半径が必要。

円筒/円錐台の写像は半径 r、半径差 d、斜辺 L、角度 phi = 2π(u-u_min)|d|/L とし、円錐台の展開半径を直接計算せず sinc と半角の式を使用する。d=0 の極限が円筒の長方形となる。厳密面積は解析式。標本境界の多角形面積誤差とは区別する。

近似モードは三角形の辺長と面積の相対二乗歪みを最小化する。境界辺と面積の重みを指定可能。全エッジの伸縮率、RMS、境界最大歪み、三角形面積の局所変化と総面積、初期/最終目的関数、反復数・停止理由を返す。符号は一貫して「平面 / 元3D - 1」であり、材料を平面から3Dに成形するときの変形率とは逆向き。元面積は**離散3Dメッシュ面積**。連続曲面の真の面積ではない。

各候補は三角形反転・極端な潰れ・非隣接境界辺の交差を拒否する。有限精度判定であり厳密な大域交差証明ではない。目的関数が低下した更新のみ採用する。収束・探索停止・反復上限を区別し、大歪みを成功した等長写像と扱わない。分割数 2〜64/方向、反復上限200、各線探索24回、点転写上限100000、協調キャンセル。

## 使用例

```rust
use nodes::surface_development::{approximate, unroll, ApproximationOptions, Patch};
use nodes::surface_kernel::Surface;

let cylinder = Surface::frustum(3., 3., 7.)?;
let exact = unroll(&cylinder, Patch::full(), &|| false)?;
let mark = exact.point([0.25, 0.75])?;
let outline = exact.boundary(128, &|| false)?;

let sphere = Surface::sphere(3.)?;
let patch = Patch::new([0.1, 0.2], [0.8, 0.8])?;
let flat = approximate(&sphere, patch, ApproximationOptions::default(), &|| false)?;
let report = flat.distortion();
# Ok::<(), String>(())
```

## 検証

Rust 単体回帰テスト11件を `src/surface_development.rs` に追加。平面、円筒、上向き/下向き円錐台、ほぼ円筒、真の円錐、部分パッチ、球面、トーラス、双曲放物面、境界・マーク、目的関数微分、無効入力・取消を対象とする。

補助的に JavaScript の独立参照計算で式と最適化の期待値を確認（**Rust実行結果ではない**）:

| 形状 | 参照確認結果 |
| --- | --- |
| 円筒 r=3, h=7 | 面積 131.9468914508、U/V計量相対誤差 6.2e-12 以下 |
| 円錐台 r0=2, r1=5, h=4 | 面積 109.9557428756、U/V計量相対誤差 2.4e-10 以下 |
| 逆向き円錐台 | 同面積、U/V計量相対誤差 2.4e-10 以下 |
| 円錐台、外周4096分割/辺 | 多角形面積相対誤差 約1.412e-7 |
| 球面パッチ r=3、12×12、80反復 | 参照目的関数 15.20359→4.92677、辺長RMS歪み約9.98%、面積変化約−3.36% |

球面参照計算は同じ目的関数の独立 JavaScript 実装で、全境界交差判定は含まない。Rust API の同一値・性能・CI成功を意味しない。ローカル環境に Rust/Cargo/rustfmt がなく GitHub の直接 clone も不可。fmt/check/Clippy/test は対象SHAのCI結果待ち。

## 対象外・残件

- 任意の可展 NURBS（証明付き認定）、B-rep トリム・穴・複数面の接合、任意三角メッシュ入力、球面の極を含むパッチ、3D曲線の直接投影・SquishBack、材料特性、ノード登録/UI は未対応。
- 厳密曲線・曲面を平面のNURBS/B-repとして再構成していない。マーキングはUVサンプルの写像であり、出力曲線のフィッティングは別工程。
- UVテクスチャ、板金シミュレーション、NURBS評価、ファイルIO、保存形式は変更しない。
- Rhino実機での結果一致・精度比較は未検証。公開仕様は設計参考であり、コードやアルゴリズムの完全互換は主張しない。

参照（公開仕様、独立実装）:
[UnrollSrf](https://docs.mcneel.com/rhino/9/help/en-us/commands/unrollsrf.htm),
[Smash](https://docs.mcneel.com/rhino/9/help/en-us/commands/smash.htm),
[Squish](https://docs.mcneel.com/rhino/9/help/en-us/commands/squish.htm).
