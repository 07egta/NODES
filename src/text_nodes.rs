//! 文字列（テキスト）の値と、テキストパネル・文字列の節。
//!
//! 文字列は `Value::Text`。テキストパネルの文字は `Node::script` に保存するので、
//! `.morph` の形式は増えません（旧版で作った作品はそのまま開けます）。
//! 他の節は、入力の項目を照合（既定は Longest）して 1 組ずつ処理します。
//! 長さは `MAX_TEXT_BYTES` までで、それを超える結果はエラーにします。

use crate::engine::cancelled;
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, i, n};
use crate::text_ops::{self, CaseMode, FormatValue, LengthUnit, SplitMode};
use std::sync::Arc;

/// Longest text (UTF-8 bytes) of a text panel, a text value or a result.
pub const MAX_TEXT_BYTES: usize = text_ops::MAX_TEXT_BYTES;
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
    K::TextJoinList,
    K::TextSubstring,
    K::TextMatch,
    K::TextTrim,
    K::TextFormatList,
];

/// Nodes that handle text values (the text panel is evaluated separately).
pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}

/// Branch-list adapters for the existing evaluator.
pub fn is_list_kind(kind: K) -> bool {
    matches!(kind, K::TextJoinList | K::TextFormatList)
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
        .map(|c| match c {
            // Keep pasted line separators and control characters out of the
            // single-line preview without changing the stored text.
            '\u{2028}' | '\u{2029}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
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
            "concatenate concat combine text string 結合 連結 文字列 つなぐ",
            Text,
            [
                g("a", "前の文字列", DataType::Text),
                g("b", "後の文字列", DataType::Text)
            ]
        ),
        K::TextSplit => spec!(
            "文字列の分割",
            "区切り文字列または各区切り文字で分割します。空の項目は保持し、区切りが空なら Unicode スカラー値に分けます。",
            "split separate divide text string 分割 区切り 文字列",
            Text,
            [
                g("text", "文字列", DataType::Text),
                g("separator", "区切り", DataType::Text),
                i("mode", "区切り（0=文字列 1=各文字）", 0., 0., 1.)
            ]
        ),
        K::TextLength => spec!(
            "文字列の長さ",
            "Unicode スカラー値、UTF-16 コード単位、UTF-8 バイト数を選択して数えます。",
            "length count characters text 長さ 文字数 文字列",
            Number,
            [
                g("text", "文字列", DataType::Text),
                i("unit", "単位（0=文字 1=UTF-16 2=バイト）", 0., 0., 2.)
            ]
        ),
        K::TextCase => spec!(
            "大文字・小文字",
            "Unicode の既定規則で大文字、小文字、または先頭だけ大文字に変換します。",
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
            "数値を {} または {0} に埋め込みます。F/E/G 書式、括弧のエスケープ、小数桁数に対応します。",
            "format template number text フォーマット 書式 数値 文字列",
            Text,
            [
                g("template", "書式（{} を使う）", DataType::Text),
                n("value", "値", 0., -1e12, 1e12, 0.1),
                i("decimals", "小数点以下の桁数", 2., 0., 12.)
            ]
        ),
        K::TextJoinList => spec!(
            "文字列リストの結合",
            "枝の文字列を指定した区切りで結合します。空の項目も保持します。",
            "text join list separator 文字列 リスト 結合 区切り",
            Text,
            [
                g("texts", "文字列リスト", DataType::Text),
                g("separator", "区切り", DataType::Text)
            ]
        ),
        K::TextSubstring => spec!(
            "文字列の部分抽出",
            "Unicode スカラー値を単位として部分文字列を抽出します。開始位置は0から、負の位置は末尾から数えます。",
            "substring text fragment extract 文字列 部分 抽出",
            Text,
            [
                g("text", "文字列", DataType::Text),
                i("start", "開始位置", 0., -20_000., 20_000.),
                i("count", "文字数", 1., 0., 20_000.)
            ]
        ),
        K::TextMatch => spec!(
            "文字列の一致",
            "ワイルドカードと正規表現の両方を満たす場合は1、その他は0。空のパターンは制約なし。",
            "match text wildcard regex pattern 文字列 一致 正規表現",
            Number,
            [
                g("text", "文字列", DataType::Text),
                g("wildcard", "ワイルドカード（空で無効）", DataType::Text),
                g("regex", "正規表現（空で無効）", DataType::Text),
                i("case", "大文字・小文字を区別", 1., 0., 1.)
            ]
        ),
        K::TextTrim => spec!(
            "文字列の空白除去",
            "指定した側の Unicode 空白を除去します。",
            "trim text whitespace 文字列 空白 除去",
            Text,
            [
                g("text", "文字列", DataType::Text),
                i("start", "先頭を除去", 1., 0., 1.),
                i("end", "末尾を除去", 1., 0., 1.)
            ]
        ),
        K::TextFormatList => spec!(
            "文字列の複数値フォーマット",
            "枝の数値・文字列を {0}、{1:F2} などの書式で組み合わせます。",
            "text format list indexed template 文字列 書式 複数値",
            Text,
            [
                g("values", "値のリスト", DataType::Any),
                g("template", "書式", DataType::Text),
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

fn integer(value: f64, min: i64, max: i64) -> Result<i64, String> {
    if !value.is_finite() || value.fract() != 0. || value < min as f64 || value > max as f64 {
        return Err("範囲内の整数を指定してください。".into());
    }
    Ok(value as i64)
}

fn text_of(value: &Value) -> Result<&str, String> {
    match value {
        Value::Text(text) => Ok(text),
        _ => Err("文字列を接続してください。".into()),
    }
}

fn first<'a>(lists: &[&'a [Value]], index: usize) -> Result<&'a Value, String> {
    lists
        .get(index)
        .copied()
        .and_then(|list| list.first())
        .ok_or_else(|| "設定の入力がありません。".into())
}

/// Runs a list-access text adapter using the existing matched branch lists.
pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let values = lists.first().copied().unwrap_or(&[]);
    if values.len() > text_ops::MAX_PARTS {
        return Err("文字列の項目数が上限を超えています。".into());
    }
    let out = match kind {
        K::TextJoinList => {
            let parts = values.iter().map(text_of).collect::<Result<Vec<_>, _>>()?;
            text_ops::join(&parts, text_of(first(lists, 1)?)?)?
        }
        K::TextFormatList => {
            let args = values
                .iter()
                .map(|value| match value {
                    Value::Text(text) => Ok(FormatValue::Text(text)),
                    Value::Number(n) => Ok(FormatValue::Number(*n)),
                    _ => Err("書式には数値または文字列を接続してください。".to_owned()),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let template = text_of(first(lists, 1)?)?;
            let decimals = integer(first(lists, 2)?.number()?, 0, 12)? as usize;
            text_ops::format_text(template, &args, decimals)?
        }
        _ => return Err("この節は文字列リストを扱いません。".into()),
    };
    cancelled(cancel)?;
    Ok(vec![text_value(out)?])
}

/// Runs one text node on one matched set of items.
pub fn run_item(kind: K, a: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let value = match kind {
        K::TextPanel => {
            return Err("テキストパネルは計算の入力にはなりません。".into());
        }
        K::TextJoin => text_value(text_ops::concatenate(&[text_arg(a, 0)?, text_arg(a, 1)?])?)?,
        K::TextSplit => {
            let mode = match integer(number_arg(a, 2)?, 0, 1)? {
                0 => SplitMode::Literal,
                _ => SplitMode::Characters,
            };
            let pieces = text_ops::split(text_arg(a, 0)?, text_arg(a, 1)?, mode)?;
            cancelled(cancel)?;
            return pieces.into_iter().map(text_value).collect();
        }
        K::TextLength => {
            let unit = match integer(number_arg(a, 1)?, 0, 2)? {
                0 => LengthUnit::Scalars,
                1 => LengthUnit::Utf16,
                _ => LengthUnit::Bytes,
            };
            Value::Number(text_ops::length(text_arg(a, 0)?, unit)? as f64)
        }
        K::TextCase => {
            let mode = match integer(number_arg(a, 1)?, 0, 2)? {
                0 => CaseMode::Upper,
                1 => CaseMode::Lower,
                _ => CaseMode::FirstUpper,
            };
            text_value(text_ops::change_case(text_arg(a, 0)?, mode)?)?
        }
        K::TextReplace => text_value(text_ops::replace(
            text_arg(a, 0)?,
            text_arg(a, 1)?,
            text_arg(a, 2)?,
        )?)?,
        K::TextFormat => {
            let decimals = integer(number_arg(a, 2)?, 0, 12)? as usize;
            text_value(text_ops::format_text(
                text_arg(a, 0)?,
                &[FormatValue::Number(number_arg(a, 1)?)],
                decimals,
            )?)?
        }
        K::TextSubstring => {
            let start = integer(number_arg(a, 1)?, -20_000, 20_000)?;
            let count = integer(number_arg(a, 2)?, 0, 20_000)? as usize;
            text_value(text_ops::substring(text_arg(a, 0)?, start, count)?)?
        }
        K::TextMatch => {
            let sensitive = integer(number_arg(a, 3)?, 0, 1)? == 1;
            let found =
                text_ops::match_text(text_arg(a, 0)?, text_arg(a, 1)?, text_arg(a, 2)?, sensitive)?;
            Value::Number(if found { 1. } else { 0. })
        }
        K::TextTrim => text_value(text_ops::trim(
            text_arg(a, 0)?,
            integer(number_arg(a, 1)?, 0, 1)? == 1,
            integer(number_arg(a, 2)?, 0, 1)? == 1,
        )?)?,
        _ => return Err("この節は文字列を扱いません。".into()),
    };
    cancelled(cancel)?;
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

#[test]
fn pasted_controls_do_not_split_text_preview() {
    assert_eq!(
        summary("図\r\n面\t甲\u{85}乙\u{2028}丙\u{2029}終"),
        "文字列 · 12 文字 · 「図  面 甲 乙 丙 終」"
    );
    assert_eq!(
        summary("寸法 １２．５"),
        "文字列 · 7 文字 · 「寸法 １２．５」"
    );
}
