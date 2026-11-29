# Ω077 — STEP・IGES 精密 CAD 連携

着手基準: main `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (2026-11-29 JST)。
担当: Ω077、入出力の情報欠落と安全性。共有型・永続化・ノード ID/port key・依存・ファイルピッカーには変更を加えない。サブエージェントなし。

## 既存実装と関連担当

- #48 (SolidCraft 0.26.0, MIT OR Apache-2.0; provenance: docs/SOLIDCRAFT_CHANGES.md), #81 (merged, IGES 対応); 既存コードを再利用する。
- vendor/truck-stepio 0.3.0 は Apache-2.0、default-features=false で writer のみ。STEP parser は SolidCraft の独立 Part 21 実装。IGES 5.3 は STEP への変換を共用する。
- #183 (ファイル UI), #196 (3MF), #153 (NURBS 交差) は範囲外。調査時点で STEP/IGES 専用 open PR は見つからなかった。
- AP203/AP214/AP242 の B-rep 幾何の限定読み込み、AP242 書き出し、IGES 5.3 の限定読み書きは存在。PMI、色・階層、単独曲線・トリム・未知 entity、独立 CAD 往復の完全性は未証明。カーネルの open body/部分成功警告を NODES の bridge が捨てている。
- 作業時点の main CI [46224023149](https://github.com/07egta/NODES/actions/runs/46224023149) は queued。過去の CI は現行 SHA の証拠ではない。

## 参照資料と比較条件

- [Rhino 8 STEP](https://docs.mcneel.com/rhino/8/help/ja-jp/fileio/step_stp_import_export.htm): AP 別出力と単位・トリム曲線の操作仕様、比較は Rhino 8 に限定。
- [Rhino 8 IGES](https://docs.mcneel.com/rhino/8/help/en-us/commands/igesstudy.htm): 開く/取り込む際の単位・公差の相違。Rhino 9/GH の実動作・優位性は未検証。
- [MBx-IF CAx Recommended Practices](https://www.mbx-if.org/home/cax/recpractices/): geometric/assembly validation properties と公開試験ファイルの探索起点。独立期待値は面・辺・体積・単位を同一条件で比較する。fixture の再配布許諾は個別確認し、未確認データは取り込まない。

## 作業単位

1. 既存 STEP/IGES ノードの未対応・部分読み込み診断を検証し、黙って正常な形状として返さない。
2. 既存 tests/step_io.rs、tests/nurbs_kernel.rs に破損・単位・形状往復を追加。独立 CAD での開閉は別の検証として扱う。
3. 未知 entity、非標準単位、トリム、単独曲線の実装範囲を段階的に拡張する。既存の ID と schema を保持。

環境: GitHub コネクタ読み書き可。ローカル cargo/rustc なし、github.com の DNS 解決不可。GitHub CI を使用し、未実行のゲートは合格扱いしない。直接 main に push/merge しない。
