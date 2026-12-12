# 生物・粒子シミュレーション CPU 参照経路

Refs #166, #168, #269, #270 (partial). 基準 main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`.

## 既存実装の監査と非変更範囲

| 機能 | 基準mainの既存経路 | 今回 |
|---|---|---|
| 反応拡散 | bio_patterns::reaction、PR #52 | 旧点出力は維持（行内キャンセルのみ改善）。別の非クリップ濃度場API |
| CA | generative::LifeGrid | 旧2Dノード維持。2D/3Dビットルール参照 |
| 成長 | biomorph::grow、BioLSystemPlant、genesis | 新しい格子分裂と親子・誕生時刻履歴。菌糸風線分 |
| 粘菌 | 独立Physarum実装を確認できず | 2D/3D格子の方向センサー、堆積、拡散、蒸発 |
| 布・弾性 | physics::relax, cloth, xpbd、PR #95/#162 | CPU経路をそのまま使用。距離拘束の誤差・エネルギー診断と離散/解析解検証を追加 |
| 力場 | field_nodesの電荷・渦・curl | 一様B場の荷電粒子軌跡（解析解） |
| 粒子・流体 | rigid_dropと緩和、XPBD | 弾道、Boids、限定2D SPH |
| GPU | compute::add_vectors、compute_wgpu、別途tools/gpu-compute | 既存の検証付きf32速度キックを呼べるAPI。GPU基盤は変更なし |

## 契約

- 格子配列は X が最速。各辺1〜128、最大262,144セル、作業見積り1億単位、最大10,000ステップ。CAは同期更新。周期境界、端セルを繰り返す反射、外部を0とする固定境界。小さな周期格子で近傍オフセットが同じセルを指すことがある（オフセットごとに数える）。
- Gray-Scott: 単位格子で陽Euler、A/B別の拡散係数と初期配列。拡散・供給・除去の保守的刻み制限と非有限・負濃度・過大値検出。反応を含む完全な安定性保証ではない。旧点ノードは別契約（固定周期・クリップ）。
- Physarum: 前ステップの場を参照し、2Dは従来の3方向、3Dは26方向から整数内積で45度以内のセンサー候補を選ぶ。最大値・seed付き同点選択、全移動後の堆積。反射端では移動拒否・反転。軸近傍は2Dで4、3Dで6、拡散率上限はそれぞれ1/4・1/6、蒸発0〜1。斜め移動は長い。生物学的精度は未検証。
- 分裂: 2D/3D Moore近傍から親ごとに1提案、同期読取、X最速順の競合解決。栄養場は固定値0〜1。生存セルと誕生時刻・親子履歴。菌糸風ネットワークは誕生辺のみで、養分輸送、融合、菌糸径などをモデル化しない。周期境界の菌糸表示は非対応。
- 粒子: 一定加速度の解析式と一様静磁場（電場なし）の解析軌跡、初期位置・速度はCPU APIで明示。Boidsは周期箱、空間バケットと最小像、速度上限、同期更新、近傍訪問上限。動物行動の予測ではない。
- SPH: 最大1,024粒子、等質量2D、poly6正規化密度、人工音速の非負圧力、対称圧力・粘性、半陰的Euler、CFL/粘性/加速度制限。周期または反射箱、境界密度補正なし。圧力・密度・位置・速度は同順序。有限支持核は疎な2D空間バケットで候補を抽出し、昇順のペア順序と周期最小像を維持。1〜2ビンの周期重複を除去し、密集時は全ペア探索へ戻る。最悪O(N²)の予算と最大粒子数を維持し、大規模GPU CFDや非圧縮性・工学精度を保証しない。
- CPU APIはf64（セルはu8）で入力と出力を分離。同seed・同環境・同順序の再現性を対象とする。異なるCPU・OS間の浮動小数点ビット一致は保証しない。キャンセル時に部分状態を返さない。
- XPBD: 既存CPU距離拘束の読み取り専用 `xpbd_monitor::distance_diagnostics` で最大/RMS長さ残差、可動粒子運動・重力位置エネルギー、有限コンプライアンスのバネエネルギーを計測。固定点・ハード拘束の扱いを明示し、角度・布曲げ・衝突等の総エネルギーではない。1次元バネの暗黙Euler離散解と連続解析解への刻み収束、自由落下、1000フレーム固定長、途中キャンセルの原子性を独立期待値で検証するテストを追加（未実行）。
- GPUは `preview_velocity_kick` のみ: f32の加速度×dtと速度加算を既存 `compute::add_vectors` に渡す。呼出側が既存アダプターを所有。完全CPU検証と明示フォールバックを継承するため、性能向上は未証明。GPUを自動初期化せず、ノードの権威あるCPU結果を置換しない。CA/RD/Physarum/Boids/SPH/XPBD専用GPUカーネル、GPU常駐、実機比較は未完。

## ノード・作例

新規13種を既存の数値入力・通常評価・出力型に登録した。複数の結果を独立したノードとして出す現行の制約がある（SPHは位置・密度・圧力・速度の各ノードが独立再評価する）。CPUのみで実行する設計。物理設定の単位は一貫させる必要がある。

- examples/simulation/01-life3d.morph
- examples/simulation/02-mycelium.morph（従来2D・depth省略）
- examples/simulation/03-mycelium3d.morph
- examples/simulation/04-physarum3d.morph

Physarum（点・場）と成長（点・菌糸線分）にオプションの `depth` を末尾追加。省略時は1で従来2D、入力キー・既存乱数順序を維持。3Dでは最大格子数と作業量の制限を引き続き適用する。

## 検証

`tests/simulation_reference.rs`: 2Dブリンカー、3D近傍、seed、キャンセル、拡散質量・固定境界、堆積蒸発量、成長履歴、自由落下・磁場の解析解、周期箱Boids、SPH密度・運動量・壁・粘性、GPUエラー時のCPU値、全新規ノードの登録とGraph JSON往復、4作例、3D軸近傍拡散・質量、3D成長履歴・競合、旧depth省略と明示1の同値性、3Dノード出力。SPHバケットの直接密度比較・疎な候補数・密集時フォールバックを追加。手動性能計測3件はignore、CI成功や実測値と混同しない。

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --test simulation_reference benchmark_cpu_simulation_scales -- --ignored --nocapture
cargo test --release --test simulation_reference benchmark_sph_neighbor_scales -- --ignored --nocapture
cargo test --release --test simulation_reference benchmark_existing_gpu_velocity_kick -- --ignored --nocapture
```

ローカルRustツールチェーン・実機GPUなし。上記Rustテスト/format/check/clippyは未実行、実機性能と消費電力も未測定。GPUベンチは転送・CPU検証込みの中央値とアダプターを記録するが、ベンチ結果なしで高速化を主張しない。論理配列上限はプロセスRSSやドライバ確保量の実測ではない。Linux/Windowsの最終SHA CIが必須。Issueは閉じずDraftのまま引き継ぐ。

AI生成: ChatGPT.
