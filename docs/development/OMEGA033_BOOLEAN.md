# Ω033 — 一般 B-rep Boolean: 第1段階

Base: `e0ba6a0db6947954963824bd88fcb2312ec690fe`. ChatGPT (GPT-6.2) 担当。PR #140 は旧土台・Clippy失敗で閉じられたため、そのBoolean関連の安全化だけを現在のmainに適応して引き継ぐ。#152 は統合済み、#153 のSSI区間演算は進行中。#48 の SolidCraft (MIT OR Apache-2.0) / truck (Apache-2.0) を再利用し、新規依存、共有ノードID・保存形式・他担当のSSI変更を避ける。

## 今回の実装範囲
- native B-repの閉シェル判定を既存checked APIと共有。メッシュ専用Body、開シェル、無効な体積を精密Booleanで成功扱いしない。
- native Booleanのretry診断を橋渡しで取得し、未確認shortcut、形状を変えるretry、診断の切り捨てを明示エラーにする。厳密結果と表示メッシュ修復は区別し、修復失敗は成功扱いしない。
- 重なり、包含、非接触、共面・接触、穴を持つ形状、キャンセル、メッシュ混入の回帰確認。既存の直交円柱の解析体積fixtureを維持する。

## 比較仕様と数学
- [Rhino 8 Boolean objects](https://docs.mcneel.com/rhino/8/help/en-us/seealso/sak_boolean.htm): 和・差・積の体積集合としての意味、Mesh Booleanと別であること。Rhino 8の公開仕様を参照し、Rhino 9/GH2の実測互換を主張しない。
- [Rhino 8 troubleshooting](https://docs.mcneel.com/rhino/8/help/en-us/information/troubleshoot_boolean_operations.htm): 閉性、向き、特異点、共面領域、非多様体の失敗条件をfixture設計に利用。
- 正則化された体積集合演算として、境界だけの接触は体積ゼロ。和と積の交換律、V(A∪B)+V(A∩B)=V(A)+V(B)、V(A\\B)+V(A∩B)=V(A)を独立解析期待値で確認する。閉シェルや標本検査だけでは任意NURBSの正しさを証明できない。

## 検証状況
本環境ではcargo/rustcがPATHに見つからず直接git接続はDNS失敗。GitHub APIで作業を保全し、Windows/Linux CIを確認する。すべての検証が揃うまでドラフト。一般SSI、UV face split、分類、縫合、自己交差・空集合の証明は別の未完了工程。
