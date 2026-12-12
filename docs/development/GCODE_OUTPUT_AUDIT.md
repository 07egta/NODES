# G-code 自動出力の読み戻し検証（独立作業）

基準: main 3fcf10c7d256823d7da57dfde5fd212e77a98422。既存の #47、#445 と関連 Issue #209、#642、#272 を確認。Open PR #705（複数輪郭）、#706（充填）、#708（色替え）、#709（充填パターン）は既存生成器を変更中のため、生成器・幾何カーネルは変更しない。#564 は mesh section node の別ファイル。

## API

- `gcode_verify::verify_generated(job, text, cancel)`: 既存の safety check 後、NODES の自動開始・終了コードと body の命令列を読み戻し、既存 move stream と照合。mm、絶対 XYZ、M82/M83、E reset、F のモーダル値、座標範囲、E、層マーカー、ファン・色替え・待機、終了コードを検査。
- `render_verified`: 文字列と既存 Stats、読み戻した押出量・経路長・移動数を返す。body の積算誤差は計画値との差 2% 以内（材料体積・造形物の実測精度を保証しない）。
- `write_verified`: 検証成功後だけ既存の atomic_write でファイルを保存。評価中の書込み、実機通信はない。
- 独自スクリプトを含む AutoPlus / Custom はこの API では拒否。既存の出力ノード・花瓶モードには接続していないため、従来の互換性を維持。GUI からこの API を選択できるようにする作業は生成器の並行 PR 整理後に行う。
- 本検査は NODES の限定された自動出力の整合性のみ。任意 G-code の解析、ファームウェアの挙動、ホーム位置、ツールヘッドの衝突、温度の実機適合、材料・サポート・押出品質、スライサー互換を認定しない。

## 検証状況

Rust の回帰テストを追加。絶対・相対 E、角/中心原点、複数層、引き戻し・Z ホップ、命令改変、欠落、座標超過、キャンセル、カスタム拒否。ローカル実行環境は Rust と GitHub へのネットワークアクセスがないため、fmt/check/clippy/test は未実行。CI の対象 SHA を確認するまでマージしない。断面精度・小輪郭・角保持・一般的なオフセット品質は残件（並行 PR の範囲と調整して扱う）。

## 2026-12-08 追補: 既存出力経路の接続

- main 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5 に取り込み直し、#949 の変更を保持。#64/#124 の事前検査は保持し、#1208 の割当・スライス変更とは別の最小差分。旧 CI は fmt で失敗（run 47715567332）；そのログの差分を適用。
- 通常の write_job は write_verified を経由する。AutoPlus/Custom は任意の命令を安全に検証できないため、実ファイル保存を明示的に拒否する（編集・評価・プレビューと保存済みスクリプトは変更しない）。任意スクリプト対応は別の明示的な方言検証が必要。
- 花瓶モード generate の戻り値を検証。既存 writer の XY 距離による E 契約、丸め許容差、F、XYZ、加熱命令、境界、終了コードを読み戻す。スライス演算・経路生成は変更しない。
- 公称造形範囲の超過を拒否。A1 mini のノズル300℃・ベッド80℃・500mm/s、Creator 5 の公称320℃・120℃・造形300/移動600mm/s、Moore 1 の造形180mm立方・造形10〜40/移動60mm/sを公式資料で確認。Creator 5 のノズルは既存の保守的な300℃制限を維持。A1 は英語ガイド100℃と日本語ガイド80℃の差があるため保守的に80℃を採用。汎用 FlashForge/Marlin の数値は例であって実機保証ではない。
- Marlin の命令意味: https://marlinfw.org/docs/gcode/G000-G001.html および https://marlinfw.org/docs/gcode/ 。A1 mini: https://cdn1.bambulab.com/documentation/quick-start-f507128172bdf/Quick%20start%20guide%20-%20A1%20mini-EN.pdf 。A1英語: https://cdn1.bambulab.com/documentation/quick-start-a75adcb1d5d5e/Quick%20Start%20Guide%20for%20A1.pdf 。A1日本語: https://cdn1.bambulab.com/documentation/quick-start-7bbefb9997312/%E3%82%AF%E3%82%A4%E3%83%83%E3%82%AF%E3%82%B9%E3%82%BF%E3%83%BC%E3%83%88%20-%20A1.pdf 。Creator 5: https://www.flashforge.com/collections/impact-product-catalog/products/flashforge-creator-5 。Moore 1: https://store.tronxy.com/storage/upload/202405/cavbsqGKQ6VFKL20wxS9Fjo8SF7EIc59SD6nRWde.pdf 。いずれも仕様値の照合のみ、実機・ファームウェア・衝突・温度安全性・Bambu raw G-code の動作保証はしない。
- Rust/Cargo/rustfmt は環境にないためローカル実行なし。対象SHAのCheckが緑になるまでDraftとする。

- 追試: 花瓶の捨て打ち位置と螺旋のファン命令、負のF・NaN・不正温度・終了欠落、Custom 終了のみでの既存ファイル保持を明示的に回帰テストへ追加。実行結果はCI待ち。
