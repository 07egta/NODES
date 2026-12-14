//! Independent mathematical nodes. SPDX-License-Identifier: MIT OR Apache-2.0
//! Existing single-output graph transports vectors as Point and domains as two Number values.
pub(crate) mod batch;

use crate::engine::{cancelled, num};
use crate::model::{DataType, MAX_ITEMS, NodeKind, NodeSpec, Value, g, i, n};
use std::cmp::Ordering;
use std::f64::consts::{E, PI, TAU};

pub mod domain_deconstruct;

pub fn spec(kind: NodeKind) -> Option<&'static NodeSpec> {
    use NodeKind::*;
    match kind {
        Negate => {
            static SPEC: NodeSpec = NodeSpec {
                label: "符号反転",
                category: "数値",
                description: "値の符号を反転。",
                keywords: "negative negate",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Round => {
            static SPEC: NodeSpec = NodeSpec {
                label: "四捨五入",
                category: "数値",
                description: "最も近い整数。ちょうど半分はゼロから遠い側へ。",
                keywords: "round",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Floor => {
            static SPEC: NodeSpec = NodeSpec {
                label: "切り下げ",
                category: "数値",
                description: "負の無限大方向の整数。",
                keywords: "floor",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Ceiling => {
            static SPEC: NodeSpec = NodeSpec {
                label: "切り上げ",
                category: "数値",
                description: "正の無限大方向の整数。",
                keywords: "ceil ceiling",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Truncate => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ゼロ方向へ切り詰め",
                category: "数値",
                description: "小数部分を除去し、ゼロ方向へ切り詰める。",
                keywords: "truncate trunc fix integer part",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        RoundToMultiple => {
            static SPEC: NodeSpec = NodeSpec {
                label: "指定刻みへ丸め",
                category: "数値",
                description: "正の有限な刻みの最も近い倍数へ丸める。中間値はゼロから遠い側。刻みが表現精度より細かい場合は入力値を保持。",
                keywords: "round multiple quantize quantum snap",
                inputs: &[
                    n("x", "値", 0.0, -1e12, 1e12, 0.01),
                    n("step", "刻み", 1.0, 0.0, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Exponential => {
            static SPEC: NodeSpec = NodeSpec {
                label: "指数関数",
                category: "数値",
                description: "自然指数 e^x。",
                keywords: "exp exponential",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Sinh => {
            static SPEC: NodeSpec = NodeSpec {
                label: "双曲線正弦",
                category: "数値",
                description: "双曲線正弦。全実数で定義される奇関数で、単調増加します。周期はありません。",
                keywords: "sinh",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Cosh => {
            static SPEC: NodeSpec = NodeSpec {
                label: "双曲線余弦",
                category: "数値",
                description: "双曲線余弦。全実数で定義される偶関数で、x = 0 で最小値 1。周期はありません。",
                keywords: "cosh",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Tanh => {
            static SPEC: NodeSpec = NodeSpec {
                label: "双曲線正接",
                category: "数値",
                description: "双曲線正接。全実数で定義され、値域は (-1, 1)。±1 へ漸近します。周期はありません。",
                keywords: "tanh",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Degrees => {
            static SPEC: NodeSpec = NodeSpec {
                label: "度へ変換",
                category: "数値",
                description: "ラジアンを度に変換。",
                keywords: "degrees rad",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Radians => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ラジアンへ変換",
                category: "数値",
                description: "度をラジアンに変換。",
                keywords: "radians deg",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Asin => {
            static SPEC: NodeSpec = NodeSpec {
                label: "逆正弦",
                category: "数値",
                description: "[-1,1] の逆正弦の主値をラジアンで返します（[-π/2, π/2]）。",
                keywords: "asin arcsin",
                inputs: &[n("x", "値", 0.0, -1.0, 1.0, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Acos => {
            static SPEC: NodeSpec = NodeSpec {
                label: "逆余弦",
                category: "数値",
                description: "[-1,1] の逆余弦の主値をラジアンで返します（[0, π]）。",
                keywords: "acos arccos",
                inputs: &[n("x", "値", 0.0, -1.0, 1.0, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Atan => {
            static SPEC: NodeSpec = NodeSpec {
                label: "逆正接",
                category: "数値",
                description: "有限実数の逆正接の主値をラジアンで返します（(-π/2, π/2)）。",
                keywords: "atan arctan",
                inputs: &[n("x", "値", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        SinRadians => {
            static SPEC: NodeSpec = NodeSpec {
                label: "正弦 (rad)",
                category: "数値",
                description: "ラジアンの正弦。周期は 2π、値域は [-1,1]。旧 Sine 波形ノードはそのまま。",
                keywords: "sin sine radians",
                inputs: &[n("angle", "角度 (rad)", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        CosRadians => {
            static SPEC: NodeSpec = NodeSpec {
                label: "余弦 (rad)",
                category: "数値",
                description: "ラジアンの余弦。周期は 2π、値域は [-1,1]。",
                keywords: "cos cosine radians",
                inputs: &[n("angle", "角度 (rad)", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        TanRadians => {
            static SPEC: NodeSpec = NodeSpec {
                label: "正接 (rad)",
                category: "数値",
                description: "ラジアンの正接。周期は π。極の近傍では大きな有限値になりえます。",
                keywords: "tan tangent radians",
                inputs: &[n("angle", "角度 (rad)", 0.0, -1e12, 1e12, 0.01)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Atan2 => {
            static SPEC: NodeSpec = NodeSpec {
                label: "二引数逆正接",
                category: "数値",
                description: "Y, X から主値 [-π, π] の符号付きラジアンを返す。原点では未定義。",
                keywords: "atan2 angle",
                inputs: &[
                    n("y", "Y", 0.0, -1e12, 1e12, 0.01),
                    n("x", "X", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Root => {
            static SPEC: NodeSpec = NodeSpec {
                label: "n乗根",
                category: "数値",
                description: "正の整数 n の根。負数は奇数根のみ。",
                keywords: "root sqrt nth",
                inputs: &[
                    n("x", "値", 0.0, -1e12, 1e12, 0.01),
                    i("degree", "次数", 2.0, 1.0, 170.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Logarithm => {
            static SPEC: NodeSpec = NodeSpec {
                label: "対数",
                category: "数値",
                description: "底 > 0 かつ底 != 1。真数 > 0。",
                keywords: "log ln logarithm",
                inputs: &[
                    n("x", "真数", 1.0, -1e12, 1e12, 0.01),
                    n("base", "底", E, 0.0, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Factorial => {
            static SPEC: NodeSpec = NodeSpec {
                label: "階乗",
                category: "数値",
                description: "0! = 1。0〜170 の整数のみ。",
                keywords: "factorial",
                inputs: &[i("x", "整数", 5.0, 0.0, 170.0)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Clamp => {
            static SPEC: NodeSpec = NodeSpec {
                label: "範囲に収める",
                category: "数値",
                description: "最小と最大の間に値を収める。端点が逆順でも正しく処理します。",
                keywords: "clamp limit",
                inputs: &[
                    n("x", "値", 0.0, -1e12, 1e12, 0.01),
                    n("min", "最小", 0.0, -1e12, 1e12, 0.01),
                    n("max", "最大", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Summation => {
            static SPEC: NodeSpec = NodeSpec {
                label: "総和",
                category: "数値",
                description: "枝ごとに総和。空枝は 0。",
                keywords: "summation mass addition sum",
                inputs: &[g("values", "数値リスト", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Product => {
            static SPEC: NodeSpec = NodeSpec {
                label: "総積",
                category: "数値",
                description: "枝ごとに総積。空枝は 1。",
                keywords: "product mass multiplication",
                inputs: &[g("values", "数値リスト", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Average => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平均",
                category: "数値",
                description: "枝ごとに算術平均。空枝は空出力。",
                keywords: "average mean",
                inputs: &[g("values", "数値リスト", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Median => {
            static SPEC: NodeSpec = NodeSpec {
                label: "中央値",
                category: "数値",
                description: "枝ごとに中央値。偶数個は中央2値の平均、空枝は空出力。",
                keywords: "median statistics",
                inputs: &[g("values", "数値リスト", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Quartiles => {
            static SPEC: NodeSpec = NodeSpec {
                label: "四分位数",
                category: "数値",
                description: "枝ごとに最小・Q1・中央値・Q3・最大の5値 (Type 7)。空枝は空出力。",
                keywords: "quartile quartiles quantile statistics 四分位",
                inputs: &[g("values", "数値リスト", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Percentile => {
            static SPEC: NodeSpec = NodeSpec {
                label: "パーセンタイル",
                category: "数値",
                description: "枝ごとに0〜100の百分位数 (Type 7)。設定は枝の先頭値、空枝は空出力。",
                keywords: "percentile quantile statistics 百分位",
                inputs: &[
                    g("values", "数値リスト", DataType::Number),
                    n("percent", "百分位 (0〜100)", 50.0, 0.0, 100.0, 0.1),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Variance => {
            static SPEC: NodeSpec = NodeSpec {
                label: "分散 (母集団/標本)",
                category: "数値",
                description: "枝ごとに母分散 (N、既定) または不偏標本分散 (N-1、2要素以上)。",
                keywords: "variance statistics population sample unbiased",
                inputs: &[
                    g("values", "数値リスト", DataType::Number),
                    i("sample", "標本 (0/1)", 0., 0., 1.),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        StdDeviation => {
            static SPEC: NodeSpec = NodeSpec {
                label: "標準偏差 (母集団/標本)",
                category: "数値",
                description: "枝ごとに母標準偏差 (既定) または不偏標本分散の平方根。",
                keywords: "standard deviation statistics population sample",
                inputs: &[
                    g("values", "数値リスト", DataType::Number),
                    i("sample", "標本 (0/1)", 0., 0., 1.),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        GhRange => {
            static SPEC: NodeSpec = NodeSpec {
                label: "範囲 (分割数)",
                category: "数値",
                description: "分割数 N に対して N+1 個、両端を含む。旧範囲は変更しない。",
                keywords: "grasshopper range steps",
                inputs: &[
                    n("start", "始点", 0.0, -1e12, 1e12, 0.01),
                    n("end", "終点", 1.0, -1e12, 1e12, 0.01),
                    i("steps", "分割数", 10.0, 1.0, 512.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        ConstructDomain => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間を作る",
                category: "数値",
                description: "区間を始点・終点の 2 数値として返す。専用区間型ではない。",
                keywords: "construct domain interval",
                inputs: &[
                    n("start", "始点", 0.0, -1e12, 1e12, 0.01),
                    n("end", "終点", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        DomainEndpoint => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間の端点",
                category: "数値",
                description: "枝に 2 個の数値が必要。端点を一つ取り出す。",
                keywords: "deconstruct domain endpoint",
                inputs: &[
                    g("domain", "区間 [始点, 終点]", DataType::Number),
                    i("end", "0:始点 1:終点", 0.0, 0.0, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        DomainLength => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間長",
                category: "数値",
                description: "枝ごとの符号付き長さ (終点 − 始点)。",
                keywords: "domain length",
                inputs: &[g("domain", "区間 [始点, 終点]", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        EvaluateDomain => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間を評価",
                category: "数値",
                description: "2 数値の区間を各 t で線形評価。範囲外は外挿。",
                keywords: "evaluate domain lerp",
                inputs: &[
                    g("domain", "区間 [始点, 終点]", DataType::Number),
                    n("t", "t", 0.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        DivideDomain => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間分割",
                category: "数値",
                description: "N 個の小区間の端点を順に [a,b,b,c,...] で出力。",
                keywords: "divide domain",
                inputs: &[
                    g("domain", "区間 [始点, 終点]", DataType::Number),
                    i("steps", "分割数", 10.0, 1.0, 512.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        DomainIntersection => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間の共通部分",
                category: "数値",
                description: "端点を昇順化し共通部分を返す。交差なしは空。",
                keywords: "domain intersection",
                inputs: &[
                    g("domain", "区間 [始点, 終点]", DataType::Number),
                    g("other", "区間 B [始点, 終点]", DataType::Number),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        DomainUnion => {
            static SPEC: NodeSpec = NodeSpec {
                label: "区間を包む",
                category: "数値",
                description: "2 区間の全端点を包む最小区間。離れた区間の隙間も含む。",
                keywords: "domain union hull",
                inputs: &[
                    g("domain", "区間 [始点, 終点]", DataType::Number),
                    g("other", "区間 B [始点, 終点]", DataType::Number),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        GraphMapper => {
            static SPEC: NodeSpec = NodeSpec {
                label: "グラフマッパー",
                category: "数値",
                description: "0〜1 入力を 6 種の曲線に変換。ベジェの 2 制御点を設定。",
                keywords: "graph mapper bezier linear sine cosine gaussian exponential ease",
                inputs: &[
                    n("x", "入力 x", 0.5, 0., 1., 0.001),
                    i("mode", "種類 (0〜5)", 1.0, 0.0, 5.0),
                    n("x1", "制御点1 X", 0.25, 0., 1., 0.01),
                    n("y1", "制御点1 Y", 0.1, 0., 1., 0.01),
                    n("x2", "制御点2 X", 0.75, 0., 1., 0.01),
                    n("y2", "制御点2 Y", 0.9, 0., 1., 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolAnd => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 AND",
                category: "数値",
                description: "0 は偽、0 以外の有限数は真。A と B が両方真なら 1。",
                keywords: "and boolean logic true false nonzero 論理 積",
                inputs: &[
                    n("a", "A (0/非0)", 0.0, -1e12, 1e12, 1.0),
                    n("b", "B (0/非0)", 1.0, -1e12, 1e12, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolOr => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 OR",
                category: "数値",
                description: "0 は偽、0 以外の有限数は真。A または B が真なら 1。",
                keywords: "or boolean logic true false nonzero 論理 和",
                inputs: &[
                    n("a", "A (0/非0)", 0.0, -1e12, 1e12, 1.0),
                    n("b", "B (0/非0)", 1.0, -1e12, 1e12, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolXor => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 XOR",
                category: "数値",
                description: "0 は偽、0 以外の有限数は真。A と B の真偽が異なる場合に 1。",
                keywords: "xor boolean logic true false nonzero 論理 排他的論理和",
                inputs: &[
                    n("a", "A (0/非0)", 0.0, -1e12, 1e12, 1.0),
                    n("b", "B (0/非0)", 1.0, -1e12, 1e12, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolNot => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 NOT",
                category: "数値",
                description: "0 は 1、0 以外の有限数は 0 に反転。",
                keywords: "not boolean logic true false nonzero 論理 否定",
                inputs: &[n("x", "値 (0/非0)", 0.0, -1e12, 1e12, 1.0)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolNand => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 NAND",
                category: "数値",
                description: "AND の否定。A と B が両方真のとき 0、それ以外は 1。",
                keywords: "nand boolean logic not and nonzero 論理 否定積",
                inputs: &[
                    n("a", "A (0/非0)", 0.0, -1e12, 1e12, 1.0),
                    n("b", "B (0/非0)", 1.0, -1e12, 1e12, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolNor => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 NOR",
                category: "数値",
                description: "OR の否定。A と B が両方偽のとき 1、それ以外は 0。",
                keywords: "nor boolean logic not or nonzero 論理 否定和",
                inputs: &[
                    n("a", "A (0/非0)", 0.0, -1e12, 1e12, 1.0),
                    n("b", "B (0/非0)", 1.0, -1e12, 1e12, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BoolXnor => {
            static SPEC: NodeSpec = NodeSpec {
                label: "論理 XNOR",
                category: "数値",
                description: "A と B の真偽が同じなら 1、異なるなら 0。",
                keywords: "xnor equivalence boolean logic nonzero 論理 同値",
                inputs: &[
                    n("a", "A (0/非0)", 0.0, -1e12, 1e12, 1.0),
                    n("b", "B (0/非0)", 1.0, -1e12, 1e12, 1.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Equals => {
            static SPEC: NodeSpec = NodeSpec {
                label: "等しい",
                category: "数値",
                description: "数値または点の厳密な同型比較。異なる型は偽。",
                keywords: "equality equal",
                inputs: &[g("a", "A", DataType::Any), g("b", "B", DataType::Any)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        LargerThan => {
            static SPEC: NodeSpec = NodeSpec {
                label: "より大きい",
                category: "数値",
                description: "A > B。",
                keywords: "larger greater than",
                inputs: &[
                    n("a", "A", 0.0, -1e12, 1e12, 0.01),
                    n("b", "B", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        SmallerThan => {
            static SPEC: NodeSpec = NodeSpec {
                label: "より小さい",
                category: "数値",
                description: "A < B。",
                keywords: "smaller less than",
                inputs: &[
                    n("a", "A", 0.0, -1e12, 1e12, 0.01),
                    n("b", "B", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        SetContains => {
            static SPEC: NodeSpec = NodeSpec {
                label: "集合に含む",
                category: "データ",
                description: "枝 A に B の各値が存在するか、0/1 で返す。完全一致（許容誤差なし）。",
                keywords: "inclusion contains member",
                inputs: &[
                    g("list", "リスト", DataType::Any),
                    g("other", "リスト B", DataType::Any),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        SetUnion => {
            static SPEC: NodeSpec = NodeSpec {
                label: "集合の和",
                category: "データ",
                description: "重複を除いて A と B を結合。完全一致、初出順。",
                keywords: "set union",
                inputs: &[
                    g("list", "リスト", DataType::Any),
                    g("other", "リスト B", DataType::Any),
                ],
                output: DataType::Any,
            };
            Some(&SPEC)
        }
        SetIntersection => {
            static SPEC: NodeSpec = NodeSpec {
                label: "集合の積",
                category: "データ",
                description: "A と B に共通する値。完全一致、初出順。",
                keywords: "set intersection",
                inputs: &[
                    g("list", "リスト", DataType::Any),
                    g("other", "リスト B", DataType::Any),
                ],
                output: DataType::Any,
            };
            Some(&SPEC)
        }
        SetDifference => {
            static SPEC: NodeSpec = NodeSpec {
                label: "集合の差",
                category: "データ",
                description: "A にあり B にない値。完全一致、初出順。",
                keywords: "set difference",
                inputs: &[
                    g("list", "リスト", DataType::Any),
                    g("other", "リスト B", DataType::Any),
                ],
                output: DataType::Any,
            };
            Some(&SPEC)
        }
        CreateSet => {
            static SPEC: NodeSpec = NodeSpec {
                label: "集合を作る",
                category: "データ",
                description: "完全一致する値の重複を除いて初出順に返す。",
                keywords: "create set unique",
                inputs: &[g("list", "リスト", DataType::Any)],
                output: DataType::Any,
            };
            Some(&SPEC)
        }
        DuplicateDetection => {
            static SPEC: NodeSpec = NodeSpec {
                label: "重複を調べる",
                category: "データ",
                description: "完全一致する値の 2 回目以降の出現に 1 を返す。",
                keywords: "duplicate detection",
                inputs: &[g("list", "リスト", DataType::Any)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        ConstructVector => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル XYZ",
                category: "数値",
                description: "現行型の制約により XYZ を点型で輸送。ベクトルとして計算。",
                keywords: "construct vector xyz",
                inputs: &[
                    n("x", "X", 1.0, -1e12, 1e12, 0.01),
                    n("y", "Y", 0.0, -1e12, 1e12, 0.01),
                    n("z", "Z", 0.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorComponent => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル成分",
                category: "数値",
                description: "X/Y/Z の一つを取り出す。",
                keywords: "deconstruct vector component",
                inputs: &[
                    g("vector", "ベクトル (XYZ)", DataType::Point),
                    i("axis", "0:X 1:Y 2:Z", 0.0, 0.0, 2.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        UnitX => {
            static SPEC: NodeSpec = NodeSpec {
                label: "X 単位ベクトル",
                category: "数値",
                description: "指定した軸の単位ベクトルに倍率を掛ける。",
                keywords: "unit x",
                inputs: &[n("amplitude", "倍率", 1.0, -1e12, 1e12, 0.01)],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        UnitY => {
            static SPEC: NodeSpec = NodeSpec {
                label: "Y 単位ベクトル",
                category: "数値",
                description: "指定した軸の単位ベクトルに倍率を掛ける。",
                keywords: "unit y",
                inputs: &[n("amplitude", "倍率", 1.0, -1e12, 1e12, 0.01)],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        UnitZ => {
            static SPEC: NodeSpec = NodeSpec {
                label: "Z 単位ベクトル",
                category: "数値",
                description: "指定した軸の単位ベクトルに倍率を掛ける。",
                keywords: "unit z",
                inputs: &[n("amplitude", "倍率", 1.0, -1e12, 1e12, 0.01)],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorLength => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル長",
                category: "数値",
                description: "XYZ の長さ。",
                keywords: "vector length magnitude",
                inputs: &[g("vector", "ベクトル (XYZ)", DataType::Point)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        Unitize => {
            static SPEC: NodeSpec = NodeSpec {
                label: "単位化",
                category: "数値",
                description: "長さ 1 に正規化。ゼロはエラー。",
                keywords: "unitize normalize vector",
                inputs: &[g("vector", "ベクトル (XYZ)", DataType::Point)],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        ReverseVector => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル反転",
                category: "数値",
                description: "XYZ の各符号を反転。",
                keywords: "reverse vector",
                inputs: &[g("vector", "ベクトル (XYZ)", DataType::Point)],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        DotProduct => {
            static SPEC: NodeSpec = NodeSpec {
                label: "内積",
                category: "数値",
                description: "A · B。",
                keywords: "dot product",
                inputs: &[
                    g("a", "A (XYZ)", DataType::Point),
                    g("b", "B (XYZ)", DataType::Point),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        CrossProduct => {
            static SPEC: NodeSpec = NodeSpec {
                label: "外積",
                category: "数値",
                description: "右手系の A × B。",
                keywords: "cross product",
                inputs: &[
                    g("a", "A (XYZ)", DataType::Point),
                    g("b", "B (XYZ)", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorAngle => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル角度",
                category: "数値",
                description: "2 ベクトルのなす角をラジアンで返す。ゼロはエラー。",
                keywords: "vector angle",
                inputs: &[
                    g("a", "A (XYZ)", DataType::Point),
                    g("b", "B (XYZ)", DataType::Point),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        VectorAddition => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル加算",
                category: "数値",
                description: "A + B。",
                keywords: "vector addition",
                inputs: &[
                    g("a", "A (XYZ)", DataType::Point),
                    g("b", "B (XYZ)", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorSubtraction => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル減算",
                category: "数値",
                description: "A − B。",
                keywords: "vector subtraction",
                inputs: &[
                    g("a", "A (XYZ)", DataType::Point),
                    g("b", "B (XYZ)", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorProjection => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル投影",
                category: "数値",
                description: "A を B の方向へ直交投影。B がゼロならエラー。",
                keywords: "vector projection",
                inputs: &[
                    g("a", "A (XYZ)", DataType::Point),
                    g("b", "B (XYZ)", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorBetweenPoints => {
            static SPEC: NodeSpec = NodeSpec {
                label: "2点間ベクトル",
                category: "数値",
                description: "点 A から点 B への差分 B − A。単位化を 1 にすると長さ 1 にします（同じ点はエラー）。0 は従来の差分です。長さが必要な場合はベクトル長ノードを使用してください。",
                keywords: "vector between points vector 2pt unitize 2点間 単位化",
                inputs: &[
                    g("a", "点 A", DataType::Point),
                    g("b", "点 B", DataType::Point),
                    i("unitize", "単位化 (0/1)", 0., 0., 1.),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        RotateVector => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル回転",
                category: "数値",
                description: "右手系。軸の周りにラジアンで回転。",
                keywords: "rotate vector axis",
                inputs: &[
                    g("vector", "ベクトル (XYZ)", DataType::Point),
                    g("axis", "回転軸 (XYZ)", DataType::Point),
                    n("angle", "角度 (rad)", 0.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        ClosestPoint => {
            static SPEC: NodeSpec = NodeSpec {
                label: "最近点",
                category: "データ",
                description: "枝内の候補点から各検索点に最も近い点を返す。同距離は初出。",
                keywords: "closest point nearest",
                inputs: &[
                    g("candidates", "候補点リスト", DataType::Point),
                    g("queries", "検索点リスト", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PlaneProject => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面へ投影",
                category: "数値",
                description: "原点・X方向・Y方向で定義する平面に点を直交投影。",
                keywords: "point projection plane",
                inputs: &[
                    g("origin", "原点", DataType::Point),
                    g("axis_x", "X 方向 (XYZ)", DataType::Point),
                    g("axis_y", "Y 方向 (XYZ)", DataType::Point),
                    g("point", "点", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PlaneCoordinates => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面座標",
                category: "数値",
                description: "原点と直交化した X/Y 方向から点の局所座標 (u,v,w) を返す。",
                keywords: "plane coordinates change basis",
                inputs: &[
                    g("origin", "原点", DataType::Point),
                    g("axis_x", "X 方向 (XYZ)", DataType::Point),
                    g("axis_y", "Y 方向 (XYZ)", DataType::Point),
                    g("point", "点", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PlanePoint => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面上の点",
                category: "数値",
                description: "局所座標を世界座標へ変換。",
                keywords: "plane oriented point change basis",
                inputs: &[
                    g("origin", "原点", DataType::Point),
                    g("axis_x", "X 方向 (XYZ)", DataType::Point),
                    g("axis_y", "Y 方向 (XYZ)", DataType::Point),
                    g("point", "点", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PointInPlane => {
            static SPEC: NodeSpec = NodeSpec {
                label: "点が平面上か",
                category: "数値",
                description: "平面への符号付き距離の絶対値が許容差以下なら 1。",
                keywords: "point in plane",
                inputs: &[
                    g("origin", "原点", DataType::Point),
                    g("axis_x", "X 方向 (XYZ)", DataType::Point),
                    g("axis_y", "Y 方向 (XYZ)", DataType::Point),
                    g("point", "点", DataType::Point),
                    n("tolerance", "許容差", 0.000001, 0., 1e6, 0.000001),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        PlaneNormal3Pt => {
            static SPEC: NodeSpec = NodeSpec {
                label: "3点から平面法線",
                category: "数値",
                description: "3点を通る平面の右手系単位法線。共線点はエラー。",
                keywords: "plane three points normal",
                inputs: &[
                    g("a", "原点 A", DataType::Point),
                    g("b", "点 B", DataType::Point),
                    g("c", "点 C", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        RandomNormal => {
            static SPEC: NodeSpec = NodeSpec {
                label: "正規乱数",
                category: "数値",
                description: "Box-Muller 法。指定シードで再現。同一実装内の再現性。",
                keywords: "normal distribution random gaussian seed",
                inputs: &[
                    i("count", "個数", 10.0, 0.0, 512.0),
                    n("mean", "平均", 0.0, -1e12, 1e12, 0.01),
                    n("sigma", "標準偏差", 1., 0., 1e12, 0.01),
                    i("seed", "シード", 1.0, 0.0, 100000.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        VectorMultiply => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル倍率",
                category: "数値",
                description: "ベクトルに倍率を掛ける。",
                keywords: "vector multiply scale",
                inputs: &[
                    g("vector", "ベクトル (XYZ)", DataType::Point),
                    n("scale", "倍率", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorDivide => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル除算",
                category: "数値",
                description: "ベクトルを非ゼロの倍率で割る。",
                keywords: "vector divide",
                inputs: &[
                    g("vector", "ベクトル (XYZ)", DataType::Point),
                    n("scale", "除数", 1.0, -1e12, 1e12, 0.01),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        VectorAmplitude => {
            static SPEC: NodeSpec = NodeSpec {
                label: "ベクトル長を設定",
                category: "数値",
                description: "方向を保ち、指定した非負の長さにする。",
                keywords: "vector amplitude",
                inputs: &[
                    g("vector", "ベクトル (XYZ)", DataType::Point),
                    n("length", "長さ", 1.0, 0.0, 1e9, 0.1),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        Lerp => {
            static SPEC: NodeSpec = NodeSpec {
                label: "数値補間",
                category: "数値",
                description: "A から B へ補間。方式0は範囲外を外挿する線形補間。方式1〜3はEase In / Out / In-Outでtを0〜1に固定。",
                keywords: "lerp interpolate easing ease-in ease-out ease-in-out",
                inputs: &[
                    n("a", "A", 0.0, -1e12, 1e12, 0.01),
                    n("b", "B", 1.0, -1e12, 1e12, 0.01),
                    n("t", "t", 0.0, -1e12, 1e12, 0.01),
                    i("mode", "方式 (0:線形 1:In 2:Out 3:In-Out)", 0.0, 0.0, 3.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        SmoothStep => {
            static SPEC: NodeSpec = NodeSpec {
                label: "滑らかな補間",
                category: "数値",
                description: "x0〜x1をy0〜y1へ滑らかに補間。次数3/5/7を選択し、範囲外は対応する端点に固定。x0とx1は異なる値が必要。",
                keywords: "smoothstep smootherstep smootheststep interpolation",
                inputs: &[
                    n("t", "入力 X", 0.0, -1e12, 1e12, 0.01),
                    n("x0", "開始 X", 0.0, -1e12, 1e12, 0.01),
                    n("x1", "終了 X", 1.0, -1e12, 1e12, 0.01),
                    n("y0", "開始 Y", 0.0, -1e12, 1e12, 0.01),
                    n("y1", "終了 Y", 1.0, -1e12, 1e12, 0.01),
                    i("degree", "次数 (3/5/7)", 3.0, 3.0, 7.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        BezierValue => {
            static SPEC: NodeSpec = NodeSpec {
                label: "3次ベジェ補間",
                category: "数値",
                description: "4つの数値制御点を de Casteljau 法で評価。tは0〜1に固定し、端点はP0/P3に一致。制御点が単調なら出力も単調。",
                keywords: "bezier cubic interpolate",
                inputs: &[
                    n("a", "P0", 0.0, -1e12, 1e12, 0.01),
                    n("b", "P1", 1.0, -1e12, 1e12, 0.01),
                    n("c", "P2", 1.0, -1e12, 1e12, 0.01),
                    n("d", "P3", 0.0, -1e12, 1e12, 0.01),
                    n("t", "t", 0.5, 0.0, 1.0, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        NormalPdf => {
            static SPEC: NodeSpec = NodeSpec {
                label: "正規分布密度",
                category: "数値",
                description: "平均と正の標準偏差から確率密度を評価。",
                keywords: "normal distribution pdf gaussian",
                inputs: &[
                    n("x", "値", 0.0, -1e12, 1e12, 0.01),
                    n("mean", "平均", 0.0, -1e12, 1e12, 0.01),
                    n("sigma", "標準偏差", 1.0, 1e-12, 1e12, 0.01),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        MatrixAdd => {
            static SPEC: NodeSpec = NodeSpec {
                label: "行列加算",
                category: "数値",
                description: "同じ行数・列数の行列 A と B を要素ごとに加算。行優先の数値列。",
                keywords: "matrix add addition sum",
                inputs: &[
                    g("a", "行列 A", DataType::Number),
                    g("b", "行列 B", DataType::Number),
                    i("rows", "行数", 2.0, 1.0, 64.0),
                    i("cols", "列数", 2.0, 1.0, 64.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        MatrixDeterminant => {
            static SPEC: NodeSpec = NodeSpec {
                label: "行列式",
                category: "数値",
                description: "行優先の正方行列の行列式。ピボット付き消去法。",
                keywords: "matrix determinant det",
                inputs: &[
                    g("matrix", "行優先の数値列", DataType::Number),
                    i("size", "次数", 2.0, 1.0, 32.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        MatrixTranspose => {
            static SPEC: NodeSpec = NodeSpec {
                label: "行列転置",
                category: "数値",
                description: "枝に行優先の数値列、行数・列数を指定。転置した平坦な列。",
                keywords: "matrix transpose",
                inputs: &[
                    g("matrix", "行優先の数値列", DataType::Number),
                    i("rows", "行数", 2.0, 1.0, 64.0),
                    i("cols", "列数", 2.0, 1.0, 64.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        MatrixMultiply => {
            static SPEC: NodeSpec = NodeSpec {
                label: "行列積",
                category: "数値",
                description: "A(m×k) と B(k×n) の積。行優先の数値列で入出力。",
                keywords: "matrix multiply product",
                inputs: &[
                    g("a", "行列 A", DataType::Number),
                    g("b", "行列 B", DataType::Number),
                    i("rows", "m", 2.0, 1.0, 64.0),
                    i("inner", "k", 2.0, 1.0, 64.0),
                    i("cols", "n", 2.0, 1.0, 64.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        MatrixInverse => {
            static SPEC: NodeSpec = NodeSpec {
                label: "逆行列",
                category: "数値",
                description: "行優先の正方行列。ピボット付きガウス・ジョルダン法。",
                keywords: "matrix inverse invert",
                inputs: &[
                    g("matrix", "行優先の数値列", DataType::Number),
                    i("size", "次数", 2.0, 1.0, 32.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        LinearSolve => {
            static SPEC: NodeSpec = NodeSpec {
                label: "連立一次方程式",
                category: "数値",
                description: "Ax=b をピボット付き消去で解く。A は行優先の正方行列。",
                keywords: "linear solve equation matrix",
                inputs: &[
                    g("matrix", "行優先の数値列", DataType::Number),
                    g("rhs", "右辺 b", DataType::Number),
                    i("size", "次数", 2.0, 1.0, 32.0),
                ],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        FourierMagnitude => {
            static SPEC: NodeSpec = NodeSpec {
                label: "離散フーリエ振幅",
                category: "数値",
                description: "枝の実数列から DFT の絶対値を返す。512 点以下。正規化なし。",
                keywords: "dft fourier spectrum magnitude",
                inputs: &[g("values", "実数のリスト", DataType::Number)],
                output: DataType::Number,
            };
            Some(&SPEC)
        }
        PlaneIntersectionPoint => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面交線上の点",
                category: "数値",
                description: "2つの平面の交線で原点に最も近い点。各平面は点と法線で指定。平行・一致はエラー。",
                keywords: "plane intersection point",
                inputs: &[
                    g("a", "平面 A の点", DataType::Point),
                    g("na", "平面 A の法線", DataType::Point),
                    g("b", "平面 B の点", DataType::Point),
                    g("nb", "平面 B の法線", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PlaneIntersectionDirection => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面交線方向",
                category: "数値",
                description: "2平面の法線の外積を単位化。平行・一致はエラー。",
                keywords: "plane intersection direction",
                inputs: &[
                    g("na", "平面 A の法線", DataType::Point),
                    g("nb", "平面 B の法線", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PlaneRotateAxis => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面の回転軸成分",
                category: "数値",
                description: "原点とX/Y方向で平面を作り、Z周りに回転したXまたはY軸を返す。",
                keywords: "rotate plane axis",
                inputs: &[
                    g("origin", "原点", DataType::Point),
                    g("axis_x", "X 方向", DataType::Point),
                    g("axis_y", "Y 方向", DataType::Point),
                    n("angle", "角度 (rad)", 0.0, -1e12, 1e12, 0.01),
                    i("axis", "0:X 1:Y", 0.0, 0.0, 1.0),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        PlaneAlignAxis => {
            static SPEC: NodeSpec = NodeSpec {
                label: "平面の軸合わせ",
                category: "数値",
                description: "ガイドを平面内へ投影し単位化した新X軸。垂直ガイドはエラー。",
                keywords: "align plane vector",
                inputs: &[
                    g("origin", "原点", DataType::Point),
                    g("axis_x", "X 方向", DataType::Point),
                    g("axis_y", "Y 方向", DataType::Point),
                    g("guide", "ガイド方向", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        WorldPlaneAxis => {
            static SPEC: NodeSpec = NodeSpec {
                label: "世界平面の軸",
                category: "数値",
                description: "XY/XZ/YZ の右手系 X/Y/Z 軸の一つを返す。",
                keywords: "xy xz yz plane axis",
                inputs: &[
                    i("plane", "0:XY 1:XZ 2:YZ", 0.0, 0.0, 2.0),
                    i("axis", "0:X 1:Y 2:Z", 0.0, 0.0, 2.0),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        ChangeBasis => {
            static SPEC: NodeSpec = NodeSpec {
                label: "基底変換",
                category: "数値",
                description: "A平面の局所座標を B平面の局所座標へ変換。",
                keywords: "change basis coordinate transform",
                inputs: &[
                    g("origin_a", "A原点", DataType::Point),
                    g("x_a", "A X方向", DataType::Point),
                    g("y_a", "A Y方向", DataType::Point),
                    g("origin_b", "B原点", DataType::Point),
                    g("x_b", "B X方向", DataType::Point),
                    g("y_b", "B Y方向", DataType::Point),
                    g("point", "点", DataType::Point),
                ],
                output: DataType::Point,
            };
            Some(&SPEC)
        }
        _ => None,
    }
}

pub fn is_list_kind(kind: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        kind,
        Summation
            | Product
            | Average
            | Median
            | Quartiles
            | Percentile
            | Variance
            | StdDeviation
            | DomainEndpoint
            | DomainLength
            | EvaluateDomain
            | DivideDomain
            | DomainIntersection
            | DomainUnion
            | SetContains
            | SetUnion
            | SetIntersection
            | SetDifference
            | CreateSet
            | DuplicateDetection
            | ClosestPoint
            | MatrixAdd
            | MatrixDeterminant
            | MatrixTranspose
            | MatrixMultiply
            | MatrixInverse
            | LinearSolve
            | FourierMagnitude
    )
}

pub fn accepts_empty_second(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::SetUnion
            | NodeKind::SetIntersection
            | NodeKind::SetDifference
            | NodeKind::SetContains
    )
}

fn scalar(x: f64) -> Result<Vec<Value>, String> {
    if x.is_finite() {
        Ok(vec![Value::Number(x)])
    } else {
        Err("計算結果が有限ではありません。".into())
    }
}
fn point(p: [f64; 3]) -> Result<Vec<Value>, String> {
    if crate::engine::finite_point(p) {
        Ok(vec![Value::Point(p)])
    } else {
        Err("座標が有限または許容範囲内ではありません。".into())
    }
}
fn xyz(a: &[&Value], index: usize) -> Result<[f64; 3], String> {
    match a.get(index).copied() {
        Some(Value::Point(p)) if crate::engine::finite_point(*p) => Ok(*p),
        _ => Err("有効な XYZ を接続してください。".into()),
    }
}
fn plus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(v: [f64; 3], k: f64) -> [f64; 3] {
    v.map(|x| x * k)
}
use crate::engine::{cross, dot, sub};
fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
// Public vector nodes use coordinates bounded by 1e9; the angle helper rescales
// internal directions below 2^257. Both keep these products and residual sums
// finite. Recover low product bits before compensated summation so large
// cancelling terms do not erase a representable small dot/determinant.
// Ordinary floating-point underflow remains; this is not exact arithmetic.
fn compensated_dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    let products = [a[0] * b[0], a[1] * b[1], a[2] * b[2]];
    let result = stable_sum(&[
        products[0],
        products[1],
        products[2],
        a[0].mul_add(b[0], -products[0]),
        a[1].mul_add(b[1], -products[1]),
        a[2].mul_add(b[2], -products[2]),
    ]);
    preserve_zero_sign(result, products[0] + products[1] + products[2])
}
fn difference_of_products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let (p, q) = (a * b, c * d);
    let result = stable_sum(&[p, -q, a.mul_add(b, -p), -c.mul_add(d, -q)]);
    preserve_zero_sign(result, p - q)
}
fn compensated_cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        difference_of_products(a[1], b[2], a[2], b[1]),
        difference_of_products(a[2], b[0], a[0], b[2]),
        difference_of_products(a[0], b[1], a[1], b[0]),
    ]
}
fn preserve_zero_sign(result: f64, original: f64) -> f64 {
    if result == 0.0 && original == 0.0 {
        original
    } else {
        result
    }
}
fn angle_cross_norm(v: [f64; 3]) -> f64 {
    // angle_direction bounds the cross product well below overflow. Normalize
    // its largest component before squaring; the square sum is then in [1, 3].
    // Unlike platform hypot, this also keeps a one-component norm exact.
    let m = v.iter().fold(0.0_f64, |a, b| a.max(b.abs()));
    if m == 0.0 {
        return 0.0;
    }
    let [x, y, z] = v.map(|component| component / m);
    m * (x * x + y * y + z * z).sqrt()
}
fn angle_direction(v: [f64; 3]) -> Result<[f64; 3], String> {
    let m = v.iter().fold(0.0_f64, |a, b| a.max(b.abs()));
    if m == 0.0 || !m.is_finite() {
        return Err("ゼロまたは無効なベクトルです。".into());
    }
    // Inputs have passed xyz's 1e9 bound. Lifting by 2^512 makes even the least
    // subnormal component normal without overflowing the largest component.
    // The second exact power-of-two scale puts the largest in [2^256, 2^257).
    // Retaining this headroom prevents rounding away tiny direction differences
    // while products, compensated sums and cross-product norms remain finite.
    const LIFT: f64 = f64::from_bits((1023_u64 + 512) << 52);
    let lifted_max = m * LIFT;
    let exponent = ((lifted_max.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    let adjust = f64::from_bits(((1023 + 256 - exponent) as u64) << 52);
    Ok(v.map(|x| (x * LIFT) * adjust))
}
fn unit(v: [f64; 3]) -> Result<[f64; 3], String> {
    // Scaling first prevents a reciprocal overflow for subnormal inputs.
    let m = v.iter().fold(0.0_f64, |a, b| a.max(b.abs()));
    if m == 0.0 || !m.is_finite() {
        return Err("ゼロまたは無効なベクトルです。".into());
    }
    let w = v.map(|x| x / m);
    Ok(w.map(|x| x / norm(w)))
}
// Both plane intersection outputs use the same axis and angular rejection.
// n and m have been scaled by exact powers of two by angle_direction.
// |n x m| / |n| is the component of m along (axis x unit(n)), so
// computing it without another nearly cancelling dot preserves shallow angles.
fn plane_intersection_axis(n: [f64; 3], m: [f64; 3]) -> Result<([f64; 3], f64), String> {
    let d = compensated_cross(n, m);
    let transverse = norm(d) / norm(n);
    if transverse / norm(m) <= 1e-12 {
        return Err("平面が平行または一致しています。".into());
    }
    Ok((unit(d)?, transverse))
}
fn rotate(v: [f64; 3], axis: [f64; 3], radians: f64) -> Result<[f64; 3], String> {
    let u = unit(axis)?;
    let (s, c) = radians.sin_cos();
    Ok(plus(
        plus(scale(v, c), scale(cross(u, v), s)),
        scale(u, dot(u, v) * (1.0 - c)),
    ))
}
#[derive(Clone, Copy)]
struct Frame {
    origin: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
    z: [f64; 3],
}
impl Frame {
    fn new(origin: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Result<Self, String> {
        let x = unit(x)?;
        let guide = unit(y)?;
        let normal = cross(x, guide);
        if norm(normal) <= 1e-12 {
            return Err("平面の軸が平行です。".into());
        }
        let z = unit(normal)?;
        let y = unit(cross(z, x))?;
        Ok(Self { origin, x, y, z })
    }
    fn local(self, p: [f64; 3]) -> [f64; 3] {
        let d = sub(p, self.origin);
        [dot(d, self.x), dot(d, self.y), dot(d, self.z)]
    }
    fn world(self, p: [f64; 3]) -> [f64; 3] {
        plus(
            self.origin,
            plus(
                plus(scale(self.x, p[0]), scale(self.y, p[1])),
                scale(self.z, p[2]),
            ),
        )
    }
}
/// Fast path for one-output point transforms with a shared frame per branch.
/// Other matching modes, varying frames, small batches and invalid inputs use
/// the existing item evaluator, preserving its error order and numeric rules.
pub(crate) fn try_point_frame_batch(
    kind: NodeKind,
    lists: &[&[Value]],
    mode: crate::data_tree::MatchMode,
    remaining_items: usize,
    remaining_weight: usize,
    stop: &dyn Fn() -> bool,
) -> Option<Result<Vec<Value>, String>> {
    use NodeKind::*;
    let frame_count = match kind {
        PlaneProject | PlaneCoordinates | PlanePoint => 3,
        ChangeBasis => 6,
        _ => return None,
    };
    if mode != crate::data_tree::MatchMode::Longest || lists.len() != frame_count + 1 {
        return None;
    }
    let (points, frames) = lists.split_last()?;
    let count = points.len();
    if count < 64
        || count > remaining_items.min(MAX_ITEMS).min(remaining_weight)
        || frames.iter().any(|list| list.len() != 1)
    {
        return None;
    }
    if let Err(error) = cancelled(stop) {
        return Some(Err(error));
    }

    let mut fixed = [[0.; 3]; 6];
    for (slot, list) in fixed.iter_mut().zip(frames) {
        match list.first()? {
            Value::Point(p) if crate::engine::finite_point(*p) => *slot = *p,
            _ => return None,
        }
    }
    let from = Frame::new(fixed[0], fixed[1], fixed[2]).ok()?;
    let to = if kind == ChangeBasis {
        Some(Frame::new(fixed[3], fixed[4], fixed[5]).ok()?)
    } else {
        None
    };

    let mut out = Vec::with_capacity(count);
    for value in *points {
        if let Err(error) = cancelled(stop) {
            return Some(Err(error));
        }
        let p = match value {
            Value::Point(p) if crate::engine::finite_point(*p) => *p,
            _ => return None,
        };
        // Preserve the scalar operation order. In particular do not combine
        // affine matrices, use a reciprocal approximation or contract FMAs.
        let result = match kind {
            PlaneProject => {
                let local = from.local(p);
                from.world([local[0], local[1], 0.0])
            }
            PlaneCoordinates => from.local(p),
            PlanePoint => from.world(p),
            ChangeBasis => to?.local(from.world(p)),
            _ => return None,
        };
        if !crate::engine::finite_point(result) {
            return None;
        }
        out.push(Value::Point(result));
    }
    Some(Ok(out))
}

/// Shared exact affine interpolation for math nodes and the sandboxed script API.
/// The fixed-point product accumulator rounds once, including extrapolation.
pub(crate) fn lerp(a: f64, b: f64, t: f64) -> f64 {
    crate::number_interpolation::lerp(a, b, t)
}

/// Read an appended optional scalar input while retaining the old node contract.
fn optional_number(a: &[&Value], index: usize, default: f64) -> Result<f64, String> {
    match a.get(index) {
        Some(value) => value.number(),
        None => Ok(default),
    }
}

/// Convert an input in a directed finite interval to [0, 1] without overflowing
/// when the endpoints have opposite signs near f64::MAX.
fn normalized_parameter(x: f64, x0: f64, x1: f64) -> Result<f64, String> {
    if !x.is_finite() || !x0.is_finite() || !x1.is_finite() {
        return Err("補間の入力と区間端点は有限値にしてください。".into());
    }
    if x0 == x1 {
        return Err("開始 X と終了 X は異なる値にしてください。".into());
    }
    if x0 < x1 {
        if x <= x0 {
            return Ok(0.0);
        }
        if x >= x1 {
            return Ok(1.0);
        }
    } else {
        if x >= x0 {
            return Ok(0.0);
        }
        if x <= x1 {
            return Ok(1.0);
        }
    }

    let scale = x0.abs().max(x1.abs());
    let start = x0 / scale;
    let end = x1 / scale;
    let value = x / scale;
    let t = (value - start) / (end - start);
    if t.is_finite() {
        Ok(t.clamp(0.0, 1.0))
    } else {
        Err("補間パラメータを有限値で表現できません。".into())
    }
}

/// S3, S5 and S7 smoothstep polynomials. Mirroring the upper half avoids
/// cancellation near one and makes both endpoints exact.
fn smoothstep_unit(t: f64, degree: u32) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    let mirrored = t > 0.5;
    let u = if mirrored { 1.0 - t } else { t };
    let value = match degree {
        3 => u * u * (3.0 - 2.0 * u),
        5 => u * u * u * (u * (6.0 * u - 15.0) + 10.0),
        7 => {
            let u2 = u * u;
            u2 * u2 * (35.0 + u * (-84.0 + u * (70.0 - 20.0 * u)))
        }
        _ => unreachable!("smoothstep degree is validated by the node"),
    };
    if mirrored { 1.0 - value } else { value }
}

/// Animation-style scalar progression. Linear mode deliberately keeps its
/// unbounded parameter; easing modes are normalized and clamped.
fn easing_parameter(t: f64, mode: f64) -> Result<f64, String> {
    if !t.is_finite() {
        return Err("補間パラメータは有限値にしてください。".into());
    }
    if !mode.is_finite() || mode.fract() != 0.0 {
        return Err("補間方式は整数の0〜3を指定してください。".into());
    }
    match mode as i32 {
        0 => Ok(t),
        1 => {
            let t = t.clamp(0.0, 1.0);
            Ok(t * t)
        }
        2 => {
            let t = t.clamp(0.0, 1.0);
            let u = 1.0 - t;
            Ok(1.0 - u * u)
        }
        3 => Ok(smoothstep_unit(t, 3)),
        _ => Err("補間方式は0:線形、1:Ease In、2:Ease Out、3:Ease In-Outです。".into()),
    }
}

fn cubic(t: f64, a: f64, b: f64) -> f64 {
    let s = 1.0 - t;
    3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t
}
/// Normalized independent mapper; cubic Bezier solves x(t)=x, not y(x) via naive t=x.
pub fn mapper(x: f64, mode: usize, controls: [f64; 4]) -> Result<f64, String> {
    let [x1, y1, x2, y2] = controls;
    if !(0.0..=1.0).contains(&x) || !controls.iter().all(|p| (0.0..=1.0).contains(p)) {
        return Err("マッパーの入力と制御点は 0〜1 にしてください。".into());
    }
    match mode {
        0 => Ok(x),
        1 => {
            if x1 > x2 {
                return Err("ベジェ制御点 X1 は X2 以下にしてください。".into());
            }
            if x == 0.0 || x == 1.0 {
                return Ok(x);
            }
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..48 {
                let mid = (lo + hi) * 0.5;
                if cubic(mid, x1, x2) < x {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            Ok(cubic((lo + hi) * 0.5, y1, y2))
        }
        2 => Ok((PI * x).sin()),
        3 => Ok((1.0 - (PI * x).cos()) * 0.5),
        4 => Ok((-0.5 * ((x - 0.5) / 0.18).powi(2)).exp()),
        5 => Ok((4.0 * x).exp_m1() / 4.0_f64.exp_m1()),
        _ => Err("未対応のグラフです。".into()),
    }
}
fn flag(x: bool) -> f64 {
    if x { 1.0 } else { 0.0 }
}
/// Strict boolean setting: only 0 and 1 are accepted.
fn bool_value(x: f64) -> Result<bool, String> {
    if x == 0.0 {
        Ok(false)
    } else if x == 1.0 {
        Ok(true)
    } else {
        Err("論理値は 0 または 1 です。".into())
    }
}

/// Match ParamBoolean: zero (including negative zero) is false; every finite
/// nonzero number is true. The numeric accessor rejects NaN and infinities.
fn logical_value(x: f64) -> bool {
    x != 0.0
}
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Key {
    Number(u64),
    Point([u64; 3]),
}
fn bits(x: f64) -> Result<u64, String> {
    if !x.is_finite() {
        Err("有限値のみ比較できます。".into())
    } else {
        Ok(if x == 0.0 { 0 } else { x.to_bits() })
    }
}
fn key(value: &Value) -> Result<Key, String> {
    match value {
        Value::Number(x) => Ok(Key::Number(bits(*x)?)),
        Value::Point(p) => Ok(Key::Point([bits(p[0])?, bits(p[1])?, bits(p[2])?])),
        _ => Err("比較・集合は数値と点のみ対応します。".into()),
    }
}
fn values(a: Vec<f64>) -> Result<Vec<Value>, String> {
    if a.len() > MAX_ITEMS || a.iter().any(|v| !v.is_finite()) {
        return Err("生成した数値が有限でないか、個数が上限を超えています。".into());
    }
    Ok(a.into_iter().map(Value::Number).collect())
}
fn domain(a: &[Value]) -> Result<(f64, f64), String> {
    if let [a, b] = a {
        Ok((a.number()?, b.number()?))
    } else {
        Err("区間は枝ごとにちょうど 2 数値が必要です。".into())
    }
}
fn stable_sum(a: &[f64]) -> f64 {
    let (mut s, mut c) = (0.0_f64, 0.0_f64);
    for &x in a {
        let t = s + x;
        c += if s.abs() >= x.abs() {
            (s - t) + x
        } else {
            (x - t) + s
        };
        s = t;
    }
    s + c
}

/// A positive finite nonzero float as mantissa in [1, 2) times 2^exponent.
/// Normalizing subnormals with an exact power of two avoids reciprocal overflow.
pub(crate) fn binary_parts(value: f64) -> (f64, i64) {
    let (value, correction) = if value < f64::MIN_POSITIVE {
        (value * 4_503_599_627_370_496.0, -52)
    } else {
        (value, 0)
    };
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i64 - 1023 + correction;
    let mantissa = f64::from_bits((bits & ((1_u64 << 52) - 1)) | (1023_u64 << 52));
    (mantissa, exponent)
}

/// Multiplication keeps its exponent separately, so a finite final answer is not
/// lost to intermediate overflow/underflow. Ordinary mantissa rounding remains.
/// Subnormal final values are supported; rounding a nonzero product to zero is an error.
fn stable_product(data: &[f64], stop: &dyn Fn() -> bool) -> Result<f64, String> {
    let mut negative = false;
    let mut has_zero = false;
    for &value in data {
        cancelled(stop)?;
        negative ^= value.is_sign_negative();
        has_zero |= value == 0.0;
    }
    if has_zero {
        return Ok(if negative { -0.0 } else { 0.0 });
    }
    let mut mantissa = 1.0;
    let mut exponent = 0_i64;
    for &value in data {
        cancelled(stop)?;
        let (m, e) = binary_parts(value.abs());
        mantissa *= m;
        exponent = exponent
            .checked_add(e)
            .ok_or("総積の指数が上限を超えました。")?;
        if mantissa >= 2.0 {
            mantissa *= 0.5;
            exponent = exponent
                .checked_add(1)
                .ok_or("総積の指数が上限を超えました。")?;
        }
    }
    if exponent > 1023 {
        return Err("総積が桁あふれしました。".into());
    }
    if exponent < -1075 {
        return Err("総積が小さすぎて、非ゼロの数値として表せません。".into());
    }
    let magnitude = if exponent >= -1022 {
        mantissa * f64::from_bits(((exponent + 1023) as u64) << 52)
    } else {
        // The first multiplication is exact and normal. Only the final scaling
        // rounds to a subnormal, including ties at half the smallest subnormal.
        (mantissa * f64::MIN_POSITIVE) * f64::from_bits(((exponent + 2045) as u64) << 52)
    };
    if !magnitude.is_finite() {
        return Err("総積が桁あふれしました。".into());
    }
    if magnitude == 0.0 {
        return Err("総積が小さすぎて、非ゼロの数値として表せません。".into());
    }
    Ok(if negative { -magnitude } else { magnitude })
}

/// Return (normalized variance, scale). Center before scaling so a large
/// shared offset cannot erase a small but representable spread. The midpoint
/// avoids overflow for opposite extrema. A binary scale avoids introducing
/// rounding from division by an arbitrary spread.
fn scaled_second_moment(
    data: &mut [f64],
    divisor: usize,
    stop: &dyn Fn() -> bool,
) -> Result<(f64, f64), String> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &value in data.iter() {
        cancelled(stop)?;
        lo = lo.min(value);
        hi = hi.max(value);
    }
    if lo == hi {
        return Ok((0.0, 1.0));
    }
    let center = lo * 0.5 + hi * 0.5;
    let mut spread = 0.0_f64;
    for value in data.iter_mut() {
        cancelled(stop)?;
        *value -= center;
        spread = spread.max(value.abs());
    }
    if spread == 0.0 {
        return Ok((0.0, 1.0));
    }
    // For subnormal spreads, MIN_POSITIVE still keeps the normalized
    // nonzero deviations large enough for their squares to be representable.
    let scale = if spread < f64::MIN_POSITIVE {
        f64::MIN_POSITIVE
    } else {
        f64::from_bits(spread.to_bits() & 0x7ff0_0000_0000_0000)
    };
    for value in data.iter_mut() {
        cancelled(stop)?;
        *value /= scale;
    }
    let mean = stable_sum(data) / data.len() as f64;
    for value in data.iter_mut() {
        cancelled(stop)?;
        *value = (*value - mean).powi(2);
    }
    Ok((stable_sum(data) / divisor as f64, scale))
}

// A matrix is transported as a row-major numeric list; dimensions are explicit.
fn dim(lists: &[&[Value]], index: usize, limit: usize) -> Result<usize, String> {
    let n = lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or("行列の次元がありません。")?
        .number()?;
    if n.fract() != 0.0 || n < 1.0 || n > limit as f64 {
        return Err("行列の次元が範囲外です。".into());
    }
    Ok(n as usize)
}
fn numeric_list(list: &[Value]) -> Result<Vec<f64>, String> {
    list.iter().map(Value::number).collect()
}
fn matrix_shape(data: &[f64], rows: usize, cols: usize) -> Result<(), String> {
    if data.len() != rows * cols {
        Err("行列の要素数と次元が一致しません。".into())
    } else {
        Ok(())
    }
}
// Split a finite, positive nonzero magnitude into [1, 2) * 2^exponent,
// including subnormals. Keep the determinant product in this representation
// to avoid premature overflow/underflow when large and small pivots cancel.
fn determinant_parts(mut magnitude: f64) -> (f64, i32) {
    let mut shift = 0;
    if magnitude < f64::MIN_POSITIVE {
        magnitude *= (1_u64 << 52) as f64;
        shift = 52;
    }
    let bits = magnitude.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023 - shift;
    let fraction = f64::from_bits((bits & ((1_u64 << 52) - 1)) | (1023_u64 << 52));
    (fraction, exponent)
}

// Only normal powers of two are needed here; subnormal results are rounded
// once, in the final multiplication.
fn determinant_power(exponent: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&exponent));
    f64::from_bits(((exponent + 1023) as u64) << 52)
}

/// Partial-pivot elimination without the inverse/solve pivot tolerance.
/// A computed zero pivot gives zero, while a nonrepresentable nonzero
/// determinant or an unsafe intermediate produces an explicit error.
/// This is an approximate f64 determinant, not an exact rank oracle.
fn matrix_determinant(
    mut a: Vec<f64>,
    size: usize,
    stop: &dyn Fn() -> bool,
) -> Result<f64, String> {
    matrix_shape(&a, size, size)?;
    let mut exponent = 0;
    let mut fraction = 1.0;
    let mut negative = false;
    for row in a.chunks_exact_mut(size) {
        cancelled(stop)?;
        let largest = row.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
        if largest == 0.0 {
            return Ok(0.0);
        }
        // Exact power-of-two rescaling bounds ordinary rows. If it would
        // discard a nonzero entry or its low bits, keep that row unchanged.
        let row_exponent = determinant_parts(largest).1.max(-1022);
        let scale = determinant_power(row_exponent);
        if row.iter().all(|&x| (x / scale) * scale == x) {
            for x in row {
                *x /= scale;
            }
            exponent += row_exponent;
        }
    }
    for k in 0..size {
        cancelled(stop)?;
        let mut pivot = k;
        for row in k + 1..size {
            if a[row * size + k].abs() > a[pivot * size + k].abs() {
                pivot = row;
            }
        }
        if a[pivot * size + k] == 0.0 {
            return Ok(0.0);
        }
        if pivot != k {
            for col in k..size {
                a.swap(k * size + col, pivot * size + col);
            }
            negative = !negative;
        }
        let diagonal = a[k * size + k];
        negative ^= diagonal.is_sign_negative();
        let (part, power) = determinant_parts(diagonal.abs());
        fraction *= part;
        exponent += power;
        if fraction >= 2.0 {
            fraction *= 0.5;
            exponent += 1;
        }
        for row in k + 1..size {
            cancelled(stop)?;
            let entry = a[row * size + k];
            let factor = entry / diagonal;
            if factor == 0.0 && entry != 0.0 {
                return Err("行列式の消去係数が表現範囲外です。".into());
            }
            for col in k + 1..size {
                let index = row * size + col;
                a[index] = (-factor).mul_add(a[k * size + col], a[index]);
                if !a[index].is_finite() {
                    return Err("行列式の途中計算が有限ではありません。".into());
                }
            }
        }
    }
    if !(-1075..=1023).contains(&exponent) {
        return Err("行列式が数値の表現範囲外です。".into());
    }
    let result = if exponent < -1022 {
        (fraction * f64::MIN_POSITIVE) * determinant_power(exponent + 1022)
    } else {
        fraction * determinant_power(exponent)
    };
    if !result.is_finite() || result == 0.0 {
        return Err("非ゼロの行列式が数値の表現範囲外です。".into());
    }
    Ok(if negative { -result } else { result })
}

/// Scaled partial-pivot Gauss-Jordan elimination on an augmented system.
/// Returns the right block in row-major order. Rejects numerically tiny pivots.
/// Large rows are normalized before elimination to avoid overflowing subtraction
/// in otherwise well-conditioned systems. Small rows are not scaled up: doing so
/// can overflow a right-hand side whose final solution is still representable.
/// This is finite-precision arithmetic, not universal overflow immunity.
fn eliminate(
    a: &[f64],
    rhs: &[f64],
    size: usize,
    cols: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    matrix_shape(a, size, size)?;
    matrix_shape(rhs, size, cols)?;
    let w = size + cols;
    let mut aug = vec![0.0; size * w];
    let mut scales = vec![0.0; size];
    for i in 0..size {
        cancelled(stop)?;
        let scale = a[i * size..(i + 1) * size]
            .iter()
            .fold(0.0_f64, |scale, value| scale.max(value.abs()));
        if scale == 0.0 {
            return Err("行列が特異です。".into());
        }
        let proposed = scale.max(1.0);
        // A nonzero subnormal quotient can still lose significant precision,
        // e.g. 1e-15 / 1e308 rounding to 1e-323. Keep the original row when a
        // division/multiplication round-trip loses meaningful relative precision.
        // This local range check is not a condition estimate for the whole solve.
        let safe_to_normalize = a[i * size..(i + 1) * size]
            .iter()
            .chain(&rhs[i * cols..(i + 1) * cols])
            .all(|value| {
                if *value == 0.0 {
                    return true;
                }
                let restored = (*value / proposed) * proposed;
                restored.is_finite() && ((restored - *value) / *value).abs() <= 16.0 * f64::EPSILON
            });
        let normalizer = if safe_to_normalize { proposed } else { 1.0 };
        scales[i] = scale / normalizer;
        for j in 0..size {
            aug[i * w + j] = a[i * size + j] / normalizer;
        }
        for j in 0..cols {
            aug[i * w + size + j] = rhs[i * cols + j] / normalizer;
        }
    }
    for k in 0..size {
        cancelled(stop)?;
        let mut pivot = k;
        for i in k + 1..size {
            if aug[i * w + k].abs() / scales[i] > aug[pivot * w + k].abs() / scales[pivot] {
                pivot = i;
            }
        }
        // Use actual post-normalization scales, retaining the relative threshold
        // for small rows without comparing large rows against obsolete maxima.
        if aug[pivot * w + k].abs() / scales[pivot] <= 1e-12 {
            return Err("行列が特異、または数値的に不安定です。".into());
        }
        if pivot != k {
            for j in 0..w {
                aug.swap(k * w + j, pivot * w + j);
            }
            scales.swap(k, pivot);
        }
        let d = aug[k * w + k];
        for j in 0..w {
            aug[k * w + j] /= d;
        }
        for i in 0..size {
            if i == k {
                continue;
            }
            let factor = aug[i * w + k];
            for j in 0..w {
                let q = aug[k * w + j];
                aug[i * w + j] -= factor * q;
            }
        }
        if aug.iter().any(|x| !x.is_finite()) {
            return Err("行列計算で桁あふれしました。".into());
        }
    }
    let mut out = Vec::with_capacity(size * cols);
    for i in 0..size {
        out.extend_from_slice(&aug[i * w + size..(i + 1) * w]);
    }
    Ok(out)
}

/// Type 7 sample quantile, on a nonempty sorted finite list and p in [0, 1].
/// The rank is computed in binary64; the existing affine interpolator rounds
/// the value without overflowing on finite endpoints.
fn quantile_sorted(data: &[f64], p: f64) -> f64 {
    let last = data.len() - 1;
    let rank = last as f64 * p;
    let lower = rank.floor() as usize;
    if lower == last || rank == lower as f64 {
        data[lower]
    } else {
        lerp(data[lower], data[lower + 1], rank - lower as f64)
    }
}

fn order_statistics(
    kind: NodeKind,
    input: &[Value],
    settings: &[Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    if input.is_empty() {
        return Ok(vec![]);
    }
    let probability = if kind == Percentile {
        let Some(value) = settings.first() else {
            return Ok(vec![]);
        };
        let percent = value.number()?;
        if !(0.0..=100.0).contains(&percent) {
            return Err("百分位は 0〜100 の範囲で指定してください。".into());
        }
        percent / 100.0
    } else {
        0.5
    };
    let mut data = Vec::with_capacity(input.len());
    for value in input {
        cancelled(stop)?;
        data.push(value.number()?);
    }
    data.sort_by(f64::total_cmp);
    cancelled(stop)?;
    if kind == Quartiles {
        Ok([0.0, 0.25, 0.5, 0.75, 1.0]
            .map(|p| Value::Number(quantile_sorted(&data, p)))
            .to_vec())
    } else {
        scalar(quantile_sorted(&data, probability))
    }
}

pub fn run_list(
    kind: NodeKind,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    cancelled(stop)?;
    let a = lists.first().copied().unwrap_or(&[]);
    let b = lists.get(1).copied().unwrap_or(&[]);
    match kind {
        SetContains | SetUnion | SetIntersection | SetDifference | CreateSet
        | DuplicateDetection => crate::set_ops::run(kind, a, b, MAX_ITEMS, stop),
        DomainEndpoint | DomainLength | EvaluateDomain | DivideDomain | DomainIntersection
        | DomainUnion => {
            if kind == DomainIntersection && (a.is_empty() || b.is_empty()) {
                // Explicitly empty interval data has no intersection, but a
                // nonempty operand must still describe a valid interval.
                let other = if a.is_empty() { b } else { a };
                if !other.is_empty() {
                    domain(other)?;
                }
                return Ok(vec![]);
            }
            if a.is_empty() {
                return Ok(vec![]);
            }
            let (s, e) = domain(a)?;
            match kind {
                DomainLength => scalar(e - s),
                DomainEndpoint => {
                    let end = b.first().ok_or("端点指定なし")?.number()?;
                    scalar(if end == 0.0 { s } else { e })
                }
                EvaluateDomain => values(
                    b.iter()
                        .map(|t| t.number().map(|t| lerp(s, e, t)))
                        .collect::<Result<Vec<_>, _>>()?,
                ),
                DivideDomain => {
                    let count = b.first().ok_or("分割数なし")?.number()? as usize;
                    if !(1..=512).contains(&count) {
                        return Err("分割数は 1〜512。".into());
                    }
                    let mut out = Vec::with_capacity(count * 2);
                    for j in 0..count {
                        cancelled(stop)?;
                        out.extend([
                            lerp(s, e, j as f64 / count as f64),
                            lerp(s, e, (j + 1) as f64 / count as f64),
                        ]);
                    }
                    values(out)
                }
                DomainIntersection | DomainUnion => {
                    let (u, v) = domain(b)?;
                    let (al, ah, bl, bh) = (s.min(e), s.max(e), u.min(v), u.max(v));
                    let (lo, hi) = if kind == DomainIntersection {
                        (al.max(bl), ah.min(bh))
                    } else {
                        (al.min(bl), ah.max(bh))
                    };
                    if lo > hi {
                        Ok(vec![])
                    } else {
                        values(vec![lo, hi])
                    }
                }
                _ => unreachable!(),
            }
        }
        ClosestPoint => {
            if a.is_empty() {
                return Ok(vec![]);
            }
            let mut out = Vec::new();
            // Bound work independently of output size.
            if a.len().saturating_mul(b.len()) > 1_000_000 {
                return Err("最近点探索が大きすぎます。候補か検索点を減らしてください。".into());
            }
            for q in b {
                cancelled(stop)?;
                let q = xyz(&[q], 0)?;
                let mut best = None;
                for (index, p) in a.iter().enumerate() {
                    if index % 256 == 0 {
                        cancelled(stop)?;
                    }
                    let p = xyz(&[p], 0)?;
                    let d = norm(sub(q, p));
                    if best.as_ref().is_none_or(|(old, _)| d < *old) {
                        best = Some((d, p));
                    }
                }
                if let Some((_, p)) = best {
                    out.push(Value::Point(p));
                }
            }
            Ok(out)
        }
        MatrixAdd => {
            let r = dim(lists, 2, 64)?;
            let c = dim(lists, 3, 64)?;
            let a = numeric_list(a)?;
            let b = numeric_list(b)?;
            matrix_shape(&a, r, c)?;
            matrix_shape(&b, r, c)?;
            let mut out = Vec::with_capacity(r * c);
            for (left, right) in a.chunks_exact(c).zip(b.chunks_exact(c)) {
                cancelled(stop)?;
                out.extend(left.iter().zip(right).map(|(x, y)| x + y));
            }
            values(out)
        }
        MatrixDeterminant => {
            let size = dim(lists, 1, 32)?;
            scalar(matrix_determinant(numeric_list(a)?, size, stop)?)
        }
        MatrixTranspose => {
            let r = dim(lists, 1, 64)?;
            let c = dim(lists, 2, 64)?;
            let a = numeric_list(a)?;
            matrix_shape(&a, r, c)?;
            let mut out = vec![0.0; r * c];
            for i in 0..r {
                cancelled(stop)?;
                for j in 0..c {
                    out[j * r + i] = a[i * c + j];
                }
            }
            values(out)
        }
        MatrixMultiply => {
            let r = dim(lists, 2, 64)?;
            let k = dim(lists, 3, 64)?;
            let c = dim(lists, 4, 64)?;
            let a = numeric_list(a)?;
            let b = numeric_list(b)?;
            matrix_shape(&a, r, k)?;
            matrix_shape(&b, k, c)?;
            let mut out = vec![0.0; r * c];
            let mut terms = vec![0.0; k];
            for i in 0..r {
                cancelled(stop)?;
                for j in 0..c {
                    for h in 0..k {
                        terms[h] = a[i * k + h] * b[h * c + j];
                    }
                    out[i * c + j] = stable_sum(&terms);
                }
            }
            values(out)
        }
        MatrixInverse | LinearSolve => {
            let a = numeric_list(a)?;
            let size = dim(lists, if kind == MatrixInverse { 1 } else { 2 }, 32)?;
            if kind == MatrixInverse {
                let mut identity = vec![0.0; size * size];
                for i in 0..size {
                    identity[i * size + i] = 1.0;
                }
                values(eliminate(&a, &identity, size, size, stop)?)
            } else {
                values(eliminate(&a, &numeric_list(b)?, size, 1, stop)?)
            }
        }
        FourierMagnitude => {
            if a.len() > 512 {
                return Err("DFT は 512 点までです。".into());
            }
            let a = numeric_list(a)?;
            let len = a.len();
            let mut out = Vec::with_capacity(len);
            let mut re = vec![0.0; len];
            let mut im = vec![0.0; len];
            for k in 0..len {
                cancelled(stop)?;
                for j in 0..len {
                    let phase = -TAU * ((k * j) % len) as f64 / len as f64;
                    let (s, c) = phase.sin_cos();
                    re[j] = a[j] * c;
                    im[j] = a[j] * s;
                }
                out.push(stable_sum(&re).hypot(stable_sum(&im)));
            }
            values(out)
        }
        Median | Quartiles | Percentile => order_statistics(kind, a, b, stop),
        Summation | Product | Average | Variance | StdDeviation => {
            let mut data = Vec::with_capacity(a.len());
            for v in a {
                cancelled(stop)?;
                data.push(v.number()?);
            }
            if kind == Product {
                return scalar(stable_product(&data, stop)?);
            }
            if data.is_empty() {
                return if kind == Summation {
                    scalar(0.0)
                } else {
                    Ok(vec![])
                };
            }
            if matches!(kind, Variance | StdDeviation) {
                // Missing mode in legacy direct callers means population.
                // An explicitly empty mode branch has no output, like other
                // list adapters with a FirstItem setting.
                let sample = match (lists.get(1), b.first()) {
                    (None, _) => false,
                    (Some(_), None) => return Ok(vec![]),
                    (_, Some(mode)) => match mode.number()? {
                        0.0 => false,
                        1.0 => true,
                        _ => return Err("標本の指定は 0 または 1 です。".into()),
                    },
                };
                if sample && data.len() < 2 {
                    return Err("不偏標本分散には 2 個以上の数値が必要です。".into());
                }
                let divisor = data.len() - usize::from(sample);
                let (moment, scale) = scaled_second_moment(&mut data, divisor, stop)?;
                // Do not square a rounded standard deviation to get variance,
                // or square scale before applying the normalized moment.
                return scalar(if kind == Variance {
                    (moment * scale) * scale
                } else {
                    moment.sqrt() * scale
                });
            }
            scalar(crate::number_aggregates::sum_divided(
                &data,
                if kind == Summation { 1 } else { data.len() },
                stop,
            )?)
        }
        _ => Err("未対応の数学リストノード。".into()),
    }
}

/// Exact dyadic representation of a positive finite binary64 value:
/// significand * 2^exponent. Subnormals use the same -1074 quantum.
fn positive_dyadic(value: f64) -> (u64, i32) {
    let bits = value.to_bits();
    let exponent_bits = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    if exponent_bits == 0 {
        (fraction, -1074)
    } else {
        ((1_u64 << 52) | fraction, exponent_bits - 1075)
    }
}

/// Compare two nonnegative dyadic rationals without first rounding either one.
/// When their top bit positions agree, the alignment shift is bounded by the
/// difference in significand widths (at most 127), so u128 is sufficient.
fn compare_dyadic(left: u128, left_exponent: i32, right: u128, right_exponent: i32) -> Ordering {
    if left == 0 {
        return if right == 0 {
            Ordering::Equal
        } else {
            Ordering::Less
        };
    }
    if right == 0 {
        return Ordering::Greater;
    }
    let left_top = (128 - left.leading_zeros()) as i32 + left_exponent;
    let right_top = (128 - right.leading_zeros()) as i32 + right_exponent;
    match left_top.cmp(&right_top) {
        Ordering::Equal if left_exponent > right_exponent => {
            let shift = (left_exponent - right_exponent) as u32;
            debug_assert!(shift < 128);
            (left << shift).cmp(&right)
        }
        Ordering::Equal if right_exponent > left_exponent => {
            let shift = (right_exponent - left_exponent) as u32;
            debug_assert!(shift < 128);
            left.cmp(&(right << shift))
        }
        Ordering::Equal => left.cmp(&right),
        order => order,
    }
}

/// Round x to the nearest integer multiple of a positive step. The quotient is
/// only used to seed a candidate integer; exact dyadic comparisons correct its
/// floor and decide the midpoint, so division rounding cannot move a tie.
/// Indices above 2^53 are already finer than binary64 can distinguish at x:
/// the nearest multiple rounds back to x. No epsilon is added to decimal inputs.
fn round_to_multiple(x: f64, step: f64) -> Result<f64, String> {
    if !x.is_finite() || !step.is_finite() || step <= 0.0 {
        return Err("値は有限で、刻みは正の有限値である必要があります。".into());
    }
    if x == 0.0 {
        return Ok(x);
    }

    let magnitude = x.abs();
    let quotient = magnitude / step;
    if !quotient.is_finite() || quotient >= 9_007_199_254_740_992.0 {
        return Ok(x);
    }

    let (x_significand, x_exponent) = positive_dyadic(magnitude);
    let (step_significand, step_exponent) = positive_dyadic(step);
    let mut lower = quotient.floor() as u64;

    // Correct a possible one-integer error from the rounded division.
    let lower_product = (lower as u128) * (step_significand as u128);
    if compare_dyadic(
        x_significand as u128,
        x_exponent,
        lower_product,
        step_exponent,
    ) == Ordering::Less
    {
        lower = lower
            .checked_sub(1)
            .ok_or_else(|| "刻みへの丸めで整数境界を解決できません。".to_owned())?;
    } else {
        let upper = lower + 1;
        let upper_product = (upper as u128) * (step_significand as u128);
        if compare_dyadic(
            x_significand as u128,
            x_exponent,
            upper_product,
            step_exponent,
        ) != Ordering::Less
        {
            lower = upper;
        }
    }

    // Compare 2*x with (2*lower+1)*step. Equality is an exact midpoint;
    // selecting the upper magnitude implements ties away from zero.
    let twice_x = 2 * (x_significand as u128);
    let midpoint_product = (2 * (lower as u128) + 1) * (step_significand as u128);
    let rounded_index =
        if compare_dyadic(twice_x, x_exponent, midpoint_product, step_exponent) == Ordering::Less {
            lower
        } else {
            lower + 1
        };

    let rounded = (rounded_index as f64) * step;
    if !rounded.is_finite() {
        return Err("指定刻みへの丸め結果が有限範囲を超えています。".into());
    }
    Ok(rounded.copysign(x))
}

pub fn run_item(
    kind: NodeKind,
    a: &[&Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    cancelled(stop)?;
    let x = || num(a, 0);
    let y = || num(a, 1);
    let v = || xyz(a, 0);
    let w = || xyz(a, 1);
    let result = match kind {
        Negate => -x()?,
        Round => x()?.round(),
        Floor => x()?.floor(),
        Ceiling => x()?.ceil(),
        Truncate => x()?.trunc(),
        RoundToMultiple => round_to_multiple(x()?, y()?)?,
        Exponential => x()?.exp(),
        Sinh => x()?.sinh(),
        Cosh => x()?.cosh(),
        Tanh => x()?.tanh(),
        Degrees => x()?.to_degrees(),
        Radians => x()?.to_radians(),
        SinRadians => x()?.sin(),
        CosRadians => x()?.cos(),
        // Keep the platform tangent result for every finite input. In binary64,
        // a rounded approximation to an irrational pole (for example PI / 2)
        // is still a finite input and can have a large, finite tangent.
        TanRadians => x()?.tan(),
        Asin => x()?.asin(),
        Acos => x()?.acos(),
        Atan => x()?.atan(),
        Atan2 => {
            let (a, b) = (x()?, y()?);
            if a == 0.0 && b == 0.0 {
                return Err("原点の角度は未定義です。".into());
            }
            a.atan2(b)
        }
        Root => {
            let (a, b) = (x()?, y()?);
            if b < 1.0 || b.fract() != 0.0 {
                return Err("次数は正整数です。".into());
            }
            if a < 0.0 {
                if b % 2.0 != 1.0 {
                    return Err("負の数の偶数根は実数ではありません。".into());
                }
                -(-a).powf(1.0 / b)
            } else {
                a.powf(1.0 / b)
            }
        }
        Logarithm => {
            let (a, b) = (x()?, y()?);
            if a <= 0.0 || b <= 0.0 || b == 1.0 {
                return Err("対数の定義域外です。".into());
            }
            a.ln() / b.ln()
        }
        Factorial => {
            let a = x()?;
            if !(0.0..=170.0).contains(&a) || a.fract() != 0.0 {
                return Err("階乗は 0〜170 の整数です。".into());
            }
            (1..=a as u32).fold(1.0, |p, n| p * n as f64)
        }
        Clamp => {
            // Treat the two endpoints as numeric extremes, independent of wire order.
            let (first, second) = (y()?, num(a, 2)?);
            let lo = first.min(second);
            let hi = first.max(second);
            x()?.clamp(lo, hi)
        }
        GhRange => {
            let (s, e) = (x()?, y()?);
            let steps = crate::engine::generation_count(num(a, 2)?, MAX_ITEMS - 1)?;
            if steps == 0 {
                return Err("分割数は 1 以上です。".into());
            }
            let mut out = crate::engine::generation_buffer(steps + 1)?;
            for j in 0..=steps {
                if j % 256 == 0 {
                    cancelled(stop)?;
                }
                let value = lerp(s, e, j as f64 / steps as f64);
                if !value.is_finite() {
                    return Err("生成した数値が有限でないか、個数が上限を超えています。".into());
                }
                out.push(Value::Number(value));
            }
            return Ok(out);
        }
        ConstructDomain => return values(vec![x()?, y()?]),
        GraphMapper => mapper(
            x()?,
            y()? as usize,
            [num(a, 2)?, num(a, 3)?, num(a, 4)?, num(a, 5)?],
        )?,
        BoolAnd => flag(logical_value(x()?) & logical_value(y()?)),
        BoolOr => flag(logical_value(x()?) | logical_value(y()?)),
        BoolXor => flag(logical_value(x()?) ^ logical_value(y()?)),
        BoolNot => flag(!logical_value(x()?)),
        BoolNand => flag(!(logical_value(x()?) & logical_value(y()?))),
        BoolNor => flag(!(logical_value(x()?) | logical_value(y()?))),
        BoolXnor => flag(logical_value(x()?) == logical_value(y()?)),
        Equals => flag(
            key(a.first().copied().ok_or("入力 A なし")?)?
                == key(a.get(1).copied().ok_or("入力 B なし")?)?,
        ),
        LargerThan => flag(x()? > y()?),
        SmallerThan => flag(x()? < y()?),
        ConstructVector => return point([x()?, y()?, num(a, 2)?]),
        VectorComponent => {
            let index = y()? as usize;
            *v()?.get(index).ok_or("成分の範囲外です。")?
        }
        UnitX => return point([x()?, 0.0, 0.0]),
        UnitY => return point([0.0, x()?, 0.0]),
        UnitZ => return point([0.0, 0.0, x()?]),
        VectorLength => norm(v()?),
        Unitize => return point(unit(v()?)?),
        ReverseVector => return point(scale(v()?, -1.0)),
        DotProduct => compensated_dot(v()?, w()?),
        CrossProduct => return point(compensated_cross(v()?, w()?)),
        VectorAngle => {
            let (u, v) = (angle_direction(v()?)?, angle_direction(w()?)?);
            let sine = angle_cross_norm(compensated_cross(u, v));
            let cosine = compensated_dot(u, v);
            if cosine > 0.0 {
                let ratio = sine / cosine;
                // For t <= 2^-27, 0 <= t - atan(t) <= t^3/3: the relative
                // correction is at most 2^-54/3. Direct division preserves tiny
                // angles that platform atan2 may round to zero. This remains an
                // approximation, not universal correctly rounded angle arithmetic.
                if ratio <= f64::from_bits((1023_u64 - 27) << 52) {
                    return scalar(ratio);
                }
            }
            sine.atan2(cosine)
        }
        VectorAddition => return point(plus(v()?, w()?)),
        VectorSubtraction => return point(sub(v()?, w()?)),
        VectorBetweenPoints => {
            let direction = sub(w()?, v()?);
            let normalize = a.get(2).map_or(Ok(false), |v| bool_value(v.number()?))?;
            return point(if normalize {
                unit(direction)?
            } else {
                direction
            });
        }
        VectorProjection => {
            let u = unit(w()?)?;
            return point(scale(u, dot(v()?, u)));
        }
        RotateVector => return point(rotate(v()?, w()?, num(a, 2)?)?),
        PlaneProject | PlaneCoordinates | PlanePoint | PointInPlane => {
            let f = Frame::new(v()?, w()?, xyz(a, 2)?)?;
            let p = xyz(a, 3)?;
            let local = f.local(p);
            match kind {
                PlaneProject => return point(f.world([local[0], local[1], 0.0])),
                PlaneCoordinates => return point(local),
                PlanePoint => return point(f.world(p)),
                _ => flag(local[2].abs() <= num(a, 4)?),
            }
        }
        PlaneNormal3Pt => {
            let p = v()?;
            let f = Frame::new(p, sub(w()?, p), sub(xyz(a, 2)?, p))?;
            return point(f.z);
        }
        VectorMultiply => return point(scale(v()?, y()?)),
        VectorDivide => {
            let d = y()?;
            if d == 0.0 {
                return Err("ゼロでは割れません。".into());
            }
            return point(v()?.map(|x| x / d));
        }
        VectorAmplitude => {
            let amp = y()?;
            if amp < 0.0 {
                return Err("長さは非負です。".into());
            }
            return point(scale(unit(v()?)?, amp));
        }
        Lerp => {
            let mode = optional_number(a, 3, 0.0)?;
            let t = easing_parameter(num(a, 2)?, mode)?;
            lerp(x()?, y()?, t)
        }
        SmoothStep => {
            let input = x()?;
            let x0 = optional_number(a, 1, 0.0)?;
            let x1 = optional_number(a, 2, 1.0)?;
            let y0 = optional_number(a, 3, 0.0)?;
            let y1 = optional_number(a, 4, 1.0)?;
            let degree = optional_number(a, 5, 3.0)?;
            let degree = if degree == 3.0 {
                3
            } else if degree == 5.0 {
                5
            } else if degree == 7.0 {
                7
            } else {
                return Err("Smoothstepの次数は3、5、7から選んでください。".into());
            };
            let t = normalized_parameter(input, x0, x1)?;
            lerp(y0, y1, smoothstep_unit(t, degree))
        }
        BezierValue => {
            let raw_t = num(a, 4)?;
            if !raw_t.is_finite() {
                return Err("ベジェ補間パラメータは有限値にしてください。".into());
            }
            let t = raw_t.clamp(0.0, 1.0);
            let (p, q, r) = (
                lerp(x()?, y()?, t),
                lerp(y()?, num(a, 2)?, t),
                lerp(num(a, 2)?, num(a, 3)?, t),
            );
            lerp(lerp(p, q, t), lerp(q, r, t), t)
        }
        NormalPdf => {
            let sigma = num(a, 2)?;
            if sigma <= 0.0 {
                return Err("標準偏差は正です。".into());
            }
            let z = (x()? - y()?) / sigma;
            let log_kernel = -0.5 * z * z;
            let kernel = log_kernel.exp();
            let scale = TAU.sqrt() * sigma;
            if kernel.is_normal() {
                kernel / scale
            } else {
                // The final density can be representable even when the
                // unscaled Gaussian numerator underflows to zero.
                (log_kernel - scale.ln()).exp()
            }
        }
        PlaneIntersectionDirection => {
            let n = angle_direction(v()?)?;
            let m = angle_direction(w()?)?;
            let (axis, _) = plane_intersection_axis(n, m)?;
            return point(axis);
        }
        PlaneIntersectionPoint => {
            let (p, q) = (v()?, xyz(a, 2)?);
            let n = angle_direction(w()?)?;
            let m = angle_direction(xyz(a, 3)?)?;
            let (axis, transverse) = plane_intersection_axis(n, m)?;
            // Solve around p instead of subtracting large global plane offsets.
            // Keep the power-of-two-scaled normal for the signed offset:
            // independent unitization of the normals can erase shallow angles.
            let lateral = compensated_cross(axis, unit(n)?);
            let distance = compensated_dot(m, sub(q, p)) / transverse;

            // Keep the origin-nearest representative by removing the
            // component of p along the intersection line.
            let axial = compensated_dot(axis, p);
            return point(std::array::from_fn(|i| {
                let base = (-axis[i]).mul_add(axial, p[i]);
                lateral[i].mul_add(distance, base)
            }));
        }
        PlaneRotateAxis => {
            let f = Frame::new(v()?, w()?, xyz(a, 2)?)?;
            let axis = if num(a, 4)? == 0.0 { f.x } else { f.y };
            return point(rotate(axis, f.z, num(a, 3)?)?);
        }
        PlaneAlignAxis => {
            let f = Frame::new(v()?, w()?, xyz(a, 2)?)?;
            let guide = unit(xyz(a, 3)?)?;
            let d = sub(guide, scale(f.z, dot(guide, f.z)));
            if norm(d) <= 1e-12 {
                return Err("ガイドが平面に垂直です。".into());
            }
            return point(unit(d)?);
        }
        WorldPlaneAxis => {
            let (ex, ey, ez) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
            let (ux, uy) = match x()? as usize {
                0 => (ex, ey),
                1 => (ex, ez),
                2 => (ey, ez),
                _ => return Err("世界平面の種類が無効です。".into()),
            };
            let axes = [ux, uy, cross(ux, uy)];
            return point(*axes.get(y()? as usize).ok_or("平面の軸が無効です。")?);
        }
        ChangeBasis => {
            let from = Frame::new(v()?, w()?, xyz(a, 2)?)?;
            let to = Frame::new(xyz(a, 3)?, xyz(a, 4)?, xyz(a, 5)?)?;
            return point(to.local(from.world(xyz(a, 6)?)));
        }
        RandomNormal => {
            let count = x()? as usize;
            let mean = y()?;
            let sigma = num(a, 2)?;
            let seed = num(a, 3)? as u64;
            if count > 512 || sigma < 0.0 {
                return Err("乱数パラメータが範囲外です。".into());
            }
            let mut rng = crate::gh_nodes::Rng::new(seed);
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                cancelled(stop)?;
                let u = (1.0 - rng.next_f64()).max(f64::MIN_POSITIVE);
                let v = rng.next_f64();
                out.push(mean + sigma * (-2.0 * u.ln()).sqrt() * (TAU * v).cos());
            }
            return values(out);
        }
        _ => return Err("未対応の数学ノード。".into()),
    };
    scalar(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use NodeKind::*;
    fn run(k: NodeKind, input: &[Value]) -> Result<Vec<Value>, String> {
        run_item(k, &input.iter().collect::<Vec<_>>(), &|| false)
    }
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-10, "{a} != {b}");
    }
    #[test]
    fn vector_between_points_optional_unitize() {
        let a = Value::Point([1., 2., 3.]);
        let b = Value::Point([4., 6., 3.]);
        let input = [a.clone(), b.clone()];
        assert_eq!(
            run(VectorBetweenPoints, &input),
            Ok(vec![Value::Point([3., 4., 0.])])
        );
        assert_eq!(
            run(
                VectorBetweenPoints,
                &[a.clone(), b.clone(), Value::Number(0.)],
            ),
            Ok(vec![Value::Point([3., 4., 0.])])
        );
        let normalized = run(
            VectorBetweenPoints,
            &[a.clone(), b.clone(), Value::Number(1.)],
        )
        .unwrap();
        match normalized.as_slice() {
            [Value::Point(p)] => {
                close(p[0], 0.6);
                close(p[1], 0.8);
                close(p[2], 0.);
                close(norm(*p), 1.);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            run(VectorBetweenPoints, &[a.clone(), a.clone()]),
            Ok(vec![Value::Point([0.; 3])])
        );
        assert!(
            run(
                VectorBetweenPoints,
                &[a.clone(), a.clone(), Value::Number(1.)]
            )
            .is_err()
        );
        assert!(run(VectorBetweenPoints, &[a, b, Value::Number(0.5)]).is_err());
        let input = &spec(VectorBetweenPoints).unwrap().inputs[2];
        assert_eq!(input.key, "unitize");
        assert_eq!(input.default, Some(0.));
    }

    #[test]
    fn scalar_domains_and_errors() {
        assert_eq!(
            run(Factorial, &[Value::Number(0.0)]).unwrap(),
            vec![Value::Number(1.0)]
        );
        assert_eq!(
            run(Root, &[Value::Number(-27.0), Value::Number(3.0)]).unwrap()[0]
                .number()
                .unwrap()
                .round(),
            -3.0
        );
        assert!(run(Root, &[Value::Number(-1.0), Value::Number(2.0)]).is_err());
        assert!(run(Logarithm, &[Value::Number(2.0), Value::Number(1.0)]).is_err());
        assert!(run(Asin, &[Value::Number(2.0)]).is_err());
        assert!(run(Exponential, &[Value::Number(1000.0)]).is_err());
        let rounded_pole = run(TanRadians, &[Value::Number(PI / 2.0)]).unwrap()[0]
            .number()
            .unwrap();
        assert!(rounded_pole.is_finite() && rounded_pole.abs() > 1.0e15);
    }
    #[test]
    fn range_includes_both_ends_and_reverses() {
        let a = run(
            GhRange,
            &[Value::Number(2.0), Value::Number(-2.0), Value::Number(4.0)],
        )
        .unwrap();
        assert_eq!(
            a,
            vec![2.0, 1.0, 0.0, -1.0, -2.0]
                .into_iter()
                .map(Value::Number)
                .collect::<Vec<_>>()
        );
    }
    #[test]
    fn orthogonal_and_rotation() {
        let x = [1.0, 0.0, 0.0];
        let y = [0.0, 1.0, 0.0];
        let z = [0.0, 0.0, 1.0];
        assert_eq!(dot(x, y), 0.0);
        assert_eq!(cross(x, y), z);
        let out = rotate(x, z, PI / 2.0).unwrap();
        close(norm(out), 1.0);
        close(out[1], 1.0);
        assert!(unit([0.0; 3]).is_err());
        close(norm(unit([f64::MIN_POSITIVE, 0.0, 0.0]).unwrap()), 1.0);
        close(
            run(VectorAngle, &[Value::Point(x), Value::Point(y)]).unwrap()[0]
                .number()
                .unwrap(),
            PI / 2.0,
        );
    }
    #[test]
    fn frame_round_trip() {
        let f = Frame::new([3.0, 4.0, 5.0], [1.0, 1.0, 0.0], [1.0, 0.0, 1.0]).unwrap();
        close(dot(f.x, f.y), 0.0);
        close(dot(f.x, f.z), 0.0);
        close(dot(cross(f.x, f.y), f.z), 1.0);
        let p = [4.0, -2.0, 1.0];
        let q = f.local(f.world(p));
        for j in 0..3 {
            close(p[j], q[j]);
        }
        assert!(Frame::new([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]).is_err());
    }
    #[test]
    fn statistics_and_sets() {
        let a = [1.0, 2.0, 3.0, 4.0].map(Value::Number);
        for (k, expected) in [
            (Summation, 10.0),
            (Product, 24.0),
            (Average, 2.5),
            (Median, 2.5),
            (Variance, 1.25),
        ] {
            close(
                run_list(k, &[&a], &|| false).unwrap()[0].number().unwrap(),
                expected,
            );
        }
        let b = [
            Value::Number(0.0),
            Value::Number(-0.0),
            Value::Point([0.0; 3]),
        ];
        assert_eq!(run_list(CreateSet, &[&b], &|| false).unwrap().len(), 2);
        assert_eq!(run_list(SetUnion, &[&b, &[]], &|| false).unwrap().len(), 2);
        assert_eq!(
            run_list(SetIntersection, &[&b, &[]], &|| false)
                .unwrap()
                .len(),
            0
        );
        assert!(run_list(Average, &[&a], &|| true).is_err());
    }
    #[test]
    fn linear_algebra_and_fourier() {
        let a = [4.0, 7.0, 2.0, 6.0];
        let i = [1.0, 0.0, 0.0, 1.0];
        let inv = eliminate(&a, &i, 2, 2, &|| false).unwrap();
        for (x, y) in inv.into_iter().zip([0.6, -0.7, -0.2, 0.4]) {
            close(x, y);
        }
        let x = eliminate(&[0.0, 2.0, 1.0, 3.0], &[4.0, 7.0], 2, 1, &|| false).unwrap();
        close(x[0], 1.0);
        close(x[1], 2.0);
        assert!(eliminate(&[1.0, 2.0, 2.0, 4.0], &i, 2, 2, &|| false).is_err());
        let a = [1.0, 1.0, 1.0, 1.0].map(Value::Number);
        let f = run_list(FourierMagnitude, &[&a], &|| false).unwrap();
        close(f[0].number().unwrap(), 4.0);
        for v in &f[1..] {
            close(v.number().unwrap(), 0.0);
        }
    }
    #[test]
    fn intersection_and_basis() {
        let p = Value::Point([1.0, 0.0, 0.0]);
        let n = Value::Point([1.0, 0.0, 0.0]);
        let q = Value::Point([0.0, 2.0, 0.0]);
        let m = Value::Point([0.0, 1.0, 0.0]);
        assert_eq!(
            run(PlaneIntersectionPoint, &[p, n, q, m]).unwrap(),
            vec![Value::Point([1.0, 2.0, 0.0])]
        );
        assert_eq!(
            run(WorldPlaneAxis, &[Value::Number(1.0), Value::Number(2.0)]).unwrap(),
            vec![Value::Point([0.0, -1.0, 0.0])]
        );
    }
    #[test]
    fn mapper_and_seed() {
        let c = [0.25, 0.25, 0.75, 0.75];
        for x in [0.0, 0.1, 0.5, 0.9, 1.0] {
            close(mapper(x, 1, c).unwrap(), x);
        }
        assert!(mapper(0.5, 1, [0.9, 0.0, 0.1, 1.0]).is_err());
        let a = [10.0, 0.0, 1.0, 8.0].map(Value::Number);
        assert_eq!(
            run(RandomNormal, &a).unwrap(),
            run(RandomNormal, &a).unwrap()
        );
    }
}

#[cfg(test)]
mod generation_regressions {
    use super::*;

    #[test]
    fn gh_range_large_reversed_and_count_boundary() {
        let s = Value::Number(7.);
        let e = Value::Number(-3.);
        let n = Value::Number((MAX_ITEMS - 1) as f64);
        let out = run_item(NodeKind::GhRange, &[&s, &e, &n], &|| false).unwrap();
        assert_eq!(out.len(), MAX_ITEMS);
        for (i, value) in out.iter().enumerate() {
            assert_eq!(
                *value,
                Value::Number(lerp(7., -3., i as f64 / (MAX_ITEMS - 1) as f64))
            );
        }
        let invalid = Value::Number(MAX_ITEMS as f64);
        assert!(run_item(NodeKind::GhRange, &[&s, &e, &invalid], &|| false).is_err());
    }
}
