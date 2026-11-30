# wgpu ベクトル演算バックエンド

NODES の `compute::VectorAccelerator` に wgpu 実装を接続する。PR #309 のバッファ配置、GPU デバイス管理、WGSL 実装を確認し、既存の CPU 照合とキャンセルの契約を使う。NURBS と B-rep の精密演算は CPU の f64 経路を使う。

このブランチは wgpu の実行経路を扱う。変更の検証条件は Linux / Windows の品質ゲート、GPU テスト、CPU フォールバックの確認。

## 関連する OSS

| OSS | 調査・実装で確認する境界 |
| --- | --- |
| solidcore、NVIDIA SMLib | Rust 移植と C++ 上流。既存の SolidCraft カーネルと PR #296、#299、#306、#308 の境界を確認する。 |
| Monstertruck | 既存の truck 系カーネルとの重複と、局所スプラインの PR #287 を確認する。 |
| Manifold-rust | メッシュ用の C++ バインディング。Windows ビルドと閉じたメッシュの入出力が条件。 |
| openNURBS | 3DM の互換性。読み書きする要素・単位・バージョンをフィクスチャで確認する。 |
| wgpu | 既存の `compute` の実行バックエンド。隔離されたプロトタイプは PR #309。 |
| Parry | 衝突・距離問い合わせ。既存の f64 形状と CCD の整合性を評価する。 |
| Rapier | 剛体物理。既存のメッシュ緩和・XPBD と独立した機能として評価する。 |
