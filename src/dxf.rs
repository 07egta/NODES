//! Bounded, group-preserving text DXF transport (not a geometry/drafting engine).
//! The complete ordered stream remains authoritative, including unsupported entities,
//! repeated groups, handles, tables, blocks, object dictionaries and XDATA.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

pub const MAX_DXF_BYTES: usize = 64 * 1024 * 1024;
const MAX_GROUPS: usize = 1_000_000;
const MAX_VALUE_BYTES: usize = 1024 * 1024;
const CHECK_INTERVAL: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub code: u16,
    /// Uninterpreted single-line value, including whitespace and exact numeric spelling.
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// Editing groups is allowed; encoding always revalidates the resulting stream.
    pub groups: Vec<Group>,
}

#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    pub section: &'a str,
    pub kind: &'a str,
    pub start: usize,
    pub groups: &'a [Group],
}

impl<'a> Record<'a> {
    /// Repeated codes must stay in order (e.g. spline knots or hatch boundary data).
    pub fn values(self, code: u16) -> impl Iterator<Item = &'a str> {
        self.groups
            .iter()
            .filter_map(move |group| (group.code == code).then_some(group.value.as_str()))
    }

    pub fn first(self, code: u16) -> Option<&'a str> {
        self.values(code).next()
    }

    /// A scalar in the source coordinate system; never scales units.
    pub fn number(self, code: u16) -> Result<Option<f64>, String> {
        self.first(code).map(finite_number).transpose()
    }

    /// For single point fields (not repeated spline/polyline/hatch coordinates).
    /// Returns the stored coordinates, not an OCS-to-WCS transformation.
    pub fn point(self, x_code: u16) -> Result<[f64; 3], String> {
        if !(10..=18).contains(&x_code) {
            return Err("DXF: 点のグループコードは10〜18を指定してください。".into());
        }
        let missing = || format!("DXF: {} の座標が不足しています。", self.kind);
        Ok([
            self.number(x_code)?.ok_or_else(missing)?,
            self.number(x_code + 10)?.ok_or_else(missing)?,
            self.number(x_code + 20)?.unwrap_or(0.0),
        ])
    }
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("DXF の処理を停止しました。".into())
    } else {
        Ok(())
    }
}

fn finite_number(value: &str) -> Result<f64, String> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .ok_or_else(|| "DXF: 有限の実数ではありません。".into())
}

fn validate_value(group: &Group) -> Result<(), String> {
    if group.code > 1071
        || group.value.len() > MAX_VALUE_BYTES
        || group.value.contains(['\r', '\n', '\0'])
    {
        return Err("DXF: グループコードまたは値が不正です。".into());
    }
    let value = group.value.trim();
    let valid = match group.code {
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => finite_number(value).is_ok(),
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => {
            value.parse::<i16>().is_ok()
        }
        90..=99 | 420..=429 | 440..=459 | 1071 => value.parse::<i32>().is_ok(),
        160..=169 => value.parse::<i64>().is_ok(),
        290..=299 => matches!(value.parse::<u8>(), Ok(0 | 1)),
        310..=319 | 1004 => {
            value.len().is_multiple_of(2) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        }
        // Unknown/reserved code values are kept, not guessed or discarded.
        _ => true,
    };
    if !valid {
        return Err(format!("DXF: グループ {} の値が不正です。", group.code));
    }
    Ok(())
}

impl Document {
    /// ASCII DXF or UTF-8 DXF (AC1021 and newer). Binary DXF and legacy
    /// non-ASCII code pages fail explicitly rather than replacing characters.
    pub fn parse(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        check_cancel(cancel)?;
        if bytes.len() > MAX_DXF_BYTES {
            return Err("DXF: ファイル上限は64 MiBです。".into());
        }
        if bytes.starts_with(b"AutoCAD Binary DXF") || bytes.starts_with(b"AC10") {
            return Err("バイナリDXF/DWGは未対応です。テキストDXFに変換してください。".into());
        }
        let input = std::str::from_utf8(bytes)
            .map_err(|_| "DXF: UTF-8/ASCII以外の文字コードは未対応です。")?;
        let mut lines = input.trim_start_matches('\u{feff}').lines();
        let mut groups = Vec::new();
        while let Some(code) = lines.next() {
            if groups.len() % CHECK_INTERVAL == 0 {
                check_cancel(cancel)?;
            }
            if groups.len() >= MAX_GROUPS {
                return Err("DXF: グループ数の上限を超えています。".into());
            }
            let code = code.trim().parse::<u16>().map_err(|_| {
                format!(
                    "DXF: {} 行目のグループコードが不正です。",
                    groups.len() * 2 + 1
                )
            })?;
            let value = lines
                .next()
                .ok_or("DXF: グループ値がありません（途中で切れています）。")?;
            if value.len() > MAX_VALUE_BYTES {
                return Err("DXF: グループ値が長すぎます。".into());
            }
            groups.push(Group {
                code,
                value: value.to_owned(),
            });
        }
        let doc = Self { groups };
        doc.validate(cancel)?;
        Ok(doc)
    }

    /// Canonical LF line endings and unpadded codes, retaining every value and its order.
    pub fn encode(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
        let size = self.validate(cancel)?;
        let mut output = String::with_capacity(size);
        for (index, group) in self.groups.iter().enumerate() {
            if index % CHECK_INTERVAL == 0 {
                check_cancel(cancel)?;
            }
            writeln!(output, "{}\n{}", group.code, group.value)
                .map_err(|error| error.to_string())?;
        }
        check_cancel(cancel)?;
        Ok(output.into_bytes())
    }

    /// Validates stream framing and known primitive types, not CAD topology,
    /// object handles, entity-specific cardinality or rendering semantics.
    fn validate(&self, cancel: &dyn Fn() -> bool) -> Result<usize, String> {
        check_cancel(cancel)?;
        if self.groups.len() > MAX_GROUPS {
            return Err("DXF: グループ数の上限を超えています。".into());
        }
        let mut size = 0usize;
        let mut section = false;
        let mut needs_name = false;
        let mut seen_section = false;
        let mut eof = false;
        let mut non_ascii = false;
        for (index, group) in self.groups.iter().enumerate() {
            if index % CHECK_INTERVAL == 0 {
                check_cancel(cancel)?;
            }
            validate_value(group)?;
            non_ascii |= !group.value.is_ascii();
            let digits = match group.code {
                0..=9 => 1,
                10..=99 => 2,
                100..=999 => 3,
                _ => 4,
            };
            size = size
                .checked_add(digits + group.value.len() + 2)
                .filter(|size| *size <= MAX_DXF_BYTES)
                .ok_or("DXF: 出力上限は64 MiBです。")?;
            if eof {
                return Err("DXF: EOF の後にデータがあります。".into());
            }
            // Comments do not change section framing.
            if group.code == 999 {
                continue;
            }
            if needs_name {
                if group.code != 2 || group.value.trim().is_empty() {
                    return Err("DXF: SECTION の名前が不正です。".into());
                }
                needs_name = false;
                section = true;
                seen_section = true;
                continue;
            }
            match (section, group.code, group.value.trim()) {
                (false, 0, "SECTION") => needs_name = true,
                (true, 0, "ENDSEC") => section = false,
                (false, 0, "EOF") if seen_section => eof = true,
                (_, 0, "SECTION" | "ENDSEC" | "EOF") | (false, _, _) => {
                    return Err("DXF: SECTION/ENDSEC/EOF の構造が不正です。".into());
                }
                _ => {}
            }
        }
        if !eof || section || needs_name {
            return Err("DXF: ENDSEC または EOF が不足しています。".into());
        }
        if non_ascii {
            let utf8 = self
                .header_value("$ACADVER", 1)
                .and_then(|value| value.trim().strip_prefix("AC"))
                .and_then(|value| value.parse::<u16>().ok())
                .is_some_and(|version| version >= 1021);
            if !utf8 {
                return Err("DXF: 旧形式の非ASCII文字は未対応です。R2007以降のUTF-8 DXFに変換してください。".into());
            }
        }
        check_cancel(cancel)?;
        Ok(size)
    }

    /// First value of a named HEADER variable, without inventing defaults.
    pub fn header_value(&self, name: &str, code: u16) -> Option<&str> {
        let mut in_header = false;
        let mut section_name = false;
        let mut matched = false;
        for group in &self.groups {
            if group.code == 999 {
                continue;
            }
            if section_name {
                in_header = group.code == 2 && group.value.trim() == "HEADER";
                section_name = false;
                continue;
            }
            match (group.code, group.value.trim()) {
                (0, "SECTION") => section_name = true,
                (0, "ENDSEC") => {
                    in_header = false;
                    matched = false;
                }
                (9, variable) if in_header => matched = variable == name,
                _ if in_header && matched && group.code == code => {
                    return Some(&group.value);
                }
                _ => {}
            }
        }
        None
    }

    /// $INSUNITS, including 0 (explicit unitless); None means not declared.
    /// No unit inference or conversion is applied.
    pub fn units_code(&self) -> Option<i16> {
        self.header_value("$INSUNITS", 70)?.trim().parse().ok()
    }

    /// Ordered zero-code records, including TABLES/BLOCKS/OBJECTS as well as ENTITIES.
    /// The underlying groups (including HEADER and comments) remain in the document.
    pub fn records(&self) -> impl Iterator<Item = Record<'_>> {
        let mut cursor = 0usize;
        let mut section = "";
        std::iter::from_fn(move || {
            while let Some(group) = self.groups.get(cursor) {
                let start = cursor;
                cursor += 1;
                if group.code != 0 {
                    continue;
                }
                let kind = group.value.trim();
                match kind {
                    "SECTION" => {
                        while self.groups.get(cursor).is_some_and(|g| g.code == 999) {
                            cursor += 1;
                        }
                        section = self
                            .groups
                            .get(cursor)
                            .filter(|g| g.code == 2)
                            .map_or("", |g| g.value.trim());
                    }
                    "ENDSEC" | "EOF" => section = "",
                    _ if !section.is_empty() => {
                        while self.groups.get(cursor).is_some_and(|g| g.code != 0) {
                            cursor += 1;
                        }
                        return Some(Record {
                            section,
                            kind,
                            start,
                            groups: &self.groups[start..cursor],
                        });
                    }
                    _ => {}
                }
            }
            None
        })
    }
}
