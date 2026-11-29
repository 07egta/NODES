# Ω070 初心者導線

着手基準: `e0ba6a0db6947954963824bd88fcb2312ec690fe` (2026-11-29 JST)。担当: ChatGPT。main への直接 push / 未検証マージは行わない。

既存の `src/tutorial.rs` はノード数・配線数・数値のハッシュで進行する。無関係なノードや数値を持つノードを追加しただけでも数値変更ステップを完了できる。現行の `src/help.rs` は NodeSpec に基づく辞典、`src/app.rs` は Tab/Ctrl+K のノードパレットを実装済み。#211 は空キャンバス案内、#181 は Inspector、#183 はファイル選択、#197 は実作品例を担当。Ω070 はこれらを再実装せず、段階的な基本形状の実習と進行判定を優先する。

## 受入条件

- ノード追加、配線、パラメータ変更を区別し、関係のない変更による誤進行を防ぐ。
- 箱 → 移動 → 出力を手動で作り、形状を変えて STL 書き出しへ進む。書き出しの成功を実際に確認するまで完了と扱わない。
- 既存ノード ID・ポートキー・保存形式を変更しない。Rust/egui、外部通信なし。
- Windows/Linux CI、実 GUI の手順と操作数、検索失敗率の測定結果を別々に記録する。未実施は未検証とする。

## 参考資料（調査起点）

- https://docs.mcneel.com/rhino/8/help/en-us/commandlist/command_list.htm （Rhino 8 のコマンド発見性）
- https://www.rhino3d.com/stories/grasshopper-2/ （GH2 と GH1 を混同しないための起点）
- https://developer.rhino3d.com/guides/grasshopper/ （GH1 の部品・入出力の概念）

外部資料は公開仕様・操作概念のみを参考にし、コード・文言・画像は転用しない。現時点では URL を調査起点として列挙しており、外部資料の照合・比較計測は未実施。
