# 拘束スケッチ: 角度ヤコビアンと診断

基準 main: 3fcf10c7d256823d7da57dfde5fd212e77a98422 (#912)。
既存 SolidCraft 拘束ソルバー、ExactSketch ノード、SketchSession を再利用する。
#81/#109, #141, #154, #324 の既存成果を尊重し、別ソルバーは作らない。
Open #507 は offset.rs の注記修正であり今回の変更範囲外。

## 担当
- crates/sc-sketch/src/solver.rs: 直線方向拘束の解析的微分と専用回帰テスト。
- src/sketch_nodes/session.rs: 既存ノードの診断（未収束を矛盾の証明としない）。
- この文書: 再現方法と検証状態。

汎用最適化、物理、Gumball、共通UI、保存形式、新規依存は変更しない。
公開アルゴリズムの参考: Zou et al., A review on geometric constraint solving (https://arxiv.org/abs/2202.13795)。
既存の LM/QR・構成的初期配置・連結成分分割・継続法を利用し、外部コードは転用しない。

## 検証
この環境は Rust/Cargo が PATH に存在せず、直接 git clone も DNS エラー。
CI の同一 SHA で fmt/check/clippy/test を確認するまで Draft のままにする。
