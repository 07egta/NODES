# 初心者実習・アクセシビリティ改善（#1060 / #683 / #684 / #685）

基準 main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`。PR [#1014](https://github.com/07egta/NODES/pull/1014) はDPI・ツールバー・日本語フォント・フォーカス、[#1013](https://github.com/07egta/NODES/pull/1013) はキー割り当て・IMEガード。両方が着手時にDraftで、未統合。ここではこれらを再実装せず、独自の表示補助・設定・実習に限定した。共有 app.rs/theme.rs/melt.rs/getting_started.rs/canvas.rs は統合担当による競合確認が必要。

## 実装

- ヘルプ → はじめての使い方 → 「動きを減らす」。既定はオフ。既存設定APIによる保存成功後に適用、再起動時に読み込む。全テーマで egui の animation_time を0にする。現行の標準視点切替は `Viewport::set_view` が角度を即時代入している。通知は一定期間表示して消える現行方式で、アプリ内で確認した箇所に独自のフェードはない。手動の回転、ドラッグ、ホイールは抑制しない。OSの設定自動取得は未実装。動きのあるすべての経路を抑制できたとは主張しない。
- 実習の「箱と移動」（既存5段階）を維持し、「形状と数値」（7段階）を追加。点・円・平面曲面・円から押し出し・数値から高さ・出力・STLを順に案内。点の座標・円の半径・平面曲面の幅または奥行は、初期値から実際に変更した有効な直接入力を要求する。接続入力で上書きされた値、固定済みの形状、範囲外・非有限値では達成扱いしない。両コースとも書き出し前に最新の非キャンセル評価と実習出力の非空メッシュを確認する。評価が最新でない間は進捗を仮表示し、書き出しボタンは無効。正しい型、接続先、非空メッシュ、変更した数値を確認。既存の新規作品・保存確認・STLダイアログを再利用。日本語既定、実習内だけ英語へ切り替え・保存（全アプリの翻訳ではない）。新規作品の通常の確認を省略しない。
- データ型12種類のポート輪郭を分け、型の凡例をヘルプに追加。配線ホバーに宣言上の出力型を表示。既存のワイヤ経路、選択線幅、型ID、保存形式は変更しない。極小ズームでは輪郭を見分けづらいため文字による確認も残す。
- [日英用語集](../GLOSSARY_JA_EN.md) と範囲限定の語数監査。既存ラベルの全面置換なし。

## 色覚シミュレーション（実行済みの定数計算）

`theme::port_color` の現行RGBを使用。sRGB→linear RGBに変換後、Machado, Oliveira, Fernandes (2009), DOI: 10.1109/TVCG.2009.113 の severity=100 行列を適用し、各チャンネルを0..1にクリップ、sRGB 8bitに戻す。12型の66組でRGB距離35未満を「要注意」とした。距離は知覚的な合否基準ではなく、この監査の便宜的な閾値。

| テーマ | 通常 | Protanopia | Deuteranopia | Tritanopia | 非減光ポート対カード/キャンバスの最小コントラスト |
| --- | ---: | ---: | ---: | ---: | ---: |
| Dark | 10 | 23 | 31 | 12 | 6.23:1 |
| OLED | 10 | 23 | 31 | 12 | 8.13:1 |
| High contrast | 10 | 23 | 31 | 12 | 7.47:1 |
| Melt | 4 | 20 | 16 | 10 | 4.99:1 |
| Light | 7 | 16 | 18 | 14 | 4.80:1 |

上記3ダーク系テーマで型のRGBが共通のため、要注意組数は同じ。主な改善は色を変更するのではなく、すべての型に輪郭と型名の識別経路を与えること。Solid/Brep、Geometry/DisplayGeometry は従来同じ色。色の衝突自体は残る。3ダーク系では通常の配線が同一の中性色、選択線が共通アクセントなので型別色を新たに割り当てていない。意図的な薄線・非選択状態、減光、実際の合成ピクセルは別途実機確認。選択/警告の色も単独の識別手段として扱わない。以下は3ダーク系共通の要注意組一覧。

- Normal (10): Number/Gcode, Curve/Surface, Curve/Solid, Curve/Brep, Solid/Brep, Solid/Any, Brep/Any, Cage/Geometry, Cage/DisplayGeometry, Geometry/DisplayGeometry
- Protanopia (23): Number/Gcode, Point/Solid, Point/Brep, Point/Cage, Point/Any, Curve/Surface, Curve/Solid, Curve/Brep, Curve/Cage, Curve/Geometry, Curve/DisplayGeometry, Surface/Solid, Surface/Brep, Surface/Cage, Surface/Any, Solid/Brep, Solid/Cage, Solid/Any, Brep/Cage, Brep/Any, Cage/Geometry, Cage/DisplayGeometry, Geometry/DisplayGeometry
- Deuteranopia (31): Number/Gcode, Point/Solid, Point/Brep, Point/Mesh, Point/Any, Curve/Surface, Curve/Solid, Curve/Brep, Curve/Cage, Curve/Geometry, Curve/DisplayGeometry, Surface/Solid, Surface/Brep, Surface/Cage, Surface/Geometry, Surface/DisplayGeometry, Surface/Any, Solid/Brep, Solid/Cage, Solid/Geometry, Solid/DisplayGeometry, Solid/Any, Brep/Cage, Brep/Geometry, Brep/DisplayGeometry, Brep/Any, Cage/Geometry, Cage/DisplayGeometry, Cage/Any, Mesh/Any, Geometry/DisplayGeometry
- Tritanopia (12): Number/Point, Number/Gcode, Point/Gcode, Surface/Mesh, Solid/Brep, Solid/Any, Brep/Any, Cage/Geometry, Cage/DisplayGeometry, Geometry/DisplayGeometry, Geometry/Any, DisplayGeometry/Any

[比較模式図](beginner-accessibility-comparison.svg) はポートの定数から生成した拡大図。実行中のアプリのスクリーンショットではない。細線は色見本であり実際の中性色配線を再現したものではない。

## テスト計画・実機の残作業

追加/更新したRustテスト: 旧設定/不正値の既定、設定をテーマ切替しても0秒、コンテキスト分離、12輪郭の一意性、全5テーマで非減光ポートのコントラスト3:1以上、実習の接続・評価結果・無効化・リセット、初期値・復元・範囲外・NaN・接続による上書きの拒否、日英ステップ数の一致。

- Windowsで100/125/150/200% DPI、アプリ内倍率、狭幅/短い画面、異なるDPIのモニター間移動を確認。実習カードをスクロールして全ボタンへ到達できること、キーボードでTab/Shift+Tab/Enter、フォーカス枠、IME、選択状態を確認する。#1014/#1013 統合後の検証が必須。
- 全テーマで未接続/接続/選択/警告/薄線、各ズーム、赤緑/青黄色覚シミュレーションの実画面を撮影。実利用者の識別性やスクリーンリーダーは未検証。
- 新規ユーザーを対象に、両コースの操作数・実時間・失敗・復旧成功を記録する。実測なし。保存/STLは既存操作を利用。通常CADの直接作図・フィレット・寸法・保存と、外部AIの実接続実習は基準mainで利用できる統合APIが確認できず未実装。関連機能が統合された後、実際のコマンド結果/セッション接続成功を観測して拡張する。CLIの利用案内は既存 [CLI.md](../CLI.md) を参照（MCP接続成功の代替にしない）。
- OSのReduce Motion取得、アプリ全体の日本語/英語切替、用語統一、ネイティブアクセシビリティ検証は未完了。

実行環境の直接cloneはDNS失敗、cargo/rustc/rustfmt未検出、Windows GUIなし。したがって本PRのRustビルド・fmt・Clippy・テスト・実機撮影は未実施。GitHub Actionsの対象head結果で確認すること。Issueを閉じない。
