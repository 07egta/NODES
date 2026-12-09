# 従来Darkテーマ：現行mainの独立視認性監査

基準main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 JST）。
対象は `theme::Mode::Dark`（ダーク（従来））のみ。Melt（標準）、Light、OLED、HighContrast、テーマ切替、データ・描画ロジックは変更しない。

## 既存PRとの分担

[開発調整プロトコル](AGENT_COORDINATION.md)に従い、[PR #1652](https://github.com/07egta/NODES/pull/1652) の実差分（`src/theme.rs`、比較図、専用CI）を取得した。既に通常境界、補助文字、ウィジェット状態の色修正を所有している。本PRは後発のため、その変更を再実装・変更・マージせず、現行mainと候補を比較する独立fixtureと統合時の合格条件に限定する。#1654（ノード診断バッジ）、#1663（フォーカス）、#1677（画像回帰）、#1151（アクセシビリティ）の変更ファイルも確認済み。本PRはそれらの共有ソースに触れない。

比較対象の #1652 head: `adb4127dd9ca530cc4cedbfe62b7bf740862d6bc`。古いbaseのため、候補の数値は現在のmainと統合済みの結果ではない。取得時点で [Check 48044349528](https://github.com/07egta/NODES/actions/runs/48044349528) と [専用fixture 48044349693](https://github.com/07egta/NODES/actions/runs/48044349693) は両方ともLinuxのformattingで失敗、対象テスト未実行。Windowsジョブもスキップ。候補のCI合格とは扱わない。

## 描画経路の確認（基準main）

- [theme.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/theme.rs#L155-L261): `ink`、`muted`、`line`、`card_border`、各面色。
- [canvas.rs:1521](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1521-L1537)（中継点）と [canvas.rs:1682](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1682-L1734)（通常カード）: 通常枠は `card_border()` の1pt、選択枠は `teal()` の2pt。無効ノードは `card_off_bg()` と `muted()`。カテゴリ色の半透明ヘッダーは枠の後に描くため、重なり部分の実効色は別途確認が必要。
- [canvas.rs:2264](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L2264-L2291): 更新中表示より後の分岐で「無効 · 出力なし」を表示する。無効ノードとeguiの disabled コントロールは別の状態。
- [canvas.rs:2576](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L2576-L2595): ミニマップ枠と面色。
- [app.rs:2029](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L2029-L2033)、[2455](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L2455-L2459)、[2651](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L2651-L2655)、[3302](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L3302-L3306): ツールバー、パネル、ステータス、ワークスペース面色。

## 実施済みの数値検証

両SHAの実ソースからRGB値を抽出し、JSでsRGB相対輝度を計算した。参考目標は [WCAG 2.2 SC 1.4.3](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) の通常文字4.5:1、[SC 1.4.11](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) の必要な非文字境界3:1。これはネイティブアプリ全体のWCAG適合判定ではない。非操作コンポーネントには基準上の例外があるため、無効の文字も読めることを独自の使いやすさ目標とする。

| 色の組 | main | #1652候補 | 参考目標 |
|---|---:|---:|---:|
| キャンバス文字 / キャンバス | 13.48 | 13.48 | 4.5 |
| ワークスペース文字 / 面 | 11.92 | 11.92 | 4.5 |
| ツールバー文字 / 面 | 11.32 | 11.32 | 4.5 |
| 補助文字 / ステータス | 6.14 | 8.29 | 4.5 |
| 無効ノード文字 / 無効面 | 5.67 | 7.65 | 4.5 |
| 補助文字 / 通常カード | 4.86 | 6.56 | 4.5 |
| 接続済みラベル / カード | 6.71 | 6.71 | 4.5 |
| エラー文字 / カード | 6.60 | 7.33 | 4.5 |
| 通常枠 / キャンバス | 2.05 | 4.76 | 3 |
| 通常枠 / 通常カード | 1.59 | 3.69 | 3 |
| 通常枠 / 無効カード | 1.85 | 4.30 | 3 |
| ミニマップ枠 / パネル | 1.85 | 4.31 | 3 |
| 境界トークン / パネル（近似） | 1.69 | 4.16 | 3 |
| 境界トークン / ワークスペース（近似） | 1.65 | 4.05 | 3 |
| idleコントロール枠 / weak fill | 1.35 | 3.44 | 3 |
| idleコントロール枠 / eguiパネル | 1.74 | 4.46 | 3 |
| 選択枠 / キャンバス | 8.65 | 8.65 | 3 |
| 選択枠 / 無効面 | 7.82 | 7.82 | 3 |
| egui選択stroke / fill | 4.80 | 4.80 | 3 |

8つの境界参考目標は基準mainで8/8未達、#1652の色定数では8/8達成の計算結果。ただしセパレータ2組はトークン間の近似であり、描画されたピクセルではない。

参考値（単独の合否判定にしない）: 通常カード/キャンバス1.29、無効面/通常面1.17、パネル/ワークスペース1.02、ツールバー/ワークスペース1.05、ステータス/ワークスペース1.11。候補も同じ。選択枠/通常枠は4.23から1.82に低下するため、候補統合時には既存2pt/1ptの幅差と選択状態を実画面で確認すること。面の差だけでパネルを識別できると保証しない。

## 再現と合格条件

新規 `tests/legacy_dark_canvas_contrast.rs` は実際の `src/theme.rs` をテスト専用モジュールとして読み、独立したegui Contextへ従来Darkの既存styleを適用する。既存テーマ内のテストもモジュールに含まれるため、以下のfilterは今回のfixtureだけを対象にする。依存追加なし。

通常の計算・文字/選択回帰・境界診断（既知の不足は出力するが、通常CIを意図的に赤くしない）:

```powershell
cargo test --locked --test legacy_dark_canvas_contrast legacy_dark -- --nocapture
```

明示的な境界受入（mainでは計算上失敗する想定、#1652と最新mainを調整した上で通すべき検証）:

```powershell
cargo test --locked --test legacy_dark_canvas_contrast legacy_dark_boundary_acceptance -- --ignored --nocapture
```

通常のCheck（fmt/check/strict Clippy/test/Windows build）も必要。fixtureの境界診断が通ることは、受入条件が達成されたことを意味しない。CIでcheckoutされたmerge SHAとPR head SHAを区別する。

## Windows GUIで未実施の確認

1. 従来Darkを選び、同じグラフを100%と縮小表示で開く。通常・選択・無効・選択かつ無効・中継点を横に並べる。更新終了後の無効ラベルと選択枠の幅、カテゴリヘッダーとの重なりを確認。
2. ツールバー、左右パネル、ステータス、ミニマップ、通常/hover/active/disabledウィジェットを同一画面で確認。パネルの境界を操作上識別できるか、無効文字が実際のegui減光後にも読めるか確認。
3. 同一ウィンドウ寸法、DPI、ノード、ズームでbaseと候補を撮影し、SHAと環境を付記。Lightや他テーマの色はこのPRで変更しない。#1652自体はLightも変更するため、Darkのみの要件に合わせた統合は担当者が調整すること。

この作業環境では直接git cloneがDNSで失敗し、cargo/rustc/rustfmtも見つからない。Windowsデスクトップや実アプリのスクリーンショットは未実施。JSでの色定数計算と実ソースの照合のみ完了。Rustテスト、fmt、Clippy、実GUIについて成功とは記載しない。

Draftを維持し、mainへマージしない。AI生成: ChatGPT。
