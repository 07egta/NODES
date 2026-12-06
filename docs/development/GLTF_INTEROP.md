# glTF 2.0 / GLB 静的シーン入出力

Refs #261. Based on main 3fcf10c7d256823d7da57dfde5fd212e77a98422.

## 対応範囲

| 機能 | Document API | NODES メッシュノード / 書き出し |
|---|---|---|
| glTF JSON / GLB 2.0 | 埋込バッファ・GLB BIN・明示的な外部バッファ resolver、複数 bufferView | 自己完結バッファのみ |
| 複数メッシュ・ノード階層 | JSON と binary を保持 | 既定シーンを展開して native Mesh へ / 各 body を独立ノードとして出力 |
| 行列 / TRS | JSON 保持 | 親子合成、負スケール時の winding 反転 |
| POSITION / NORMAL / UV / COLOR_0 / PBR / alphaMode | 元の属性・材料を保持 | native Mesh が頂点座標・三角形だけなので外観を保持しない |
| インデックス | UNSIGNED_BYTE / SHORT / INT、非 indexed | export は SHORT または INT、import は triangles / strip / fan |
| 座標・単位 | glTF の右手系 Y-up・m | NODES 右手系 Z-up・mm: (x,-z,y)×1000、逆変換は (x,z,-y)/1000 |

## 安全性と制限

- 入力および集約バッファを各64 MiBに制限。ネイティブ投影には既存の250,000頂点・500,000三角形上限を適用。accessor count、stride、bufferView範囲、チャンクサイズ、有限座標、インデックス、階層深度・循環を確認する。外部 URI は自動アクセスしない。
- glTF 側に存在する法線・UV・頂点色・PBRマテリアル・透明度は Document::json() / buffers() で保持できる。Document::to_mesh() は明示的な損失ありの投影。既存レンダラーや Mesh 型は変更しない。
- テクスチャの外部画像 URI は再配置時の参照破損を防ぐため再書き出し時に拒否。埋込画像・画像 bufferView は保持するが画像のデコードや描画はしない。
- 複数バッファ GLB 変換は core bufferView を4バイト境界で再配置する。拡張によるバッファ参照の再配置は未対応。未知 GLB チャンクは無視。
- sparse accessor、行列型 accessor、暗黙ゼロ初期化 accessor、skin / morph targets、必須拡張、点・線描画、アニメーションの評価、複数シーンの同時展開、外部画像の取得は未対応。JSON 全体の Khronos schema 検証ではない。
- native export は float32 へ変換するので絶対精度は座標の大きさに依存する。印刷用の既存書き出し UI の倍率・配置・分割を引き継ぐ。位置保持は床配置・中心移動を無効にすること。

## 検証

    cargo test --locked --test gltf_io_tests
    cargo fmt --all -- --check
    cargo clippy --locked --all-targets -- -D warnings

公式 [Khronos glTF Validator](https://github.com/KhronosGroup/glTF-Validator) CLI を PATH に置くか GLTF_VALIDATOR に実行ファイルを指定し、次を実行すると native / rich fixture の4ファイルを生成して validator の終了コードと numErrors を検証する。

    cargo test --locked --test gltf_io_tests khronos_validator_accepts_exported_native_and_rich_fixtures -- --ignored

Authoring environment has no Rust toolchain or validator; these commands have **not been executed** here. Draft PR requires hosted/native tests and independent validator results before merging.

Specification: https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html (sections 3.4–3.9, 4).
