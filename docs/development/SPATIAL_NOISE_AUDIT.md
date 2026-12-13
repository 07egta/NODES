# 空間ノイズ監査・回帰契約

監査基準: `main` = `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08)
対象: 既存の CPU 空間ノイズ経路。ノードID、保存形式、既定値、実行結果は変更しない。

## 実装の棚卸し

| 経路 | 実装 | 共通サンプラー |
|---|---|---|
| Noise | `src/gh_nodes.rs` | `gh_nodes::perlin` |
| NoiseDeform | `src/gh_nodes.rs` | `gh_nodes::perlin` |
| NoiseField | `src/generative.rs` | `gh_nodes::perlin` |
| FieldNoiseGradient | `src/field_nodes.rs` | `gh_nodes::perlin` |
| FieldCurlNoise2d / 3d | `src/field_nodes.rs` | `gh_nodes::perlin` の中心差分 |
| FieldCurlTrajectory / FieldCurlDeform | `src/field_nodes.rs` | 上記 Curl 経路 |

通常のノイズノード群は同じ 3D Perlin 系サンプラーを共有する。独立した Simplex Noise サンプラーまたは Simplex Noise ノードは現行コードで確認できなかった。Simplex Noise として誤表示せず、新しいノード登録や保存契約の追加もしない。

`src/implicit.rs` には ImplicitPerlinSurface 等のための別の private Perlin / fBm / cellular 実装がある。これは SDF・Implicit 経路であり今回の対象外なので変更していない。`src/bio_patterns.rs` の Poisson-disk / blue-noise は点群の確率的配置であり、連続スカラー場ではないため変更していない。Random ノード、TPMS、GPU シミュレーションも変更していない。

## 既存サンプラーの契約

- 3D gradient noise。格子勾配は seed と整数セル座標から決定的に選択される。乱数状態や実行順に依存しない。
- Quintic fade: `6t^5 - 15t^4 + 10t^3`。格子境界で値・一次・二次導関数が連続する設計。
- 座標セルは `floor` で求めるため、負座標でも整数格子の意味が崩れない。
- サンプラーの各座標は有限値かつ絶対値 1e12 以下。これを超える入力はエラーで拒否する。
- Noise / NoiseDeform / NoiseField の `size` は座標を割る空間スケールであり、値が大きいほど低周波になる。Noise の `amp` はサンプラー値への乗数で、負値は符号を反転する。
- 出力は `[-1, 1]` に制限される。今回の固定分布fixtureではサンプルのクリップは観測されなかった。
- 同一実行環境・同一入力の再現性を検証する。OS / CPU 間のビット単位一致は主張しない。

## 固定fixture

`tests/fixtures/spatial_noise_v1.json` は以下を固定する。

- seed 42 の原点、正負座標、負の格子セル、混合スケールの大座標を含む既知サンプル。
- seed 17、24 x 24 x 24 = 13,824 点の決定的な3D格子分布。
- 分布の最小・最大・平均・母標準偏差・RMS。

fixture の数値は現在の整数ハッシュ、勾配選択、fade、補間順を独立した IEEE-754 double 精度の参照転記で再計算した値。Grasshopper の非公開ランタイムとの実機比較値ではない。Rust 側のCIがfixtureとの一致を確認する。

## 回帰テスト

既存の `tests/generative_tests.rs` に次の契約を追加した。

1. 固定サンプル・同seed再現性・seed変更の識別。
2. 13,824点の分布統計。
3. 負の格子面をまたぐ一次導関数の連続性。
4. NaN / Infinity / 座標上限超過の拒否と上限付近の有限性。
5. Noise ノードの逆スケール周波数・符号付き振幅。
6. NoiseField / NoiseDeform の共有サンプラーとの整合。
7. FieldNoiseGradient の無次元座標での中心差分。
8. 2D / 3D Curl ノードのseed再現性と2DのZ=0。

## 競合と変更範囲

- Open PR #1003 は `src/gh_nodes.rs` のリスト操作を担当するため、本変更ではそのファイルを編集しない。
- Open PR #1504 の `src/generative.rs`、#1516 の `src/field_nodes.rs` とも重複編集しない。
- 変更ファイルは既存テスト `tests/generative_tests.rs`、固定fixture、本文書のみ。ランタイム、NodeKind、ノードID、依存、保存形式は変更しない。

## 検証状況

作業コンテナに `cargo` / `rustc` がないため、Rustテスト、fmt、clippy、Windowsビルドはローカル実行していない。独立した Python double 精度参照でfixture統計・サンプル・周波数傾向を確認した。GitHub PR の対象head SHAに対する `Check` Linux / Windows CIでRustの実行検証を行い、未完了または失敗したチェックは成功扱いしない。
