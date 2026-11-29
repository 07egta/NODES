# Ω022 — Extrude / Revolve / Ruled
着手 2026-11-29 JST。base main e0ba6a0db6947954963824bd88fcb2312ec690fe。
担当: ChatGPT (GPT-6.2)。mainへの直接push・mergeなし。

## 現状と担当境界
AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS.md、ARCHITECTURE.md、SolidCraft再利用記録、PR #48、既存 kernel_bridge / kernel_ops / surface_kernel / surface_nodes / nurbs_nodes および関連テストを確認。
PR #216 の追加ノード登録は侵食しない。#217 の曲線基盤も変更しない。#139 の曲線加工・#153 の交差、Ω020 の平面領域位相は別担当。
- SurfaceExtrude: Z方向、正の高さのみのUI、閉じないNURBS側面。RuledSurface: 同じ次数・ノット・重みの全区間、または対応した折れ線。
- ExactExtrude: 平面法線方向の蓋付きB-rep。橋渡し層は穴を受けるが既存ノードは空リスト固定。
- ExactRevolve: Z軸、開輪郭は直線閉じ。SolidCraft側は負角も受けるが、回転方向はスケッチ平面法線に依存。NurbsVaseは専用の有理二次回転面。
- ExactPatch: 単一閉輪郭の平面面。曲線に沿う押出は姿勢維持とSweepの違いに注意。単純なSweepの名称変更はしない。
- GH1/GH2独立oracle未取得。VERIFIEDへの昇格なし。

## 公開仕様・数学（実装コードの転用なし）
- Rhino 8 Revolve: https://docs.mcneel.com/rhino/8/help/en-us/commands/revolve.htm
- Rhino 9 Revolve: https://docs.mcneel.com/rhino/9/help/en-us/commands/revolve.htm
- Rhino 8 Mac ExtrudeCrv: https://docs.mcneel.com/rhino/8mac/help/en-us/commands/extrudecrv.htm — 方向指定、平面閉輪郭のキャップを分離。
- Rhino 8 ExtrudeCrvAlongCrv: https://docs.mcneel.com/rhino/8/help/en-us/commands/extrudecrvalongcrv.htm — 並進による曲線押出と姿勢を変えるSweepは別。
- Rhino 8 PlanarSrf: https://docs.mcneel.com/rhino/8/help/en-us/commands/planarsrf.htm — 内包境界は穴。
- NURBSのテンソル積: 平行移動面 S(u,v)=C(u)+vD は同一の曲線基底・重みを2行に並べることで表現できる。C(u)の表示点列から再近似しない。
- 回転面: 円弧を90度以下に分割し、有理二次Bezierの中点制御半径を1/cos(半角)倍、重みをcos(半角)とする。profile方向の基底とのテンソル積で厳密な軌跡を表現。角度は正規化パラメータと一般には線形関係ではない。

## 初回単位
SurfaceExtrudeの方向・負方向・零変位の契約と既存精密面経路を改善し、解析期待値の回帰を追加する。既存ID/port keyを残し、追加入力がある場合は既定値で従来の形状を保持する。新規依存なし。
円柱、円錐台、穴、回転体の期待値を用いる。位相や近似の限界を別記する。
## 検証状態
実行環境にcargo/rustcなし、git ls-remoteはDNS失敗。GitHub connectorで取得・保存する。base SHAに対するPR起点CIは取得結果0件（main push CIの成否は不明）。本変更のfmt/clippy/test/build/GUI/速度はまだ未実行。CI未確認のためdraftを維持する。
