//! Safe, bounded GH1-inspired Path Mapper expression support.
//! The parent module owns Path and Tree validation; this module changes neither.
use super::{validate_path, validate_topology, Builder, Path, Tree, MAX_DEPTH};
use crate::model::{Value, MAX_ITEMS};
use std::collections::BTreeMap;

const MAX_RULES: usize = 32;
const MAX_EXPRESSION_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug)]
enum UnaryOp {
    Positive,
    Negative,
    Not,
}

#[derive(Clone, Copy, Debug)]
enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
}

#[derive(Clone, Copy, Debug)]
enum Function {
    If,
    Abs,
    Sqrt,
    Floor,
    Ceil,
    Round,
    Trunc,
    Min,
    Max,
    Pow,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Exp,
    Ln,
    Log10,
    Sign,
    Sqr,
    Clamp,
}

impl Function {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "if" => Self::If,
            "abs" => Self::Abs,
            "sqrt" => Self::Sqrt,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "round" => Self::Round,
            "trunc" => Self::Trunc,
            "min" => Self::Min,
            "max" => Self::Max,
            "pow" => Self::Pow,
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "asin" => Self::Asin,
            "acos" => Self::Acos,
            "atan" => Self::Atan,
            "atan2" => Self::Atan2,
            "exp" => Self::Exp,
            "ln" => Self::Ln,
            "log" | "log10" => Self::Log10,
            "sign" => Self::Sign,
            "sqr" => Self::Sqr,
            "clamp" => Self::Clamp,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::If => "if",
            Self::Abs => "abs",
            Self::Sqrt => "sqrt",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Round => "round",
            Self::Trunc => "trunc",
            Self::Min => "min",
            Self::Max => "max",
            Self::Pow => "pow",
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
            Self::Asin => "asin",
            Self::Acos => "acos",
            Self::Atan => "atan",
            Self::Atan2 => "atan2",
            Self::Exp => "exp",
            Self::Ln => "ln",
            Self::Log10 => "log10",
            Self::Sign => "sign",
            Self::Sqr => "sqr",
            Self::Clamp => "clamp",
        }
    }

    fn arity(self) -> usize {
        match self {
            Self::If | Self::Clamp => 3,
            Self::Min | Self::Max | Self::Pow | Self::Atan2 => 2,
            _ => 1,
        }
    }
}

#[derive(Clone, Debug)]
enum Expr {
    Number(f64),
    Variable(usize),
    ItemIndex,
    ItemCount,
    PathCount,
    PathIndex,
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Call(Function, Vec<Expr>),
}

#[derive(Clone, Copy)]
struct EvalContext {
    variables: [Option<u32>; 26],
    item_index: Option<usize>,
    item_count: usize,
    path_count: usize,
    path_index: usize,
}

impl Expr {
    fn uses_item_index(&self) -> bool {
        match self {
            Self::ItemIndex => true,
            Self::Unary(_, value) => value.uses_item_index(),
            Self::Binary(_, left, right) => {
                left.uses_item_index() || right.uses_item_index()
            }
            Self::Call(_, arguments) => arguments.iter().any(Self::uses_item_index),
            _ => false,
        }
    }

    fn eval(&self, context: &EvalContext) -> Result<f64, String> {
        let value = match self {
            Self::Number(value) => *value,
            Self::Variable(index) => context.variables[*index]
                .ok_or_else(|| format!("変数 {} に値がありません。", (b'A' + *index as u8) as char))?
                as f64,
            Self::ItemIndex => context
                .item_index
                .ok_or("この枝には要素index i がありません。")? as f64,
            Self::ItemCount => context.item_count as f64,
            Self::PathCount => context.path_count as f64,
            Self::PathIndex => context.path_index as f64,
            Self::Unary(operator, operand) => {
                let value = operand.eval(context)?;
                match operator {
                    UnaryOp::Positive => value,
                    UnaryOp::Negative => -value,
                    UnaryOp::Not => bool_number(value == 0.0),
                }
            }
            Self::Binary(BinaryOp::And, left, right) => {
                let left = left.eval(context)?;
                if left == 0.0 {
                    0.0
                } else {
                    bool_number(right.eval(context)? != 0.0)
                }
            }
            Self::Binary(BinaryOp::Or, left, right) => {
                let left = left.eval(context)?;
                if left != 0.0 {
                    1.0
                } else {
                    bool_number(right.eval(context)? != 0.0)
                }
            }
            Self::Binary(operator, left, right) => {
                let a = left.eval(context)?;
                let b = right.eval(context)?;
                match operator {
                    BinaryOp::Add => a + b,
                    BinaryOp::Subtract => a - b,
                    BinaryOp::Multiply => a * b,
                    BinaryOp::Divide => {
                        if b == 0.0 {
                            return Err("式で 0 による除算が発生しました。".into());
                        }
                        a / b
                    }
                    BinaryOp::Remainder => {
                        if b == 0.0 {
                            return Err("式で 0 による剰余演算が発生しました。".into());
                        }
                        a % b
                    }
                    BinaryOp::Power => a.powf(b),
                    BinaryOp::Less => bool_number(a < b),
                    BinaryOp::LessEqual => bool_number(a <= b),
                    BinaryOp::Greater => bool_number(a > b),
                    BinaryOp::GreaterEqual => bool_number(a >= b),
                    BinaryOp::Equal => bool_number(a == b),
                    BinaryOp::NotEqual => bool_number(a != b),
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                }
            }
            Self::Call(Function::If, arguments) => {
                if arguments.len() != 3 {
                    return Err("if 関数は 3 個の引数が必要です。".into());
                }
                if arguments[0].eval(context)? != 0.0 {
                    arguments[1].eval(context)?
                } else {
                    arguments[2].eval(context)?
                }
            }
            Self::Call(function, arguments) => {
                if arguments.len() != function.arity() {
                    return Err(format!(
                        "{} 関数は {} 個の引数が必要です。",
                        function.name(),
                        function.arity()
                    ));
                }
                let values = arguments
                    .iter()
                    .map(|argument| argument.eval(context))
                    .collect::<Result<Vec<_>, _>>()?;
                let a = values[0];
                let b = values.get(1).copied().unwrap_or(0.0);
                let c = values.get(2).copied().unwrap_or(0.0);
                match function {
                    Function::Abs => a.abs(),
                    Function::Sqrt => a.sqrt(),
                    Function::Floor => a.floor(),
                    Function::Ceil => a.ceil(),
                    Function::Round => a.round(),
                    Function::Trunc => a.trunc(),
                    Function::Min => a.min(b),
                    Function::Max => a.max(b),
                    Function::Pow => a.powf(b),
                    Function::Sin => a.sin(),
                    Function::Cos => a.cos(),
                    Function::Tan => a.tan(),
                    Function::Asin => a.asin(),
                    Function::Acos => a.acos(),
                    Function::Atan => a.atan(),
                    Function::Atan2 => a.atan2(b),
                    Function::Exp => a.exp(),
                    Function::Ln => a.ln(),
                    Function::Log10 => a.log10(),
                    Function::Sign => {
                        if a > 0.0 {
                            1.0
                        } else if a < 0.0 {
                            -1.0
                        } else {
                            0.0
                        }
                    }
                    Function::Sqr => a * a,
                    Function::Clamp => {
                        if b > c {
                            return Err("clamp の下限が上限を超えています。".into());
                        }
                        a.clamp(b, c)
                    }
                    Function::If => unreachable!(),
                }
            }
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Err("式の結果が有限値ではありません。".into())
        }
    }
}

fn bool_number(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

struct ExprParser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    position: usize,
    declared: [bool; 26],
    has_item_index: bool,
}

impl<'a> ExprParser<'a> {
    fn new(input: &'a str, declared: [bool; 26], has_item_index: bool) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            position: 0,
            declared,
            has_item_index,
        }
    }

    fn error(&self, message: &str) -> String {
        format!("位置 {}: {}", self.position + 1, message)
    }

    fn skip_whitespace(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.position += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_whitespace();
        self.bytes.get(self.position).copied()
    }

    fn consume_byte(&mut self, byte: u8) -> bool {
        self.skip_whitespace();
        if self.bytes.get(self.position) == Some(&byte) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn consume_pair(&mut self, pair: &str) -> bool {
        self.skip_whitespace();
        if self.input[self.position..].starts_with(pair) {
            self.position += pair.len();
            true
        } else {
            false
        }
    }

    fn consume_keyword(&mut self, keyword: &str) -> bool {
        self.skip_whitespace();
        if !self.input[self.position..].starts_with(keyword) {
            return false;
        }
        let end = self.position + keyword.len();
        if self.bytes.get(end).is_some_and(|byte| {
            byte.is_ascii_alphanumeric() || *byte == b'_'
        }) {
            return false;
        }
        self.position = end;
        true
    }

    fn parse_all(mut self) -> Result<Expr, String> {
        if self.input.len() > MAX_EXPRESSION_BYTES {
            return Err("式が長すぎます。".into());
        }
        let expression = self.parse_or()?;
        self.skip_whitespace();
        if self.position != self.bytes.len() {
            return Err(self.error("式の末尾に解釈できない文字があります。"));
        }
        Ok(expression)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut expression = self.parse_and()?;
        loop {
            let operator = if self.consume_pair("||") || self.consume_keyword("or") {
                Some(BinaryOp::Or)
            } else {
                None
            };
            let Some(operator) = operator else { break };
            let right = self.parse_and()?;
            expression = Expr::Binary(operator, Box::new(expression), Box::new(right));
        }
        Ok(expression)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut expression = self.parse_comparison()?;
        loop {
            let operator = if self.consume_pair("&&") || self.consume_keyword("and") {
                Some(BinaryOp::And)
            } else {
                None
            };
            let Some(operator) = operator else { break };
            let right = self.parse_comparison()?;
            expression = Expr::Binary(operator, Box::new(expression), Box::new(right));
        }
        Ok(expression)
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let mut expression = self.parse_addition()?;
        loop {
            let operator = if self.consume_pair("<=") {
                Some(BinaryOp::LessEqual)
            } else if self.consume_pair(">=") {
                Some(BinaryOp::GreaterEqual)
            } else if self.consume_pair("==") {
                Some(BinaryOp::Equal)
            } else if self.consume_pair("!=") {
                Some(BinaryOp::NotEqual)
            } else if self.consume_byte(b'<') {
                Some(BinaryOp::Less)
            } else if self.consume_byte(b'>') {
                Some(BinaryOp::Greater)
            } else {
                None
            };
            let Some(operator) = operator else { break };
            let right = self.parse_addition()?;
            expression = Expr::Binary(operator, Box::new(expression), Box::new(right));
        }
        Ok(expression)
    }

    fn parse_addition(&mut self) -> Result<Expr, String> {
        let mut expression = self.parse_multiplication()?;
        loop {
            let operator = if self.consume_byte(b'+') {
                Some(BinaryOp::Add)
            } else if self.consume_byte(b'-') {
                Some(BinaryOp::Subtract)
            } else {
                None
            };
            let Some(operator) = operator else { break };
            let right = self.parse_multiplication()?;
            expression = Expr::Binary(operator, Box::new(expression), Box::new(right));
        }
        Ok(expression)
    }

    fn parse_multiplication(&mut self) -> Result<Expr, String> {
        let mut expression = self.parse_unary()?;
        loop {
            let operator = if self.consume_byte(b'*') {
                Some(BinaryOp::Multiply)
            } else if self.consume_byte(b'/') {
                Some(BinaryOp::Divide)
            } else if self.consume_byte(b'%') {
                Some(BinaryOp::Remainder)
            } else {
                None
            };
            let Some(operator) = operator else { break };
            let right = self.parse_unary()?;
            expression = Expr::Binary(operator, Box::new(expression), Box::new(right));
        }
        Ok(expression)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.consume_byte(b'+') {
            return Ok(Expr::Unary(UnaryOp::Positive, Box::new(self.parse_unary()?)));
        }
        if self.consume_byte(b'-') {
            return Ok(Expr::Unary(UnaryOp::Negative, Box::new(self.parse_unary()?)));
        }
        if self.consume_byte(b'!') || self.consume_keyword("not") {
            return Ok(Expr::Unary(UnaryOp::Not, Box::new(self.parse_unary()?)));
        }
        self.parse_power()
    }

    fn parse_power(&mut self) -> Result<Expr, String> {
        let left = self.parse_primary()?;
        if self.consume_byte(b'^') {
            let right = self.parse_unary()?;
            Ok(Expr::Binary(
                BinaryOp::Power,
                Box::new(left),
                Box::new(right),
            ))
        } else {
            Ok(left)
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(b'(') => {
                self.position += 1;
                let expression = self.parse_or()?;
                if !self.consume_byte(b')') {
                    return Err(self.error("閉じ括弧 ) がありません。"));
                }
                Ok(expression)
            }
            Some(byte) if byte.is_ascii_digit() || byte == b'.' => self.parse_number(),
            Some(byte) if byte.is_ascii_alphabetic() || byte == b'_' => {
                self.parse_identifier()
            }
            Some(_) => Err(self.error("数値、変数、関数または括弧が必要です。")),
            None => Err(self.error("式が途中で終わっています。")),
        }
    }

    fn parse_number(&mut self) -> Result<Expr, String> {
        self.skip_whitespace();
        let start = self.position;
        let mut digits = 0usize;
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_digit)
        {
            self.position += 1;
            digits += 1;
        }
        if self.bytes.get(self.position) == Some(&b'.') {
            self.position += 1;
            while self
                .bytes
                .get(self.position)
                .is_some_and(u8::is_ascii_digit)
            {
                self.position += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return Err(self.error("数値の形式が正しくありません。"));
        }
        if self.bytes.get(self.position).is_some_and(|byte| *byte == b'e' || *byte == b'E') {
            self.position += 1;
            if self.bytes.get(self.position).is_some_and(|byte| *byte == b'+' || *byte == b'-') {
                self.position += 1;
            }
            let exponent_start = self.position;
            while self
                .bytes
                .get(self.position)
                .is_some_and(u8::is_ascii_digit)
            {
                self.position += 1;
            }
            if exponent_start == self.position {
                return Err(self.error("指数部に数字がありません。"));
            }
        }
        let value = self.input[start..self.position]
            .parse::<f64>()
            .map_err(|_| self.error("数値を読み取れません。"))?;
        if !value.is_finite() {
            return Err(self.error("数値は有限値にしてください。"));
        }
        Ok(Expr::Number(value))
    }

    fn parse_identifier(&mut self) -> Result<Expr, String> {
        self.skip_whitespace();
        let start = self.position;
        while self.bytes.get(self.position).is_some_and(|byte| {
            byte.is_ascii_alphanumeric() || *byte == b'_'
        }) {
            self.position += 1;
        }
        let name = &self.input[start..self.position];
        if self.peek() == Some(b'(') {
            let function = Function::from_name(name)
                .ok_or_else(|| self.error("未対応の関数名です。"))?;
            self.position += 1;
            let mut arguments = Vec::new();
            if self.peek() != Some(b')') {
                loop {
                    arguments.push(self.parse_or()?);
                    if self.consume_byte(b',') {
                        continue;
                    }
                    break;
                }
            }
            if !self.consume_byte(b')') {
                return Err(self.error("関数の閉じ括弧 ) がありません。"));
            }
            if arguments.len() != function.arity() {
                return Err(format!(
                    "位置 {}: {} 関数は {} 個の引数が必要です。",
                    start + 1,
                    function.name(),
                    function.arity()
                ));
            }
            return Ok(Expr::Call(function, arguments));
        }

        if name.len() == 1 {
            let byte = name.as_bytes()[0];
            if byte.is_ascii_uppercase() {
                let index = usize::from(byte - b'A');
                if !self.declared[index] {
                    return Err(self.error("入力側で未定義の変数です。"));
                }
                return Ok(Expr::Variable(index));
            }
            if byte == b'i' {
                if !self.has_item_index {
                    return Err(self.error("要素index i を使うには入力側に (i) が必要です。"));
                }
                return Ok(Expr::ItemIndex);
            }
        }

        match name.to_ascii_lowercase().as_str() {
            "item_count" => Ok(Expr::ItemCount),
            "path_count" => Ok(Expr::PathCount),
            "path_index" => Ok(Expr::PathIndex),
            "pi" => Ok(Expr::Number(std::f64::consts::PI)),
            "e" => Ok(Expr::Number(std::f64::consts::E)),
            "true" => Ok(Expr::Number(1.0)),
            "false" => Ok(Expr::Number(0.0)),
            _ => Err(self.error("未定義の変数または識別子です。")),
        }
    }
}

fn parse_expression(
    input: &str,
    declared: [bool; 26],
    has_item_index: bool,
) -> Result<Expr, String> {
    ExprParser::new(input.trim(), declared, has_item_index).parse_all()
}

struct MaskParts<'a> {
    path: &'a str,
    item_index: Option<&'a str>,
}

fn split_mask(input: &str) -> Result<MaskParts<'_>, String> {
    let input = input.trim();
    if !input.starts_with('{') {
        return Err("パスは {A;B} 形式で開始してください。".into());
    }
    let close = input
        .find('}')
        .ok_or("パスの閉じ括弧 } がありません。")?;
    let path = &input[1..close];
    let tail = input[close + 1..].trim();
    if tail.is_empty() {
        return Ok(MaskParts {
            path,
            item_index: None,
        });
    }
    if !tail.starts_with('(') || !tail.ends_with(')') {
        return Err("要素indexは末尾に (i) または (式) で指定してください。".into());
    }
    let mut depth = 0usize;
    for (index, byte) in tail.bytes().enumerate() {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or("括弧の対応が正しくありません。")?;
                if depth == 0 && index + 1 != tail.len() {
                    return Err("要素indexの後ろに余分な文字があります。".into());
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err("要素indexの閉じ括弧 ) がありません。".into());
    }
    Ok(MaskParts {
        path,
        item_index: Some(&tail[1..tail.len() - 1]),
    })
}

#[derive(Clone, Copy)]
enum SourceToken {
    Literal(u32),
    Variable(usize),
}

struct SourceMask {
    path: Vec<SourceToken>,
    variables: [bool; 26],
    has_item_index: bool,
}

impl SourceMask {
    fn parse(input: &str) -> Result<Self, String> {
        let parts = split_mask(input)?;
        let mut path = Vec::new();
        let mut variables = [false; 26];
        for part in parts.path.split(';') {
            let token = part.trim();
            if token.is_empty() {
                return Err("入力パスに空の成分があります。".into());
            }
            let bytes = token.as_bytes();
            let parsed = if bytes.len() == 1 && bytes[0].is_ascii_uppercase() {
                let index = usize::from(bytes[0] - b'A');
                variables[index] = true;
                SourceToken::Variable(index)
            } else if bytes.iter().all(u8::is_ascii_digit) {
                let value = token
                    .parse::<u32>()
                    .map_err(|_| "入力パスの整数が範囲外です。")?;
                validate_path(&[value])?;
                SourceToken::Literal(value)
            } else {
                return Err("入力パスには A〜Z の変数または非負整数を指定してください。".into());
            };
            path.push(parsed);
            if path.len() > MAX_DEPTH {
                return Err("入力パスが深すぎます。".into());
            }
        }
        if path.is_empty() {
            return Err("入力パスに少なくとも 1 成分が必要です。".into());
        }
        let has_item_index = match parts.item_index {
            None => false,
            Some(index) if index.trim() == "i" => true,
            Some(_) => return Err("入力側の要素indexは (i) のみ指定できます。".into()),
        };
        Ok(Self {
            path,
            variables,
            has_item_index,
        })
    }

    fn match_path(&self, path: &[u32]) -> Option<[Option<u32>; 26]> {
        if path.len() != self.path.len() {
            return None;
        }
        let mut variables = [None; 26];
        for (&value, token) in path.iter().zip(&self.path) {
            match *token {
                SourceToken::Literal(expected) if expected != value => return None,
                SourceToken::Variable(index) => match variables[index] {
                    Some(previous) if previous != value => return None,
                    _ => variables[index] = Some(value),
                },
                _ => {}
            }
        }
        Some(variables)
    }
}

struct TargetMask {
    path: Vec<Expr>,
    item_index: Option<Expr>,
}

impl TargetMask {
    fn parse(
        input: &str,
        variables: [bool; 26],
        has_item_index: bool,
    ) -> Result<Self, String> {
        let parts = split_mask(input)?;
        let mut path = Vec::new();
        for part in parts.path.split(';') {
            let part = part.trim();
            if part.is_empty() {
                return Err("出力パスに空の成分があります。".into());
            }
            path.push(parse_expression(part, variables, has_item_index)?);
            if path.len() > MAX_DEPTH {
                return Err("出力パスが深すぎます。".into());
            }
        }
        if path.is_empty() {
            return Err("出力パスに少なくとも 1 成分が必要です。".into());
        }
        let item_index = parts
            .item_index
            .map(|expression| parse_expression(expression, variables, has_item_index))
            .transpose()?;
        Ok(Self { path, item_index })
    }

    fn uses_item_index(&self) -> bool {
        self.path.iter().any(Expr::uses_item_index)
            || self
                .item_index
                .as_ref()
                .is_some_and(Expr::uses_item_index)
    }

    fn evaluate_path(
        &self,
        context: &EvalContext,
        rule_number: usize,
    ) -> Result<Path, String> {
        let mut path = Vec::with_capacity(self.path.len());
        for (index, expression) in self.path.iter().enumerate() {
            let value = expression.eval(context).map_err(|error| {
                format!(
                    "規則 {} の出力パス第 {} 成分: {}",
                    rule_number,
                    index + 1,
                    error
                )
            })?;
            path.push(to_path_index(value).map_err(|error| {
                format!(
                    "規則 {} の出力パス第 {} 成分: {}",
                    rule_number,
                    index + 1,
                    error
                )
            })?);
        }
        validate_path(&path)
            .map_err(|error| format!("規則 {} の出力パス: {}", rule_number, error))?;
        Ok(path)
    }

    fn evaluate_item_index(
        &self,
        context: &EvalContext,
        rule_number: usize,
    ) -> Result<Option<usize>, String> {
        let Some(expression) = &self.item_index else {
            return Ok(None);
        };
        let value = expression
            .eval(context)
            .map_err(|error| format!("規則 {} の出力要素index: {}", rule_number, error))?;
        to_item_index(value)
            .map(Some)
            .map_err(|error| format!("規則 {} の出力要素index: {}", rule_number, error))
    }
}

struct Rule {
    source: SourceMask,
    target: TargetMask,
}

impl Rule {
    fn parse(input: &str, rule_number: usize) -> Result<Self, String> {
        if input.matches("->").count() != 1 {
            return Err(format!(
                "規則 {}: 左辺と右辺を 1 個の -> で区切ってください。",
                rule_number
            ));
        }
        let (source, target) = input
            .split_once("->")
            .ok_or_else(|| format!("規則 {} に -> がありません。", rule_number))?;
        let source = SourceMask::parse(source)
            .map_err(|error| format!("規則 {} の左辺: {}", rule_number, error))?;
        let target = TargetMask::parse(target, source.variables, source.has_item_index)
            .map_err(|error| format!("規則 {} の右辺: {}", rule_number, error))?;
        Ok(Self { source, target })
    }

    fn context(
        &self,
        variables: [Option<u32>; 26],
        item_index: Option<usize>,
        item_count: usize,
        path_count: usize,
        path_index: usize,
    ) -> EvalContext {
        EvalContext {
            variables,
            item_index: if self.source.has_item_index {
                item_index
            } else {
                None
            },
            item_count,
            path_count,
            path_index,
        }
    }
}

fn split_rules(input: &str) -> Vec<&str> {
    let bytes = input.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut braces = 0usize;
    let mut parentheses = 0usize;
    for (index, byte) in bytes.iter().copied().enumerate() {
        match byte {
            b'{' => braces = braces.saturating_add(1),
            b'}' => braces = braces.saturating_sub(1),
            b'(' => parentheses = parentheses.saturating_add(1),
            b')' => parentheses = parentheses.saturating_sub(1),
            _ => {}
        }
        if byte == b'|'
            && braces == 0
            && parentheses == 0
            && bytes.get(index + 1) != Some(&b'|')
            && (index == 0 || bytes[index - 1] != b'|')
        {
            parts.push(input[start..index].trim());
            start = index + 1;
        }
    }
    parts.push(input[start..].trim());
    parts
}

fn to_path_index(value: f64) -> Result<u32, String> {
    if !value.is_finite() || value.fract() != 0.0 || value < 0.0 || value > i32::MAX as f64 {
        return Err("パス成分は 0〜2147483647 の整数でなければなりません。".into());
    }
    Ok(value as u32)
}

fn to_item_index(value: f64) -> Result<usize, String> {
    if !value.is_finite()
        || value.fract() != 0.0
        || value < 0.0
        || value >= MAX_ITEMS as f64
    {
        return Err(format!(
            "出力要素indexは 0〜{} の整数でなければなりません。",
            MAX_ITEMS - 1
        ));
    }
    Ok(value as usize)
}

/// Apply ordered lexical path rules with a safe arithmetic expression subset.
/// Branch-only targets append collisions in numeric source-path order. Explicit
/// item-index targets require unique, dense zero-based positions because this
/// data model deliberately has no native Null item for sparse list slots.
pub(super) fn map(tree: &Tree, expression: &str) -> Result<Tree, String> {
    validate_topology(tree)?;
    if expression.len() > MAX_EXPRESSION_BYTES {
        return Err("パスマップが長すぎます。".into());
    }
    if expression.trim().is_empty() {
        return Err("パスマップの規則がありません。".into());
    }
    let parts = split_rules(expression);
    if parts.len() > MAX_RULES {
        return Err(format!("パスマップの規則は {} 個までです。", MAX_RULES));
    }
    let rules = parts
        .iter()
        .enumerate()
        .map(|(index, part)| Rule::parse(part, index + 1))
        .collect::<Result<Vec<_>, _>>()?;

    let path_count = tree.branches.len();
    let mut appended = Builder::default();
    let mut indexed: BTreeMap<Path, BTreeMap<usize, Value>> = BTreeMap::new();

    for (path_index, (path, items)) in tree.branches.iter().enumerate() {
        let selected = rules.iter().enumerate().find_map(|(index, rule)| {
            rule.source
                .match_path(path)
                .map(|variables| (index + 1, rule, variables))
        });
        let Some((rule_number, rule, variables)) = selected else {
            appended.append(path, items)?;
            continue;
        };

        let uses_item_index = rule.target.uses_item_index();
        let has_explicit_item_index = rule.target.item_index.is_some();
        if items.is_empty() {
            if uses_item_index {
                return Err(format!(
                    "規則 {}: 空枝 {} では要素index i を評価できません。",
                    rule_number,
                    super::path_text(path)
                ));
            }
            let context = rule.context(
                variables,
                None,
                items.len(),
                path_count,
                path_index,
            );
            let target_path = rule.target.evaluate_path(&context, rule_number)?;
            // Evaluate the target index too, so a constant invalid expression
            // is diagnosed even when the matching source branch is empty.
            rule.target
                .evaluate_item_index(&context, rule_number)?;
            if has_explicit_item_index {
                indexed.entry(target_path).or_default();
            } else {
                appended.append(&target_path, &[])?;
            }
            continue;
        }

        if uses_item_index || has_explicit_item_index {
            for (item_index, item) in items.iter().enumerate() {
                let context = rule.context(
                    variables,
                    Some(item_index),
                    items.len(),
                    path_count,
                    path_index,
                );
                let target_path = rule.target.evaluate_path(&context, rule_number)?;
                if let Some(target_index) =
                    rule.target.evaluate_item_index(&context, rule_number)?
                {
                    let branch = indexed.entry(target_path.clone()).or_default();
                    if branch.insert(target_index, item.clone()).is_some() {
                        return Err(format!(
                            "規則 {}: 出力枝 {} の要素index {} が重複しています。",
                            rule_number,
                            super::path_text(&target_path),
                            target_index
                        ));
                    }
                } else {
                    appended.append(&target_path, std::slice::from_ref(item))?;
                }
            }
        } else {
            let context = rule.context(
                variables,
                None,
                items.len(),
                path_count,
                path_index,
            );
            let target_path = rule.target.evaluate_path(&context, rule_number)?;
            appended.append(&target_path, items)?;
        }
    }

    let appended = appended.finish();
    let mut output = Builder::default();
    for (path, items) in &appended.branches {
        output.append(path, items)?;
    }
    for (path, slots) in indexed {
        if !slots.is_empty()
            && appended
                .branches
                .get(&path)
                .is_some_and(|items| !items.is_empty())
        {
            return Err(format!(
                "出力枝 {} に通常追加と明示的index配置が混在しています。",
                super::path_text(&path)
            ));
        }
        let mut items = Vec::with_capacity(slots.len());
        for (expected, (actual, value)) in slots.iter().enumerate() {
            if *actual != expected {
                return Err(format!(
                    "出力枝 {} の要素indexに空きがあります。{} の位置に Null が必要ですが、NODES の現行データ型では表現できません。",
                    super::path_text(&path),
                    expected
                ));
            }
            items.push(value.clone());
        }
        output.append(&path, &items)?;
    }
    Ok(output.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
        Tree {
            branches: branches
                .iter()
                .map(|(path, values)| {
                    (
                        path.to_vec(),
                        values.iter().map(|value| Value::Number(*value)).collect(),
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn expression_parser_checks_precedence_functions_and_booleans() {
        let expression = parse_expression(
            "if(B < 3 && i >= 0, (B % 2) + pow(i, 2), -1)",
            {
                let mut variables = [false; 26];
                variables[1] = true;
                variables
            },
            true,
        )
        .unwrap();
        let context = EvalContext {
            variables: {
                let mut variables = [None; 26];
                variables[1] = Some(2);
                variables
            },
            item_index: Some(3),
            item_count: 4,
            path_count: 2,
            path_index: 0,
        };
        assert_eq!(expression.eval(&context).unwrap(), 9.0);
    }

    #[test]
    fn split_rules_ignores_pipes_inside_expressions() {
        assert_eq!(
            split_rules("{A}->{if(A>0 || A<0,1,0)} | {B}->{B}"),
            vec!["{A}->{if(A>0 || A<0,1,0)}", "{B}->{B}"]
        );
    }

    #[test]
    fn index_mapping_requires_dense_unique_positions() {
        let input = numbers(&[
            (&[1, 0], &[10., 11.]),
            (&[1, 1], &[20., 21.]),
            (&[1, 2], &[30., 31.]),
        ]);
        let mapped = map(&input, "{A;B}(i)->{A;i}(B)").unwrap();
        assert_eq!(
            mapped,
            numbers(&[
                (&[1, 0], &[10., 20., 30.]),
                (&[1, 1], &[11., 21., 31.]),
            ])
        );
    }
}
