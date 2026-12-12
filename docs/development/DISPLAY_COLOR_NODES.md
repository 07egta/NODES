# Display ノード: 色データと数値注釈（段階1）

Refs #694, #405（#405 自体は曲線・曲面ノードの課題）。基準 main: `19d5c4770a0856cd14ed42a056212862fec6d4c2`。

## 境界と設計

既存 Value は色、文字、形状への表示属性を保持できない。通常の PreviewItem はツリーと選択状態のみを受け取る。G-code の色は造形パス専用であり、一般形状を擬似 G-code に変換しない。本変更は共通 Value/DataType、レンダラー、Data Recorder を変更しない。

暫定色交換形式は **数値型の符号なし 32 bit ARGB（0xAARRGGBB）**。f64 で全ビットを厳密に表現できる。通常数値から色を自動推論しない。色専用ノードの明示的な入力だけで整数・範囲を検証し、出力は数値と明記する。将来の専用型は別の移行とテストが必要。色見本・グラデーション・補間の未接続色ポートはインスペクターのRGBピッカーと独立したA設定で編集する。RGBとAを別に編集し、A=0でもRGBを保持する。出力色の先頭16個をチェッカー背景と16進ARGBのホバーで表示する。

- RGB: 0–255 の整数チャンネル。A=255 は不透明。HSV/HSL: A・H・S・V/L は0–1。H=0とH=1は同色。公開コンポーネントの入力範囲に合わせ、範囲外・非有限値を拒否する。HSL は `visual_color::hsl` の標準変換を使う。
- Gradient: 下限・上限・評価値・始点色・中間色・終点色。中間は正規化 0.5。逆向き区間を許可、同値の上下限はエラー。区間外は端点へクランプ。グラフの数値ポートは ±1e9。内部正規化は極端な有限区間でもスケールしてオーバーフローを回避する。色空間は 0=sRGB、1=Linear RGB、2=OKLab、3=HSV最短色相、4=HSL最短色相。Alpha はRGBと独立して線形補間し、透明でもRGBバイトを保持する。無効な色、非有限値、無効なモードはエラー。
- Mix: 同じ色形式と補間モードで2色を混合。割合は0–1を要求する。HSV/HSL補間は色相円上の短い弧を使い、180度の同距離では負方向を選ぶ。彩度0の端点は相手側の色相を借り、両端とも無彩色なら色相0を使う。アルファはstraight-alphaで独立補間する。
- 数値タグと Point List: 既存の曲線プレビューで XY 平面に数字の線を描く。サイズはワールド単位。Point List は枝内の 0 始まり添字。文字列・画面固定テキストとは異なる。出力は実曲線で、製造用 Output へ接続しない。サイズと座標を検証し、出力量を制限する。
- Vector Display は既存の DisplayArrow を再利用し、重複ノードを追加しない。
- 欠損した必須接続は既存エンジンのエラー、空枝は既存照合規則。GH1 の実機照合ではない。

## 残り

Custom Preview（各形状の任意色・透明度）、文字列 Text Tag、画面固定 Point List、任意位置のグラデーションハンドルは未対応。専用値型および表示 API が必要で、今回の禁止範囲では実装しない。形状への割り当てを実装済みとは記録しない。

公開仕様（挙動のみ参照）:
- https://grasshopperdocs.com/components/grasshopperdisplay/colourRGB.html
- https://grasshopperdocs.com/components/grasshopperdisplay/colourHSV.html
- https://grasshopperdocs.com/components/grasshopperdisplay/colourHSL.html
- https://grasshopperdocs.com/components/grasshopperparams/gradient.html
- https://grasshopperdocs.com/addons/grasshopper-display.html
- https://www.rhino3d.com/docs/grasshopper2/specs/00000000825a44409845d1b8171c5886.html

検証計画: 既知のRGB/HSV/HSL原色、色相0/1の同値、350度→10度の循環補間、無彩色端点、色空間別の中点、透明度と透明色のRGB保持、範囲外、逆区間、同値区間、空枝・枝ごとの添字、取消、保存・再読込。ローカルに Rust ツールチェーンがなく、GitHub CI が最初の Rust 検証となる。
