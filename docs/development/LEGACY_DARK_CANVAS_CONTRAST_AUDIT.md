# 従来Darkテーマ：実styleとミニマップ境界の補足監査

開始時main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 JST）。
対象は `theme::Mode::Dark`（ダーク（従来））のみ。Light、Melt、OLED、HighContrast、テーマ切替、製品コード、描画ロジックは変更しない。

## 調整経緯

- [#1652](https://github.com/07egta/NODES/pull/1652) が通常境界、補助文字、ウィジェット状態の配色修正を担当。候補は Light も変更するため、Darkのみの統合に調整が必要。
- 再検索で先行 [#2024](https://github.com/07egta/NODES/pull/2024)（確認head `fd19200248b0981e6ba6b03274b286e9139fd7a1`）を発見。実際に同PRの `tests/legacy_dark_canvas_color_audit.rs` と監査記録を読み、通常/無効/選択/エラーのノード、reroute、パネルの色定数と描画経路検証は #2024 に委ねる。重複する自PRのfixtureを削除し、本PRはミニマップ境界、**実際のegui Contextに適用された** idleコントロールのstrokeとfill、選択stroke/fillの4組、および選択枠と通常枠の相互比の補足に縮小。
- #1654（ノード診断バッジ）、#1663（フォーカス）、#1677（画像回帰）、#1151（アクセシビリティ）の変更ファイルも確認した。共有製品ソース、他PR、mainを変更しない。

## ソースと数値

基準 [theme.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/theme.rs)、[canvas.rs:2576–2595](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L2576-L2595) のミニマップ枠・面色を確認。#1652 head `adb4127dd9ca530cc4cedbfe62b7bf740862d6bc` の実差分から候補色を抽出して比較。いずれもJSでsRGB相対輝度を計算した。以下の3:1は [WCAG 2.2 SC 1.4.11](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) を参考にした必要な境界の独自目標であり、ネイティブアプリ全体の適合判定ではない。

| 色の組 | 基準main | #1652候補 | 参考目標 |
|---|---:|---:|---:|
| ミニマップ枠 / パネル | 1.854 | 4.312 | 3 |
| idleコントロール枠 / weak fill | 1.347 | 3.443 | 3 |
| idleコントロール枠 / eguiパネル | 1.744 | 4.458 | 3 |
| egui選択stroke / fill | 4.797 | 4.797 | 3 |
| 選択ノード枠 / 通常ノード枠 | 4.230 | 1.819 | 参考のみ |

3つの境界組は基準mainで0/3達成、#1652の色定数では3/3達成の計算結果。選択stroke/fillは両方で目標を満たす。通常枠の明色化で選択枠との相互比が低下する。既存 [canvas.rs:1682–1734](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1682-L1734) は選択2pt/通常1pt。実画面で幅差と色差を併せて確認すること。候補の数値は最新mainと統合済みの実行結果ではない。

#2024が所有する通常ノード/文字の監査でも、通常枠/キャンバス2.045→4.757、通常枠/カード1.586→3.690、無効ノード文字/面5.669→7.654、選択枠/キャンバス8.652の計算結果を本作業で照合済み。重複fixtureは残さない。

## 再現

`tests/legacy_dark_canvas_contrast.rs` は本体 `src/theme.rs` をテスト専用モジュールとして読み、独立egui ContextにDarkの既存styleを適用する。テスト名filterで今回のfixtureを対象にする。依存追加なし。既存テーマ内テストも同モジュールに含まれる。

通常テスト（相対輝度の算式、選択回帰、境界診断）:

```powershell
cargo test --locked --test legacy_dark_canvas_contrast legacy_dark -- --nocapture
```

明示的な境界受入（既知のmainの不足により失敗を想定。#1652のDark限定統合後に合格を要求）:

```powershell
cargo test --locked --test legacy_dark_canvas_contrast legacy_dark_boundary_acceptance -- --ignored --nocapture
```

通常CIの診断が成功しても、ignoredの受入が合格したことにはならない。#2024のソースアンカー・通常ノード等の受入も別途必要。

## 先行CIと未実施事項

#1652 の [Check 48044349528](https://github.com/07egta/NODES/actions/runs/48044349528) と [専用fixture 48044349693](https://github.com/07egta/NODES/actions/runs/48044349693) は取得時点でLinuxのformattingで失敗、対象テスト未実行、Windowsスキップ。#1652の実行成功とは扱わない。自PRのCIは最終headに対して別に確認する。

この作業環境で直接git取得はDNS失敗、cargo/rustc/rustfmtなし。実行済みは色定数のJS計算とソース照合のみ。実際のegui styleを用いるRust fixtureは作成したがローカルでは未実行。Windowsの実GUI、スクリーンショット、実際のdisabled減光・半透明ヘッダー・選択枠幅・DPI・パネル分離は未確認。補足試験として実画面で同じグラフ、寸法、ズーム、DPIを維持してbase/候補を比較し、SHAと環境を記録すること。

Draft維持、mainへマージしない。AI生成: ChatGPT。
