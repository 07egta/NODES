# KERNEL EVOLUTION Ω10 — Exchange budget and upstream inventory
着手: 2026-11-29 JST。担当: ChatGPT。基準 main: b7cce51949ef229eb655bd004d87ee9880d739ac。
関連: #259, #261。#235 は sc-geom の数値ガード、#153 は曲面交差、#220 は曲面分割、#224 はメッシュ演算を担当。本 PR は STEP/IGES の NODES 側の入出力資源制限のみ担当し、共有カーネルの再設計や上流コードの直接改造は行わない。

## 上流候補の固定リビジョン（GitHub repository metadata / branch API）
| Repository | Head | Repository license metadata |
| --- | --- | --- |
| [Monstertruck](https://github.com/virtualritz/monstertruck) | 467ac2f50bdca4dd75c6f3d220909443d8853d04 | Apache-2.0 |
| [truck](https://github.com/ricosjp/truck) | 117470c2e2a8ce184177c6d76b41c8dd5b1b2935 | Apache-2.0 |
| [USD BRep](https://github.com/NVIDIA-Omniverse/usd-brep) | 9701dd0cf4b8f4fe379290b3032e9407deb220df | Apache-2.0 |
| [solidcore](https://github.com/tangency-labs/solidcore) | 43d01b8d600dcc88142fbe6a1314434e3d1fa08a | Apache-2.0 |
| [SolidCraft](https://github.com/tangency-labs/solidcraft) | c0863c547072b733931cb8c3977ae70b96bdf94a | Apache-2.0 |

上記はリポジトリ単位の宣言のみ。ファイル単位のライセンス、NOTICE、依存、特許、第三者コードは未承認。新規取り込みなし。既存の SolidCraft 0.26.0 と truck 修正版を維持し、docs/SOLIDCRAFT_CHANGES.md の出所・表示を保持する。新規上流取り込みは別 PR として exact revision、license/notice、依存 lock、独立試験を揃える。

## 作業範囲
従来の per-body 上限と 64 MiB 入出力サイズ制限に加え、交換ファイル全体のボディ数・面数・保持するプレビューメッシュの三角形数/頂点数を制限し、キャンセルを確認する。パーサー自身の内部割当てを制限するものではない。
検証: ローカル環境に Rust toolchain がなく GitHub への直接 git 接続も DNS で失敗。GitHub connector で作業し、既存 CI を必須とする。初期状態は未検証。
