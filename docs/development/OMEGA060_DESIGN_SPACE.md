# Ω060 — 設計空間探索

着手時の main: `e0ba6a0db6947954963824bd88fcb2312ec690fe`。担当: Ω060 (ChatGPT)。

## 範囲と調査

AGENTS、CONTRIBUTING、Cargo.toml、NODE_COVERAGE、ROADMAP、STATUS、ARCHITECTURE、SolidCraft変更記録を確認。open PR一覧では直接の重複なし（#182 は計算ポリシー、#181 は入力UI、#214 は数学ノード。共有型やregistryは変更しない）。

- [Grasshopper developer guide](https://developer.rhino3d.com/guides/grasshopper/) / [GH2紹介](https://www.rhino3d.com/stories/grasshopper-2/) / [GH2 specs](https://www.rhino3d.com/docs/grasshopper2/specs/): 比較起点。GH1とGH2の挙動の同一性を仮定しない。版付きoracleは未取得。
- [Bergstra & Bengio 2012](https://www.jmlr.org/papers/v13/bergstra12a.html): gridとrandomを同じ評価回数で比較する動機。CADでの性能優越は未確認。
- [Deb et al. 2002](https://doi.org/10.1109/4235.996017): Pareto非支配と制約の扱いの数学的参考。NSGA-IIそのものの実装・同等性は主張しない。
- [Houdini SOP](https://www.sidefx.com/docs/houdini/nodes/sop): 比較起点。ノードの文章・実装を転用しない。

## 実装順序

1. 有界・決定的な探索カーネル（grid/random、目的の方向、制約、予算、seed、非支配集合、候補記録）。
2. 既存の安全なgraph APIに接続し、Numberノードの値を差し替えて実際のグラフを評価するCLI。候補の再適用は既存CLI applyを活用する。入力作品は変更しない。
3. 独立期待値、退化入力、再現性、制約・評価失敗のテスト。
4. 進化探索、局所探索、感度分析、候補並列化、GUIは独立して検証・追加する。

本環境はGitHub connector経由で書込可能だが、ローカルgit cloneはDNS失敗、Rustツールチェーンは見つからない。CI以外の実行検証は未実施。新規依存なし、native保存schema変更なし。SolidCraftの直接変更は不要。
