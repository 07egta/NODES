# Ω086 GPU描画・大規模モデル表示 — 作業記録

- 2026-11-29 JST、基点 main `ab17547975373da0faecff34fb2eb3cfb9d5b12a`。
- AI: ChatGPT。担当は既存ソフトウェア深度描画の大規模モデルのピックのみ。保存・ノード契約・カーネル・依存の変更なし。
- AGENTS.md、CONTRIBUTING.md、Cargo.toml、ROADMAP.md、NODE_COVERAGE.md、STATUS.md、ARCHITECTURE.md、windows.ymlを確認。#48 は統合済みであり厳密形状は変更しない。
- #83（LOD/共有）、#122（描画深度とピックの整合）はマージ済み。#185（操作中の描画）は未マージで閉じている。#163、#164、#167 の GPU compute は描画と分ける。公開検索結果で同じ担当の進行中PRは確認できなかった。mainのcombined statusは空、PR workflow一覧も空（mainの全CIを保証しない）。
- 現状: eframe 0.33.3 Glow、CPUラスタの色・深度からテクスチャをアップロード。最大20万表示三角形、10万超で微小三角形LOD。フレーム単位のキャッシュは既存。クリックは面の全走査（最大20万）とオーバーレイ探索。
- 最初の単位: 深度テストで実際に勝った表示三角形のIDを有界のオプションバッファに記録。大規模画面の面ピックでそのIDを引き、オーバーレイ順序・同深度の先勝ち・LOD・小規模/割当失敗時の既存走査を維持する。GPU ID attachmentへの移行の参照動作とする。実GPU実装ではない。
- 検証環境: ローカルのcargo/rustcおよびgit cloneが利用できない（DNS失敗）。GitHub接続は利用可。ドラフトPRとCIで保全し、未検証ならマージしない。実GUI・実GPUは未検証。

## 公開資料と採用理由

- [Rhino 8 Display modes](https://docs.mcneel.com/rhino/8/help/en-us/options/view_displaymode_options.htm): 表示モードは操作上の基準であり精密形状と区別する。
- [Rhino 9 New](https://www.rhino3d.com/9/new/): 大規模モデルの表示・選択の応答性は比較対象。版ごとの公開説明のみ参照し、数値比較は未実施。
- [wgpu RenderPass](https://docs.rs/wgpu/latest/wgpu/struct.RenderPass.html): indexed/instanced drawおよび非同期readbackの設計候補。現段階では依存導入しない。
- [WebGPU](https://gpuweb.github.io/gpuweb/): 次段階の機能・制限・整数ID attachment/コピーの仕様確認先。コード流用なし。

着手時点: 実装・性能測定は未実施。
