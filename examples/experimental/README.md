# 試験版：複数出力の配線 / Experimental multi-output wiring

解凍後、実行ファイルと `examples` が並ぶ書き込み可能なフォルダーで実行します。サンプルは試験形式（v2）なので、通常版の「開く」ではなく、次のコマンドを使います。

```powershell
& .\NODES3D.exe --edit-ports '.\examples\experimental\point-ports-v2.json'
```

Linux は下の `./NODES3D` の例を使ってください。

- **配線の例:** 点 #0 の X は #1 の足し算の入力 A に、Z は #2 の入力 A に接続済みです。#2 の配線を X に差し替えると、結果は 219 から 202 になります。**元に戻す**で元の配線に戻せます。
- **対応する端子:** 「点」と「ベクトル」の X・Y・Z を、足し算（A・B）、直方体（幅・奥行き・高さ）、円柱（半径・高さ）、厳密球（半径）の入力に接続できます。「値として固定」のノードは保存された値を使います。
- **確認と保存:** 配線画面は計算結果を表示しません。確認だけなら、コマンドの `--edit-ports` を `--inspect-ports` に替え、**結果を計算**を押します。**試験形式のコピーを保存**は直接配線を残し、**通常形式のコピーを保存**は X・Y・Z の配線を編集できる成分ノードに置き換えます。通常形式に変換できない配線は削除せず、コピーを作らずに止まります。新しい `.morph` 名を指定してください。元ファイルや既存ファイルは上書きしません。

From the extracted writable folder containing both the executable and `examples`, run the PowerShell command above on Windows or the following command on Linux. The sample uses tagged v2; do not open it through the normal editor.

```sh
./NODES3D --edit-ports ./examples/experimental/point-ports-v2.json
```

- **Example:** Point #0’s X feeds Add #1 input A and Z feeds Add #2 input A. Replacing Add #2’s source with X changes its result from 219 to 202. **元に戻す** (Undo) restores the original wire.
- **Supported ports:** Point and Vector X/Y/Z can drive Add (A/B), Box (width/depth/height), Cylinder (radius/height), and Exact Sphere (radius). Baked nodes use their saved values.
- **Inspect and save:** The wire editor does not show results. For read-only inspection, replace `--edit-ports` with `--inspect-ports` and choose **結果を計算** (Calculate). **試験形式のコピーを保存** keeps the typed wires; **通常形式のコピーを保存** replaces XYZ wires with editable component nodes. An unsupported wire blocks the normal copy rather than being dropped. Use a new `.morph` filename; neither option overwrites the source or an existing file.
