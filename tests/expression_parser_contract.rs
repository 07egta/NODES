//! Independent scalar parser contracts; both AST and IR must match literal expectations.
use nodes::expr::{CompiledExpr, MAX_EXPR_DEPTH, MAX_EXPR_LEN, MAX_EXPR_NODES, parse};

fn expect(source: &str, vars: [f64; 4], expected: f64) {
    let ast = parse(source).unwrap().eval(vars).unwrap();
    let ir = CompiledExpr::compile(source).unwrap().eval(vars).unwrap();
    for actual in [ast, ir] {
        assert!(
            (actual - expected).abs() <= 1e-12 * expected.abs().max(1.),
            "{source}: {actual} != {expected}"
        );
    }
}

fn reject(source: &str) {
    let error = parse(source).unwrap_err();
    assert!(!error.is_empty(), "{source}");
    assert_eq!(CompiledExpr::compile(source).unwrap_err(), error);
}

#[test]
fn precedence_associativity_and_unary_signs() {
    for (source, expected) in [
        ("2+3*4", 14.),
        ("(2+3)*4", 20.),
        ("20/5*2", 8.),
        ("20-5-3", 12.),
        ("2^3^2", 512.),
        ("-2^2", -4.),
        ("(-2)^2", 4.),
        ("2^-2", 0.25),
        ("2^−2", 0.25),
        ("2*-3", -6.),
        ("--2+ +3", 5.),
        ("-7%3", 2.),
    ] {
        expect(source, [0.; 4], expected);
    }
}

#[test]
fn variables_constants_and_scientific_notation() {
    let vars = [2., 3., 4., 5.];
    for (source, expected) in [
        ("X+Y*Z-W", 9.),
        ("w-z+y-x", 2.),
        ("x+x+y", 7.),
        ("1e-3", 0.001),
        ("1e−3", 0.001),
        ("２Ｅ−２", 0.02),
        (".5+2E+1", 20.5),
        ("π", std::f64::consts::PI),
        ("PI", std::f64::consts::PI),
        ("e", std::f64::consts::E),
    ] {
        expect(source, vars, expected);
    }
}

#[test]
fn nested_functions_and_japanese_input() {
    for (source, expected) in [
        ("SIN(π/2)+cos(0)", 2.),
        ("sqrt(abs(-9))+max(2,3)", 6.),
        ("clamp(lerp(0,8,0.5),1,3)", 3.),
        ("ｍｉｎ（３、２）×４", 8.),
        ("log2(8)+floor(2.9)+ceil(-1.2)", 4.),
    ] {
        expect(source, [0.; 4], expected);
    }
}

#[test]
fn malformed_calls_have_actionable_errors() {
    for (source, message) in [
        ("sin()", "値が 1 個必要"),
        ("max()", "値が 2 個必要"),
        ("max(1)", "値が 2 個必要"),
        ("max(1,2,3)", "値が 2 個必要"),
        ("max(,2)", "空の引数"),
        ("max(1,)", "空の引数"),
        ("max(1 2)", "コンマで区切"),
        ("max(1,2", "かっこが閉じていません"),
    ] {
        reject(source);
        let error = parse(source).unwrap_err();
        assert!(error.contains(message), "{source}: {error}");
    }
}

#[test]
fn syntax_rejects_non_math_and_incomplete_input() {
    for source in [
        "",
        "()",
        "(1+2",
        "1+2)",
        "2(3)",
        "1 2",
        "1..2",
        "1e+",
        "1e−",
        "x+",
        "2^^3",
        "x,y",
        "unknown",
        "unknown(1)",
        "x=1",
        "x;2",
        "x[0]",
        "x.foo",
        "system(1)",
        "import(1)",
        "1e999",
        "NaN",
        "Infinity",
    ] {
        reject(source);
    }
}

#[test]
fn bounds_and_runtime_errors_are_separate_from_syntax() {
    let max_len = format!("{}1", " ".repeat(MAX_EXPR_LEN - 1));
    expect(&max_len, [0.; 4], 1.);
    reject(&format!(" {max_len}"));
    let nested = |depth: usize| format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
    expect(&nested(MAX_EXPR_DEPTH), [0.; 4], 1.);
    reject(&nested(MAX_EXPR_DEPTH + 1));
    reject(&format!("{}1", "x+".repeat(MAX_EXPR_NODES / 2)));
    reject(&format!("{}1", "-".repeat(MAX_EXPR_DEPTH + 1)));
    for source in ["1/0", "1%0", "sqrt(-1)", "ln(0)", "0^-1", "x", "exp(1000)"] {
        let vars = [f64::NAN, 0., 0., 0.];
        let error = parse(source).unwrap().eval(vars).unwrap_err();
        assert_eq!(
            CompiledExpr::compile(source)
                .unwrap()
                .eval(vars)
                .unwrap_err(),
            error
        );
    }
}
