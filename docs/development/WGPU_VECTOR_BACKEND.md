# wgpu ベクトル加算

配布版の `nodes-cli` から、2組の f32 ベクトルをまとめて加算できる。GPU を選んだ場合は、wgpu 27.0.1 の OpenGL 経由で WGSL を実行し、符号付きゼロを含めて CPU 参照とビット単位で一致する結果を返す。GPU が使えない場合や結果が一致しない場合は、CPU の値と切り替え理由を出力する。

`vectors.json` の例。

```json
{"lhs":[[1,2,3]],"rhs":[[4,5,6]]}
```

```console
nodes-cli vector-add vectors.json gpu
nodes-cli vector-add vectors.json cpu
```

実行結果の `values` は `[[5.0,7.0,9.0]]`。使用した経路は `backend`（`wgpu_verified`、`cpu`、`cpu_fallback`）に出る。指定したモードは `requested_mode` で区別できる。アダプターが取得できた場合、`adapter` に名前、ソフトウェア判定、実際のグラフィックス API（例: `gl`）、デバイス種別、ドライバー名・バージョン情報が出る。アダプターやドライバー情報が報告されない場合、それぞれの項目は `null`。CPU 照合を毎回行うため、この機能の用途は GPU の計算結果と互換性の確認。GUI の描画や精密 NURBS・B-rep は従来の経路を使う。

入力ファイルは既存 CLI と同じ 1 MiB 上限。ライブラリのバッチ上限は 262,144 ベクトルで、その場合の論理 GPU バッファ合計は 16 MiB。読み戻しの待機に上限を設ける。グラフィックスドライバーが同期呼び出しの中で停止した場合、同じプロセスからの待機期限では中断できない。

## 実装と検証

- NODES の既存 `compute::VectorAccelerator`、演算結果の照合、CPU フォールバックを利用する。
- [#309](https://github.com/07egta/NODES/pull/309) のデバイス管理、16 バイトのベクトル配置、読み戻し方式をベクトル和に絞って使う。
- wgpu と bytemuck のバージョンは既存の lock を維持。追加された依存は OpenGL バックエンドと対応 OS のためのもの。wgpu は MIT OR Apache-2.0、bytemuck は Zlib OR Apache-2.0 OR MIT。
- 自動検査は空入力、キャンセル、CLI 経由の CPU 演算を確認する。計算対応アダプター上で WGSL まで確認するには `cargo test --lib --locked wgpu_matches_cpu -- --ignored --nocapture` を実行する。


## セッション内バッファ再利用・Auto（2026-12-06）

今回の対象は既存のベクトル計算アダプターのみ。既存の `add_vectors`、
CPU/GPU CLI、WGSL、精密 CAD、描画経路の契約を変更しない。

- アダプター内で4個の GPU バッファ（2入力、出力、readback）を
  上限16 MiBの論理容量内で再利用する。16バイト境界で容量を拡張し、
  実際に使う範囲のみをバインド・読み戻す。バインドグループは同サイズで再利用。
- CPU側のパック用一時配列は2入力分から1入力分にする。最大262,144件では
  論理ペイロードが8 MiBから4 MiBとなる（ドライバの内部 staging は別）。
  GPUのピーク物理メモリや電力を測った値ではない。
- `buffer_stats()` はセッション内の論理容量と確保セット回数を返す。
  一度大きく確保した容量は後続の小さい仕事でも保持するため、
  `release_resources()` をアイドル時・メモリ圧迫時の明示的な解放に使える。
  GPU障害・タイムアウト・中断時には既存と同じくセッションを退役させる。
- `calibrate(lhs, rhs, cancel)` は明示的にウォームアップと5組の
  CPU/GPU実測を実行し、転送・readback・全CPU照合込みの中央値を保存する。
  セッションごとに最大16件、同じ要素数・転送量・カーネル世代のみ再利用。
  `add_auto(lhs, rhs, cancel)` は既存の `compute_policy::choose` を通し、
  少なくとも20%短縮が実測された同一ウォーム条件だけGPUを選ぶ。
  プロファイルなし・失効・小さい未計測の仕事はCPU。
  Auto自体はGPUを初期化せず、GPU失敗・結果不一致で計測を無効化する。
  精密f64 CADをこのAPIで代用しない。
- 現行の全CPU照合は省略しないため、GPUが速いとは限らない。
  Autoは新しいライブラリAPIであり、グラフ評価への自動導入や
  複数ノード間のGPU常駐中間データ、入力転送自体の省略は未実装。

### 再現コマンド

```console
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --lib --locked compute
cargo test --lib --locked compute_wgpu -- --ignored --nocapture
cargo test --release --locked --test compute_vector_benchmark -- --ignored --nocapture
```

比較用テスト `tests/compute_vector_benchmark.rs` は旧mainの公開APIだけを使用する。
同ファイルを旧main (`adc79d41f6276aca7be2c43c35664fc19396f551`) の別worktree
にもコピーし、同じRust・ドライバー・電源設定でrelease実行する。
CSV行には要素数、cold/warm/mixed条件、サンプル、wall_ns、実際のbackendを含む。
GPU時間として集計するのは AcceleratorVerified 行だけとし、
ソフトウェアGLと物理GPUを区別する。CPU paired と GPU warm の中央値・
P95を比較し、cold初期化は別集計とする。Windows Intel Arc実機では
アダプター情報、OS、ドライバー、電源設定、プロセスピークRSS/Private Bytes、
GPU共有メモリと消費電力を別途計測する。

今回の作業環境にはRustツールチェーンと物理GPUがなく、変更前後の実測値、
コンパイル、fmt/clippy、テスト、Intel Arc実機の検証は未取得。
容量・確保回数はソースからの論理上限であり、実測の速度・電力ではない。
