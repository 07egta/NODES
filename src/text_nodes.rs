//! 文字列（テキスト）の値と、テキストパネル・文字列の節。
//!
//! 文字列は `Value::Text`。テキストパネルの文字は `Node::script` に保存するので、
//! `.morph` の形式は増えません（旧版で作った作品はそのまま開けます）。
//! 他の節は、入力の項目を照合（既定は Longest）して 1 組ずつ処理します。
//! 長さは `MAX_TEXT_BYTES` までで、それを超える結果はエラーにします。

use crate::engine::cancelled;
use crate::model::{DataType, MAX_ITEMS, NodeKind as K, NodeSpec, Value, g, i, n};
use std::sync::Arc;

/// Longest text (UTF-8 bytes) of a text panel, a text value or a result.
pub const MAX_TEXT_BYTES: usize = 20_000;
/// Characters shown in the value view before it is cut.
const SUMMARY_CHARS: usize = 40;
const CATEGORY: &str = "文字列";

const KINDS: &[K] = &[
    K::TextPanel,
    K::TextJoin,
    K::TextSplit,
    K::TextLength,
    K::TextCase,
    K::TextReplace,
    K::TextFormat,
];

/// Nodes that handle text values (the text panel is evaluated separately).
pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}

pub fn too_long_message() -> String {
    format!("文字列が長すぎます（{MAX_TEXT_BYTES} バイトまで）。短くしてください。")
}

fn check_len(len: usize) -> Result<(), String> {
    if len > MAX_TEXT_BYTES {
        Err(too_long_message())
    } else {
        Ok(())
    }
}

/// The value an テキストパネル outputs for its saved text.
pub fn panel_value(text: &str) -> Result<Value, String> {
    check_len(text.len())?;
    Ok(Value::Text(Arc::from(text)))
}

fn text_value(text: String) -> Result<Value, String> {
    check_len(text.len())?;
    Ok(Value::Text(Arc::from(text)))
}

/// One-line description of a text value for the value view.
pub fn summary(text: &str) -> String {
    let chars = text.chars().count();
    let head: String = text
        .chars()
        .take(SUMMARY_CHARS)
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    let more = if chars > SUMMARY_CHARS { " …" } else { "" };
    format!("文字列 · {chars} 文字 · 「{head}{more}」")
}

macro_rules! spec {
    ($label:literal, $description:literal, $keywords:literal, $out:ident, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: CATEGORY,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: DataType::$out,
        };
        &SPEC
    }};
}

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::TextPanel => spec!(
            "テキストパネル",
            "文字を書き、つないだ先へ文字列として流します。文章は右のパネルで書き、Enterで改行し、「適用」を押して反映します。「キャンセル」で元に戻せます。上限は 20,000 バイトです。",
            "text panel string note text 文字列 テキスト 文章 パネル",
            Text,
            []
        ),
        K::TextJoin => spec!(
            "文字列の結合",
            "前の文字列と後の文字列を、この順につなげて 1 つの文字列にします。間に区切りを入れたいときは、空白や記号だけの文字列パネルを間に置きます。",
            "join concat combine text string 結合 連結 文字列 つなぐ",
            Text,
            [
                g("a", "前の文字列", DataType::Text),
                g("b", "後の文字列", DataType::Text)
            ]
        ),
        K::TextSplit => spec!(
            "文字列の分割",
            "区切りの文字列で文字列を分け、分けた文字列をそれぞれ 1 つの項目として出します。区切りが空のときは 1 文字ずつに分けます。",
            "split separate divide text string 分割 区切り 文字列",
            Text,
            [
                g("text", "文字列", DataType::Text),
                g("separator", "区切り", DataType::Text)
            ]
        ),
        K::TextLength => spec!(
            "文字列の長さ",
            "文字列の文字数を数えます。改行も 1 文字として数えます。",
            "length count characters text 長さ 文字数 文字列",
            Number,
            [g("text", "文字列", DataType::Text)]
        ),
        K::TextCase => spec!(
            "大文字・小文字",
            "英字を変換します。変換 0 は大文字、1 は小文字、2 は先頭の 1 字だけを大文字にして残りはそのままです。英字以外の文字は変わりません。",
            "case upper lower capitalize 大文字 小文字 変換 文字列",
            Text,
            [
                g("text", "文字列", DataType::Text),
                i(
                    "mode",
                    "変換（0=大文字 1=小文字 2=先頭だけ大文字）",
                    0.,
                    0.,
                    2.
                )
            ]
        ),
        K::TextReplace => spec!(
            "文字列の置換",
            "文字列の中にある「置換前」をすべて「置換後」に変えます。置換前は空にできません。置換後を空にすると、置換前の文字を取り除きます。",
            "replace substitute text string 置換 文字列 差し替え",
            Text,
            [
                g("text", "文字列", DataType::Text),
                g("from", "置換前", DataType::Text),
                g("to", "置換後", DataType::Text)
            ]
        ),
        K::TextFormat => spec!(
            "文字列のフォーマット",
            "書式の「{}」を数値に置き換えます。小数点以下の桁数を指定できます。「{}」がない書式は、そのまま出ます。",
            "format template number text フォーマット 書式 数値 文字列",
            Text,
            [
                g("template", "書式（{} を使う）", DataType::Text),
                n("value", "値", 0., -1e12, 1e12, 0.1),
                i("decimals", "小数点以下の桁数", 2., 0., 12.)
            ]
        ),
        _ => spec!(
            "文字列",
            "文字列を扱います。",
            "text string 文字列",
            Text,
            []
        ),
    }
}

fn text_arg<'a>(a: &[&'a Value], index: usize) -> Result<&'a str, String> {
    match a.get(index) {
        Some(Value::Text(t)) => Ok(&**t),
        _ => Err("文字列を接続してください。".into()),
    }
}

fn number_arg(a: &[&Value], index: usize) -> Result<f64, String> {
    a.get(index).ok_or("数値を接続してください。")?.number()
}

/// Largest number of pieces a split may produce (one item per piece).
fn check_pieces(count: usize) -> Result<(), String> {
    if count > MAX_ITEMS {
        Err("分割した数が多すぎます。区切りを増やさず、文字列を短くしてください。".into())
    } else {
        Ok(())
    }
}

/// Runs one text node on one matched set of items.
pub fn run_item(kind: K, a: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let value = match kind {
        K::TextPanel => {
            return Err("テキストパネルは計算の入力にはなりません。".into());
        }
        K::TextJoin => {
            let front = text_arg(a, 0)?;
            let back = text_arg(a, 1)?;
            text_value(format!("{front}{back}"))?
        }
        K::TextSplit => {
            let text = text_arg(a, 0)?;
            let separator = text_arg(a, 1)?;
            let pieces: Vec<String> = if separator.is_empty() {
                check_pieces(text.chars().count())?;
                text.chars().map(String::from).collect()
            } else {
                let parts: Vec<&str> = text.split(separator).collect();
                check_pieces(parts.len())?;
                parts.into_iter().map(String::from).collect()
            };
            return pieces.into_iter().map(text_value).collect();
        }
        K::TextLength => {
            let count = text_arg(a, 0)?.chars().count();
            Value::Number(count as f64)
        }
        K::TextCase => {
            let text = text_arg(a, 0)?;
            let converted = match number_arg(a, 1)?.round() as i64 {
                0 => text.to_uppercase(),
                1 => text.to_lowercase(),
                2 => {
                    let mut chars = text.chars();
                    let mut out = String::with_capacity(text.len());
                    if let Some(first) = chars.next() {
                        out.extend(first.to_uppercase());
                    }
                    out.extend(chars);
                    out
                }
                _ => {
                    return Err(
                        "変換は 0（大文字）・1（小文字）・2（先頭だけ大文字）にしてください。"
                            .into(),
                    );
                }
            };
            text_value(converted)?
        }
        K::TextReplace => {
            let text = text_arg(a, 0)?;
            let from = text_arg(a, 1)?;
            let to = text_arg(a, 2)?;
            if from.is_empty() {
                return Err("置換前の文字列を入れてください。".into());
            }
            text_value(text.replace(from, to))?
        }
        K::TextFormat => {
            let template = text_arg(a, 0)?;
            let value = number_arg(a, 1)?;
            if !value.is_finite() {
                return Err("値が有限の数ではありません。".into());
            }
            let decimals = number_arg(a, 2)?.round().clamp(0., 12.) as usize;
            let shown = format!("{value:.decimals$}");
            text_value(template.replace("{}", &shown))?
        }
        _ => return Err("この節は文字列を扱いません。".into()),
    };
    Ok(vec![value])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_limit_is_checked_before_a_value_is_made() {
        assert!(panel_value("abc").is_ok());
        assert!(panel_value(&"a".repeat(MAX_TEXT_BYTES + 1)).is_err());
    }

    #[test]
    fn summary_cuts_long_text_and_counts_characters() {
        assert_eq!(summary("あいう"), "文字列 · 3 文字 · 「あいう」");
    }
}
