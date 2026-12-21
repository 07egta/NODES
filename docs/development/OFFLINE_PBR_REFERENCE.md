# #1255 オフライン PBR 参照レンダラー

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。関連 [#1255](https://github.com/07egta/NODES/issues/1255)。

## 着手時監査

- [#1085](https://github.com/07egta/NODES/pull/1085): 未マージ。照明設定、既存 preview の限定照明。面光源/HDRI は設定のみ。
- [#1086](https://github.com/07egta/NODES/pull/1086): 未マージ。PBR パラメータ/割当/テクスチャ参照。実描画なし。
- [#1098](https://github.com/07egta/NODES/pull/1098): 未マージ。タイル PNG・線形 AA・透過・CPU depth rasterizer。PBR なし。
- main の `visual_color`、`graph_api`、`model::Mesh`、`persistence::save_bytes_atomic`、既存 PNG codec を再利用する。未マージの PR にコンパイル依存しない。
- 通常ビューポート、GPU 移行、共有材質ライブラリ、タイル画像出力、.morph、幾何カーネルは変更しない。参照レンダラーを専用 Rust CLI に限定する。

## 実装と使い方

`nodes-pbr-reference` は Cargo の独立した CLI バイナリ。通常の GUI、GPU、幾何カーネル、グラフ評価・保存形式に変更なし。既存 `image` の PNG codec を利用し、新規依存なし。

```powershell
cargo run --release --locked --bin nodes-pbr-reference -- reference reference.png
cargo run --release --locked --bin nodes-pbr-reference -- project model.morph model.png settings.json
```

reference は床・粗い誘電体・金属・青い発光面の固定シーン（8 triangles）。project は安全な既存 graph API による評価結果から、明示された Output の非空 Mesh のみ使用する。B-rep・曲面・曲線は明示メッシュ変換が必要。失敗・欠落・無効 Output、存在しない材質割当はエラー。元作品の変更なし。既定カメラは参照シーン用なので作品座標に合わせて調整する。

settings.json はバージョン1の独立設定。例えば次のように指定する（すべての項目は省略可、materials の node_id は実際の Output ID を指定）。reference では default_material / materials を指定しない。未対応・未知項目は拒否する。

```json
{
  "version": 1,
  "options": {
    "width": 320, "height": 240, "samples": 2,
    "eye": [60, -80, 50], "target": [0, 0, 10],
    "up": [0, 0, 1], "vertical_span": 75,
    "toward_light": [-1, -2, 3],
    "light_color": [1, 1, 1], "light_strength": 3,
    "environment_color": [0.8, 0.9, 1], "environment_strength": 0.15,
    "exposure_ev": 0, "transparent": true,
    "indirect": true, "reflection": true
  },
  "default_material": {"base_color": [0.75, 0.5, 0.25], "roughness": 0.25, "metallic": 0.7},
  "materials": [],
  "timeout_ms": 300000
}
```

## 実装範囲と制限

| 項目 | 参照実装 | 制限 |
| --- | --- | --- |
| PBR | opaque GGX / Smith / Schlick、Lambert diffuse、base_color・roughness・metallic・IOR・emission | #1086 の永続ライブラリとは未接続。対応する因子名・sRGB意味のみ整合。roughness は計算時に 0.045 以上。テクスチャ、透過、屈折、法線マップは未対応 |
| 照明・影 | 相対強度の方向光と幾何レイによる硬い影 | #1085 の設定 UI とは未接続。面光源・点光源・ソフトシャドウ・物理単位なし |
| 環境光・GI | 一様環境色、固定整数 hash の cosine-weighted 1 bounce、二次面の発光/直接照明 | HDRI、複数 bounce、MIS、収束判定、ノイズ除去なし。拡散間接光近似 |
| 反射 | 単一鏡面 ray、Fresnel と粗さによる減衰 | GGX rough reflection の積分ではない |
| カメラ | 正射影 eye/target/up/span、出力アスペクト | perspective、DOF、既存ビュー同期なし |
| 色 | sRGB 因子→linear sRGB→線形サンプル解決→2^EV→Reinhard→sRGB8 | 透明背景は straight alpha のカバレッジ。材質透過ではない。ICC/HDR 出力・色校正なし |
| 画像 | PNG RGBA8、1/4/16 samples per pixel、固定サンプル順 | #1098 のタイル大解像度出力とは別。最大辺 2048、処理量に応じてさらに制限 |
| 性能 | CPU 単一スレッド、総当たり三角形交差 | 参照専用、小規模シーン。BVH/GPU/高速化/商用品質の主張なし |

settings 最大 64 KiB、timeout 1–300000 ms、最大 4096 triangles、各 mesh 最大 12288 vertices、座標絶対値 1e6 以下、退化/不正 index を拒否。レイの交差試行上限は width × height × samples² × triangles × (2 + 2*indirect + 2*reflection) ≤ 250,000,000。RGBA payload 最大 16 MiB、PNG sink 上限は RGBA bytes + 1/16 + 64 KiB。scene の実容量、PNG 上限、画像サイズ、実測 wall time、画素 fingerprint を JSON に記録する。これらは payload 制限であって encoder 内部・グラフ評価を含む RSS 上限の測定ではない。極小・近接面でのオフセット誤差や同距離の重なりの順序依存あり。

中止コールバックを画素とサンプルごとに検査し、評価/PNG encode 前後にも期限を検査する。PNG encode と原子的保存開始後は途中中止しない。検証・中止・encode 失敗時に既存出力を置き換えない。入力と同一の出力パスを拒否する。

## 期待値と再現手順

```powershell
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin nodes-pbr-reference
cargo test --all-targets --locked
cargo run --release --locked --bin nodes-pbr-reference -- reference reference1.png
cargo run --release --locked --bin nodes-pbr-reference -- reference reference2.png
```

9 Rust tests: emission + alpha + exposure の画素 oracle、解析 GGX + shadow、環境・反射、参照シーンの全 RGBA 再現と中止、異常形状/予算、設定制約、PNG decode + fingerprint、保存した箱の .morph→Mesh→PNG の 4×4 oracle、既存ファイル保持。期待値の別計算: 赤 emission 1/2 → 188、EV+1 の 2/3 → 213、GGX 正面 0.97/pi = 0.30876058959827696、環境 0.24、鏡面 0.81、FNV-1a64("hello") = a430d84680aabd0b。これは Rust 実行結果ではない。固定条件の raw RGBA 比較を使い、浮動小数点のプラットフォーム差や PNG 圧縮バイトの全環境同一性は保証しない。

CPU 実測は CLI JSON の render_ms / encode_and_save_ms / total_ms を同一 SHA、設定、OS、CPU、release profile で複数回取得する。Windows の PeakWorkingSet64 / Linux の time -v で別途 RSS を記録する。GPUはこの CLI が使用しないため GPU 比較は未測定。ローカル Rust/Cargo/rustfmt と直接 clone 不可のため、この作業環境ではビルド、fmt、Clippy、Rust テスト、実画像、Windows 実機、性能/RSS の実測は未実施。対象 head の CI 結果は PR に記録する。通常ビューのコード無変更は差分で確認できるが GUI 実測は別途必要。#1255 全体の完了は主張しない。
