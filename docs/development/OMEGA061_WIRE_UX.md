# Ω061 — 配線操作の安全性

2026-11-29 JST。担当: ChatGPT。基準 main `e0ba6a0db6947954963824bd88fcb2312ec690fe`。
AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS、ARCHITECTURE、GRASSHOPPER_MECHANICS と src/canvas.rs を確認。
関連: Issue #79、#32、#34、#37。#211 は文言・色のみの先行PR、#181 は数値入力。#197 は作品fixture/graph API。共有model、registry、保存形式、数値入力と色テーマは変更しない。
SolidCraft統合 #48 は幾何カーネル用途であり、このUI限定の差分では新規再利用なし。

## 公開資料と比較
- GH1: https://modelab.gitbooks.io/grasshopper-primer/content/1-foundations/1-2/4_wiring-components.html （検索で閲覧した公開Primerの操作説明。出力から入力、通常置換、Shift追加、Ctrl削除。文章・コード・アイコンは採用しない）。
- GH1開発ガイド: https://developer.rhino3d.com/guides/grasshopper/ （GH2と別の入口）。
- GH2: https://www.rhino3d.com/stories/grasshopper-2/ と https://www.rhino3d.com/docs/grasshopper2/specs/ （Rhino 9にGH1/2併存、コンポーネント一覧。GH1配線ショートカットがGH2で同じとは断定しない）。
- Houdini 22: https://www.sidefx.com/docs/houdini/network/wire.html （クリック/ドラッグ、キャンセル、ワイヤへの挿入、分岐）; https://www.sidefx.com/products/houdini/modeling/procedural-modeling/ ; https://www.sidefx.com/docs/houdini/nodes/sop （SOPの編集可能なデータ流）。参照は操作原則のみ。
- egui 0.33.3: https://docs.rs/egui/0.33.3/egui/response/struct.Response.html （特定ボタンのドラッグ判定）。

## 現状と優先事項
既存: 配置、検索、出力→入力のクリック/ドラッグ、型・循環検査、既存線置換、複数選択、コピー、入力メニュー、リルート点、履歴、グループ。ソース監査でありGUI実測ではない。
差分: Ctrlで指定した線だけ削除する意図と、Shift追加が既存線を誤って置換しないこと、非主ボタンのドラッグを配線と誤認しないことを優先。
現行 Graph は入力keyにつき単一のsource NodeId。複数sourceのShift追加はmodel/評価/保存担当の領域。Ω061では既存線を保持し、日本語で制約を説明する。新規接続は可能。
Ctrl+Shift は曖昧なので変更なし。修飾操作の空白ドロップはノード追加を開かずキャンセルする。通常のドロップ検索は維持。
次にクリックとドラッグの共通適用処理、型・循環拒否、修飾操作と履歴・旧グラフの回帰を実装する。

## 検証
ローカルで git ls-remote はDNS失敗、cargo/rustc 不在。GitHub連携で作業を保存する。実機GUI・GH1/GH2比較、fmt/check/clippy/test/releaseは未実施。CIを確認するまでドラフト、マージ禁止。
AI生成: ChatGPT (GPT-6.2)。
