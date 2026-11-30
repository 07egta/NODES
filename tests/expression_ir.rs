//! Differential tests for the bounded Expression IR (no external runtime).
use nodes::expr::{CompiledExpr, MAX_EXPR_NODES, parse};

fn assert_same(source: &str, vars: [f64; 4]) {
    let ast = parse(source).unwrap();
    let ir = CompiledExpr::compile(source).unwrap();
    assert!(ir.instruction_count() <= MAX_EXPR_NODES);
    match (ast.eval(vars), ir.eval(vars)) {
        (Ok(a), Ok(b)) => assert_eq!(a.to_bits(), b.to_bits(), "{source}: {vars:?}"),
        (Err(a), Err(b)) => assert_eq!(a, b, "{source}: {vars:?}"),
        (a, b) => panic!("{source}: {vars:?}: AST={a:?}, IR={b:?}"),
    }
}

#[test]
fn folds_constants_and_interns_ordered_subexpressions() {
    let ir = CompiledExpr::compile("sin(x*2)+sin(x*2)+(3*4)").unwrap();
    // x, 2, x*2, sin, add, 12, final add.
    assert_eq!(ir.instruction_count(), 7);
    assert_eq!(
        CompiledExpr::compile("sqrt(16)+2^3")
            .unwrap()
            .instruction_count(),
        1
    );
    assert_same("sin(x*2)+sin(x*2)+(3*4)", [0.25, 0., 0., 0.]);
}

#[test]
fn preserves_error_order_signed_zero_and_nonfinite_guards() {
    for source in [
        "x+(1/0)",
        "(1/0)+x",
        "sqrt(-1)+ln(0)",
        "sqrt(x)+ln(0)",
        "clamp(x,1,-1)",
        "lerp(-1e308,1e308,x)",
        "smoothstep(x,-1e308,1e308)",
        "atan2(-0,-1)+atan2(0,-1)",
        "atan2(x,-1)",
        "min(-0,0)",
        "x*0",
        "x+0",
        "(x+1)-1",
        "(x*x)+(x*x)",
        "0*(1/0)",
        "x^y",
        "x%y",
    ] {
        for x in [
            0.,
            -0.,
            1.,
            -1.,
            1e308,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert_same(source, [x, -0., 1., 2.]);
        }
    }
    assert_same("3*4", [f64::NAN; 4]);
    assert_same("atan2(-0,-1)", [0.; 4]);
}

#[test]
fn deterministic_generated_inputs_cover_supported_operation_families() {
    let sources = [
        "sin(x)+cos(y)+tan(z)",
        "sqrt(abs(x))+cbrt(y)",
        "asin(x)+acos(y)+atan(z)+atan2(x,y)",
        "sinh(x)+cosh(y)+tanh(z)",
        "min(x,y)+max(y,z)+hypot(x,w)",
        "floor(x)+ceil(y)+round(z)",
        "ln(abs(x))+log2(abs(y))+log10(abs(z))",
        "log1p(x)+expm1(y)+exp(z)",
        "clamp(x,-1,1)+lerp(y,z,w)+smoothstep(x,-1,1)",
        "((x+y)*(x+y))/(z-w)",
        "((x-y)^2)%(abs(w)+1)",
    ];
    let mut state = 0x1d6a_730f_ef47_9231_u64;
    for _ in 0..128 {
        let vars = std::array::from_fn(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 32) as i32 as f64) / 1_000_000_000.
        });
        for source in sources {
            assert_same(source, vars);
        }
    }
}

#[test]
fn compiler_retains_parser_limits() {
    for invalid in [
        "".to_string(),
        "clamp(1,2)".to_string(),
        "x+".repeat(200),
        format!("{}x{}", "(".repeat(30), ")".repeat(30)),
    ] {
        assert_eq!(
            CompiledExpr::compile(&invalid).unwrap_err(),
            parse(&invalid).unwrap_err()
        );
    }
}

/// Informational only; do not assert a wall-clock speedup on shared CI.
#[test]
#[ignore = "manual paired benchmark"]
fn bench_scalar_ir_against_ast() {
    use std::hint::black_box;
    use std::time::Instant;

    let source = "sin(x*2)+sin(x*2)+sin(x*2)+sqrt(25)+3*4";
    let ast = parse(source).unwrap();
    let ir = CompiledExpr::compile(source).unwrap();
    for round in 0..5 {
        let start = Instant::now();
        for i in 0..100_000 {
            black_box(
                ast.eval(black_box([f64::from(i) / 100_000., 0., 0., 0.]))
                    .unwrap(),
            );
        }
        let ast_time = start.elapsed();
        let start = Instant::now();
        for i in 0..100_000 {
            black_box(
                ir.eval(black_box([f64::from(i) / 100_000., 0., 0., 0.]))
                    .unwrap(),
            );
        }
        eprintln!(
            "round {round}: AST={ast_time:?} IR={:?} instructions={}",
            start.elapsed(),
            ir.instruction_count()
        );
    }
}
