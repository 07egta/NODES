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
