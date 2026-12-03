# 試験版：点の X・Z 出力 / Experimental Point X and Z outputs

このサンプルは試験版専用のタグ付き v2 です。通常版の「開く」には渡さず、以下のオプションが使えるビルドで試してください。以下は実行ファイルとサンプルを同じ書き込み可能なフォルダーに置いて実行する例です。

- **確認だけ:** PowerShell で `.\NODES.exe --inspect-ports .\point-ports-v2.json`。**結果を計算**を押すと、点 #0 の出力 X が 2、Z が 19 と表示されます。
- **配線を編集:** `.\NODES.exe --edit-ports .\point-ports-v2.json`。最初から X → #1 入力 A、Z → #2 入力 A が接続済みです。足し算の結果はそれぞれ 102 と 219。例えば #0 出力 X を選び、#2 の「Aを差し替え」を選ぶと #2 の結果が 202 になります。**元に戻す**で元の配線に戻せます。配線画面自体は結果を表示しません。足し算の値は通常形式のコピーを開いて確認できます。
- 新しい `.morph` 名を入れ、通常版で開くなら **通常形式のコピーを保存**、試験版の直接配線を残すなら **試験形式のコピーを保存**。通常形式では座標ノードが配線を引き継ぎます。どちらの保存も元ファイルや既存ファイルを上書きしません。

点の X・Y・Z は、足し算・直方体・円柱の数値入力に接続できます。「値として固定」の点からは保存された値を取り出します。通常形式に変換できない配線は、自動で取り除かず、試験形式のコピーに残せます。

This example uses tagged v2 and requires a build with the experimental switches. The commands below assume the executable and sample are in the same writable folder.

- **Inspect:** Run `./NODES --inspect-ports ./point-ports-v2.json` and choose **結果を計算** (Calculate). Point #0 exposes X = 2 and Z = 19.
- **Edit:** Run `./NODES --edit-ports ./point-ports-v2.json`. Initially X feeds Add #1 input A, and Z feeds Add #2 input A; their results are 102 and 219. Selecting point #0’s X output and Add #2’s **Aを差し替え** (Replace A) changes the second result to 202. **元に戻す** undoes that edit. The wire editor itself does not show results; open a normal-format copy to inspect the Add values.
- Enter a new `.morph` name. **通常形式のコピーを保存** makes a normal-editor copy with editable coordinate nodes. **試験形式のコピーを保存** keeps the tagged beta format. Neither replaces an existing file.

Point X/Y/Z can drive numeric inputs on Add, Box, and Cylinder. A baked point uses its saved values. A connection that cannot be converted is not dropped; the tagged beta copy can retain it.
