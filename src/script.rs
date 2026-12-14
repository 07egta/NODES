//! Sandboxed user scripts for the 「スクリプト」 node, powered by the `rhai` crate.
//!
//! Safety model (see docs/ARCHITECTURE.md, section "スクリプトのサンドボックス"):
//! * Rhai has no file, network or process access of its own, and we register none.
//!   `import` is removed with the `no_module` feature and `eval` is disabled.
//! * Hard Engine limits: operations, call depth, expression depth, string/array/map size.
//! * The script runs on a helper thread. The calling (worker) thread polls the existing
//!   cooperative cancel callback every few milliseconds and tells the script to stop
//!   through an atomic flag that `Engine::on_progress` checks on every operation.
//!   A wall-clock limit is checked in the same place.
//! * Native arrays and meshes are charged against a logical allocation budget. Meshes pass through the
//!   engine's normal `checked_tree` (size limits, finite coordinates, no zero-area faces).
//! * Every failure becomes a Japanese `Err(String)`; nothing here panics on bad input.
use crate::model::*;
use rhai::{Array, Dynamic, Engine, EvalAltResult, Map, OptimizationLevel, Position, Scope};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

pub const MAX_SCRIPT_BYTES: usize = 8 * 1024;
pub const MAX_OPERATIONS: u64 = 200_000;
pub const MAX_CALL_LEVELS: usize = 16;
pub const MAX_EXPR_DEPTH: usize = 64;
pub const MAX_FUNCTION_EXPR_DEPTH: usize = 32;
pub const MAX_STRING_SIZE: usize = 4_096;
pub const MAX_MAP_SIZE: usize = 1_000;
pub const TIME_LIMIT: Duration = Duration::from_secs(2);
const SCRIPT_STACK_BYTES: usize = 16 * 1024 * 1024;
const MAX_MERGE_PARTS: usize = 4_096;
const MAX_OUTPUT_BRANCHES: usize = 256;
const MAX_SCRIPT_VARIABLES: usize = 256;
const MAX_SCRIPT_FUNCTIONS: usize = 128;
const CANCELLED: &str = "計算を停止しました。";

type UnaryMathFunction = fn(f64) -> f64;
type BinaryMathFunction = fn(f64, f64) -> f64;

const fn number_input(key: &'static str, label: &'static str, default: f64) -> InputSpec {
    InputSpec {
        key,
        label,
        kind: DataType::Number,
        default: Some(default),
        min: -1e6,
        max: 1e6,
        step: 0.1,
        integer: false,
    }
}
static SCRIPT_INPUTS: [InputSpec; 5] = [
    number_input("a", "a", 8.),
    number_input("b", "b", 30.),
    number_input("c", "c", 25.),
    number_input("d", "d", 12.),
    InputSpec {
        key: "g",
        label: "g（形状・任意）",
        kind: DataType::Any,
        default: None,
        min: 0.,
        max: 0.,
        step: 0.,
        integer: false,
    },
];
pub static SCRIPT_SPEC: NodeSpec = NodeSpec {
    label: "スクリプト",
    category: "データ",
    description: "短いスクリプト（Rhai）で数値・点・メッシュとリストを作ります。入力 a〜d と形状 g、複数の結果を枝に分ける #{outputs: [...]} を使えます。",
    keywords: "script rhai code program 式 コード プログラム スクリプト 自由 関数",
    inputs: &SCRIPT_INPUTS,
    output: DataType::Any,
};

/// 例1: らせん階段（a=段数, b=半径, c=1段の回転角(度), d=1段の高さ）
pub const EXAMPLE_STAIRS: &str = "\
// a=段数  b=半径  c=1段ごとの回転角(度)  d=1段の高さ
let n = to_int(a);
let parts = [];
for i in 0..n {
    let ang = radians(c * i);
    let step = mesh_box(b * 0.5, b * 0.25, d * 0.4);
    step = mesh_rotate(step, c * i);
    step = mesh_move(step, b * cos(ang), b * sin(ang), d * i);
    parts.push(step);
}
mesh_merge(parts)
";
/// 例2: 数値のリスト（a=個数, b=振幅, c=1つごとの角度(度)）。「移動」の Z などへつなぐ。
pub const EXAMPLE_WAVE: &str = "\
// a=個数  b=振幅  c=1つごとの角度(度)  → 数値のリストを返す
let n = to_int(a);
let out = [];
for i in 0..n {
    out.push(b * sin(radians(c * i)));
}
out
";

/// Inputs handed to a script. A list with exactly one number becomes a plain number in the
/// script; any other length becomes an array. `geometry` is `None` when `g` is unconnected.
#[derive(Clone, Debug, Default)]
pub struct ScriptInputs {
    pub numbers: [Vec<f64>; 4],
    pub geometry: Option<Vec<Value>>,
}

#[derive(Clone)]
struct SPoint([f64; 3]);
#[derive(Clone)]
struct SMesh(Arc<Mesh>);

type ScriptResult<T> = Result<T, Box<EvalAltResult>>;

/// Evaluate a `Script` node (called from `cluster::evaluate_any`).
pub fn evaluate_node(
    node: &Node,
    outputs: &crate::engine::Outputs,
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    let mut inputs = ScriptInputs::default();
    for (slot, spec) in SCRIPT_SPEC.inputs.iter().take(4).enumerate() {
        if let Some(source) = node.inputs.get(spec.key) {
            let tree = linked(outputs, *source, spec.label)?;
            let mut list = Vec::new();
            for value in tree.branches.values().flatten() {
                if cancel() {
                    return Err(CANCELLED.into());
                }
                if list.len() == MAX_ITEMS {
                    return Err(format!("「{}」の入力が多すぎます。", spec.label));
                }
                list.push(
                    value
                        .number()
                        .map_err(|_| format!("「{}」には数値を接続してください。", spec.label))?,
                );
            }
            inputs.numbers[slot] = list;
        } else {
            let v = node
                .params
                .get(spec.key)
                .copied()
                .or(spec.default)
                .unwrap_or(0.);
            if !v.is_finite() || v < spec.min || v > spec.max {
                return Err(format!(
                    "「{}」は {} 〜 {} の範囲にしてください。",
                    spec.label, spec.min, spec.max
                ));
            }
            inputs.numbers[slot] = vec![v];
        }
    }
    if let Some(source) = node.inputs.get("g") {
        let tree = linked(outputs, *source, "g")?;
        let mut values = Vec::new();
        for value in tree.branches.values().flatten() {
            if cancel() {
                return Err(CANCELLED.into());
            }
            if values.len() == MAX_ITEMS {
                return Err("「g」の入力が多すぎます。".into());
            }
            values.push(value.clone());
        }
        inputs.geometry = Some(values);
    }
    let tree = run_script(&node.script, &inputs, cancel)?;
    crate::engine::checked_tree(tree, cancel)
}

fn linked<'a>(
    outputs: &'a crate::engine::Outputs,
    source: NodeId,
    label: &str,
) -> Result<&'a Tree, String> {
    match outputs.get(&source) {
        Some(Ok(t)) => Ok(t),
        Some(Err(_)) => Err(format!(
            "「{label}」の入力元にエラーがあります。上流の赤いノードを確認してください。"
        )),
        None => Err(format!("「{label}」の計算結果がありません。")),
    }
}

/// Run `source` in the sandbox. `cancel` is the engine's cooperative cancel callback.
/// Ordinary results use branch `{0}`; an explicit `#{outputs: [...]}` creates indexed branches.
/// Callers should still run `checked_tree` for full geometry validation.
pub fn run_script(
    source: &str,
    inputs: &ScriptInputs,
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    if source.len() > MAX_SCRIPT_BYTES {
        return Err(format!(
            "スクリプトが長すぎます（{} バイト）。上限は {} バイトです。",
            source.len(),
            MAX_SCRIPT_BYTES
        ));
    }
    if source.trim().is_empty() {
        return Err("スクリプトが空です。右側の「ノードの設定」で書いてください。".into());
    }
    if cancel() {
        return Err(CANCELLED.into());
    }
    let started = Instant::now();
    validate_inputs(inputs, &|| {
        if cancel() {
            Err(CANCELLED.into())
        } else if started.elapsed() >= TIME_LIMIT {
            Err(timeout_message())
        } else {
            Ok(())
        }
    })?;
    let stop = Arc::new(AtomicBool::new(false));
    let control = RunControl {
        stop: stop.clone(),
        started,
    };
    let (sender, receiver) = mpsc::channel();
    let source = source.to_owned();
    let inputs = inputs.clone();
    let handle = std::thread::Builder::new()
        .name("morphlet-script".into())
        .stack_size(SCRIPT_STACK_BYTES)
        .spawn(move || {
            let result = execute(&source, &inputs, control);
            let _ = sender.send(result);
        })
        .map_err(|e| format!("スクリプトを実行する準備に失敗しました: {e}"))?;
    let mut cancelled = false;
    let result = loop {
        match receiver.recv_timeout(Duration::from_millis(4)) {
            Ok(r) => break Some(r),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !cancelled && cancel() {
                    cancelled = true;
                    stop.store(true, Ordering::SeqCst);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break None,
        }
    };
    let _ = handle.join();
    if cancelled || cancel() {
        return Err(CANCELLED.into());
    }
    if started.elapsed() >= TIME_LIMIT {
        return Err(timeout_message());
    }
    result.unwrap_or_else(|| Err("スクリプトの実行中に内部エラーが起きました。".into()))
}

fn timeout_message() -> String {
    // Existing evaluator recognizes this marker and does not cache wall-clock failures.
    format!(
        "{} スクリプトの実行時間が上限（{} 秒）を超えました。",
        crate::optimization_nodes::TIMEOUT_ERROR,
        TIME_LIMIT.as_secs()
    )
}

#[derive(Clone)]
struct RunControl {
    stop: Arc<AtomicBool>,
    started: Instant,
}

impl RunControl {
    fn check(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) {
            Err(CANCELLED.into())
        } else if self.started.elapsed() >= TIME_LIMIT {
            Err(timeout_message())
        } else {
            Ok(())
        }
    }
}

// Validate host-provided values before copying them into Rhai. The interpreter's
// limits alone do not bound the work of converting externally supplied data.
fn validate_inputs(
    inputs: &ScriptInputs,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let mut weight = 0usize;
    for (index, list) in inputs.numbers.iter().enumerate() {
        if list.len() > MAX_ITEMS {
            return Err(format!(
                "入力 {} のリストが長すぎます。",
                ["a", "b", "c", "d"][index]
            ));
        }
        for number in list {
            check()?;
            if !number.is_finite() {
                return Err("入力に有限でない数値が含まれています。".into());
            }
        }
        weight = weight.saturating_add(list.len());
    }
    if let Some(values) = &inputs.geometry {
        if values.len() > MAX_ITEMS {
            return Err("「g」の入力が多すぎます。".into());
        }
        let mut curve_points = 0usize;
        for value in values {
            check()?;
            match value {
                Value::Number(n) if n.is_finite() => {}
                Value::Point(p) if p.iter().all(|v| v.is_finite() && v.abs() <= 1e9) => {}
                Value::Curve(c) => {
                    curve_points = curve_points.saturating_add(c.points.len());
                    if curve_points > MAX_ITEMS {
                        return Err("「g」の曲線を点に変換するとリストが長すぎます。".into());
                    }
                    for p in &c.points {
                        check()?;
                        if p.iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
                            return Err("「g」の曲線の座標が無効です。".into());
                        }
                    }
                }
                Value::Mesh(m) => {
                    if m.vertices.len() > MAX_VERTICES || m.triangles.len() > MAX_TRIANGLES {
                        return Err("「g」のメッシュが大きすぎます。".into());
                    }
                    // Charge before traversing even when several entries share one Arc.
                    if weight.saturating_add(value.weight()) > MAX_TOTAL_WEIGHT / 2 {
                        return Err("スクリプトの入力データの合計が大きすぎます。".into());
                    }
                    for p in &m.vertices {
                        check()?;
                        if p.iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
                            return Err("「g」のメッシュの座標が無効です。".into());
                        }
                    }
                    for triangle in &m.triangles {
                        check()?;
                        if triangle.iter().any(|&i| i as usize >= m.vertices.len()) {
                            return Err("「g」のメッシュの頂点番号が無効です。".into());
                        }
                    }
                }
                Value::Surface(_)
                | Value::Solid(_)
                | Value::Brep(_)
                | Value::Cage(_)
                | Value::Gcode(_)
                | Value::Plane(_) => {
                    return Err("精密形状・Gコード・平面はスクリプトで未対応です。".into());
                }
                _ => return Err("「g」に無効な数値または座標が含まれています。".into()),
            }
            weight = weight.saturating_add(value.weight().max(1));
            if weight > MAX_TOTAL_WEIGHT / 2 {
                return Err("スクリプトの入力データの合計が大きすぎます。".into());
            }
        }
    }
    check()
}

fn execute(source: &str, inputs: &ScriptInputs, control: RunControl) -> Result<Tree, String> {
    control.check()?;
    let engine = build_engine(control.clone());
    let ast = engine.compile(source).map_err(|e| {
        format!(
            "スクリプトの書き方に誤りがあります{}: {}",
            position_suffix(e.position()),
            e.err_type()
        )
    })?;
    control.check()?;
    let mut scope = Scope::new();
    for (slot, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
        scope.push_dynamic(name, numbers_to_dynamic(&inputs.numbers[slot]));
    }
    match &inputs.geometry {
        Some(values) => {
            let mut items = Vec::with_capacity(values.len());
            for value in values {
                control.check()?;
                items.push(value_to_dynamic(value));
            }
            let g = if items.len() == 1 {
                items.into_iter().next().unwrap_or(Dynamic::UNIT)
            } else {
                Dynamic::from_array(items)
            };
            scope.push_dynamic("g", g);
        }
        None => {
            scope.push_dynamic("g", Dynamic::UNIT);
        }
    }
    control.check()?;
    let result = engine.eval_ast_with_scope::<Dynamic>(&mut scope, &ast);
    control.check()?;
    let tree = output_tree(result.map_err(|e| describe_error(&e))?, &control)?;
    control.check()?;
    Ok(tree)
}

fn position_suffix(position: Position) -> String {
    match (position.line(), position.position()) {
        (Some(line), Some(column)) => format!("（{line} 行目、{column} 列目）"),
        (Some(line), None) => format!("（{line} 行目）"),
        _ => String::new(),
    }
}

fn describe_error(error: &EvalAltResult) -> String {
    let line = position_suffix(error.position());
    match error {
        EvalAltResult::ErrorTooManyOperations(..) => format!(
            "スクリプトの実行回数が上限（{MAX_OPERATIONS} 回）を超えたため止めました{line}。無限ループになっていないか確認してください。"
        ),
        EvalAltResult::ErrorTerminated(token, _) => {
            if token.to_string() == "timeout" {
                format!("{}{line}", timeout_message())
            } else {
                CANCELLED.to_string()
            }
        }
        EvalAltResult::ErrorDataTooLarge(what, _) => format!(
            "スクリプトのデータが大きすぎます{line}（{what}）。文字列は {MAX_STRING_SIZE} 文字、リストは {MAX_ITEMS} 個までです。"
        ),
        EvalAltResult::ErrorStackOverflow(..) => {
            format!("関数の呼び出しが深すぎます{line}（上限 {MAX_CALL_LEVELS} 段）。")
        }
        EvalAltResult::ErrorFunctionNotFound(signature, _) => {
            format!("使えない関数、または引数の数・型が合わない呼び出しです{line}: {signature}")
        }
        EvalAltResult::ErrorVariableNotFound(name, _) => {
            format!("変数「{name}」が見つかりません{line}。")
        }
        EvalAltResult::ErrorArithmetic(message, _) => {
            format!("計算できません{line}: {message}")
        }
        EvalAltResult::ErrorParsing(kind, _) => {
            format!("スクリプトの書き方に誤りがあります{line}: {kind}")
        }
        EvalAltResult::ErrorRuntime(value, _) => format!("{value}{line}"),
        other => format!("スクリプトを実行できません{line}: {other}"),
    }
}

fn build_engine(control: RunControl) -> Engine {
    let mut engine = Engine::new();
    engine.set_max_operations(MAX_OPERATIONS);
    engine.set_max_call_levels(MAX_CALL_LEVELS);
    engine.set_max_expr_depths(MAX_EXPR_DEPTH, MAX_FUNCTION_EXPR_DEPTH);
    engine.set_max_string_size(MAX_STRING_SIZE);
    engine.set_max_array_size(MAX_ITEMS);
    engine.set_max_map_size(MAX_MAP_SIZE);
    engine.set_max_variables(MAX_SCRIPT_VARIABLES);
    engine.set_max_functions(MAX_SCRIPT_FUNCTIONS);
    // Nothing is evaluated at compile time, so no native call escapes the progress checks.
    engine.set_optimization_level(OptimizationLevel::None);
    engine.disable_symbol("eval");
    engine.on_print(|_| {});
    engine.on_debug(|_, _, _| {});
    let progress = control.clone();
    engine.on_progress(move |ops| {
        if progress.stop.load(Ordering::Relaxed) {
            return Some(Dynamic::from("cancel".to_string()));
        }
        if ops % 64 == 0 && progress.started.elapsed() >= TIME_LIMIT {
            return Some(Dynamic::from("timeout".to_string()));
        }
        None
    });
    register_api(&mut engine, control);
    engine
}

fn num(d: &Dynamic) -> ScriptResult<f64> {
    let v = if let Ok(f) = d.as_float() {
        f
    } else if let Ok(i) = d.as_int() {
        i as f64
    } else {
        return Err("数値を渡してください。".into());
    };
    finite(v)
}
fn finite(v: f64) -> ScriptResult<f64> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err("計算結果が有限の数値になりません。".into())
    }
}
fn bounded(d: &Dynamic, name: &str, low: f64, high: f64) -> ScriptResult<f64> {
    let v = num(d)?;
    if v < low || v > high {
        return Err(format!("{name} は {low} 〜 {high} の範囲にしてください。").into());
    }
    Ok(v)
}

struct NativeBudget {
    weight: Cell<usize>,
    control: RunControl,
}

impl NativeBudget {
    fn check(&self) -> ScriptResult<()> {
        self.control.check().map_err(Into::into)
    }

    fn charge(&self, weight: usize) -> ScriptResult<()> {
        self.check()?;
        let total = self.weight.get().saturating_add(weight);
        if total > MAX_TOTAL_WEIGHT / 2 {
            return Err("スクリプトが作るデータの合計が大きすぎます。".into());
        }
        self.weight.set(total);
        Ok(())
    }
}

fn register_api(engine: &mut Engine, control: RunControl) {
    let budget = Rc::new(NativeBudget {
        weight: Cell::new(0),
        control,
    });
    engine.register_type_with_name::<SPoint>("Point");
    engine.register_type_with_name::<SMesh>("Mesh");
    engine.register_get("x", |p: &mut SPoint| p.0[0]);
    engine.register_get("y", |p: &mut SPoint| p.0[1]);
    engine.register_get("z", |p: &mut SPoint| p.0[2]);

    // Math. Arguments may be integers or floats (Rhai itself is strict about that).
    let unary: [(&str, UnaryMathFunction); 15] = [
        ("sin", f64::sin),
        ("cos", f64::cos),
        ("tan", f64::tan),
        ("asin", f64::asin),
        ("acos", f64::acos),
        ("atan", f64::atan),
        ("sqrt", f64::sqrt),
        ("exp", f64::exp),
        ("ln", f64::ln),
        ("abs", f64::abs),
        ("floor", f64::floor),
        ("ceil", f64::ceil),
        ("round", f64::round),
        ("radians", f64::to_radians),
        ("degrees", f64::to_degrees),
    ];
    for (name, f) in unary {
        engine.register_fn(name, move |x: Dynamic| -> ScriptResult<f64> {
            finite(f(num(&x)?))
        });
    }
    let binary: [(&str, BinaryMathFunction); 4] = [
        ("atan2", f64::atan2),
        ("pow", f64::powf),
        ("min", f64::min),
        ("max", f64::max),
    ];
    for (name, f) in binary {
        engine.register_fn(name, move |x: Dynamic, y: Dynamic| -> ScriptResult<f64> {
            finite(f(num(&x)?, num(&y)?))
        });
    }
    engine.register_fn("pi", || std::f64::consts::PI);
    engine.register_fn(
        "clamp",
        |x: Dynamic, low: Dynamic, high: Dynamic| -> ScriptResult<f64> {
            let (x, low, high) = (num(&x)?, num(&low)?, num(&high)?);
            if low > high {
                return Err("clamp は 最小 <= 最大 にしてください。".into());
            }
            Ok(x.clamp(low, high))
        },
    );
    engine.register_fn(
        "lerp",
        |a: Dynamic, b: Dynamic, t: Dynamic| -> ScriptResult<f64> {
            let (a, b, t) = (num(&a)?, num(&b)?, num(&t)?);
            finite(crate::math_nodes::lerp(a, b, t))
        },
    );
    // `n` evenly spaced numbers from a to b, both included (like the 「範囲」 node).
    // Rhai's built-in integer `range(a, b)` keeps its usual meaning.
    let b = budget.clone();
    engine.register_fn(
        "linspace",
        move |a: Dynamic, end: Dynamic, n: Dynamic| -> ScriptResult<Array> {
            let (a, end) = (num(&a)?, num(&end)?);
            let n = bounded(&n, "個数", 1., MAX_ITEMS as f64)?.round() as usize;
            b.charge(n)?;
            let mut out = Array::with_capacity(n);
            for i in 0..n {
                if i % 256 == 0 {
                    b.check()?;
                }
                let t = if n == 1 {
                    0.
                } else {
                    i as f64 / (n - 1) as f64
                };
                out.push(Dynamic::from(finite(crate::math_nodes::lerp(a, end, t))?));
            }
            Ok(out)
        },
    );

    engine.register_fn(
        "point",
        |x: Dynamic, y: Dynamic, z: Dynamic| -> ScriptResult<SPoint> {
            let p = [num(&x)?, num(&y)?, num(&z)?];
            if p.iter().any(|v| v.abs() > 1e9) {
                return Err("点の座標が大きすぎます。".into());
            }
            Ok(SPoint(p))
        },
    );

    // Native arrays and meshes share a cumulative logical allocation budget.
    let b = budget.clone();
    engine.register_fn(
        "mesh_box",
        move |w: Dynamic, d: Dynamic, h: Dynamic| -> ScriptResult<SMesh> {
            let mesh = box_mesh(
                bounded(&w, "幅", 0.01, 10_000.)?,
                bounded(&d, "奥行", 0.01, 10_000.)?,
                bounded(&h, "高さ", 0.01, 10_000.)?,
            );
            made(&b, mesh)
        },
    );
    let b = budget.clone();
    engine.register_fn(
        "mesh_cylinder",
        move |r: Dynamic, h: Dynamic, n: Dynamic| -> ScriptResult<SMesh> {
            let r = bounded(&r, "半径", 0.01, 10_000.)?;
            let h = bounded(&h, "高さ", 0.01, 10_000.)?;
            let n = bounded(&n, "分割数", 3., 256.)?.round() as usize;
            made(&b, cylinder_mesh(r, h, n))
        },
    );
    let b = budget.clone();
    engine.register_fn(
        "mesh_move",
        move |m: SMesh, x: Dynamic, y: Dynamic, z: Dynamic| -> ScriptResult<SMesh> {
            let d = [num(&x)?, num(&y)?, num(&z)?];
            transformed(&b, &m, |p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]])
        },
    );
    let b = budget.clone();
    engine.register_fn(
        "mesh_scale",
        move |m: SMesh, s: Dynamic| -> ScriptResult<SMesh> {
            let s = bounded(&s, "倍率", 0.001, 1_000.)?;
            transformed(&b, &m, |p| [p[0] * s, p[1] * s, p[2] * s])
        },
    );
    let b = budget.clone();
    engine.register_fn(
        "mesh_rotate",
        move |m: SMesh, degrees: Dynamic| -> ScriptResult<SMesh> {
            let (sin, cos) = num(&degrees)?.to_radians().sin_cos();
            transformed(&b, &m, |p| {
                [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos, p[2]]
            })
        },
    );
    let b = budget.clone();
    engine.register_fn(
        "mesh_merge",
        move |a: SMesh, c: SMesh| -> ScriptResult<SMesh> { merged(&b, &[a.0, c.0]) },
    );
    let b = budget.clone();
    engine.register_fn("mesh_merge", move |list: Array| -> ScriptResult<SMesh> {
        if list.is_empty() {
            return Err("まとめるメッシュが 1 つもありません。".into());
        }
        if list.len() > MAX_MERGE_PARTS {
            return Err(format!("まとめられるメッシュは {MAX_MERGE_PARTS} 個までです。").into());
        }
        let mut parts = Vec::with_capacity(list.len());
        for item in list {
            b.check()?;
            match item.try_cast::<SMesh>() {
                Some(m) => parts.push(m.0),
                None => return Err("リストにメッシュ以外が含まれています。".into()),
            }
        }
        merged(&b, &parts)
    });
    engine.register_fn("mesh_triangles", |m: SMesh| m.0.triangles.len() as i64);
    engine.register_fn("mesh_vertices", |m: SMesh| m.0.vertices.len() as i64);
}

fn charge_mesh(budget: &NativeBudget, vertices: usize, triangles: usize) -> ScriptResult<()> {
    if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
        return Err("メッシュが大きすぎます。分割数や個数を減らしてください。".into());
    }
    budget.charge(vertices.saturating_add(triangles.saturating_mul(3)))
}

fn made(budget: &NativeBudget, mesh: Mesh) -> ScriptResult<SMesh> {
    charge_mesh(budget, mesh.vertices.len(), mesh.triangles.len())?;
    Ok(SMesh(Arc::new(mesh)))
}
fn transformed(
    budget: &NativeBudget,
    m: &SMesh,
    f: impl Fn([f64; 3]) -> [f64; 3],
) -> ScriptResult<SMesh> {
    charge_mesh(budget, m.0.vertices.len(), m.0.triangles.len())?;
    let mut vertices = Vec::with_capacity(m.0.vertices.len());
    for (i, p) in m.0.vertices.iter().enumerate() {
        if i % 256 == 0 {
            budget.check()?;
        }
        let p = f(*p);
        if p.iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
            return Err("座標が大きすぎるか、無効な値になりました。".into());
        }
        vertices.push(p);
    }
    let mut triangles = Vec::with_capacity(m.0.triangles.len());
    for chunk in m.0.triangles.chunks(256) {
        budget.check()?;
        triangles.extend_from_slice(chunk);
    }
    Ok(SMesh(Arc::new(Mesh {
        vertices,
        triangles,
    })))
}

fn merged(budget: &NativeBudget, parts: &[Arc<Mesh>]) -> ScriptResult<SMesh> {
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    for part in parts {
        budget.check()?;
        vertices = vertices.saturating_add(part.vertices.len());
        triangles = triangles.saturating_add(part.triangles.len());
        if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
            return Err("まとめたメッシュが大きすぎます。".into());
        }
    }
    charge_mesh(budget, vertices, triangles)?;
    let mut out = Mesh {
        vertices: Vec::with_capacity(vertices),
        triangles: Vec::with_capacity(triangles),
    };
    for part in parts {
        let offset = out.vertices.len() as u32;
        for chunk in part.vertices.chunks(256) {
            budget.check()?;
            out.vertices.extend_from_slice(chunk);
        }
        for chunk in part.triangles.chunks(256) {
            budget.check()?;
            out.triangles.extend(
                chunk
                    .iter()
                    .map(|t| [t[0] + offset, t[1] + offset, t[2] + offset]),
            );
        }
    }
    Ok(SMesh(Arc::new(out)))
}

/// Closed box, XY-centred, base at Z=0, outward-facing triangles.
fn box_mesh(w: f64, d: f64, h: f64) -> Mesh {
    let (x, y) = (w / 2., d / 2.);
    Mesh {
        vertices: vec![
            [-x, -y, 0.],
            [x, -y, 0.],
            [x, y, 0.],
            [-x, y, 0.],
            [-x, -y, h],
            [x, -y, h],
            [x, y, h],
            [-x, y, h],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }
}
/// Closed cylinder, base at Z=0, `n` sides.
fn cylinder_mesh(r: f64, h: f64, n: usize) -> Mesh {
    let mut vertices = Vec::with_capacity(2 * n + 2);
    for z in [0., h] {
        for i in 0..n {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            vertices.push([r * a.cos(), r * a.sin(), z]);
        }
    }
    vertices.push([0., 0., 0.]);
    vertices.push([0., 0., h]);
    let (bottom, top) = (2 * n as u32, 2 * n as u32 + 1);
    let n32 = n as u32;
    let mut triangles = Vec::with_capacity(4 * n);
    for i in 0..n32 {
        let j = (i + 1) % n32;
        triangles.push([i, j, n32 + j]);
        triangles.push([i, n32 + j, n32 + i]);
        triangles.push([bottom, j, i]);
        triangles.push([top, n32 + i, n32 + j]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn numbers_to_dynamic(list: &[f64]) -> Dynamic {
    if list.len() == 1 {
        Dynamic::from(list[0])
    } else {
        Dynamic::from_array(list.iter().map(|v| Dynamic::from(*v)).collect())
    }
}
fn value_to_dynamic(value: &Value) -> Dynamic {
    match value {
        Value::Number(v) => Dynamic::from(*v),
        Value::Point(p) => Dynamic::from(SPoint(*p)),
        Value::Mesh(m) => Dynamic::from(SMesh(m.clone())),
        Value::Text(t) => Dynamic::from(t.to_string()),
        Value::Surface(_)
        | Value::Solid(_)
        | Value::Brep(_)
        | Value::Cage(_)
        | Value::Gcode(_)
        | Value::Plane(_) => Dynamic::UNIT, // rejected before conversion
        // A path is given to scripts as its list of indices; null as the unit value.
        Value::Path(p) => {
            Dynamic::from_array(p.iter().map(|n| Dynamic::from(f64::from(*n))).collect())
        }
        Value::Null => Dynamic::UNIT,
        // A curve is given to scripts as a list of points (open/closed is not kept).
        Value::Curve(c) => {
            Dynamic::from_array(c.points.iter().map(|p| Dynamic::from(SPoint(*p))).collect())
        }
    }
}

fn output_tree(result: Dynamic, control: &RunControl) -> Result<Tree, String> {
    let mut branches = BTreeMap::new();
    if result.is::<Map>() {
        let mut map = result
            .try_cast::<Map>()
            .ok_or("出力を読み取れませんでした。")?;
        if map.len() != 1 {
            return Err("複数結果は #{outputs: [...]} で指定してください。".into());
        }
        let outputs = map
            .remove("outputs")
            .and_then(|value| value.try_cast::<Array>())
            .ok_or("複数結果は #{outputs: [...]} で指定してください。")?;
        if outputs.is_empty() || outputs.len() > MAX_OUTPUT_BRANCHES {
            return Err(format!(
                "出力の枝は 1 〜 {MAX_OUTPUT_BRANCHES} 個にしてください。"
            ));
        }
        for (index, output) in outputs.into_iter().enumerate() {
            control.check()?;
            branches.insert(vec![index as u32], output_values(output, control)?);
        }
    } else {
        branches.insert(vec![0], output_values(result, control)?);
    }
    let tree = Tree { branches };
    if tree.item_count() > MAX_ITEMS || tree.weight() > MAX_TOTAL_WEIGHT / 2 {
        return Err("返したデータの合計が大きすぎます。".into());
    }
    Ok(tree)
}

fn output_values(result: Dynamic, control: &RunControl) -> Result<Vec<Value>, String> {
    if result.is_array() {
        let list = result
            .try_cast::<Array>()
            .ok_or("リストを読み取れませんでした。")?;
        if list.len() > MAX_ITEMS {
            return Err("返したリストが長すぎます。".into());
        }
        list.iter()
            .map(|value| {
                control.check()?;
                single_value(value)
            })
            .collect()
    } else {
        Ok(vec![single_value(&result)?])
    }
}
fn single_value(d: &Dynamic) -> Result<Value, String> {
    if d.is_unit() {
        return Err(
            "スクリプトの最後に値（数値・数値のリスト・点・メッシュ）を書いてください。".into(),
        );
    }
    if let Ok(f) = d.as_float() {
        return if f.is_finite() {
            Ok(Value::Number(f))
        } else {
            Err("結果が有限の数値ではありません。".into())
        };
    }
    if let Ok(i) = d.as_int() {
        return Ok(Value::Number(i as f64));
    }
    if d.is::<SPoint>() {
        return d
            .clone()
            .try_cast::<SPoint>()
            .map(|p| Value::Point(p.0))
            .ok_or_else(|| "点の出力を読み取れませんでした。".into());
    }
    if d.is::<SMesh>() {
        return d
            .clone()
            .try_cast::<SMesh>()
            .map(|m| Value::Mesh(m.0))
            .ok_or_else(|| "メッシュの出力を読み取れませんでした。".into());
    }
    Err(format!(
        "返せるのは数値・数値のリスト・点・メッシュ（のリスト）です（今回の型: {}）。",
        d.type_name()
    ))
}
