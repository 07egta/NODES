//! Bounded UTF-8 text operations, independent of graph values and UI.
//!
//! Text length and offsets default to Unicode scalar values (not bytes or UTF-16).
//! Byte and UTF-16 length are explicit alternatives. No normalization is implicit.
//! All limits are checked before expanding output; split preserves empty fragments.

use regex::RegexBuilder;
use std::collections::HashSet;

/// Keep the existing text-value proposal's UTF-8 limit.
pub const MAX_TEXT_BYTES: usize = 20_000;
pub const MAX_PARTS: usize = 16_384;
pub const MAX_PATTERN_BYTES: usize = 2_048;
const REGEX_SIZE_LIMIT: usize = 256 * 1024;
const REGEX_DFA_LIMIT: usize = 256 * 1024;
const MAX_PRECISION: usize = 12;

pub type TextResult<T> = Result<T, String>;

fn check_text(text: &str) -> TextResult<()> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(format!(
            "文字列が長すぎます（{MAX_TEXT_BYTES} バイトまで）。"
        ));
    }
    Ok(())
}

fn check_count(count: usize) -> TextResult<()> {
    if count > MAX_PARTS {
        return Err(format!(
            "文字列の項目数が多すぎます（{MAX_PARTS} 件まで）。"
        ));
    }
    Ok(())
}

fn push(out: &mut String, text: &str) -> TextResult<()> {
    if text.len() > MAX_TEXT_BYTES - out.len() {
        return Err(format!(
            "文字列の結果が長すぎます（{MAX_TEXT_BYTES} バイトまで）。"
        ));
    }
    out.push_str(text);
    Ok(())
}

/// Concatenate in input order, without an inserted separator.
pub fn concatenate(parts: &[&str]) -> TextResult<String> {
    join(parts, "")
}

/// Join one list of fragments; an empty list produces an empty string.
/// The aggregate size is calculated before allocating the output.
pub fn join(parts: &[&str], separator: &str) -> TextResult<String> {
    check_count(parts.len())?;
    check_text(separator)?;
    let mut bytes = separator
        .len()
        .checked_mul(parts.len().saturating_sub(1))
        .ok_or("文字列の長さが上限を超えました。")?;
    for part in parts {
        check_text(part)?;
        bytes = bytes
            .checked_add(part.len())
            .ok_or("文字列の長さが上限を超えました。")?;
        if bytes > MAX_TEXT_BYTES {
            return Err("結合した文字列が長すぎます。".into());
        }
    }
    let mut out = String::with_capacity(bytes);
    for (index, part) in parts.iter().enumerate() {
        if index != 0 {
            out.push_str(separator);
        }
        out.push_str(part);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitMode {
    /// One complete separator string, preserving the existing proposed node behavior.
    Literal,
    /// Every scalar in the separator string is an independent separator (GH-style).
    Characters,
}

/// Empty separators split into Unicode scalar values (empty input -> zero items).
/// Otherwise leading, trailing, adjacent and empty fragments are preserved.
pub fn split(text: &str, separator: &str, mode: SplitMode) -> TextResult<Vec<String>> {
    check_text(text)?;
    check_text(separator)?;
    let mut result = Vec::new();
    let mut append = |part: &str| -> TextResult<()> {
        check_count(result.len() + 1)?;
        result.push(part.to_owned());
        Ok(())
    };
    if separator.is_empty() {
        for ch in text.chars() {
            let mut buf = [0; 4];
            append(ch.encode_utf8(&mut buf))?;
        }
    } else {
        match mode {
            SplitMode::Literal => {
                for part in text.split(separator) {
                    append(part)?;
                }
            }
            SplitMode::Characters => {
                let separators: HashSet<char> = separator.chars().collect();
                for part in text.split(|ch| separators.contains(&ch)) {
                    append(part)?;
                }
            }
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthUnit {
    Scalars,
    Utf16,
    Bytes,
}

pub fn length(text: &str, unit: LengthUnit) -> TextResult<usize> {
    check_text(text)?;
    Ok(match unit {
        LengthUnit::Scalars => text.chars().count(),
        LengthUnit::Utf16 => text.encode_utf16().count(),
        LengthUnit::Bytes => text.len(),
    })
}

/// Extract a range in Unicode scalar values. Strict bounds, zero-based indices.
/// A negative start is counted from the end; a zero count is valid at the end.
/// Never slice UTF-8 at arbitrary byte offsets.
pub fn substring(text: &str, start: i64, count: usize) -> TextResult<String> {
    check_text(text)?;
    let total = text.chars().count();
    let start = if start < 0 {
        let back = usize::try_from(start.unsigned_abs()).map_err(|_| "開始位置が範囲外です。")?;
        total.checked_sub(back).ok_or("開始位置が範囲外です。")?
    } else {
        usize::try_from(start).map_err(|_| "開始位置が範囲外です。")?
    };
    let end = start
        .checked_add(count)
        .ok_or("文字列の範囲が大きすぎます。")?;
    if end > total {
        return Err("文字列の範囲が長さを超えています。".into());
    }
    let mut offsets = text
        .char_indices()
        .map(|(offset, _)| offset)
        .chain([text.len()]);
    let first = offsets.nth(start).ok_or("開始位置が範囲外です。")?;
    let last = if count == 0 {
        first
    } else {
        offsets.nth(count - 1).ok_or("終了位置が範囲外です。")?
    };
    Ok(text[first..last].to_owned())
}

/// Non-overlapping literal replacement. The replacement is never searched again.
/// Empty find is an error; empty replacement deletes the matches.
pub fn replace(text: &str, find: &str, replacement: &str) -> TextResult<String> {
    check_text(text)?;
    check_text(find)?;
    check_text(replacement)?;
    if find.is_empty() {
        return Err("置換前の文字列は空にできません。".into());
    }
    let mut out = String::with_capacity(text.len());
    let mut previous = 0;
    for (offset, matched) in text.match_indices(find) {
        push(&mut out, &text[previous..offset])?;
        push(&mut out, replacement)?;
        previous = offset + matched.len();
    }
    push(&mut out, &text[previous..])?;
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseMode {
    Upper,
    Lower,
    FirstUpper,
}

/// Unicode default casing. Input is bounded before allocation; the output is
/// checked again because a scalar may expand into several scalars (e.g. ß).
pub fn change_case(text: &str, mode: CaseMode) -> TextResult<String> {
    check_text(text)?;
    let result = match mode {
        CaseMode::Upper => text.to_uppercase(),
        CaseMode::Lower => text.to_lowercase(),
        CaseMode::FirstUpper => {
            let mut chars = text.chars();
            let mut result = String::with_capacity(text.len());
            if let Some(first) = chars.next() {
                result.extend(first.to_uppercase());
                result.push_str(chars.as_str());
            }
            result
        }
    };
    check_text(&result)?;
    Ok(result)
}

pub fn trim(text: &str, start: bool, end: bool) -> TextResult<String> {
    check_text(text)?;
    Ok(match (start, end) {
        (true, true) => text.trim(),
        (true, false) => text.trim_start(),
        (false, true) => text.trim_end(),
        (false, false) => text,
    }
    .to_owned())
}

#[derive(Clone, Copy, Debug)]
pub enum FormatValue<'a> {
    Text(&'a str),
    Number(f64),
}

fn format_number(value: f64, tag: &str, default_precision: usize) -> TextResult<String> {
    if !value.is_finite() {
        return Err("数値は有限である必要があります。".into());
    }
    if tag.is_empty() {
        return Ok(format!("{value:.default_precision$}"));
    }
    let (kind, digits) = tag.split_at(tag.char_indices().nth(1).map_or(tag.len(), |(i, _)| i));
    let precision = if digits.is_empty() {
        default_precision
    } else {
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err("数値の書式が無効です。".into());
        }
        digits.parse::<usize>().map_err(|_| "桁数が無効です。")?
    };
    if precision > MAX_PRECISION {
        return Err(format!("小数桁数は {MAX_PRECISION} 以下にしてください。"));
    }
    match kind {
        "F" | "f" => Ok(format!("{value:.precision$}")),
        "E" => Ok(format!("{value:.precision$E}")),
        "e" => Ok(format!("{value:.precision$e}")),
        "G" | "g" if digits.is_empty() => Ok(value.to_string()),
        _ => Err("未対応の数値書式です（F、E、G）。".into()),
    }
}

/// Deterministic locale-independent formatting. Supports {}, {0}, {1},
/// {0:F2}, {0:E3}, {0:G}, {{ and }}. A single value may fill repeated {}
/// placeholders, preserving the existing TextFormat proposal. Multiple values
/// use sequential {} placeholders. Alignment, locale and other .NET tags are
/// explicitly unsupported rather than silently approximated.
pub fn format_text(
    template: &str,
    values: &[FormatValue<'_>],
    default_precision: usize,
) -> TextResult<String> {
    check_text(template)?;
    check_count(values.len())?;
    if default_precision > MAX_PRECISION {
        return Err("小数桁数が範囲外です。".into());
    }
    for value in values {
        match value {
            FormatValue::Text(s) => check_text(s)?,
            FormatValue::Number(n) if !n.is_finite() => {
                return Err("数値は有限である必要があります。".into());
            }
            FormatValue::Number(_) => {}
        }
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    let mut next = 0usize;
    while let Some(offset) = rest.find(['{', '}']) {
        push(&mut out, &rest[..offset])?;
        rest = &rest[offset..];
        if rest.starts_with("{{") || rest.starts_with("}}") {
            push(&mut out, &rest[..1])?;
            rest = &rest[2..];
            continue;
        }
        if rest.starts_with('}') {
            return Err("閉じ括弧 } が対応していません。".into());
        }
        let end = rest.find('}').ok_or("書式の括弧が閉じていません。")?;
        let field = &rest[1..end];
        let (index, tag) = field.split_once(':').unwrap_or((field, ""));
        let index = if index.is_empty() {
            let current = if values.len() == 1 { 0 } else { next };
            next += 1;
            current
        } else {
            if !index.bytes().all(|b| b.is_ascii_digit()) {
                return Err("書式の項目番号が無効です。".into());
            }
            index
                .parse::<usize>()
                .map_err(|_| "書式の項目番号が大きすぎます。")?
        };
        match values
            .get(index)
            .ok_or("書式の項目に対応する入力がありません。")?
        {
            FormatValue::Text(s) if tag.is_empty() => push(&mut out, s)?,
            FormatValue::Text(_) => return Err("文字列に数値書式は指定できません。".into()),
            FormatValue::Number(n) => push(&mut out, &format_number(*n, tag, default_precision)?)?,
        }
        rest = &rest[end + 1..];
    }
    push(&mut out, rest)?;
    Ok(out)
}

fn check_pattern(pattern: &str) -> TextResult<()> {
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(format!(
            "検索パターンが長すぎます（{MAX_PATTERN_BYTES} バイトまで）。"
        ));
    }
    Ok(())
}

/// Wildcard * and ? match zero-or-more and one Unicode scalar respectively,
/// including newlines. Other characters are literal; backslash escapes the
/// next scalar. Wildcard matches the whole string.
fn wildcard_regex(pattern: &str) -> TextResult<String> {
    let mut out = String::from(r"\A");
    let mut chars = pattern.chars();
    let mut star = false;
    while let Some(ch) = chars.next() {
        if ch == '*' {
            if !star {
                out.push_str("(?s:.*)");
            }
            star = true;
            continue;
        }
        star = false;
        if ch == '?' {
            out.push_str("(?s:.)");
        } else {
            let literal = if ch == '\\' {
                chars
                    .next()
                    .ok_or("ワイルドカード末尾のエスケープが不完全です。")?
            } else {
                ch
            };
            let mut buf = [0; 4];
            out.push_str(&regex::escape(literal.encode_utf8(&mut buf)));
        }
    }
    out.push_str(r"\z");
    Ok(out)
}

fn pattern_matches(text: &str, pattern: &str, case_sensitive: bool) -> TextResult<bool> {
    let matcher = RegexBuilder::new(pattern)
        .case_insensitive(!case_sensitive)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_DFA_LIMIT)
        .nest_limit(64)
        .build()
        .map_err(|_| "検索パターンが無効か、複雑すぎます。".to_owned())?;
    Ok(matcher.is_match(text))
}

/// Match Text: all supplied patterns must match. Empty patterns are optional
/// and impose no constraint. Regex uses search semantics; anchor explicitly
/// for whole-string matching. No lookaround or backreferences are supported
/// by the non-backtracking regex engine. Patterns and compiled automata are
/// independently bounded to limit resource use.
pub fn match_text(
    text: &str,
    wildcard: &str,
    regex_pattern: &str,
    case_sensitive: bool,
) -> TextResult<bool> {
    check_text(text)?;
    check_pattern(wildcard)?;
    check_pattern(regex_pattern)?;
    // Evaluate both patterns, even if the first does not match, so an invalid
    // second input is never silently hidden by a short circuit.
    let wildcard_ok =
        wildcard.is_empty() || pattern_matches(text, &wildcard_regex(wildcard)?, case_sensitive)?;
    let regex_ok =
        regex_pattern.is_empty() || pattern_matches(text, regex_pattern, case_sensitive)?;
    Ok(wildcard_ok && regex_ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concatenate_and_join_keep_order_and_empty_values() {
        assert_eq!(concatenate(&["前", "", "後"]).unwrap(), "前後");
        assert_eq!(
            join(&["", "東京", "", "佐賀", ""], "・").unwrap(),
            "・東京・・佐賀・"
        );
        assert_eq!(join(&[], " ").unwrap(), "");
        assert!(join(&["a", "b"], &"x".repeat(MAX_TEXT_BYTES)).is_err());
        assert!(join(&vec![""; MAX_PARTS + 1], "").is_err());
    }

    #[test]
    fn split_modes_and_newlines_are_explicit() {
        assert_eq!(
            split("a::b:", "::", SplitMode::Literal).unwrap(),
            ["a", "b:"]
        );
        assert_eq!(
            split("a::b:", ":", SplitMode::Characters).unwrap(),
            ["a", "", "b", ""]
        );
        assert_eq!(
            split("a、b。c", "、。", SplitMode::Characters).unwrap(),
            ["a", "b", "c"]
        );
        assert_eq!(
            split("あ🙂\n", "", SplitMode::Literal).unwrap(),
            ["あ", "🙂", "\n"]
        );
        assert_eq!(split("", ",", SplitMode::Literal).unwrap(), [""]);
        assert!(split("", "", SplitMode::Literal).unwrap().is_empty());
        assert_eq!(
            split("a\r\nb\r\n", "\r\n", SplitMode::Literal).unwrap(),
            ["a", "b", ""]
        );
        assert!(split(&"a".repeat(MAX_PARTS + 1), "", SplitMode::Literal).is_err());
        assert!(split(&",".repeat(MAX_PARTS), ",", SplitMode::Literal).is_err());
    }

    #[test]
    fn length_and_substring_do_not_confuse_utf8_utf16_or_scalars() {
        let s = "日🙂e\u{301}\n";
        assert_eq!(length(s, LengthUnit::Scalars).unwrap(), 5);
        assert_eq!(length(s, LengthUnit::Utf16).unwrap(), 6);
        assert_eq!(length(s, LengthUnit::Bytes).unwrap(), 11);
        assert_eq!(substring(s, 1, 3).unwrap(), "🙂e\u{301}");
        assert_eq!(substring(s, -2, 2).unwrap(), "\u{301}\n");
        assert_eq!(substring(s, 5, 0).unwrap(), "");
        assert_eq!(substring("", 0, 0).unwrap(), "");
        assert!(substring(s, 6, 0).is_err());
        assert!(substring(s, -6, 1).is_err());
        assert!(substring(s, i64::MIN, 0).is_err());
        assert!(substring(s, 1, usize::MAX).is_err());
    }

    #[test]
    fn replacement_is_literal_non_overlapping_and_bounded() {
        assert_eq!(replace("日日日", "日日", "🙂").unwrap(), "🙂日");
        assert_eq!(replace("a.a", ".", "").unwrap(), "aa");
        assert_eq!(replace("a", "a", "aa").unwrap(), "aa");
        assert!(replace("abc", "", "x").is_err());
        assert!(replace(&"a".repeat(MAX_TEXT_BYTES), "a", "zz").is_err());
        assert_eq!(
            replace("a", "a", &"x".repeat(MAX_TEXT_BYTES))
                .unwrap()
                .len(),
            MAX_TEXT_BYTES
        );
    }

    #[test]
    fn casing_and_trimming_handle_unicode_without_normalization() {
        assert_eq!(
            change_case("straße・日本", CaseMode::Upper).unwrap(),
            "STRASSE・日本"
        );
        assert_eq!(change_case("ßabc", CaseMode::FirstUpper).unwrap(), "SSabc");
        assert_eq!(change_case("İ", CaseMode::Lower).unwrap(), "i\u{307}");
        assert_eq!(trim("\u{3000}日本\n", true, true).unwrap(), "日本");
        assert_eq!(trim(" x ", false, true).unwrap(), " x");
        assert!(change_case(&"İ".repeat(MAX_TEXT_BYTES / 2), CaseMode::Lower).is_err());
    }

    #[test]
    fn formatting_supports_japanese_indices_escapes_and_precision() {
        use FormatValue::{Number, Text};
        assert_eq!(
            format_text("部品{0}：{1:F2}mm", &[Text("A"), Number(1.25)], 2).unwrap(),
            "部品A：1.25mm"
        );
        assert_eq!(
            format_text("{{{0}}} {}", &[Number(2.0)], 1).unwrap(),
            "{2.0} 2.0"
        );
        assert_eq!(
            format_text("{}-{}", &[Text("日"), Text("本")], 2).unwrap(),
            "日-本"
        );
        assert_eq!(format_text("固定", &[], 0).unwrap(), "固定");
        assert!(format_text("{0:F999999}", &[Number(1.0)], 2).is_err());
        assert!(format_text("{0:F2}", &[Text("x")], 2).is_err());
        assert!(format_text("{2}", &[Text("x")], 2).is_err());
        assert!(format_text("{0", &[Text("x")], 2).is_err());
        assert!(format_text("}", &[], 0).is_err());
        assert!(format_text("{}", &[Number(f64::NAN)], 2).is_err());
        assert!(format_text("{}{}", &[Text(&"x".repeat(MAX_TEXT_BYTES))], 2).is_err());
    }

    #[test]
    fn matching_uses_both_patterns_and_is_unicode_safe() {
        assert!(match_text("東京\nA🙂", "東京*A?", r"\p{Han}+", true).unwrap());
        assert!(match_text("Étage", "é*", "", false).unwrap());
        assert!(!match_text("Étage", "é*", "", true).unwrap());
        assert!(match_text("a*b?", r"a\*b\?", "", true).unwrap());
        assert!(!match_text("abc", "a*", r"\d", true).unwrap());
        assert!(match_text("", "", "", true).unwrap());
        assert!(match_text("🙂", "?", r"^.$", true).unwrap());
        assert!(match_text("abc", "z*", "(", true).is_err());
        assert!(match_text("a", "", r"(a)\1", true).is_err());
        assert!(match_text("a", "", &"a".repeat(MAX_PATTERN_BYTES + 1), true).is_err());
        assert!(match_text("a", "", r"a{1000000000}", true).is_err());
        assert!(!match_text(&"a".repeat(MAX_TEXT_BYTES), "", r"^(a+)+b$", true).unwrap());
    }

    #[test]
    fn byte_limit_is_checked_on_inputs_even_when_output_would_be_small() {
        let huge = "a".repeat(MAX_TEXT_BYTES + 1);
        assert!(length(&huge, LengthUnit::Scalars).is_err());
        assert!(substring(&huge, 0, 0).is_err());
        assert!(replace(&huge, "a", "").is_err());
        assert!(match_text(&huge, "", "", true).is_err());
        assert!(format_text("no placeholders", &[FormatValue::Text(&huge)], 0).is_err());
    }
}
