# 曲面展開 / Surface development

基準 main: b6adb9e7688104acc1971ac87c617ca8b9fc0699。関連 #259。#897 は B-rep 円柱トリム面積の認定専用なので変更しない。

## 契約

- 厳密モード: 解析的平面および円筒・円錐台の等長写像。一般 NURBS は証明なしに厳密と呼ばない。
- 近似モード: 矩形 UV パッチを切り開いた三角形メッシュの辺長・面積歪みを低減する。結果はあくまで離散近似であり、材料物性・曲げを予測しない。
- UV の点および曲線サンプルを同じ写像で転写する。周期境界の両端は別の切断辺とする。UV テクスチャ処理・NURBS 評価・ファイル I/O は変更しない。
- 未対応の特異点、トリム、複数パッチ、失敗は明示し、近似を厳密に自動切替しない。

参照（公開仕様のみ、独立実装）:
[UnrollSrf](https://docs.mcneel.com/rhino/9/help/en-us/commands/unrollsrf.htm),
[Smash](https://docs.mcneel.com/rhino/9/help/en-us/commands/smash.htm),
[Squish](https://docs.mcneel.com/rhino/9/help/en-us/commands/squish.htm).
