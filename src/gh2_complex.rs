//! GH2-inspired complex arithmetic, with one [real, imaginary] pair per branch.
//! This adapter is deliberately not a native graph Complex port. A future
//! native type requires a coordinated model, cache, UI, and persistence migration.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use crate::engine::cancelled;
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, n};

const LIMIT: f64 = 1e12;
const KINDS: &[K] = &[
    K::Gh2ComplexPicker,
    K::Gh2ComplexPolar,
    K::Gh2ComplexConjugate,
    K::Gh2ComplexAdd,
    K::Gh2ComplexMultiply,
    K::Gh2ComplexMagnitude,
    K::Gh2ComplexArgument,
    K::Gh2ComplexReal,
    K::Gh2ComplexImaginary,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}

macro_rules! spec {
    ($label:literal, $description:literal, $keywords:literal, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "数値",
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: DataType::Number,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::Gh2ComplexPicker => spec!(
            "複素数入力",
            "実部・虚部から各枝に複素数を1個生成します。出力は数値2個 [実部, 虚部] です。",
            "complex picker rectangular real imaginary 複素数 入力",
            [
                n("real", "実部", 1., -LIMIT, LIMIT, 0.1),
                n("imaginary", "虚部", 0., -LIMIT, LIMIT, 0.1)
            ]
        ),
        K::Gh2ComplexPolar => spec!(
            "極形式の複素数",
            "絶対値と偏角（ラジアン）から各枝に [実部, 虚部] を作ります。",
            "complex polar magnitude phase radians 極形式 複素数",
            [
                n("radius", "絶対値", 1., 0., LIMIT, 0.1),
                n("angle", "偏角 (rad)", 0., -LIMIT, LIMIT, 0.01)
            ]
        ),
        K::Gh2ComplexConjugate => spec!(
            "複素共役",
            "[実部, 虚部] の虚部の符号を反転します。",
            "complex conjugate 共役 複素数",
            [g("z", "複素数 [実部, 虚部]", DataType::Number)]
        ),
        K::Gh2ComplexAdd => spec!(
            "複素数の和",
            "対応する枝にある複素数を足します。各入力は数値2個です。",
            "complex addition sum 複素数 加算",
            [
                g("a", "複素数 A", DataType::Number),
                g("b", "複素数 B", DataType::Number)
            ]
        ),
        K::Gh2ComplexMultiply => spec!(
            "複素数の積",
            "対応する枝にある複素数を掛けます。各入力は数値2個です。",
            "complex multiplication product 複素数 乗算",
            [
                g("a", "複素数 A", DataType::Number),
                g("b", "複素数 B", DataType::Number)
            ]
        ),
        K::Gh2ComplexMagnitude => spec!(
            "複素数の絶対値",
            "複素数の大きさを求めます。",
            "complex modulus magnitude absolute 複素数 絶対値",
            [g("z", "複素数", DataType::Number)]
        ),
        K::Gh2ComplexArgument => spec!(
            "複素数の偏角",
            "複素数の偏角をラジアンで返します。原点ではエラーになります。",
            "complex argument phase angle radians 複素数 偏角",
            [g("z", "複素数", DataType::Number)]
        ),
        K::Gh2ComplexReal => spec!(
            "複素数の実部",
            "複素数 [実部, 虚部] から実部を取り出します。",
            "complex real component 複素数 実部",
            [g("z", "複素数", DataType::Number)]
        ),
        K::Gh2ComplexImaginary => spec!(
            "複素数の虚部",
            "複素数 [実部, 虚部] から虚部を取り出します。",
            "complex imaginary component 複素数 虚部",
            [g("z", "複素数", DataType::Number)]
        ),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ComplexPair {
    re: f64,
    im: f64,
}

impl ComplexPair {
    fn new(re: f64, im: f64) -> Result<Self, String> {
        if re.is_finite() && im.is_finite() {
            Ok(Self { re, im })
        } else {
            Err("複素数が有限ではありません。".into())
        }
    }

    fn from_branch(values: &[Value]) -> Result<Self, String> {
        let [re, im] = values else {
            return Err("複素数には枝ごとに数値2個 [実部, 虚部] が必要です。".into());
        };
        Self::new(re.number()?, im.number()?)
    }

    fn values(self) -> Vec<Value> {
        vec![Value::Number(self.re), Value::Number(self.im)]
    }
}

fn scalar(values: &[Value]) -> Result<f64, String> {
    let [value] = values else {
        return Err("枝ごとに数値が1個必要です。".into());
    };
    value.number()
}

fn number(value: f64) -> Result<Vec<Value>, String> {
    if value.is_finite() {
        Ok(vec![Value::Number(value)])
    } else {
        Err("複素数の演算結果が有限ではありません。".into())
    }
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let input = |index| lists.get(index).copied().ok_or("入力がありません。".to_owned());
    let values = match kind {
        K::Gh2ComplexPicker => {
            ComplexPair::new(scalar(input(0)?)?, scalar(input(1)?)?)?.values()
        }
        K::Gh2ComplexPolar => {
            let radius = scalar(input(0)?)?;
            let angle = scalar(input(1)?)?;
            if radius < 0. {
                return Err("絶対値は0以上にしてください。".into());
            }
            let (sin, cos) = angle.sin_cos();
            ComplexPair::new(radius * cos, radius * sin)?.values()
        }
        K::Gh2ComplexConjugate => {
            let z = ComplexPair::from_branch(input(0)?)?;
            ComplexPair::new(z.re, -z.im)?.values()
        }
        K::Gh2ComplexAdd | K::Gh2ComplexMultiply => {
            let a = ComplexPair::from_branch(input(0)?)?;
            let b = ComplexPair::from_branch(input(1)?)?;
            if kind == K::Gh2ComplexAdd {
                ComplexPair::new(a.re + b.re, a.im + b.im)?.values()
            } else {
                ComplexPair::new(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re)?
                    .values()
            }
        }
        K::Gh2ComplexMagnitude => {
            let z = ComplexPair::from_branch(input(0)?)?;
            number(z.re.hypot(z.im))?
        }
        K::Gh2ComplexArgument => {
            let z = ComplexPair::from_branch(input(0)?)?;
            if z.re == 0. && z.im == 0. {
                return Err("原点の偏角は定義されません。".into());
            }
            number(z.im.atan2(z.re))?
        }
        K::Gh2ComplexReal | K::Gh2ComplexImaginary => {
            let z = ComplexPair::from_branch(input(0)?)?;
            number(if kind == K::Gh2ComplexReal { z.re } else { z.im })?
        }
        _ => return Err("複素数ノードではありません。".into()),
    };
    Ok(values)
}
