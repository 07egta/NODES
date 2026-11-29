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

## 実装と検証
- 1024 ボディ・10 万面を交換単位で上限とする。面数は preview 作成前に検査する。
- import では保持する preview の合計を 60 万三角形・180 万頂点に制限する。超過時は部分結果を返さずエラーにする。最後の一体の tessellation の一時割当て、パーサーの内部、export の文字列の生成途中を制限するものではない。
- export はシリアライズ前に body/face budget を確認する。既存の 64 MiB 出力検査は維持する。
- #286 は同じ bridge ファイルの native closure / solid edit 部分を担当しているが STEP/IGES 節は変更していないため、変更箇所を分離した。
- 上限は低メモリ機器を意識した暫定の安全ポリシー。実測による最適値ではなく、巨大な交換ファイルは分割が必要。
- 追加した Rust テスト: 上限境界・整数 overflow・キャンセル・preview budget の失敗時不変性・STEP 複数立体の体積往復・STEP/IGES export の事前棄却。
- 任意ベンチ: `cargo test --release --locked --test nurbs_kernel step_exchange_batch_benchmark -- --ignored --nocapture`。1/8/32 個の箱で export/import 時間、ファイルサイズ、三角形数を出力する。計測は未実行、速度向上は主張しない。
- ローカル Rust の実行不可のため、fmt/check/clippy/test/build の成否は CI で判定する。

## 上流の追加確認（2026-11-29）
- Monstertruck / truck: root LICENSE blob は両方 `261eeb9e9f8b2b4b0d119366dda99c6fd7d35c64`。Monstertruck の [TRUCK-PARITY.md](https://github.com/virtualritz/monstertruck/blob/467ac2f50bdca4dd75c6f3d220909443d8853d04/TRUCK-PARITY.md) は上流の Boolean 回帰を理由に一括同期を避ける方針。NODES も機能単位の取り込みを優先する。active basis window は #287 が担当。
- USD BRep: [THIRD_PARTY_NOTICES.md](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/THIRD_PARTY_NOTICES.md) に OpenUSD 等の別ライセンス依存がある。リポジトリ全体の Apache 表示だけで全ソース・依存を許可しない。
- solidcore: [NOTICE](https://github.com/tangency-labs/solidcore/blob/43d01b8d600dcc88142fbe6a1314434e3d1fa08a/NOTICE) と [ATTRIBUTION.md](https://github.com/tangency-labs/solidcore/blob/43d01b8d600dcc88142fbe6a1314434e3d1fa08a/ATTRIBUTION.md) は SMLib / SM_API を NVIDIA の v1.0.1 (3fd5b95) から移植したと記録。OCCT、USD/Hydra 等は対象外。移植済みコードと upstream C++ の出所・NOTICE を保つ必要がある。README は API を実験段階 (0.0.x) とし、未実装経路があると明示。
- SolidCraft: [Cargo.toml](https://github.com/tangency-labs/solidcraft/blob/c0863c547072b733931cb8c3977ae70b96bdf94a/Cargo.toml) は 0.52.0、Rust 1.95、MIT OR Apache-2.0。現行 NODES の 0.26.0/1.88 とは API・MSRV が異なる。[NOTICE](https://github.com/tangency-labs/solidcraft/blob/c0863c547072b733931cb8c3977ae70b96bdf94a/NOTICE) に solidcore 同梱が記載されているが、ブランドと SVG icon artwork は別ライセンス。NODES への画像・ブランド素材の転用はしない。
- 将来の比較試験は、現行 SolidCraft/truck を baseline に固定し、solidcore を別 adapter で比較する。独立した解析解、STEP 回帰、閉じたシェル、失敗分類、候補の正確なリビジョン、実測値を記録するまでは既定バックエンドを置換しない。

## CI 履歴
- [Check 46242455106](https://github.com/07egta/NODES/actions/runs/46242455106) (e9f3943): Linux の rustfmt が 4 箇所の整形差で失敗。後続の check/clippy/test/build は実行されなかった。ログに従って修正。再検証の成否は次の CI を参照。
