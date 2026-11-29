# Ω039 機械フィーチャ — 作業記録
開始時の main: e0ba6a0db6947954963824bd88fcb2312ec690fe
担当: ChatGPT / Ω039。別担当の shared kernel、graph schema、UI を変更しない。main 直接更新・マージなし。

## 現状と優先順位
- AGENTS、CONTRIBUTING、Cargo、NODE_COVERAGE、ROADMAP、STATUS、ARCHITECTURE、SOLIDCRAFT_CHANGES を確認。文書の古い記載よりソースを優先。
- src/kernel_bridge.rs: SolidCraft 0.26.0 (MIT OR Apache-2.0、取り込み元 melt3D 7f18150bdcc156944fee71617705d66213757dab) の円柱、回転体、Boolean、STEP の既存境界を利用。vendorは変更しない。
- src/kernel_ops.rs: 既存ドラフトは Z=0 の垂直壁限定、直線配列・円周配列は存在。重複実装しない。格子、任意中心、干渉は別検証。
- crates/sc-kernel/src/helix.rs: 既存スクリュー掃引は近似B-splineまたは分割面。実ねじとしての精度・干渉は未確認。最初は明示的な表示用ピッチ曲線に限定。
- open PR一覧 #217, #216, #215, #214, #213, #212 等には同一題名なし。特に #216（Curve/Surface）、#217（analytic curve）、今後の Ω031–038 と registry / カーネルの競合に注意。コード検索が空だったため完全な重複不存在は断定しない。
- 最初の実装単位: ユーザー寸法の座ぐり・皿穴用回転体（切削工具）と既存差演算で合成できる原子ノード。穴をあけた完成形ではない。Z軸・入口 z=0、深さ方向 -Z。mm、角度は全頂角（度）。母材の厚み・干渉は別入力での検証が必要。
- 次: 表示用ねじ中心線、実形状ねじ掃引の誤差証拠、長穴、リブ・ボス、配列拡張、STEP/再編集 fixture。公差・規格適合・加工保証は行わない。

## 公開資料
- Rhino 8 command list: https://docs.mcneel.com/rhino/8/help/en-us/commandlist/command_list.htm
- Rhino 8 Array / ArrayHole: https://docs.mcneel.com/rhino/8/help/en-us/commands/array.htm ; https://docs.mcneel.com/rhino/8/help/en-us/commands/arrayhole.htm — 個数、間隔、中心を別の入力として扱う根拠。GHとの数値互換を主張しない。
- Autodesk Fusion Hole/Thread: https://help.autodesk.com/cloudhelp/ENU/Fusion-Model/files/SLD-HOLE-THREAD.htm — 単純穴、座ぐり、皿穴、表示/実ねじを区別。操作や実装の複製なし。
- ISO 261:1998 https://www.iso.org/standard/4165.html ; ISO 724:2023 https://www.iso.org/standard/85104.html ; ISO 262:2023 https://www.iso.org/standard/85105.html — 公開概要のみ確認、規格表未取得。任意入力を規格準拠と表示しない。
- Rhino 9、GH1/2 の同等性は未検証。比較対象の版・fixture・誤差を別記する。

## 環境と検証
このセッションのコンテナには cargo/rustc がなく、github.com の DNS が解決できない。GitHub connector で読み書き可能。CIのLinux/Windows strict gate を利用し、実行できていないチェックは成功としない。
