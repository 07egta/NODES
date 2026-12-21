# 進化探索セッション・候補評価・限定密度最適化

関連: #170, #271, #693（部分対応、Issueは閉じない）。基点 main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`。

## 監査と分担

- main の `OptEvolution` は式 x,y,z,w の遺伝的探索、seed、エリート保存、時間制限、取消を備える。既存 `OptParetoIndices` と `ScientificParetoIndices` は候補集合の非支配判定を担当する。
- #1093 はグラフ目的関数、多目的制約付き差分進化、crowding、履歴を実装中の独立ドラフト。二重実装しない。未マージ成果への依存はない。
- #135 の変更ファイルは文書のみ（実装完了とは見なさない）。
- main の `compute::VectorAccelerator` と `compute_wgpu::WgpuVectorAccelerator` は CPU 検証付き f32 ベクトル加算。任意式や CAD カーネルの GPU 実行 API ではない。GPU 設備の変更はしない。

## 操作

1. `examples/optimization/02-evolution-session.morph` を開く。
2. 進化ソルバー #2 を選ぶ。上流評価が最新になったら「探索開始」。
3. 初期集団を世代 0 とし、各完了世代の最良目的値、評価回数、履歴を表示する。CPU 候補並列評価は実験オプション（既定は逐次、最大4スレッド）。
4. 「探索を中断」は専用探索を止める。通常の自動グラフ評価を止めるものではない。中断・時間切れ・入力変更後の結果は採用不可。
5. 最良値の採用先に `3` を入力して反映。x,y,z,w の順に最大4 ID を明示する。重複、接続済み、無効・固定ノード、非有限、範囲外、整数不整合を拒否し、全対象検証後に一括変更する。既存の編集追跡とUndoを利用。探索中の作品の更新は結果を無効化する。

通常の OptEvolution ノードは従来どおり純粋な逐次評価で、出力の形と保存IDは変更しない。明示セッションの並列評価は世代ごとの小さな scoped thread バッチで、乱数・選択は親スレッド、結果順は入力順。小さい式ではスレッド作成の方が高くつく場合がある。タイムアウトは壁時計依存で、完了した同じseedの計算のみ再現性を比較する。

## 解法の追加（2026-12-14、#2192 の部分移植）

- `method` は既存の `time_ms` の後ろに追加した。既存グラフの入力キーとインデックス（`time_ms` は 6）は変えず、未指定時は 0（遺伝的）に既定化する。
- 0 は従来の遺伝的探索。1 は CMA-ES、2 は NSGA-II。NSGA-II は式を空行以外の改行で区切った1〜8個の目的として扱い、パレート前線の各解を枝ごとに返す。
- 通常のノード評価では 0/1/2 を実行する。対話セッション（`EvolutionRequest`）は 0 のみ対応し、1/2 は明示的なエラーで拒否する。対話セッションの遺伝的並列評価、進捗 callback、取消・時間制限は従来どおり。
- 依存関係・プロファイラは変更しない。GUI の式入力は `method` が 2 のときだけ複数行エディタになり、1行に1目的を入力できる。0/1 と他の最適化ノードは従来の単一行のまま。入力欄は同じ widget ID を保ち、解法の切替時もキーボードフォーカスを維持する。`method` が配線されている場合はその評価値を優先し、未評価・古い評価では保存パラメータへフォールバックする。

## API

- `optimization_nodes::evolution_session::EvolutionRequest`: 最新ノード入力を既存の入力準備APIから取得、1〜8 workers と AtomicBool、進捗 callback。評価 revision の一致は呼び出し側の責任。
- `apply_genes`: 明示ID順で値だけ反映。Undo と revision はアプリ側責任。
- `optimization_nodes::candidate_targets::score_point_targets_exact`: f64 のみで順位を確定する純CPU基準経路。f32 packing、近似診断、GPU呼出しは行わない。GPU比較の基準にする。
- `optimization_nodes::candidate_targets::score_point_targets`: 3D点目標への距離。最大262144候補。既存 compute API で f32 残差をバッチ計算して診断値・誤差・backendを返す。精密順位は入力の f64 座標のCPU距離から決め、GPU近似で誤採用しない。f32範囲外なら近似なし。GPU実行は既存検証モードのため全件CPU検証を行い、高速化を保証しない。任意式GAへのGPU接続ではない。
- `optimization_nodes::density_network::optimize_density`: 2〜32四方の格子辺の密度 [0,1]、体積率等式制約、SIMP型正の伝導率、固定左右ポテンシャル、CG、解析感度、capped-simplex射影、単調なbacktracking。停滞・反復上限・射影停留を区別する。結果は辺IDと密度、ポテンシャル、伝導度、履歴。これは限定スカラー伝導モデルで、実構造FEM、応力、製造性、強度保証、メッシュCAD変換ではない。APIのみ（ノード登録なし）。

## 検証状況

新規 Rust テスト: 進化履歴/並列決定性、中断、原子的採用、UIの古い結果拒否、作例の読み書き、近似誤差/CPU再評価、フォールバック、入力範囲、格子の解析解/感度/体積制約/再現性/取消。手動性能テスト3件を追加。Rust toolchain (cargo/rustc/rustfmt) は作業環境に存在せず、直接 clone は DNS エラー。Rust test、fmt、clippy、Windows実機、GPU計測は未実行。

独立 Python/NumPy 検算（Rust実行結果ではない）:
- 同じSplitMix64・GA式の独立再現、x最適値3。24個体40世代 seed7: x=3.000799880466603、目的値6.398087608529587e-7。60世代: x=2.996972173754814、目的値9.167731771036779e-6。
- 密度格子の独立した密行列直接解法: 5×4、均一密度0.5、penalty 2の伝導度0.28750000000000003（解析値0.2875）。4×3非均一密度の中心差分と解析感度の最大絶対差3.8031716664832516e-11。2×2線形・体積率0.5で水平辺を満密度、垂直辺を0にすると解析最適値2.0。

### 再現コマンド

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --lib optimization_nodes --locked
cargo test --test evolution_session --locked
cargo test --test optimization_iteration --locked
cargo test --bin NODES evolution_ui --locked
cargo test --all-targets --locked

cargo test --release --lib candidate_wall_clock --locked -- --ignored --nocapture
cargo test --release --lib target_batch_benchmark --locked -- --ignored --nocapture
cargo test --release --lib density_grid_benchmark --locked -- --ignored --nocapture
```

性能テストは入力数、評価数、worker数、wall timeを記録。GPUテストは純f64 CPU基準と転送・CPU再検証込みのGPU経路を比較し、backend、最大誤差、実adapterを表示する。GPU検証成功ゼロなら失敗。初期化と繰り返しは区別する。実測値を捏造しない。

## 残件

#1093 の統合・検証、任意グラフのGPUバッチ・CPU精密評価による再選別、GUIからの一般グラフ多目的/制約探索、実行中の通常評価の中断、一般構造密度法、Windows操作・Undo検証、実機GPU性能比較。3 Issue とも完了扱いにしない。エンジン、Cluster、物理ソルバー、共有GPU基盤、保存codecは変更しない。

## 継続監査（2026-12-07）

- 旧head `bc0f5dec6896e3cdd1b8830f6593a9d5b2ae8857`: [Check](https://github.com/07egta/NODES/actions/runs/47837782359) はLinuxの整形で失敗、check/Clippy/testおよびWindowsはskip。CIの差分32箇所を既存ソースと照合して整形コミット `d498292bafc30fb722e30d7b0eaa2590b5ed9402` に反映。
- 純f64 CPU基準経路を分離し、ベンチマークから不要なf32診断処理を除外。巨大座標、同順位、空集合、f64オーバーフロー、GPU dispatch中の取消、固定境界での最大化履歴の回帰テストを追加。新SHAのRust/CI/実機検証は別途必要。
