# Ω052 — 変形の精度・安全性

- 着手: 2026-11-29 JST / main e0ba6a0db6947954963824bd88fcb2312ec690fe
- 担当: ChatGPT。専用ブランチ omega100/052-deformation-safety。共有 registry の追加は末尾のみ、既存 ID・port key・schema を変更しない。
- 現行の AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS.md、ARCHITECTURE.md を確認。公開 API の open PR 一覧に同一テーマなし（同時進行 PR との統合時の競合は別途確認）。#48 SolidCraft はマージ済み、#146 SubD ブラシはマージ済み。既存機能を再実装しない。
- 既存 Bend は円弧写像だが微小角で大きな半径同士の差が桁落ちする。Twist/Taper は頂点写像で、恒等/アフィンの場合でも精密曲線情報を落とす。一般 Flow/体積格子 FFD は未接続。
- 第1段階: Bend の安定評価、曲げの局所ヤコビアンと角度範囲、Taper の縮退防止、恒等変換の保持。既存点・曲線・メッシュ経路の改善を優先。
- 第2段階: コンパクト支持の局所変位 SoftMove を原子ノードとして追加する場合、解析的な変形勾配の上界で折り返しを拒否し、近似メッシュの自己交差未検証を明記する。既存 SubD ブラシとは独立した点/曲線/メッシュの変形。
- 後続: 平行移動フレームによる曲線 Flow、曲面 UV Flow、格子 FFD、精密曲線/曲面の許容差付き再構築、全体自己交差・曲率・変形量計測。厳密 B-rep を近似メッシュと混同しない。

## 調査と採用理由

- Rhino 8 公開操作仕様: [Bend](https://docs.mcneel.com/rhino/8/help/en-us/commands/bend.htm)、[Twist](https://docs.mcneel.com/rhino/8/help/en-us/commands/twist.htm)、[Taper](https://docs.mcneel.com/rhino/8/help/en-us/commands/taper.htm)、[Stretch](https://docs.mcneel.com/rhino/8/help/en-us/commands/stretch.htm)、[Flow](https://docs.mcneel.com/rhino/8/help/en-us/commands/flow.htm)、[CageEdit](https://docs.mcneel.com/rhino/8/help/en-us/commands/cageedit.htm)、[SoftTransform](https://docs.mcneel.com/rhino/8/help/en-us/commands/softtransform.htm)。操作・入力の比較対象のみ。Rhino 8 のオプション全件、Rhino 9 および GH1/GH2 の数値互換は未確認。
- Sederberg and Parry, 1986, [Free-form deformation of solid geometric models](https://doi.org/10.1145/15922.15903): テンソル積 Bernstein 多項式を使う格子 FFD の原理。将来の格子実装の数学的根拠。コード・文言は流用しない。
- 追加依存なし、独立 Rust 実装。SolidCraft は #48 の既存橋渡しを維持し、本変更でカーネル本体は変更しない。

## 検証状況

着手時の環境は GitHub API 経由の読み書きが可能だが、ローカルの GitHub DNS 解決・Rust/Cargo/rustfmt が利用不能。CI はドラフト PR で起動する。未実行の fmt/check/clippy/test/build、GUI、Grasshopper/Rhino 比較を成功扱いしない。数値テストは既存 tests/shape_tests.rs に追加し、CI が緑になるまでマージしない。
