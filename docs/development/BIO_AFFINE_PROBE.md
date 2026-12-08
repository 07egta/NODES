# 生物生成 GPU Compute 検証経路（#166 / #269、部分実装）

## 担当と依存

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。既存の #52 の ReactionDiffusion は周期境界・固定時間刻み・点出力であり、既存作品との互換性を守るため変更しない。#1148 は CPU 参照・ノード登録・細胞分裂・菌糸・Physarum のエージェントを担当する。取得した head `ad986a158df372d1ce8597255796493ad1b00938` の [Check](https://github.com/07egta/NODES/actions/runs/47844616319) は Linux の formatting で failure、Windows は skipped。統合済みとは扱わない。

#1125 / #1147 は実際に tools/gpu-compute/src/lib.rs 等を変更しているため、本 PR では既存の public GpuEngine / execute / Operation::Affine を利用する独立 example のみを実装する。共通 GPU API、WGSL、Cargo、ノード登録、保存形式は変更しない。新規依存なし。専用 resident stencil kernel、ping-pong GPU buffer、GUI 配線、.morph 出力統合は未実装。

## 計算・精度契約

- 格子は x-fastest、2D 4 近傍または 3D 6 近傍。周期、reflect（端セルを反復）、外部ゼロの三境界。CA は 8/26 Moore 近傍。次世代は旧状態から生成。
- Gray-Scott: f64 参照で明示 Euler、単位格子幅。候補はホストが近傍和・uvv を集め、既存 affine GPU 演算で U/V を別々に更新。係数と値の f32 変換誤差も含めて元の f64 軌道と毎ステップ比較（abs=2e-5, rel=2e-5）。拡散刻み上限は必要な保守条件であり反応の全領域の安定性証明ではない。0..10 の濃度域外はエラー。クランプしない。GPU 出力を次ステップに伝播し累積誤差を検査。
- CA: 近傍を三行/三層に分けた整数部分和を GPU affine で加算し、個々の近傍数を厳密一致確認。ルール適用は CPU、2D B3/S23、3D B5/S45 は生成例。専用 CA GPU カーネルではない。
- Physarum: 拡散・蒸発・合成 deposit の格子フィールド段階のみを検証。センサー、移動、同点選択、衝突は #1148 の CPU 担当。菌糸・細胞分裂の birth forest も既存担当 PR を重複実装しない。生物学的妥当性は未検証。
- SplitMix64 整数 seed、CPU 再現試験。GPU モードは初期化不可・候補不一致・CPU fallback を成功扱いせず終了。CPU emulation は f32 packing/係数量子化/出力丸めを検証するが、WGSL の FMA/丸め・実 GPU は検証しない。
- 各軸 1..128、総セル数 MAX_COUNT、最大 256 ステップ、2,097,152 cell-steps、キャンセル検査。GPU example 実測ケースは最大 16,384 セル、予算 2 MiB。既存 API の dispatch/readback 制限を利用。初期化・プロセス全体の厳密な hard deadline や VRAM 実測ではない。

## 再現手順

```sh
cargo test --manifest-path tools/gpu-compute/Cargo.toml --lib --example bio_affine_validation
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example bio_affine_validation -- --cpu
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example bio_affine_validation -- --dx12
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example bio_affine_validation -- --vulkan
```

32²/64²/128²、16×16×8 の固定生成 fixture。各 8 steps、3 repeats、seed 0。CPU f64 参照時間、候補全経路（近傍 gather、CPU oracle、GPU dispatch/readback、軌道比較を含む）、dispatch/readback、engine validation、最大絶対誤差、GPU 成功回数、論理 buffer bytes、初期化と adapter 情報を別記。CPU-only の時間はハードウェア測定ではない。3 repeat は最初の試行も含む。速度改善を断定しない。固定条件の cross-adapter 結果比較と実機 Intel Arc の試験が必要。

単体 fixture は境界の小格子・退化軸、解析的 diffusion impulse、時間刻み拒否、seed 再現、64-step の f64/f32 軌道、blinker、3D 近傍、trail の保存/蒸発/吸収境界、リソース上限とキャンセル。独立 CI は exact head を checkout して Windows/Linux の CPU fixture・既存 WGSL validation・Clippy・CPU 計測を試行。root Check も別に必要。standalone crate の lockfile は今回追加しない。ローカル Rust/実 GPU がないため Rust/Naga 実行は CI の結果で判断する。

## 独立数値モデルの照合（Rust/実GPUの実行結果ではない）

JavaScript の独立実装で、packed-f32 入力 + f64 dot + f32 出力のモデル、および各演算を f32 に丸めるモデルを比較。Gray-Scott 44/44 条件（9×7×1、5×4×3、seed 0/1/42、3境界、64 step、および4サイズ8 step）で許容誤差内、最大絶対誤差 2.3027618153426133e-6、最大許容誤差比 0.05862004810903217。trail 6/6 条件、最大絶対誤差 2.3566651297102226e-8。周期/reflect の総量 2.414157904492688（解析値 2.4141579044926877）、外部ゼロ 1.1328812402746793。CA 873 のセル近傍数で不一致 0。WGSL dot の実際の FMA、ドライバ、Rust のビルドおよび実時間の証明ではない。

局所反応除去項に対する Euler 非負係数条件 dt*(degree*Da+feed+B²) <= 1 を参照/候補それぞれに適用し、拡散条件だけが通る高濃度 fixture を拒否する。保守的 positivity guard であり全域の収束証明ではない。比較中のキャンセル、CA 不正状態の拒否、seed 0/1/42 の反復と数値 bit fingerprint を追加。fingerprint は再現性比較用で暗号学的・プラットフォーム横断の同一性保証ではない。
