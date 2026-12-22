//! Maths components that were still missing: more comparisons and logic, powers and
//! reciprocals, extra trigonometry, constants, triangle solvers, list statistics,
//! domain helpers (one- and two-dimensional) and matrix row / column swaps.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! Every node uses only the existing value types. A domain is two numbers, a two-
//! dimensional domain is four numbers (u0, u1, v0, v1), and a matrix is a row-major
//! list of numbers, as in `math_nodes`. Angles are in degrees unless a label says rad.
use crate::engine::{cancelled, num};
use crate::model::{DataType, MAX_ITEMS, NodeKind as K, NodeSpec, Value, g, i, n};
use crate::number_interpolation::lerp;
use std::f64::consts::{E, PI};

mod retained_product;

const BIG: f64 = 1e12;
/// Poles of secant / cosecant / cotangent are rejected within this distance of zero.
const POLE: f64 = 4.0 * f64::EPSILON;

const ITEM_KINDS: &[K] = &[
    K::MathGateMajority,
    K::MathLargerOrEqual,
    K::MathSmallerOrEqual,
    K::MathNotEqual,
    K::MathPow2,
    K::MathPow10,
    K::MathReciprocal,
    K::MathSinc,
    K::MathSecant,
    K::MathCosecant,
    K::MathCotangent,
    K::MathGoldenRatio,
    K::MathEpsilon,
    K::MathNaturalE,
    K::MathRightTriangle,
    K::MathTriangle,
    K::MathDivideDomain2,
    K::MathIncludes2d,
];

const LIST_KINDS: &[K] = &[
    K::MathMassAddition,
    K::MathMassMultiplication,
    K::MathRelativeDifferences,
    K::MathBounds,
    K::MathTruncate,
    K::MathWeightedAverage,
    K::MathBlur,
    K::MathInterpolateData,
    K::MathConsecutiveDomains,
    K::MathFindDomain,
    K::MathBounds2d,
    K::MatrixSwapRows,
    K::MatrixSwapColumns,
];

/// Nodes evaluated one matched item at a time.
pub fn is_item_kind(kind: K) -> bool {
    ITEM_KINDS.contains(&kind)
}

/// Nodes that read a whole list per branch.
pub fn is_list_kind(kind: K) -> bool {
    LIST_KINDS.contains(&kind)
}

pub fn is_kind(kind: K) -> bool {
    is_item_kind(kind) || is_list_kind(kind)
}

macro_rules! node_spec {
    ($label:literal, $category:literal, $description:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $category,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::MathGateMajority => node_spec!(
            "論理 多数決",
            "数値",
            "A・B・C のうち 2 つ以上が 1 なら 1、そうでなければ 0。",
            "gate majority vote logic 論理 多数決",
            DataType::Number,
            [
                i("a", "A (0/1)", 1., 0., 1.),
                i("b", "B (0/1)", 1., 0., 1.),
                i("c", "C (0/1)", 0., 0., 1.)
            ]
        ),
        K::MathLargerOrEqual => node_spec!(
            "以上",
            "数値",
            "A が B 以上（A ≥ B）なら 1、そうでなければ 0。",
            "larger than or equal greater ge compare 以上 比較 大きいか等しい",
            DataType::Number,
            [
                n("a", "A", 1., -BIG, BIG, 0.01),
                n("b", "B", 1., -BIG, BIG, 0.01)
            ]
        ),
        K::MathSmallerOrEqual => node_spec!(
            "以下",
            "数値",
            "A が B 以下（A ≤ B）なら 1、そうでなければ 0。",
            "smaller than or equal less le compare 以下 比較 小さいか等しい",
            DataType::Number,
            [
                n("a", "A", 1., -BIG, BIG, 0.01),
                n("b", "B", 1., -BIG, BIG, 0.01)
            ]
        ),
        K::MathNotEqual => node_spec!(
            "等しくない",
            "数値",
            "A と B が違う数なら 1、同じなら 0。小数の誤差を許したいときは「ほぼ等しい」を使います。",
            "not equal inequality difference ne 等しくない 不一致 比較",
            DataType::Number,
            [
                n("a", "A", 0., -BIG, BIG, 0.01),
                n("b", "B", 1., -BIG, BIG, 0.01)
            ]
        ),
        K::MathPow2 => node_spec!(
            "2のべき乗",
            "数値",
            "2 の x 乗（2^x）。",
            "power of 2 two exponent pow2 べき乗 2のx乗",
            DataType::Number,
            [n("x", "指数", 3., -BIG, BIG, 0.1)]
        ),
        K::MathPow10 => node_spec!(
            "10のべき乗",
            "数値",
            "10 の x 乗（10^x）。",
            "power of 10 ten exponent pow10 べき乗 10のx乗",
            DataType::Number,
            [n("x", "指数", 2., -BIG, BIG, 0.1)]
        ),
        K::MathReciprocal => node_spec!(
            "逆数",
            "数値",
            "1 ÷ x。x が 0 のときはエラーです。",
            "one over x reciprocal inverse 逆数 1/x",
            DataType::Number,
            [n("x", "値", 2., -BIG, BIG, 0.01)]
        ),
        K::MathSinc => node_spec!(
            "シンク関数 (rad)",
            "数値",
            "sin(x) ÷ x（x はラジアン）。x = 0 のときは 1 です。",
            "sinc cardinal sine sinus cardinalis シンク 三角",
            DataType::Number,
            [n("x", "角度 (rad)", 1., -BIG, BIG, 0.01)]
        ),
        K::MathSecant => node_spec!(
            "正割 (rad)",
            "数値",
            "1 ÷ cos(x)（x はラジアン）。cos が 0 になる角ではエラーです。",
            "secant sec trig 正割 三角",
            DataType::Number,
            [n("x", "角度 (rad)", 0.5, -BIG, BIG, 0.01)]
        ),
        K::MathCosecant => node_spec!(
            "余割 (rad)",
            "数値",
            "1 ÷ sin(x)（x はラジアン）。sin が 0 になる角ではエラーです。",
            "cosecant csc cosec trig 余割 三角",
            DataType::Number,
            [n("x", "角度 (rad)", 0.5, -BIG, BIG, 0.01)]
        ),
        K::MathCotangent => node_spec!(
            "余接 (rad)",
            "数値",
            "cos(x) ÷ sin(x)（x はラジアン）。sin が 0 になる角ではエラーです。",
            "cotangent cot trig 余接 三角",
            DataType::Number,
            [n("x", "角度 (rad)", 0.5, -BIG, BIG, 0.01)]
        ),
        K::MathGoldenRatio => node_spec!(
            "黄金比の倍数",
            "数値",
            "黄金比 φ（約 1.618）に倍率をかけた値。",
            "golden ratio phi constant 黄金比 定数",
            DataType::Number,
            [n("factor", "倍率", 1., -BIG, BIG, 0.01)]
        ),
        K::MathEpsilon => node_spec!(
            "イプシロン (倍数)",
            "数値",
            "倍精度の機械イプシロン（1 と、その次に大きい数の差。約 2.2e-16）に倍率をかけた値。",
            "epsilon machine epsilon tolerance float イプシロン 微小 定数",
            DataType::Number,
            [n("factor", "倍率", 1., -BIG, BIG, 0.01)]
        ),
        K::MathNaturalE => node_spec!(
            "ネイピア数 e の倍数",
            "数値",
            "ネイピア数 e（約 2.718）に倍率をかけた値。",
            "natural constant euler e napier constant ネイピア数 自然対数の底 定数",
            DataType::Number,
            [n("factor", "倍率", 1., -BIG, BIG, 0.01)]
        ),
        K::MathRightTriangle => node_spec!(
            "直角三角形の計算",
            "数値",
            "直角三角形の 5 つの値のうち 2 つを入れると、残りを求めます。0 は未指定です。直角は C。α の向かいが a、β の向かいが b、斜辺が c。結果は [α, β, a, b, c]（角は度）。",
            "right triangle trigonometry pythagoras 直角三角形 三角比 三平方",
            DataType::Number,
            [
                n("alpha", "角 α (度)", 0., 0., 90., 1.),
                n("beta", "角 β (度)", 0., 0., 90., 1.),
                n("a", "辺 a", 0., 0., BIG, 0.1),
                n("b", "辺 b", 3., 0., BIG, 0.1),
                n("c", "辺 c (斜辺)", 5., 0., BIG, 0.1)
            ]
        ),
        K::MathTriangle => node_spec!(
            "三角形の計算",
            "数値",
            "三角形の 3 つの角と 3 つの辺のうち、3 つ（辺を 1 つ以上）を入れると残りを求めます。0 は未指定です。角 A の向かいが辺 a。結果は [A, B, C, a, b, c]（角は度）。2 辺と、その向かいの角（SSA）は指定角の向かいの辺が他方以上のときに限って解きます（曖昧な場合を避けるため）。極端な寸法でも二乗のオーバーフローや桁落ちを抑えます。",
            "triangle trigonometry law of sines cosines sss sas asa 三角形 正弦定理 余弦定理",
            DataType::Number,
            [
                n("angle_a", "角 A (度)", 0., 0., 180., 1.),
                n("angle_b", "角 B (度)", 0., 0., 180., 1.),
                n("angle_c", "角 C (度)", 0., 0., 180., 1.),
                n("side_a", "辺 a", 3., 0., BIG, 0.1),
                n("side_b", "辺 b", 4., 0., BIG, 0.1),
                n("side_c", "辺 c", 5., 0., BIG, 0.1)
            ]
        ),
        K::MathDivideDomain2 => node_spec!(
            "2次元区間を等分割",
            "数値",
            "U 区間と V 区間でできた長方形を、U 方向・V 方向に等分します。小区間ごとに 4 数値 [u0, u1, v0, v1] を、U 方向を先に進めて並べます。反転区間は方向を保ち、数値精度で分割できない場合はエラーにします。",
            "divide domain2 grid cells 2d domain 2次元区間 格子 等分割",
            DataType::Number,
            [
                n("u0", "U 始点", 0., -BIG, BIG, 0.1),
                n("u1", "U 終点", 1., -BIG, BIG, 0.1),
                n("v0", "V 始点", 0., -BIG, BIG, 0.1),
                n("v1", "V 終点", 1., -BIG, BIG, 0.1),
                i("count_u", "U 方向の分割数", 2., 1., 64.),
                i("count_v", "V 方向の分割数", 2., 1., 64.)
            ]
        ),
        K::MathIncludes2d => node_spec!(
            "2次元区間に含まれるか",
            "数値",
            "点 (u, v) が 2 次元区間の中（境界を含む）なら 1、外なら 0。始点と終点が逆でも使えます。",
            "includes domain2 inside rectangle 2d domain point 2次元区間 含む 内側",
            DataType::Number,
            [
                n("u", "U", 0.5, -BIG, BIG, 0.01),
                n("v", "V", 0.5, -BIG, BIG, 0.01),
                n("u0", "U 始点", 0., -BIG, BIG, 0.1),
                n("u1", "U 終点", 1., -BIG, BIG, 0.1),
                n("v0", "V 始点", 0., -BIG, BIG, 0.1),
                n("v1", "V 終点", 1., -BIG, BIG, 0.1)
            ]
        ),
        K::MathMassAddition => node_spec!(
            "累積和",
            "数値",
            "枝ごとに入力順の累積値を返します。空枝は空リスト。GrasshopperのPartial Results (Pr) に相当します。総和は「合計」を使用してください。",
            "mass addition partial results running total cumulative sum 累積和 合計 途中経過",
            DataType::Number,
            [g("values", "数値のリスト", DataType::Number)]
        ),
        K::MathMassMultiplication => node_spec!(
            "累積積",
            "数値",
            "リストを先頭からかけていった途中経過のリスト。最後の値が全体の積です。",
            "mass multiplication running product cumulative partial 累積積 積 途中経過",
            DataType::Number,
            [g("values", "数値のリスト", DataType::Number)]
        ),
        K::MathRelativeDifferences => node_spec!(
            "隣どうしの差",
            "数値",
            "リストの隣り合う値の差（次の値 − 前の値）。個数は元より 1 つ少なくなります。",
            "relative differences delta consecutive difference 差分 隣 差",
            DataType::Number,
            [g("values", "数値のリスト", DataType::Number)]
        ),
        K::MathBounds => node_spec!(
            "数値の範囲",
            "数値",
            "リストの最小値と最大値を [最小, 最大] の区間にして返します。",
            "bounds extremes min max domain range lowest highest 範囲 最小 最大 極値",
            DataType::Number,
            [g("values", "数値のリスト", DataType::Number)]
        ),
        K::MathTruncate => node_spec!(
            "極端な値を除く",
            "数値",
            "小さい順に並べ、両端の極端な値を同じ数ずつ取り除きます。割合は両端の合計で、0.2 なら全体の 10% ずつです。残りを小さい順で返します。",
            "truncate trim extremes outliers trimmed 外れ値 除く 切り詰め",
            DataType::Number,
            [
                g("values", "数値のリスト", DataType::Number),
                n("factor", "取り除く割合 (0〜1)", 0.2, 0., 1., 0.05)
            ]
        ),
        K::MathWeightedAverage => node_spec!(
            "加重平均",
            "数値",
            "各値に重みをかけて足し、重みの合計で割ります。値と重みの個数は同じにします。重みの合計が 0 のときはエラーです。",
            "weighted average mean weights 加重平均 重み 平均",
            DataType::Number,
            [
                g("values", "値のリスト", DataType::Number),
                g("weights", "重みのリスト", DataType::Number)
            ]
        ),
        K::MathBlur => node_spec!(
            "数値をぼかす",
            "数値",
            "各値を、両隣の平均に近づけてなだらかにします。強さ 1 で完全に隣の平均、0 で変化なし。回数だけくり返します。",
            "blur numbers smooth average neighbours moving average ぼかし 平滑化 なめらか",
            DataType::Number,
            [
                g("values", "数値のリスト", DataType::Number),
                n("strength", "強さ (0〜1)", 0.5, 0., 1., 0.05),
                i("iterations", "回数", 1., 1., 64.),
                i("lock_ends", "両端を固定 (0/1)", 1., 0., 1.)
            ]
        ),
        K::MathInterpolateData => node_spec!(
            "リストの補間",
            "数値",
            "リストの先頭を 0、末尾を 1 として、パラメータの位置の値を隣り合う 2 つから直線で求めます。「つなげる」が 1 なら末尾から先頭へも補間します。",
            "interpolate data list parameter lerp wrap 補間 リスト 内挿",
            DataType::Number,
            [
                g("values", "数値のリスト", DataType::Number),
                n("t", "パラメータ (0〜1)", 0.5, 0., 1., 0.01),
                i("wrap", "つなげる (0/1)", 0., 0., 1.)
            ]
        ),
        K::MathConsecutiveDomains => node_spec!(
            "連続する区間",
            "数値",
            "数値のリストから、隣り合う 2 つを端にした区間 [前, 次] を順に作ります。「長さとして足す」が 1 なら、各数値を区間の長さとし、0 から順につなげます。区間は 2 数値ずつ並べて返します。",
            "consecutive domains additive intervals pairs 連続 区間 隣",
            DataType::Number,
            [
                g("values", "数値のリスト", DataType::Number),
                i("additive", "長さとして足す (0/1)", 0., 0., 1.)
            ]
        ),
        K::MathFindDomain => node_spec!(
            "値を含む区間を探す",
            "数値",
            "区間のリスト（2 数値ずつ）から、値を含む最初の区間の番号（0 始まり）を返します。どれにも含まれなければ -1。",
            "find domain index contains first interval 区間 探す 番号",
            DataType::Number,
            [
                g("domains", "区間のリスト (2 数値ずつ)", DataType::Number),
                n("x", "値", 0.5, -BIG, BIG, 0.01)
            ]
        ),
        K::MathBounds2d => node_spec!(
            "点の2次元範囲",
            "数値",
            "点のリストを X・Y で囲む長方形を、4 数値 [u0, u1, v0, v1]（X の最小・最大、Y の最小・最大）で返します。",
            "bounds 2d bounding rectangle domain2 points 点 範囲 2次元区間",
            DataType::Number,
            [g("points", "点のリスト", DataType::Point)]
        ),
        K::MatrixSwapRows => node_spec!(
            "行列の行を入れ替え",
            "数値",
            "行優先の数値列で表した行列の、2 つの行を入れ替えた行列を返します。行は 0 から数えます。",
            "matrix swap rows exchange 行列 行 入れ替え",
            DataType::Number,
            [
                g("matrix", "行優先の数値列", DataType::Number),
                i("rows", "行数", 2., 1., 64.),
                i("cols", "列数", 2., 1., 64.),
                i("first", "入れ替える行 1 (0 始まり)", 0., 0., 63.),
                i("second", "入れ替える行 2 (0 始まり)", 1., 0., 63.)
            ]
        ),
        K::MatrixSwapColumns => node_spec!(
            "行列の列を入れ替え",
            "数値",
            "行優先の数値列で表した行列の、2 つの列を入れ替えた行列を返します。列は 0 から数えます。",
            "matrix swap columns exchange 行列 列 入れ替え",
            DataType::Number,
            [
                g("matrix", "行優先の数値列", DataType::Number),
                i("rows", "行数", 2., 1., 64.),
                i("cols", "列数", 2., 1., 64.),
                i("first", "入れ替える列 1 (0 始まり)", 0., 0., 63.),
                i("second", "入れ替える列 2 (0 始まり)", 1., 0., 63.)
            ]
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------- helpers

fn number(v: f64) -> Result<Vec<Value>, String> {
    if v.is_finite() {
        Ok(vec![Value::Number(v)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn flag(v: bool) -> Result<Vec<Value>, String> {
    number(if v { 1. } else { 0. })
}

fn bit(v: f64) -> Result<bool, String> {
    if v == 0. {
        Ok(false)
    } else if v == 1. {
        Ok(true)
    } else {
        Err("論理値は 0 または 1 です。".into())
    }
}

fn many(values: Vec<f64>) -> Result<Vec<Value>, String> {
    if values.len() > MAX_ITEMS {
        return Err("結果の個数が上限を超えました。".into());
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err("計算結果が大きすぎます。".into());
    }
    Ok(values.into_iter().map(Value::Number).collect())
}

fn numbers(list: &[Value]) -> Result<Vec<f64>, String> {
    list.iter().map(Value::number).collect()
}

const EXACT_LIMBS: usize = 68;
type Exact = [u64; EXACT_LIMBS];
const NUMERATOR_BASE_EXPONENT: i64 = -2148;
const WEIGHT_BASE_EXPONENT: i64 = -1074;

/// Exact integer significand and power-of-two exponent of a finite nonzero f64.
fn dyadic_parts(value: f64) -> (u64, i64) {
    let bits = value.abs().to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i64;
    let fraction = bits & ((1_u64 << 52) - 1);
    if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), exponent - 1023 - 52)
    }
}

/// Add `value * 2^shift` to an exact little-endian integer.
fn exact_add(words: &mut Exact, value: u128, shift: usize) -> Result<(), String> {
    let base = shift / 64;
    let offset = shift % 64;
    for (i, chunk) in [(value as u64), (value >> 64) as u64]
        .into_iter()
        .enumerate()
    {
        if chunk == 0 {
            continue;
        }
        let mut carry = (chunk as u128) << offset;
        let mut position = base + i;
        while carry != 0 {
            let word = words
                .get_mut(position)
                .ok_or("重み付き平均の合計が内部容量を超えました。")?;
            let total = *word as u128 + (carry & 0xffff_ffff_ffff_ffff);
            *word = total as u64;
            carry = (carry >> 64) + (total >> 64);
            position += 1;
        }
    }
    Ok(())
}

fn exact_subtract(a: &mut Exact, b: &Exact) {
    let mut borrow = false;
    for (word, other) in a.iter_mut().zip(b) {
        let (value, first) = word.overflowing_sub(*other);
        let (value, second) = value.overflowing_sub(u64::from(borrow));
        *word = value;
        borrow = first || second;
    }
    debug_assert!(!borrow);
}

fn exact_cmp(a: &Exact, b: &Exact) -> std::cmp::Ordering {
    for (left, right) in a.iter().rev().zip(b.iter().rev()) {
        match left.cmp(right) {
            std::cmp::Ordering::Equal => {}
            order => return order,
        }
    }
    std::cmp::Ordering::Equal
}

fn exact_bits(a: &Exact) -> usize {
    a.iter()
        .rposition(|word| *word != 0)
        .map_or(0, |i| i * 64 + 64 - a[i].leading_zeros() as usize)
}

fn exact_shifted(a: &Exact, shift: usize) -> Result<Exact, String> {
    let mut out = [0; EXACT_LIMBS];
    if shift == 0 {
        return Ok(*a);
    }
    for (i, word) in a.iter().enumerate() {
        if *word != 0 {
            exact_add(&mut out, *word as u128, shift + i * 64)?;
        }
    }
    Ok(out)
}

/// Round `numerator / divisor` to the nearest integer, ties to even.
fn exact_div_rounded(numerator: &Exact, divisor: &Exact) -> Result<u64, String> {
    let numerator_bits = exact_bits(numerator);
    let divisor_bits = exact_bits(divisor);
    if divisor_bits == 0 {
        return Err("重みの合計が 0 です。".into());
    }
    let mut remainder = *numerator;
    let mut quotient = 0_u64;
    if numerator_bits >= divisor_bits {
        let shift = numerator_bits - divisor_bits;
        if shift >= 64 {
            return Err("重み付き平均が浮動小数点数の範囲を超えました。".into());
        }
        for bit in (0..=shift).rev() {
            let shifted = exact_shifted(divisor, bit)?;
            if exact_cmp(&remainder, &shifted) != std::cmp::Ordering::Less {
                exact_subtract(&mut remainder, &shifted);
                quotient |= 1_u64 << bit;
            }
        }
    }
    let twice = exact_shifted(&remainder, 1)?;
    let order = exact_cmp(&twice, divisor);
    if order == std::cmp::Ordering::Greater
        || (order == std::cmp::Ordering::Equal && quotient & 1 == 1)
    {
        quotient += 1;
    }
    Ok(quotient)
}

fn exact_ratio_exponent(numerator: &Exact, divisor: &Exact) -> Result<i64, String> {
    let numerator_bits = exact_bits(numerator) as i64;
    let divisor_bits = exact_bits(divisor) as i64;
    if divisor_bits == 0 {
        return Err("重みの合計が 0 です。".into());
    }
    let candidate = numerator_bits - divisor_bits;
    if candidate >= 0 {
        let shifted = exact_shifted(divisor, candidate as usize)?;
        if exact_cmp(numerator, &shifted) != std::cmp::Ordering::Less {
            Ok(candidate)
        } else {
            Ok(candidate - 1)
        }
    } else if candidate <= -2 {
        Ok(-2)
    } else {
        let shifted = exact_shifted(numerator, 1)?;
        if exact_cmp(&shifted, divisor) != std::cmp::Ordering::Less {
            Ok(-1)
        } else {
            Ok(-2)
        }
    }
}

/// Return the binary64 fraction bits of the exactly normalized integer
/// (significand in [1, 2)), along with its original leading-bit exponent.
fn exact_normalized_fraction(value: &Exact) -> Option<(u64, i64)> {
    let first = value.iter().position(|&word| word != 0)?;
    let offset = value[first].trailing_zeros() as usize;
    let bit_length = exact_bits(value);
    let width = bit_length - (first * 64 + offset);
    if width > 53 {
        return None;
    }
    let mut significand = value[first] >> offset;
    if width > 64 - offset {
        significand |= value[first + 1] << (64 - offset);
    }
    let fraction = (significand << (53 - width)) & ((1_u64 << 52) - 1);
    Some((fraction, bit_length as i64 - 1))
}

fn fast_weighted_ratio(numerator: &Exact, denominator: &Exact, negative: bool) -> Option<f64> {
    let (numerator_fraction, numerator_top) = exact_normalized_fraction(numerator)?;
    let (denominator_fraction, denominator_top) = exact_normalized_fraction(denominator)?;
    let exponent = numerator_top - denominator_top + NUMERATOR_BASE_EXPONENT - WEIGHT_BASE_EXPONENT;
    if !(-1075..=1024).contains(&exponent) {
        return None;
    }
    // With at most 53 bits from the lowest to the highest set bit, each
    // normalized significand is exact. Splitting the exponent difference
    // keeps both operands normal (unbiased exponents in [-538, 538]) and
    // preserves the exact scaled ratio, so the operand error is zero.
    // Binary64 division rounds the actual ratio once, to nearest with ties to
    // even, including subnormals. Rounding is symmetric, so the sign can be
    // applied afterward, even for zero. Leave overflow to the exact path.
    let numerator_exponent = exponent / 2;
    let denominator_exponent = numerator_exponent - exponent;
    let numerator_bits = (((numerator_exponent + 1023) as u64) << 52) | numerator_fraction;
    let denominator_bits = (((denominator_exponent + 1023) as u64) << 52) | denominator_fraction;
    let rounded = f64::from_bits(numerator_bits) / f64::from_bits(denominator_bits);
    rounded
        .is_finite()
        .then_some(if negative { -rounded } else { rounded })
}

/// Convert an exact ratio whose numerator and denominator use the fixed bases
/// above, rounded once to nearest, ties to even.
fn exact_weighted_ratio(
    numerator: &Exact,
    denominator: &Exact,
    negative: bool,
) -> Result<f64, String> {
    let sign = u64::from(negative) << 63;
    let exponent = exact_ratio_exponent(numerator, denominator)?;
    if exponent <= -2 {
        return Ok(f64::from_bits(sign));
    }
    if exponent < 52 {
        let significand = exact_div_rounded(numerator, denominator)?;
        return Ok(f64::from_bits(sign | significand));
    }
    if exponent > 2097 {
        return Err("重み付き平均が浮動小数点数の範囲を超えました。".into());
    }
    let scaled = exact_shifted(denominator, (exponent - 52) as usize)?;
    let mut significand = exact_div_rounded(numerator, &scaled)?;
    let mut exponent = exponent;
    if significand == 1_u64 << 53 {
        significand >>= 1;
        exponent += 1;
    }
    if exponent > 2097 {
        return Err("重み付き平均が浮動小数点数の範囲を超えました。".into());
    }
    let bits = sign | (((exponent - 51) as u64) << 52) | (significand & ((1_u64 << 52) - 1));
    Ok(f64::from_bits(bits))
}

fn weighted_average(
    values: &[f64],
    weights: &[f64],
    stop: &dyn Fn() -> bool,
) -> Result<f64, String> {
    let mut positive_weights = [0; EXACT_LIMBS];
    let mut negative_weights = [0; EXACT_LIMBS];
    let mut positive_terms = [0; EXACT_LIMBS];
    let mut negative_terms = [0; EXACT_LIMBS];
    for (&value, &weight) in values.iter().zip(weights) {
        cancelled(stop)?;
        if weight == 0. {
            continue;
        }
        let (weight_significand, weight_exponent) = dyadic_parts(weight);
        let weight_shift = (weight_exponent - WEIGHT_BASE_EXPONENT) as usize;
        let weight_target = if weight.is_sign_negative() {
            &mut negative_weights
        } else {
            &mut positive_weights
        };
        exact_add(weight_target, weight_significand as u128, weight_shift)?;
        if value == 0. {
            continue;
        }
        let (value_significand, value_exponent) = dyadic_parts(value);
        let product = value_significand as u128 * weight_significand as u128;
        let product_exp = value_exponent + weight_exponent;
        let term_shift = (product_exp - NUMERATOR_BASE_EXPONENT) as usize;
        let term_target = if value.is_sign_negative() ^ weight.is_sign_negative() {
            &mut negative_terms
        } else {
            &mut positive_terms
        };
        exact_add(term_target, product, term_shift)?;
    }
    cancelled(stop)?;
    let weight_order = exact_cmp(&positive_weights, &negative_weights);
    if weight_order == std::cmp::Ordering::Equal {
        return Err("重みの合計が 0 です。".into());
    }
    let mut denominator = if weight_order == std::cmp::Ordering::Greater {
        positive_weights
    } else {
        negative_weights
    };
    let smaller_weights = if weight_order == std::cmp::Ordering::Greater {
        negative_weights
    } else {
        positive_weights
    };
    exact_subtract(&mut denominator, &smaller_weights);
    // MAX + 2^970 is the nearest-even overflow threshold: the tie is between
    // MAX (odd significand) and 2^1024 (infinite exponent, even significand).
    // Smaller totals, including MAX + 1, round to finite MAX, while the exact
    // denominator stays unrounded for the final ratio.
    let mut overflow_threshold = [0; EXACT_LIMBS];
    exact_add(&mut overflow_threshold, ((1_u64 << 54) - 1) as u128, 2044)?;
    if exact_cmp(&denominator, &overflow_threshold) != std::cmp::Ordering::Less {
        return Err("重みの合計が浮動小数点数の範囲を超えました。".into());
    }
    let term_order = exact_cmp(&positive_terms, &negative_terms);
    if term_order == std::cmp::Ordering::Equal {
        return Ok(0.);
    }
    let mut numerator = if term_order == std::cmp::Ordering::Greater {
        positive_terms
    } else {
        negative_terms
    };
    let smaller_terms = if term_order == std::cmp::Ordering::Greater {
        negative_terms
    } else {
        positive_terms
    };
    exact_subtract(&mut numerator, &smaller_terms);
    let negative =
        (term_order == std::cmp::Ordering::Less) ^ (weight_order == std::cmp::Ordering::Less);
    if let Some(rounded) = fast_weighted_ratio(&numerator, &denominator, negative) {
        return Ok(rounded);
    }
    exact_weighted_ratio(&numerator, &denominator, negative)
}

/// First value of list input `index` (a scalar setting next to a list input).
fn setting(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or_else(|| "設定の値がありません。".to_string())?
        .number()
}

/// A whole-number setting in `0..=max`.
fn index_setting(lists: &[&[Value]], index: usize, max: usize) -> Result<usize, String> {
    let v = setting(lists, index)?;
    if v.fract() != 0. || !(0. ..=max as f64).contains(&v) {
        return Err("番号または個数が範囲外です。".into());
    }
    Ok(v as usize)
}

fn reciprocal_of(denominator: f64, message: &str) -> Result<f64, String> {
    if denominator.abs() <= POLE {
        Err(message.into())
    } else {
        Ok(1. / denominator)
    }
}

/// The origin is exactly representable. Nearby nonzero angles are not poles;
/// keep the conventional tolerance around other, approximate multiples of π.
fn checked_sine_for_reciprocal(angle: f64, message: &str) -> Result<f64, String> {
    let sine = angle.sin();
    if angle == 0. || (angle.abs() >= std::f64::consts::FRAC_PI_2 && sine.abs() <= POLE) {
        Err(message.into())
    } else {
        Ok(sine)
    }
}

/// Inclusive membership in the range between `p` and `q`, in either order.
fn between(x: f64, p: f64, q: f64) -> bool {
    (p.min(q)..=p.max(q)).contains(&x)
}

// ---------------------------------------------------------------- triangles

/// Compute the missing leg without squaring either input or subtracting
/// nearly equal squares. The caller has checked 0 < leg < hypotenuse.
fn missing_leg(hypotenuse: f64, leg: f64) -> f64 {
    let difference = (hypotenuse - leg) / hypotenuse;
    let ratio = leg / hypotenuse;
    hypotenuse * (difference * (1. + ratio)).min(1.).sqrt()
}

/// Right triangle from two of (alpha, beta, a, b, c); 0 means "not given".
/// The right angle is at C, `a` is opposite alpha, `b` opposite beta, `c` the hypotenuse.
fn right_triangle(v: [f64; 5]) -> Result<Vec<f64>, String> {
    if v.iter().any(|x| *x < 0.) {
        return Err("負の値は指定できません。".into());
    }
    let given = v.map(|x| x != 0.);
    if given.iter().filter(|g| **g).count() != 2 {
        return Err("5 つのうちちょうど 2 つを指定してください（0 は未指定）。".into());
    }
    let [al, be, sa, sb, sc] = given;
    let angle = |degrees: f64| -> Result<f64, String> {
        if degrees >= 90. {
            Err("直角三角形の鋭角は 90 度未満です。".into())
        } else {
            Ok(degrees.to_radians())
        }
    };
    let (a, b, c) = if al && be {
        return Err("角度 2 つだけでは大きさが決まりません。辺を 1 つ指定してください。".into());
    } else if al || be {
        // For a supplied beta, use its sine directly rather than taking
        // cos(pi/2 - beta), which loses very small complementary angles.
        let (sin_alpha, cos_alpha) = if al {
            angle(v[0])?.sin_cos()
        } else {
            let (sin_beta, cos_beta) = angle(v[1])?.sin_cos();
            (cos_beta, sin_beta)
        };
        if sa {
            let hypotenuse = v[2] / sin_alpha;
            (v[2], hypotenuse * cos_alpha, hypotenuse)
        } else if sb {
            let hypotenuse = v[3] / cos_alpha;
            (hypotenuse * sin_alpha, v[3], hypotenuse)
        } else {
            (v[4] * sin_alpha, v[4] * cos_alpha, v[4])
        }
    } else if sa && sb {
        (v[2], v[3], v[2].hypot(v[3]))
    } else if sa {
        if v[2] >= v[4] {
            return Err("斜辺 c は辺 a より長くしてください。".into());
        }
        (v[2], missing_leg(v[4], v[2]), v[4])
    } else if sb && sc {
        if v[3] >= v[4] {
            return Err("斜辺 c は辺 b より長くしてください。".into());
        }
        (missing_leg(v[4], v[3]), v[3], v[4])
    } else {
        return Err("指定の組み合わせから求められません。".into());
    };
    if [a, b, c]
        .iter()
        .any(|side| !side.is_finite() || *side <= 0.)
    {
        return Err("辺の長さを正の有限値で表現できません。".into());
    }
    let alpha = a.atan2(b).to_degrees();
    let beta = b.atan2(a).to_degrees();
    Ok(vec![alpha, beta, a, b, c])
}

/// Angle opposite a side, using the half-angle identity. Scale all sides
/// before forming products; avoid acos close to 1 or -1.
fn angle_from_sides(opposite: f64, s1: f64, s2: f64) -> f64 {
    let scale = opposite.max(s1).max(s2);
    let (a, b, c) = (opposite / scale, s1 / scale, s2 / scale);
    // Form each triangle-inequality gap with the larger addend first.
    // Otherwise, a small side can disappear when two large sides coincide.
    let gap = |x: f64, y: f64, z: f64| ((x.max(y) - z) + x.min(y)).max(0.);
    let numerator = gap(a, b, c).sqrt() * gap(a, c, b).sqrt();
    let denominator = (a + b + c).sqrt() * gap(b, c, a).sqrt();
    2. * numerator.atan2(denominator)
}

/// General triangle from three of (A, B, C, a, b, c); 0 means "not given".
/// Side `a` is opposite angle `A`, and so on. Returns [A, B, C, a, b, c] in degrees.
fn triangle(v: [f64; 6]) -> Result<Vec<f64>, String> {
    if v.iter().any(|x| *x < 0.) {
        return Err("負の値は指定できません。".into());
    }
    if v.iter().filter(|x| **x != 0.).count() != 3 {
        return Err("6 つのうちちょうど 3 つを指定してください（0 は未指定）。".into());
    }
    let mut ang: [Option<f64>; 3] =
        std::array::from_fn(|k| (v[k] != 0.).then(|| v[k].to_radians()));
    let mut side: [Option<f64>; 3] = std::array::from_fn(|k| (v[k + 3] != 0.).then_some(v[k + 3]));
    if ang.iter().flatten().any(|a| *a >= PI) {
        return Err("三角形の角は 180 度未満です。".into());
    }
    let sides_given = side.iter().flatten().count();
    match sides_given {
        0 => return Err("少なくとも辺を 1 つ指定してください。".into()),
        1 => {
            // Two angles and one side: the third angle, then the law of sines.
            let missing = ang
                .iter()
                .position(Option::is_none)
                .ok_or("角が足りません。")?;
            let known: f64 = ang.iter().flatten().sum();
            let third = PI - known;
            if third <= 0. {
                return Err("角の合計が 180 度以上です。".into());
            }
            ang[missing] = Some(third);
            let angles = [
                ang[0].ok_or("角が足りません。")?,
                ang[1].ok_or("角が足りません。")?,
                ang[2].ok_or("角が足りません。")?,
            ];
            let known_side = side
                .iter()
                .position(Option::is_some)
                .ok_or("辺が足りません。")?;
            let ratio = side[known_side].ok_or("辺が足りません。")? / angles[known_side].sin();
            let sides = angles.map(|a| ratio * a.sin());
            return Ok(triangle_output(angles, sides));
        }
        2 => {
            let k = ang
                .iter()
                .position(Option::is_some)
                .ok_or("角が足りません。")?;
            let x = ang[k].ok_or("角が足りません。")?;
            if let Some(opposite) = side[k] {
                // Two sides and an angle opposite one of them (SSA).
                let j = (0..3)
                    .find(|j| *j != k && side[*j].is_some())
                    .ok_or("辺が足りません。")?;
                let y = side[j].ok_or("辺が足りません。")?;
                if opposite < y {
                    return Err("2 通りの三角形ができるため解けません。角の向かいの辺を、もう一方の辺より長くしてください。".into());
                }
                let other = (y * x.sin() / opposite).clamp(-1., 1.).asin();
                let rest = PI - x - other;
                if rest <= 0. {
                    return Err("三角形ができません。".into());
                }
                let m = 3 - k - j;
                let mut angles = [0.; 3];
                angles[k] = x;
                angles[j] = other;
                angles[m] = rest;
                let mut sides = [0.; 3];
                sides[k] = opposite;
                sides[j] = y;
                sides[m] = opposite * rest.sin() / x.sin();
                return Ok(triangle_output(angles, sides));
            }
            // Two sides and the angle between them (SAS): the opposite side by the law of cosines.
            let (y, z) = (
                side[(k + 1) % 3].ok_or("辺が足りません。")?,
                side[(k + 2) % 3].ok_or("辺が足りません。")?,
            );
            // Equivalent to the cosine law, but stable for small included
            // angles and very large or very small sides.
            let scale = y.max(z);
            let chord = 2. * (y / scale).sqrt() * (z / scale).sqrt() * (x / 2.).sin();
            side[k] = Some(scale * ((y - z) / scale).hypot(chord));
        }
        _ => {}
    }
    let sides = [
        side[0].ok_or("辺が足りません。")?,
        side[1].ok_or("辺が足りません。")?,
        side[2].ok_or("辺が足りません。")?,
    ];
    let [p, q, r] = sides;
    if sides.iter().any(|side| !side.is_finite() || *side <= 0.) {
        return Err("辺の長さを正の有限値で表現できません。".into());
    }
    let mut sorted = sides;
    sorted.sort_by(f64::total_cmp);
    // Subtract the largest two instead of adding the shorter sides:
    // this also retains the small side of a very skinny isosceles triangle.
    if sorted[0] <= sorted[2] - sorted[1] {
        return Err("この辺の長さでは三角形ができません。".into());
    }
    let angles = [
        angle_from_sides(p, q, r),
        angle_from_sides(q, p, r),
        angle_from_sides(r, p, q),
    ];
    if angles
        .iter()
        .any(|angle| !angle.is_finite() || *angle <= 0. || *angle >= PI)
    {
        return Err("三角形の角を有効な浮動小数点数で表現できません。".into());
    }
    Ok(triangle_output(angles, sides))
}

fn triangle_output(angles: [f64; 3], sides: [f64; 3]) -> Vec<f64> {
    let mut out: Vec<f64> = angles.iter().map(|a| a.to_degrees()).collect();
    out.extend(sides);
    out
}

// ---------------------------------------------------------------- item nodes

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let x = || num(a, 0);
    let y = || num(a, 1);
    match kind {
        K::MathGateMajority => {
            let votes = [bit(x()?)?, bit(y()?)?, bit(num(a, 2)?)?];
            flag(votes.iter().filter(|v| **v).count() >= 2)
        }
        K::MathLargerOrEqual => flag(x()? >= y()?),
        K::MathSmallerOrEqual => flag(x()? <= y()?),
        K::MathNotEqual => flag(x()? != y()?),
        K::MathPow2 => number(x()?.exp2()),
        K::MathPow10 => number(10f64.powf(x()?)),
        K::MathReciprocal => {
            let v = x()?;
            if v == 0. {
                return Err("0 の逆数は求められません。".into());
            }
            number(1. / v)
        }
        K::MathSinc => {
            let v = x()?;
            number(if v == 0. { 1. } else { v.sin() / v })
        }
        K::MathSecant => number(reciprocal_of(
            x()?.cos(),
            "正割は cos が 0 になる角では未定義です。",
        )?),
        K::MathCosecant => number(
            1. / checked_sine_for_reciprocal(x()?, "余割は sin が 0 になる角では未定義です。")?,
        ),
        K::MathCotangent => {
            let v = x()?;
            let s = checked_sine_for_reciprocal(v, "余接は sin が 0 になる角では未定義です。")?;
            number(v.cos() / s)
        }
        K::MathGoldenRatio => number(scale_golden_ratio(x()?)),
        K::MathEpsilon => number(x()? * f64::EPSILON),
        K::MathNaturalE => number(x()? * E),
        K::MathRightTriangle => {
            let v = [x()?, y()?, num(a, 2)?, num(a, 3)?, num(a, 4)?];
            many(right_triangle(v)?)
        }
        K::MathTriangle => {
            let v = [x()?, y()?, num(a, 2)?, num(a, 3)?, num(a, 4)?, num(a, 5)?];
            many(triangle(v)?)
        }
        K::MathDivideDomain2 => {
            let (u0, u1, v0, v1) = (x()?, y()?, num(a, 2)?, num(a, 3)?);
            let (cu, cv) = (num(a, 4)?, num(a, 5)?);
            if cu.fract() != 0.
                || cv.fract() != 0.
                || !(1. ..=64.).contains(&cu)
                || !(1. ..=64.).contains(&cv)
            {
                return Err("分割数は 1〜64 の整数です。".into());
            }
            let (cu, cv) = (cu as usize, cv as usize);
            // Compute each boundary once, preserving the original endpoints
            // and signed direction. Never emit collapsed cells accidentally.
            let bounds = |from: f64, to: f64, count: usize| -> Result<Vec<f64>, String> {
                let mut edges = Vec::with_capacity(count + 1);
                edges.push(from);
                for step in 1..count {
                    cancelled(stop)?;
                    edges.push(lerp(from, to, step as f64 / count as f64));
                }
                edges.push(to);
                if edges.iter().any(|x| !x.is_finite())
                    || edges
                        .windows(2)
                        .any(|w| (from < to && w[0] >= w[1]) || (from > to && w[0] <= w[1]))
                {
                    return Err(
                        "分割境界を数値精度で区別できません。分割数を減らしてください。".into(),
                    );
                }
                Ok(edges)
            };
            let u = bounds(u0, u1, cu)?;
            let v = bounds(v0, v1, cv)?;
            let mut out = Vec::with_capacity(cu * cv * 4);
            for vv in v.windows(2) {
                cancelled(stop)?;
                for uu in u.windows(2) {
                    out.extend([uu[0], uu[1], vv[0], vv[1]]);
                }
            }
            many(out)
        }
        K::MathIncludes2d => {
            let (u, v) = (x()?, y()?);
            flag(between(u, num(a, 2)?, num(a, 3)?) && between(v, num(a, 4)?, num(a, 5)?))
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

// ---------------------------------------------------------------- list nodes

fn scale_golden_ratio(x: f64) -> f64 {
    let bits = x.to_bits();
    let ticks = bits & !(1_u64 << 63);
    if (1..(1_u64 << 52)).contains(&ticks) {
        // A nonzero subnormal is n*2^-1074. Its magnitude after scaling
        // stays below 2^53 ticks, so this integer tick spacing also covers
        // any result in the first normal binade. sqrt(5*n*n) is irrational;
        // the ceiling after integer division rounds the exact value once.
        let n = ticks as u128;
        let rounded = (n + (5 * n * n).isqrt()).div_ceil(2);
        return f64::from_bits((bits & (1_u64 << 63)) | rounded as u64);
    }
    x * ((1. + 5_f64.sqrt()) * 0.5)
}

fn cumulative_products(list: &[Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    many(retained_product::prefixes(&numbers(list)?, stop)?)
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let list: &[Value] = lists.first().copied().unwrap_or(&[]);
    match kind {
        K::MathMassMultiplication => cumulative_products(list, stop),
        K::MathMassAddition => many(crate::number_aggregates::prefix_sums(
            &numbers(list)?,
            stop,
        )?),
        K::MathRelativeDifferences => {
            let Some((first, rest)) = list.split_first() else {
                return Ok(Vec::new());
            };
            let mut previous = first.number()?;
            let mut out = Vec::with_capacity(rest.len());
            for value in rest {
                let current = value.number()?;
                out.push(current - previous);
                previous = current;
            }
            many(out)
        }
        K::MathBounds => {
            if list.is_empty() {
                return Ok(Vec::new());
            }
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for value in list {
                let v = value.number()?;
                lo = crate::engine::ordered_min(lo, v);
                hi = crate::engine::ordered_max(hi, v);
            }
            many(vec![lo, hi])
        }
        K::MathTruncate => {
            let mut v = numbers(list)?;
            let factor = setting(lists, 1)?;
            if !(0. ..=1.).contains(&factor) {
                return Err("割合は 0〜1 にしてください。".into());
            }
            v.sort_by(f64::total_cmp);
            // Each cut removes a pair. Odd lists cannot remove their center
            // while taking the same number from both ends.
            let cut = ((v.len() as f64 * factor / 2.).round() as usize).min(v.len() / 2);
            if v.is_empty() {
                return Ok(Vec::new());
            }
            if cut.saturating_mul(2) >= v.len() {
                return Err("取り除く割合が大きすぎて、値が残りません。".into());
            }
            many(v[cut..v.len() - cut].to_vec())
        }
        K::MathWeightedAverage => {
            let values = numbers(list)?;
            let weights = numbers(lists.get(1).copied().unwrap_or(&[]))?;
            if values.len() != weights.len() {
                return Err("値と重みの個数が同じではありません。".into());
            }
            if values.is_empty() {
                return Ok(Vec::new());
            }
            many(vec![weighted_average(&values, &weights, stop)?])
        }
        K::MathBlur => {
            let mut v = numbers(list)?;
            let strength = setting(lists, 1)?;
            let rounds = index_setting(lists, 2, 64)?;
            let lock = bit(setting(lists, 3)?)?;
            if !(0. ..=1.).contains(&strength) {
                return Err("強さは 0〜1 にしてください。".into());
            }
            if strength == 0. {
                // Preserve the original cancellation cadence without blending.
                for _ in 0..rounds {
                    cancelled(stop)?;
                }
                return many(v);
            }
            let count = v.len();
            // One scratch buffer, swapped each round, instead of cloning per round.
            // Every slot is rewritten, so the buffer never carries stale values.
            let mut next = v.clone();
            for _ in 0..rounds {
                cancelled(stop)?;
                for k in 0..count {
                    if lock && (k == 0 || k + 1 == count) {
                        next[k] = v[k];
                        continue;
                    }
                    let mut sum = 0.;
                    let mut neighbours = 0.;
                    if k > 0 {
                        sum += v[k - 1];
                        neighbours += 1.;
                    }
                    if k + 1 < count {
                        sum += v[k + 1];
                        neighbours += 1.;
                    }
                    next[k] = if neighbours > 0. {
                        let blended = v[k] * (1. - strength) + strength * sum / neighbours;
                        if blended.is_finite() {
                            blended
                        } else {
                            // The mean and its convex blend are finite even if
                            // the legacy intermediate sum or blend overflowed.
                            let mean = if neighbours == 2. {
                                v[k - 1].midpoint(v[k + 1])
                            } else {
                                sum
                            };
                            lerp(v[k], mean, strength)
                        }
                    } else {
                        v[k]
                    };
                }
                std::mem::swap(&mut v, &mut next);
            }
            many(v)
        }
        K::MathInterpolateData => {
            let v = numbers(list)?;
            let t = setting(lists, 1)?;
            let wrap = bit(setting(lists, 2)?)?;
            if v.is_empty() {
                return Ok(Vec::new());
            }
            if !(0. ..=1.).contains(&t) {
                return Err("パラメータは 0〜1 にしてください。".into());
            }
            let count = v.len();
            let position = if wrap {
                t * count as f64
            } else {
                t * (count - 1) as f64
            };
            let base = (position.floor() as usize).min(count - 1);
            let frac = position - base as f64;
            let next = if wrap {
                (base + 1) % count
            } else {
                (base + 1).min(count - 1)
            };
            many(vec![lerp(v[base], v[next], frac)])
        }
        K::MathConsecutiveDomains => {
            let v = numbers(list)?;
            let additive = bit(setting(lists, 1)?)?;
            let mut out = Vec::new();
            if additive {
                let mut start = 0.;
                for length in &v {
                    out.extend([start, start + length]);
                    start += length;
                }
            } else {
                for w in v.windows(2) {
                    out.extend([w[0], w[1]]);
                }
            }
            many(out)
        }
        K::MathFindDomain => {
            let v = numbers(list)?;
            let x = setting(lists, 1)?;
            if v.len() % 2 != 0 {
                return Err("区間は 2 数値ずつ並べてください。".into());
            }
            let found = (0..v.len() / 2)
                .find(|k| between(x, v[2 * k], v[2 * k + 1]))
                .map_or(-1., |k| k as f64);
            many(vec![found])
        }
        K::MathBounds2d => {
            if list.is_empty() {
                return Ok(Vec::new());
            }
            let mut range = [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for value in list {
                let Value::Point(p) = value else {
                    return Err("点を接続してください。".into());
                };
                range[0] = range[0].min(p[0]);
                range[1] = range[1].max(p[0]);
                range[2] = range[2].min(p[1]);
                range[3] = range[3].max(p[1]);
            }
            many(range.to_vec())
        }
        K::MatrixSwapRows | K::MatrixSwapColumns => {
            let data = numbers(list)?;
            let rows = index_setting(lists, 1, 64)?;
            let cols = index_setting(lists, 2, 64)?;
            let (first, second) = (index_setting(lists, 3, 63)?, index_setting(lists, 4, 63)?);
            if rows == 0 || cols == 0 || data.len() != rows * cols {
                return Err("行列の要素数と行数・列数が一致しません。".into());
            }
            let limit = if kind == K::MatrixSwapRows {
                rows
            } else {
                cols
            };
            if first >= limit || second >= limit {
                return Err("入れ替える番号が範囲外です。".into());
            }
            let mut out = data;
            if kind == K::MatrixSwapRows {
                for col in 0..cols {
                    out.swap(first * cols + col, second * cols + col);
                }
            } else {
                for row in 0..rows {
                    out.swap(row * cols + first, row * cols + second);
                }
            }
            many(out)
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Number(*v)).collect()
    }
    fn item(kind: K, values: &[f64]) -> Result<Vec<f64>, String> {
        let owned = nums(values);
        let refs: Vec<&Value> = owned.iter().collect();
        run_item(kind, &refs, &|| false)?
            .iter()
            .map(Value::number)
            .collect()
    }
    fn list(kind: K, lists: &[&[f64]]) -> Result<Vec<f64>, String> {
        let owned: Vec<Vec<Value>> = lists.iter().map(|l| nums(l)).collect();
        let refs: Vec<&[Value]> = owned.iter().map(Vec::as_slice).collect();
        run_list(kind, &refs, &|| false)?
            .iter()
            .map(Value::number)
            .collect()
    }
    fn close(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9, "{got:?} vs {want:?}");
        }
    }

    #[test]
    fn every_kind_has_a_spec_and_nothing_else_does() {
        for kind in K::all() {
            assert_eq!(is_kind(*kind), spec(*kind).is_some(), "{kind:?}");
        }
        for kind in ITEM_KINDS {
            assert!(!is_list_kind(*kind), "{kind:?}");
        }
    }

    #[test]
    fn comparisons_and_majority() {
        assert_eq!(item(K::MathLargerOrEqual, &[2., 2.]), Ok(vec![1.]));
        assert_eq!(item(K::MathLargerOrEqual, &[1., 2.]), Ok(vec![0.]));
        assert_eq!(item(K::MathSmallerOrEqual, &[2., 2.]), Ok(vec![1.]));
        assert_eq!(item(K::MathSmallerOrEqual, &[3., 2.]), Ok(vec![0.]));
        assert_eq!(item(K::MathNotEqual, &[1., 2.]), Ok(vec![1.]));
        assert_eq!(item(K::MathNotEqual, &[2., 2.]), Ok(vec![0.]));
        assert_eq!(item(K::MathGateMajority, &[1., 1., 0.]), Ok(vec![1.]));
        assert_eq!(item(K::MathGateMajority, &[1., 0., 0.]), Ok(vec![0.]));
        assert_eq!(item(K::MathGateMajority, &[0., 0., 0.]), Ok(vec![0.]));
        assert!(item(K::MathGateMajority, &[2., 0., 0.]).is_err());
    }

    #[test]
    fn powers_reciprocal_and_trig() {
        close(&item(K::MathPow2, &[10.]).unwrap_or_default(), &[1024.]);
        close(&item(K::MathPow2, &[-1.]).unwrap_or_default(), &[0.5]);
        close(&item(K::MathPow10, &[3.]).unwrap_or_default(), &[1000.]);
        close(&item(K::MathReciprocal, &[4.]).unwrap_or_default(), &[0.25]);
        assert!(item(K::MathReciprocal, &[0.]).is_err());
        close(&item(K::MathSinc, &[0.]).unwrap_or_default(), &[1.]);
        close(
            &item(K::MathSinc, &[PI / 2.]).unwrap_or_default(),
            &[2. / PI],
        );
        close(&item(K::MathSecant, &[0.]).unwrap_or_default(), &[1.]);
        close(&item(K::MathSecant, &[PI / 3.]).unwrap_or_default(), &[2.]);
        close(
            &item(K::MathCosecant, &[PI / 6.]).unwrap_or_default(),
            &[2.],
        );
        close(
            &item(K::MathCotangent, &[PI / 4.]).unwrap_or_default(),
            &[1.],
        );
        assert!(item(K::MathSecant, &[PI / 2.]).is_err());
        assert!(item(K::MathCosecant, &[0.]).is_err());
        assert!(item(K::MathCotangent, &[0.]).is_err());
    }

    #[test]
    fn constants_scale_by_the_factor() {
        close(
            &item(K::MathGoldenRatio, &[1.]).unwrap_or_default(),
            &[1.618_033_988_749_895],
        );
        close(
            &item(K::MathGoldenRatio, &[2.]).unwrap_or_default(),
            &[3.236_067_977_499_79],
        );
        close(&item(K::MathNaturalE, &[1.]).unwrap_or_default(), &[E]);
        assert_eq!(item(K::MathEpsilon, &[1.]), Ok(vec![f64::EPSILON]));
    }

    #[test]
    fn right_triangle_from_any_two_values() {
        let want = [36.869_897_645_844_02, 53.130_102_354_155_98, 3., 4., 5.];
        close(
            &item(K::MathRightTriangle, &[0., 0., 3., 4., 0.]).unwrap_or_default(),
            &want,
        );
        close(
            &item(K::MathRightTriangle, &[0., 0., 3., 0., 5.]).unwrap_or_default(),
            &want,
        );
        close(
            &item(K::MathRightTriangle, &[0., 0., 0., 4., 5.]).unwrap_or_default(),
            &want,
        );
        assert!(item(K::MathRightTriangle, &[0., 0., 0., 0., 0.]).is_err());
        close(
            &item(K::MathRightTriangle, &[30., 0., 0., 0., 10.]).unwrap_or_default(),
            &[30., 60., 5., 75f64.sqrt(), 10.],
        );
        close(
            &item(K::MathRightTriangle, &[0., 60., 0., 0., 10.]).unwrap_or_default(),
            &[30., 60., 5., 75f64.sqrt(), 10.],
        );
        close(
            &item(K::MathRightTriangle, &[45., 0., 0., 2., 0.]).unwrap_or_default(),
            &[45., 45., 2., 2., 8f64.sqrt()],
        );
        assert!(item(K::MathRightTriangle, &[30., 60., 0., 0., 0.]).is_err());
        assert!(item(K::MathRightTriangle, &[0., 0., 5., 0., 3.]).is_err());
        assert!(item(K::MathRightTriangle, &[0., 0., 5., 0., 0.]).is_err());
    }

    #[test]
    fn general_triangle_by_each_case() {
        let want = [
            36.869_897_645_844_02,
            53.130_102_354_155_98,
            90.,
            3.,
            4.,
            5.,
        ];
        // Three sides.
        close(
            &item(K::MathTriangle, &[0., 0., 0., 3., 4., 5.]).unwrap_or_default(),
            &[want[0], want[1], want[2], 3., 4., 5.],
        );
        // Two sides and the angle between them.
        close(
            &item(K::MathTriangle, &[0., 0., 90., 3., 4., 0.]).unwrap_or_default(),
            &want,
        );
        // Two angles and a side.
        close(
            &item(
                K::MathTriangle,
                &[0., 53.130_102_354_155_98, 90., 3., 0., 0.],
            )
            .unwrap_or_default(),
            &want,
        );
        close(
            &item(
                K::MathTriangle,
                &[36.869_897_645_844_02, 0., 90., 0., 0., 5.],
            )
            .unwrap_or_default(),
            &want,
        );
        // Two sides and an angle opposite the longer one.
        close(
            &item(K::MathTriangle, &[0., 0., 90., 0., 4., 5.]).unwrap_or_default(),
            &want,
        );
        // Equilateral.
        close(
            &item(K::MathTriangle, &[60., 60., 0., 2., 0., 0.]).unwrap_or_default(),
            &[60., 60., 60., 2., 2., 2.],
        );
        // Too short, ambiguous, too many or too few values, no side.
        assert!(item(K::MathTriangle, &[0., 0., 0., 1., 2., 5.]).is_err());
        assert!(item(K::MathTriangle, &[30., 0., 0., 3., 5., 0.]).is_err());
        assert!(item(K::MathTriangle, &[0., 0., 0., 3., 4., 0.]).is_err());
        assert!(item(K::MathTriangle, &[60., 60., 60., 0., 0., 0.]).is_err());
        assert!(item(K::MathTriangle, &[100., 90., 0., 5., 0., 0.]).is_err());
    }

    #[test]
    fn domain2_preserves_direction_and_rejects_unrepresentable_cells() {
        assert_eq!(
            item(K::MathDivideDomain2, &[2., 0., 4., 2., 2., 2.]),
            Ok(vec![
                2., 1., 4., 3., 1., 0., 4., 3., 2., 1., 3., 2., 1., 0., 3., 2.,
            ])
        );
        let next = f64::from_bits(1_f64.to_bits() + 1);
        for (a, b) in [(1., next), (next, 1.)] {
            assert!(item(K::MathDivideDomain2, &[a, b, 0., 1., 2., 1.]).is_err());
            assert_eq!(
                item(K::MathDivideDomain2, &[a, b, 0., 1., 1., 1.]),
                Ok(vec![a, b, 0., 1.])
            );
        }
        assert_eq!(
            item(K::MathDivideDomain2, &[1., 1., 0., 1., 2., 1.]),
            Ok(vec![1., 1., 0., 1., 1., 1., 0., 1.])
        );
        for bad in [0., 1.5, 65., f64::NAN, f64::INFINITY] {
            assert!(item(K::MathDivideDomain2, &[0., 1., 0., 1., bad, 1.]).is_err());
        }
    }

    #[test]
    fn triangle_solvers_are_scale_invariant() {
        for scale in [1e-200, 1e200] {
            let (a, b, c) = (3. * scale, 4. * scale, 5. * scale);
            for args in [[0., 0., a, 0., c], [0., 0., 0., b, c]] {
                let got = item(K::MathRightTriangle, &args).unwrap();
                close(&got[..2], &[36.869_897_645_844_02, 53.130_102_354_155_98]);
                close(
                    &[got[2] / scale, got[3] / scale, got[4] / scale],
                    &[3., 4., 5.],
                );
            }
            for args in [[0., 0., 0., a, b, c], [0., 0., 90., a, b, 0.]] {
                let got = item(K::MathTriangle, &args).unwrap();
                close(
                    &got[..3],
                    &[36.869_897_645_844_02, 53.130_102_354_155_98, 90.],
                );
                close(
                    &[got[3] / scale, got[4] / scale, got[5] / scale],
                    &[3., 4., 5.],
                );
            }
        }
        let tiny_beta = 1e-10;
        let got = item(K::MathRightTriangle, &[0., tiny_beta, 0., 0., 10.]).unwrap();
        assert!((got[1] / tiny_beta - 1.).abs() < 1e-12);

        let hypotenuse: f64 = 1e200;
        let leg = f64::from_bits(hypotenuse.to_bits() - 1);
        let got = item(K::MathRightTriangle, &[0., 0., leg, 0., hypotenuse]).unwrap();
        assert!(got[3].is_finite() && got[3] > 0.);
        let normalized = got[3] / hypotenuse;
        let expected = ((hypotenuse - leg) / hypotenuse * (1. + leg / hypotenuse)).sqrt();
        assert!((normalized / expected - 1.).abs() < 1e-12);
        let skinny = item(K::MathTriangle, &[0., 0., 0., 1e-20, 1., 1.]).unwrap();
        assert!((skinny[0].to_radians() / 1e-20 - 1.).abs() < 1e-12);
        close(&skinny[1..3], &[90., 90.]);
        assert!(item(K::MathTriangle, &[0., 0., 0., 1e200, 1e200, 2e200]).is_err());
    }

    #[test]
    fn domain_helpers_in_two_dimensions() {
        close(
            &item(K::MathDivideDomain2, &[0., 2., 0., 1., 2., 2.]).unwrap_or_default(),
            &[
                0., 1., 0., 0.5, 1., 2., 0., 0.5, 0., 1., 0.5, 1., 1., 2., 0.5, 1.,
            ],
        );
        assert!(item(K::MathDivideDomain2, &[0., 1., 0., 1., 0., 2.]).is_err());
        assert_eq!(
            item(K::MathIncludes2d, &[1., 1., 0., 1., 0., 1.]),
            Ok(vec![1.])
        );
        assert_eq!(
            item(K::MathIncludes2d, &[0.5, 2., 0., 1., 0., 1.]),
            Ok(vec![0.])
        );
        assert_eq!(
            item(K::MathIncludes2d, &[0.5, 0.5, 1., 0., 1., 0.]),
            Ok(vec![1.])
        );
        let points = [
            Value::Point([1., 5., 0.]),
            Value::Point([-2., 3., 9.]),
            Value::Point([4., -1., 0.]),
        ];
        let got = run_list(K::MathBounds2d, &[&points], &|| false)
            .map(|v| v.iter().filter_map(|x| x.number().ok()).collect::<Vec<_>>());
        assert_eq!(got, Ok(vec![-2., 4., -1., 5.]));
        assert!(run_list(K::MathBounds2d, &[&nums(&[1.])], &|| false).is_err());
    }

    #[test]
    fn running_totals_differences_and_bounds() {
        close(
            &list(K::MathMassAddition, &[&[1., 2., 3., 4.]]).unwrap_or_default(),
            &[1., 3., 6., 10.],
        );
        close(
            &list(K::MathMassMultiplication, &[&[1., 2., 3., 4.]]).unwrap_or_default(),
            &[1., 2., 6., 24.],
        );
        close(
            &list(K::MathRelativeDifferences, &[&[1., 4., 2., 2.]]).unwrap_or_default(),
            &[3., -2., 0.],
        );
        assert_eq!(list(K::MathRelativeDifferences, &[&[5.]]), Ok(vec![]));
        close(
            &list(K::MathBounds, &[&[3., -1., 7., 2.]]).unwrap_or_default(),
            &[-1., 7.],
        );
        assert_eq!(list(K::MathBounds, &[&[]]), Ok(vec![]));
    }

    #[test]
    fn blur_finite_extremes_keep_zero_sign_and_cancellation() {
        let high = f64::MAX;
        for (s, expected) in [(0.5, f64::MAX / 2.), (1., high)] {
            let out = list(K::MathBlur, &[&[high, 0., high], &[s], &[1.], &[1.]]).unwrap();
            assert_eq!(out, vec![high, expected, high]);
        }
        let zero = list(K::MathBlur, &[&[high, -0., high], &[0.], &[1.], &[1.]]).unwrap();
        assert_eq!(zero[1].to_bits(), (-0_f64).to_bits());
        let vals = nums(&[high, -0., high]);
        let strength = nums(&[0.]);
        let rounds = nums(&[2.]);
        let lock = nums(&[1.]);
        let calls = std::cell::Cell::new(0);
        let interrupted = run_list(K::MathBlur, &[&vals, &strength, &rounds, &lock], &|| {
            calls.set(calls.get() + 1);
            calls.get() == 2
        });
        assert!(interrupted.is_err());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn weighted_average_scales_representable_large_results() {
        // Direct products overflow while the weighted mean itself is finite.
        for value in [1e308, f64::MAX] {
            let got = list(K::MathWeightedAverage, &[&[value, value], &[1., 2.]]).unwrap();
            assert_eq!(got.len(), 1);
            assert!((got[0] / value - 1.).abs() < 1e-12, "{got:?}");
        }
    }

    #[test]
    fn weighted_average_keeps_mixed_magnitude_products() {
        // Normalizing both operands separately underflows both products here,
        // although the weighted mean is representable.
        let got = list(
            K::MathWeightedAverage,
            &[&[1e-308, 1e308], &[1e308, 1e-308]],
        )
        .unwrap();
        assert_eq!(got.len(), 1);
        assert!((got[0] / 2e-308 - 1.).abs() < 1e-12, "{got:?}");
    }

    #[test]
    fn weighted_average_accepts_totals_that_round_to_finite_max() {
        let max = f64::MAX;
        let half_ulp = 2_f64.powi(970);
        let below = half_ulp - 2_f64.powi(917);
        assert_eq!(
            list(K::MathWeightedAverage, &[&[1., 1.], &[max, 1.]]),
            Ok(vec![1.])
        );
        assert_eq!(
            list(K::MathWeightedAverage, &[&[1., 1.], &[max, below]]),
            Ok(vec![1.])
        );
        assert_eq!(
            list(K::MathWeightedAverage, &[&[1., 1.], &[-max, -below]]),
            Ok(vec![1.])
        );
        assert!(list(K::MathWeightedAverage, &[&[1., 1.], &[max, half_ulp]]).is_err());
        assert!(list(K::MathWeightedAverage, &[&[1., 1.], &[-max, -half_ulp]]).is_err());
        assert!(list(K::MathWeightedAverage, &[&[1., 1.], &[max, max]]).is_err());
    }

    #[test]
    fn weighted_average_rounds_adjacent_ties_to_even() {
        let lower = f64::from_bits(0x3ff0_0000_0000_0000);
        let upper = f64::from_bits(0x3ff0_0000_0000_0001);
        let next = f64::from_bits(0x3ff0_0000_0000_0002);
        assert_eq!(
            list(K::MathWeightedAverage, &[&[lower, upper], &[1., 1.]]),
            Ok(vec![lower])
        );
        assert_eq!(
            list(K::MathWeightedAverage, &[&[upper, next], &[1., 1.]]),
            Ok(vec![next])
        );
        assert_eq!(
            list(K::MathWeightedAverage, &[&[-lower, -upper], &[1., 1.]]),
            Ok(vec![-lower])
        );
        assert_eq!(
            list(K::MathWeightedAverage, &[&[-upper, -next], &[1., 1.]]),
            Ok(vec![-next])
        );
    }

    #[test]
    fn weighted_average_handles_subnormal_and_min_normal_rounding() {
        let min_subnormal = f64::from_bits(1);
        let twice_subnormal = f64::from_bits(2);
        let max_subnormal = f64::from_bits((1_u64 << 52) - 1);
        assert_eq!(
            list(
                K::MathWeightedAverage,
                &[&[min_subnormal, min_subnormal], &[1., 1.]]
            ),
            Ok(vec![min_subnormal])
        );
        assert_eq!(
            list(K::MathWeightedAverage, &[&[0., min_subnormal], &[1., 1.]]),
            Ok(vec![0.])
        );
        assert_eq!(
            list(
                K::MathWeightedAverage,
                &[&[min_subnormal, twice_subnormal], &[1., 1.]]
            ),
            Ok(vec![twice_subnormal])
        );
        assert_eq!(
            list(
                K::MathWeightedAverage,
                &[&[max_subnormal, f64::MIN_POSITIVE], &[1., 1.]]
            ),
            Ok(vec![f64::MIN_POSITIVE])
        );
    }

    #[test]
    fn weighted_ratio_fast_path_matches_exact_rounding() {
        let min_subnormal = f64::from_bits(1);
        let max_significand = (1_u128 << 53) - 1;
        let below_one = 1_f64.next_down();
        // Each integer is supplied as (significand, shift); the ratio also
        // includes the fixed 2^-1074 factor from the accumulators' bases.
        let cases = [
            // Ordinary inexact division, with a denominator crossing limbs.
            ((7, 1137), (3, 63), Some(7. / 3.), true),
            // Subnormal results, including both tie parities and signed zero.
            ((1, 0), (2, 0), Some(0.), true),
            ((2, 0), (3, 0), Some(min_subnormal), true),
            ((3, 0), (2, 0), Some(f64::from_bits(2)), true),
            ((max_significand, 0), (2, 0), Some(f64::MIN_POSITIVE), true),
            // A normal tie needs more than 53 bits in the numerator.
            (((1 << 53) + 1, 1021), (1, 0), Some(1.), false),
            // A wide denominator must also be left unrounded.
            ((1, 1127), ((1 << 53) + 1, 0), Some(below_one), false),
            // MAX, both sides of the overflow midpoint, the midpoint itself,
            // and an overflow with exact f64 division operands.
            ((max_significand, 2045), (1, 0), Some(f64::MAX), true),
            (((1 << 55) - 3, 2043), (1, 0), Some(f64::MAX), false),
            (((1 << 54) - 1, 2044), (1, 0), None, false),
            (((1 << 55) - 1, 2043), (1, 0), None, false),
            ((1, 2098), (1, 0), None, false),
        ];
        for ((n, n_shift), (d, d_shift), expected, uses_fast_path) in cases {
            let mut numerator = [0; EXACT_LIMBS];
            let mut denominator = [0; EXACT_LIMBS];
            exact_add(&mut numerator, n, n_shift).unwrap();
            exact_add(&mut denominator, d, d_shift).unwrap();
            for negative in [false, true] {
                let expected_bits = expected.map(|v| if negative { -v } else { v }.to_bits());
                let exact = exact_weighted_ratio(&numerator, &denominator, negative);
                let exact_bits = exact.ok().map(f64::to_bits);
                assert_eq!(exact_bits, expected_bits);
                let fast = fast_weighted_ratio(&numerator, &denominator, negative);
                assert_eq!(
                    fast.is_some(),
                    uses_fast_path,
                    "{n} / {d}, negative={negative}"
                );
                if let Some(fast) = fast {
                    assert_eq!(Some(fast.to_bits()), exact_bits);
                }
            }
        }
    }

    #[test]
    fn weighted_average_handles_signed_cancellation() {
        let cancelled = list(K::MathWeightedAverage, &[&[1., -1.], &[1., 1.]]).unwrap();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].to_bits(), 0);
        let reversed = list(K::MathWeightedAverage, &[&[1., -1.], &[-1., -1.]]).unwrap();
        assert_eq!(reversed.len(), 1);
        assert_eq!(reversed[0].to_bits(), 0);
        assert_eq!(
            list(
                K::MathWeightedAverage,
                &[&[1., 1., 7.], &[f64::MAX, -f64::MAX, 1.]]
            ),
            Ok(vec![7.])
        );
        assert!(list(K::MathWeightedAverage, &[&[1., 2.], &[f64::MAX, -f64::MAX]]).is_err());
    }

    #[test]
    fn truncate_weighted_average_blur_and_interpolation() {
        let ten: Vec<f64> = (1..=10).map(f64::from).collect();
        // 0.2 of ten values: one from each end.
        close(
            &list(K::MathTruncate, &[&ten, &[0.2]]).unwrap_or_default(),
            &[2., 3., 4., 5., 6., 7., 8., 9.],
        );
        close(
            &list(K::MathTruncate, &[&[5., 1., 9.], &[0.]]).unwrap_or_default(),
            &[1., 5., 9.],
        );
        assert!(list(K::MathTruncate, &[&[5., 1.], &[1.]]).is_err());
        assert!(list(K::MathTruncate, &[&[5., 1.], &[2.]]).is_err());
        close(
            &list(K::MathWeightedAverage, &[&[1., 2., 3.], &[1., 1., 2.]]).unwrap_or_default(),
            &[2.25],
        );
        assert!(list(K::MathWeightedAverage, &[&[1., 2.], &[1.]]).is_err());
        assert!(list(K::MathWeightedAverage, &[&[1., 2.], &[1., -1.]]).is_err());
        // Full strength with fixed ends: the spike is replaced by its neighbours' mean.
        close(
            &list(K::MathBlur, &[&[0., 10., 0.], &[1.], &[1.], &[1.]]).unwrap_or_default(),
            &[0., 0., 0.],
        );
        close(
            &list(K::MathBlur, &[&[0., 10., 0.], &[0.5], &[1.], &[1.]]).unwrap_or_default(),
            &[0., 5., 0.],
        );
        // Ends free: the first value moves toward its single neighbour.
        close(
            &list(K::MathBlur, &[&[0., 10.], &[1.], &[1.], &[0.]]).unwrap_or_default(),
            &[10., 0.],
        );
        close(
            &list(K::MathInterpolateData, &[&[0., 10., 20.], &[0.25], &[0.]]).unwrap_or_default(),
            &[5.],
        );
        close(
            &list(K::MathInterpolateData, &[&[0., 10., 20.], &[1.], &[0.]]).unwrap_or_default(),
            &[20.],
        );
        close(
            &list(K::MathInterpolateData, &[&[0., 10., 20.], &[0.5], &[1.]]).unwrap_or_default(),
            &[15.],
        );
        close(
            &list(K::MathInterpolateData, &[&[0., 10., 20.], &[1.], &[1.]]).unwrap_or_default(),
            &[0.],
        );
        assert!(list(K::MathInterpolateData, &[&[0., 1.], &[2.], &[0.]]).is_err());
    }

    #[test]
    fn interpolation_and_domain_division_handle_extreme_finite_endpoints() {
        let max = f64::MAX;
        assert_eq!(
            item(K::MathDivideDomain2, &[-max, max, 0., 1., 2., 1.]),
            Ok(vec![-max, 0., 0., 1., 0., max, 0., 1.])
        );
        assert_eq!(
            item(K::MathDivideDomain2, &[max, -max, 0., 1., 2., 1.]),
            Ok(vec![max, 0., 0., 1., 0., -max, 0., 1.])
        );
        for (t, want) in [(0., -max), (0.5, 0.), (1., max)] {
            assert_eq!(
                list(K::MathInterpolateData, &[&[-max, max], &[t], &[0.]]),
                Ok(vec![want])
            );
        }
        assert_eq!(
            list(K::MathInterpolateData, &[&[-max, max], &[1.], &[1.]]),
            Ok(vec![-max])
        );
        assert_eq!(
            list(K::MathInterpolateData, &[&[max], &[0.75], &[1.]]),
            Ok(vec![max])
        );
    }

    #[test]
    fn weighted_average_rejects_overflow_and_mismatched_empty_values() {
        assert!(list(K::MathWeightedAverage, &[&[0., 1.], &[f64::MAX, f64::MAX]]).is_err());
        assert!(list(K::MathWeightedAverage, &[&[], &[1.]]).is_err());
        assert_eq!(list(K::MathWeightedAverage, &[&[], &[]]), Ok(vec![]));
    }

    #[test]
    fn consecutive_domains_find_and_matrix_swaps() {
        close(
            &list(K::MathConsecutiveDomains, &[&[0., 2., 5.], &[0.]]).unwrap_or_default(),
            &[0., 2., 2., 5.],
        );
        close(
            &list(K::MathConsecutiveDomains, &[&[1., 2., 3.], &[1.]]).unwrap_or_default(),
            &[0., 1., 1., 3., 3., 6.],
        );
        assert_eq!(list(K::MathConsecutiveDomains, &[&[4.], &[0.]]), Ok(vec![]));
        let domains = [0., 1., 1., 3., 5., 4.];
        assert_eq!(list(K::MathFindDomain, &[&domains, &[1.]]), Ok(vec![0.]));
        assert_eq!(list(K::MathFindDomain, &[&domains, &[2.]]), Ok(vec![1.]));
        assert_eq!(list(K::MathFindDomain, &[&domains, &[4.5]]), Ok(vec![2.]));
        assert_eq!(list(K::MathFindDomain, &[&domains, &[9.]]), Ok(vec![-1.]));
        assert!(list(K::MathFindDomain, &[&[0., 1., 2.], &[0.]]).is_err());
        let m = [1., 2., 3., 4., 5., 6.];
        close(
            &list(K::MatrixSwapRows, &[&m, &[2.], &[3.], &[0.], &[1.]]).unwrap_or_default(),
            &[4., 5., 6., 1., 2., 3.],
        );
        close(
            &list(K::MatrixSwapColumns, &[&m, &[2.], &[3.], &[0.], &[2.]]).unwrap_or_default(),
            &[3., 2., 1., 6., 5., 4.],
        );
        assert!(list(K::MatrixSwapRows, &[&m, &[2.], &[3.], &[0.], &[2.]]).is_err());
        assert!(list(K::MatrixSwapRows, &[&m, &[3.], &[3.], &[0.], &[1.]]).is_err());
    }

    #[test]
    fn stop_request_cancels() {
        let owned = nums(&[1., 2.]);
        let refs: Vec<&Value> = owned.iter().collect();
        assert!(run_item(K::MathPow2, &refs, &|| true).is_err());
        assert!(run_list(K::MathBounds, &[&owned], &|| true).is_err());
    }
}
