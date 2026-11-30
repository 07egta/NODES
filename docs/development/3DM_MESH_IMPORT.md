# 3DM のメッシュ読み込み

既存の「ファイル読み込み」ノードで `.3dm` を選択する。ドラッグ＆ドロップも利用できる。ファイル内の独立したメッシュを連結し、四角面を三角形化する。座標は cadmpeg が変換したミリメートル値を使う。元の位置が必要な場合は「XYを原点へ」と「床に置く」を 0 にする。

対象はメッシュの頂点と面。曲線・曲面・B-rep・マテリアルの取り込み、ブロック展開、3DM への書き出しは対象外。ブロックがある場合は分解して再保存するよう案内する。曲面や立体だけのモデルは、元の CAD でメッシュに変換して保存すると読み込める。

[C++ の openNURBS](https://github.com/mcneel/opennurbs) は対応形式の確認と互換性テストに利用する。読み込みには、外部ランタイムを増やさない Apache-2.0 の Rust 実装 [cadmpeg 0.6.12](https://github.com/cadmpeg/cadmpeg) の Rhino codec を使う。入力は既存の 64 MiB 上限を使う。展開量と保持データ量を各 128 MiB に制限する。キャンセルはデコードの前後とメッシュ変換中に確認する。

## 互換性サンプル

`tests/fixtures/opennurbs/v7_my_mesh.3dm` は [McNeel の公式サンプル](https://github.com/mcneel/opennurbs/blob/eb92af3ba1806b0a34a99aba0d3bda83e3d46083/example_files/V7/v7_my_mesh.3dm)。Robert McNeel & Associates の著作物。元のバイナリを変更せずに保存している。[openNURBS の配布条件](https://developer.rhino3d.com/guides/opennurbs/what-is-opennurbs/) と [上流の表示](https://github.com/mcneel/opennurbs/blob/eb92af3ba1806b0a34a99aba0d3bda83e3d46083/LICENSE) を参照。既存のインポートテストで、9頂点、四角形の三角形化を含む6面、頂点座標と無効入力・キャンセルを確認する。
