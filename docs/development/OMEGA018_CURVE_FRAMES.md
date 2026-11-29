# Ω018 — 曲線評価・分割・フレーム・曲率

着手: 2026-11-29 JST。基準 main: e0ba6a0db6947954963824bd88fcb2312ec690fe。
担当: ChatGPT。変更対象は src/curve_geometry.rs、src/curve_nodes.rs、既存 tests/curve_geometry_tests.rs。
共有 NodeKind、保存形式、依存関係、他担当の交差・トリムには触れない。

## 監査と公開仕様
- AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、docs/development/STATUS.md、docs/ARCHITECTURE.md、docs/CURVE_ENGINE.md、kernel_bridge、PR #48 を確認。過去のCI結果は今回の証拠にしない。
- #216 は弦長分割等を追加中だが Frame 系を明示的に対象外とする。#139 のブレンド/トリムと #153 の交差を侵食しない。
- Rhino 8 Divide: https://docs.mcneel.com/rhino/8/help/en-us/commands/divide.htm — 弧長と弦長を区別。
- RhinoCommon Curve: https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.curve/ — DivideByCount/Length、LengthParameter は公開仕様参照。NODES は正規化0..1、閉曲線の重複終端なしという既存契約を守る。Rhino実測は未実施。
- PerpendicularFrameAt: https://developer.rhino3d.com/api/RhinoCommon/html/M_Rhino_Geometry_Curve_PerpendicularFrameAt.htm — 最小回転という目的を参照。実装コードは参照しない。
- Rhino 8 CurvatureGraph: https://docs.mcneel.com/rhino/8/help/en-us/commands/curvature.htm — 曲率0と曲率の不連続、表示スケールの区別。
- GH2公式索引: https://www.rhino3d.com/docs/grasshopper2/specs/ — Curve Frames/Curvature/Evaluate At Length/Evaluate Curve を別機能として扱う。GH1/GH2の実機オラクルは未取得。

## 優先順位
1. 既存のフレームX/Yは点ごとの世界軸選択で突然回転する。始点を固定した接線間の最小回転の離散輸送に置換し、直線・変曲点・閉円・らせんの独立期待値を試験する。近似であり、一般の閉曲線のホロノミーは強制的に消去しない。
2. 弧長分割の整数境界・零長、弧長反転の精度・キャンセル・不正値を検査する。現行の適応積分は誤差証明ではない。
3. 曲率ベクトル・Frenet法線・コーム、複数出力/Plane 型は独立の接続契約を要する。今回の既存軸改善を先行する。

## 検証
現環境は cargo/rustc がなく、GitHubの直接cloneもDNSエラー。GitHubコネクタによる取得・書込は可能。CI Check に提出し、fmt/check/clippy/test/release の結果が出るまで未検証。GUI/Windows実機とGH比較は未実施。mainへの直接push/マージはしない。
