//! Restricted XLSX value interchange using the existing bounded ZIP codec.
//! No external relationship resolution, formula evaluation or macro loading.
use crate::model::MAX_ITEMS;
use crate::tabular::{
    Cell, MAX_CELL_BYTES, MAX_SHEETS, MAX_TABLE_BYTES, Sheet, Workbook, check_bytes,
};
use std::collections::{BTreeMap, BTreeSet};
use xml::reader::{EventReader, XmlEvent};

type Res<T> = Result<T, String>;
const SS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const BAD: &str = "XLSX の構造が不正か、未対応の形式です。";
const LIMIT: &str = "XLSX の容量上限を超えました。";
const MAX_XML_TOTAL: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Element {
    name: String,
    namespace: Option<String>,
    attrs: BTreeMap<String, String>,
    text: String,
    children: Vec<Element>,
}

impl Element {
    fn attr(&self, name: &str) -> Res<&str> {
        self.attrs
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| BAD.into())
    }

    fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|e| e.name == name)
    }

    fn is(&self, name: &str, ns: &str) -> bool {
        self.name == name && self.namespace.as_deref() == Some(ns)
    }
}

fn parse_xml(bytes: &[u8]) -> Res<Element> {
    let text = std::str::from_utf8(bytes).map_err(|_| BAD)?;
    if text.contains("<!DOCTYPE") || text.contains("<!ENTITY") || text.contains('\0') {
        return Err(BAD.into());
    }
    let mut stack = Vec::<Element>::new();
    let mut root = None;
    let mut count = 0;
    for event in EventReader::new(bytes) {
        match event.map_err(|_| BAD)? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                count += 1;
                if count > MAX_ITEMS * 8 || stack.len() >= 32 || attributes.len() > 32 {
                    return Err(LIMIT.into());
                }
                let mut element = Element {
                    name: name.local_name,
                    namespace: name.namespace,
                    ..Element::default()
                };
                for attr in attributes {
                    let key = match attr.name.namespace.as_deref() {
                        None if attr.name.local_name == "rel_id" => return Err(BAD.into()),
                        None => attr.name.local_name,
                        Some(REL) if attr.name.local_name == "id" => "rel_id".into(),
                        Some(_) => continue,
                    };
                    if element.attrs.insert(key, attr.value).is_some() {
                        return Err(BAD.into());
                    }
                }
                stack.push(element);
            }
            XmlEvent::Characters(s) | XmlEvent::CData(s) | XmlEvent::Whitespace(s) => {
                if let Some(element) = stack.last_mut() {
                    if element.text.len().saturating_add(s.len()) > MAX_CELL_BYTES {
                        return Err(LIMIT.into());
                    }
                    element.text.push_str(&s);
                }
            }
            XmlEvent::EndElement { .. } => {
                let element = stack.pop().ok_or(BAD)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(element);
                } else if root.replace(element).is_some() {
                    return Err(BAD.into());
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(BAD.into());
    }
    root.ok_or_else(|| BAD.into())
}

fn part(bytes: &[u8], name: &str, remaining: &mut usize) -> Res<Element> {
    let data =
        crate::threemf_import::zip_part(bytes, name, (*remaining).min(MAX_TABLE_BYTES), &|| false)
            .map_err(|e| format!("XLSX ZIP: {e}"))?;
    *remaining = remaining.checked_sub(data.len()).ok_or(LIMIT)?;
    parse_xml(&data)
}

fn target_path(target: &str) -> Res<String> {
    let path = target.strip_prefix("/xl/").unwrap_or(target);
    if path.is_empty()
        || path.len() > 240
        || path.split('/').any(|p| {
            p.is_empty()
                || p == "."
                || p == ".."
                || !p
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
    {
        return Err(BAD.into());
    }
    Ok(format!("xl/{path}"))
}

// OOXML's special escaped UTF-16 spelling needs a separate text codec.
fn checked_xstring(s: &str) -> Res<()> {
    if s.as_bytes().windows(7).any(|w| {
        w[0] == b'_' && w[1] == b'x' && w[6] == b'_' && w[2..6].iter().all(u8::is_ascii_hexdigit)
    }) {
        return Err("XLSX の特殊文字エスケープは未対応です。".into());
    }
    Ok(())
}

fn string_text(element: &Element) -> Res<String> {
    let mut value = String::new();
    for child in &element.children {
        if child.is("t", SS) {
            value.push_str(&child.text);
        } else if child.is("r", SS) {
            let text = child.child("t").filter(|e| e.is("t", SS)).ok_or(BAD)?;
            value.push_str(&text.text);
        } else {
            return Err("未対応の XLSX 文字列要素です。".into());
        }
        if value.len() > MAX_CELL_BYTES {
            return Err(LIMIT.into());
        }
    }
    checked_xstring(&value)?;
    Ok(value)
}

fn reserve_payload(total: &mut usize, len: usize) -> Res<()> {
    *total = total.saturating_add(len);
    if *total > MAX_TABLE_BYTES {
        return Err(LIMIT.into());
    }
    Ok(())
}

fn scalar(cell: &Element, shared: &[String], payload: &mut usize) -> Res<Option<Cell>> {
    let kind = cell.attrs.get("t").map_or("n", String::as_str);
    let value = cell
        .child("v")
        .filter(|e| e.is("v", SS))
        .map(|v| v.text.as_str());
    if cell.child("f").is_some() && kind == "n" && value == Some("") {
        return Ok(None);
    }
    match (kind, value) {
        ("inlineStr", _) => {
            let inline = cell.child("is").filter(|e| e.is("is", SS)).ok_or(BAD)?;
            let s = string_text(inline)?;
            reserve_payload(payload, s.len())?;
            Ok(Some(Cell::Text(s)))
        }
        ("s", Some(v)) => {
            let index = v.parse::<usize>().map_err(|_| BAD)?;
            let s = shared.get(index).ok_or(BAD)?;
            reserve_payload(payload, s.len())?;
            Ok(Some(Cell::Text(s.clone())))
        }
        ("n" | "str" | "e", Some(v)) => {
            if kind == "str" {
                checked_xstring(v)?;
            }
            reserve_payload(payload, v.len())?;
            let cell = match kind {
                "n" => Cell::Number(v.into()),
                "str" => Cell::Text(v.into()),
                _ => Cell::Error(v.into()),
            };
            Ok(Some(cell))
        }
        ("b", Some("0")) => Ok(Some(Cell::Boolean(false))),
        ("b", Some("1")) => Ok(Some(Cell::Boolean(true))),
        ("n" | "str" | "b" | "e", None) => Ok(None),
        _ => Err("未対応の XLSX セル型です。".into()),
    }
}

fn coordinate(s: &str) -> Res<(usize, usize)> {
    let mut col = 0usize;
    let mut split = 0;
    for b in s.bytes().take_while(u8::is_ascii_uppercase) {
        split += 1;
        col = col
            .checked_mul(26)
            .and_then(|n| n.checked_add(usize::from(b - b'A' + 1)))
            .ok_or(LIMIT)?;
    }
    if split == 0 || col > MAX_ITEMS || s.len() <= split {
        return Err(BAD.into());
    }
    let row = s[split..].parse::<usize>().map_err(|_| BAD)?;
    if row == 0 || row > MAX_ITEMS {
        return Err(LIMIT.into());
    }
    Ok((row, col))
}

fn reserve_slots(slots: &mut usize, n: usize) -> Res<()> {
    *slots = slots.saturating_add(n);
    if *slots > MAX_ITEMS {
        return Err(LIMIT.into());
    }
    Ok(())
}

fn worksheet(
    root: &Element,
    shared: &[String],
    slots: &mut usize,
    payload: &mut usize,
) -> Res<Vec<Vec<Cell>>> {
    if !root.is("worksheet", SS) {
        return Err(BAD.into());
    }
    let data = root
        .child("sheetData")
        .filter(|e| e.is("sheetData", SS))
        .ok_or(BAD)?;
    let mut rows = Vec::new();
    for row in &data.children {
        if !row.is("row", SS) {
            return Err(BAD.into());
        }
        let r = row.attr("r")?.parse::<usize>().map_err(|_| BAD)?;
        if r <= rows.len() || r > MAX_ITEMS {
            return Err(BAD.into());
        }
        reserve_slots(slots, r - rows.len())?;
        rows.resize_with(r, Vec::new);
        let values = &mut rows[r - 1];
        for cell in &row.children {
            if !cell.is("c", SS) {
                return Err(BAD.into());
            }
            let (rr, c) = coordinate(cell.attr("r")?)?;
            if rr != r || c <= values.len() {
                return Err(BAD.into());
            }
            reserve_slots(slots, c - values.len())?;
            values.resize(c - 1, Cell::Missing);
            let value = scalar(cell, shared, payload)?;
            if let Some(formula) = cell.child("f") {
                if !formula.is("f", SS)
                    || formula.attrs.contains_key("t")
                    || formula.text.is_empty()
                {
                    return Err("共有または配列数式は未対応です。".into());
                }
                reserve_payload(payload, formula.text.len())?;
                values.push(Cell::Formula {
                    expression: formula.text.clone(),
                    cached: value.map(Box::new),
                });
            } else {
                values.push(value.unwrap_or(Cell::Missing));
            }
        }
    }
    Ok(rows)
}

pub(crate) fn decode(bytes: &[u8]) -> Res<Workbook> {
    check_bytes(bytes)?;
    let mut remaining = MAX_XML_TOTAL;
    let workbook = part(bytes, "xl/workbook.xml", &mut remaining)?;
    let rels = part(bytes, "xl/_rels/workbook.xml.rels", &mut remaining)?;
    if !workbook.is("workbook", SS) || !rels.is("Relationships", PKG) {
        return Err(BAD.into());
    }
    let mut sheets = BTreeMap::new();
    let mut shared = Vec::new();
    let mut shared_seen = false;
    for relation in &rels.children {
        if !relation.is("Relationship", PKG) {
            return Err(BAD.into());
        }
        if relation
            .attrs
            .get("TargetMode")
            .is_some_and(|s| s != "Internal")
        {
            return Err("外部 XLSX 参照は未対応です。".into());
        }
        let kind = relation.attr("Type")?;
        if kind == format!("{REL}/worksheet") {
            let path = target_path(relation.attr("Target")?)?;
            if sheets.insert(relation.attr("Id")?, path).is_some() {
                return Err(BAD.into());
            }
        } else if kind == format!("{REL}/sharedStrings") {
            if shared_seen {
                return Err(BAD.into());
            }
            shared_seen = true;
            let root = part(
                bytes,
                &target_path(relation.attr("Target")?)?,
                &mut remaining,
            )?;
            if !root.is("sst", SS) || root.children.len() > MAX_ITEMS {
                return Err(BAD.into());
            }
            for item in &root.children {
                if !item.is("si", SS) {
                    return Err(BAD.into());
                }
                shared.push(string_text(item)?);
            }
        }
    }
    let list = workbook
        .child("sheets")
        .filter(|e| e.is("sheets", SS))
        .ok_or(BAD)?;
    if list.children.len() > MAX_SHEETS {
        return Err(LIMIT.into());
    }
    let mut result = Vec::new();
    let mut slots = 0usize;
    let mut payload = 0usize;
    let mut used = BTreeSet::new();
    for sheet in &list.children {
        if !sheet.is("sheet", SS) {
            return Err(BAD.into());
        }
        let id = sheet.attr("rel_id")?;
        let target = sheets.get(id).ok_or(BAD)?;
        if !used.insert(target) {
            return Err(BAD.into());
        }
        let root = part(bytes, target, &mut remaining)?;
        let name = sheet.attr("name")?;
        checked_xstring(name)?;
        reserve_payload(&mut payload, name.len())?;
        result.push(Sheet {
            name: name.into(),
            rows: worksheet(&root, &shared, &mut slots, &mut payload)?,
        });
    }
    let book = Workbook {
        version: 1,
        sheets: result,
    };
    book.validate()?;
    Ok(book)
}

fn escape(s: &str) -> Res<String> {
    checked_xstring(s)?;
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\t' | '\n' => out.push(ch),
            c if c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => return Err(BAD.into()),
            c => out.push(c),
        }
    }
    Ok(out)
}

fn column(mut n: usize) -> String {
    let mut letters = Vec::new();
    while n > 0 {
        n -= 1;
        letters.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    letters.iter().rev().collect()
}

/// Deterministic minimal XLSX. Formula cells are preserved in JSON only:
/// never emit an executable formula imported from an untrusted workbook.
pub(crate) fn encode(book: &Workbook) -> Res<Vec<u8>> {
    book.validate()?;
    if book.sheets.is_empty() {
        return Err(BAD.into());
    }
    let mut names = BTreeSet::new();
    let mut sheets_xml = String::new();
    let mut rels_xml = String::new();
    let mut types_xml = String::new();
    let mut parts = Vec::<(String, String)>::new();
    let mut total = 0usize;
    for (index, sheet) in book.sheets.iter().enumerate() {
        let id = index + 1;
        if sheet.name.encode_utf16().count() > 31
            || sheet.name.chars().any(char::is_control)
            || sheet.name.contains(['[', ']', ':', '*', '?', '/', '\\'])
            || sheet.name.starts_with('\'')
            || sheet.name.ends_with('\'')
            || !names.insert(sheet.name.to_lowercase())
        {
            return Err("Excel シート名が無効です。".into());
        }
        sheets_xml.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{id}\" r:id=\"rId{id}\"/>",
            escape(&sheet.name)?
        ));
        rels_xml.push_str(&format!(
            "<Relationship Id=\"rId{id}\" Type=\"{REL}/worksheet\" Target=\"worksheets/sheet{id}.xml\"/>"
        ));
        types_xml.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{id}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        let mut xml = format!("<worksheet xmlns=\"{SS}\"><sheetData>");
        for (r, row) in sheet.rows.iter().enumerate() {
            xml.push_str(&format!("<row r=\"{}\">", r + 1));
            for (c, cell) in row.iter().enumerate() {
                let reference = format!("{}{}", column(c + 1), r + 1);
                let element = match cell {
                    Cell::Missing => format!("<c r=\"{reference}\"/>"),
                    Cell::Text(s) => format!(
                        "<c r=\"{reference}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                        escape(s)?
                    ),
                    Cell::Number(s) => format!("<c r=\"{reference}\"><v>{}</v></c>", escape(s)?),
                    Cell::Boolean(v) => {
                        format!("<c r=\"{reference}\" t=\"b\"><v>{}</v></c>", u8::from(*v))
                    }
                    Cell::Error(s) => {
                        format!("<c r=\"{reference}\" t=\"e\"><v>{}</v></c>", escape(s)?)
                    }
                    Cell::Formula { .. } => {
                        return Err(
                            "数式を実行可能な XLSX へ書き出しません。JSON を使用してください。"
                                .into(),
                        );
                    }
                };
                xml.push_str(&element);
                if total.saturating_add(xml.len()) > MAX_TABLE_BYTES {
                    return Err(LIMIT.into());
                }
            }
            xml.push_str("</row>");
        }
        xml.push_str("</sheetData></worksheet>");
        total = total.saturating_add(xml.len());
        if total > MAX_TABLE_BYTES {
            return Err(LIMIT.into());
        }
        parts.push((format!("xl/worksheets/sheet{id}.xml"), xml));
    }
    parts.push((
        "xl/workbook.xml".into(),
        format!(
            "<workbook xmlns=\"{SS}\" xmlns:r=\"{REL}\"><sheets>{sheets_xml}</sheets></workbook>"
        ),
    ));
    parts.push((
        "xl/_rels/workbook.xml.rels".into(),
        format!("<Relationships xmlns=\"{PKG}\">{rels_xml}</Relationships>"),
    ));
    parts.push((
        "_rels/.rels".into(),
        format!("<Relationships xmlns=\"{PKG}\"><Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"),
    ));
    parts.push((
        "[Content_Types].xml".into(),
        format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{types_xml}</Types>"),
    ));
    let entries: Vec<_> = parts
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_bytes()))
        .collect();
    let bytes = crate::stl_export::zip_stored(&entries)?;
    check_bytes(&bytes)?;
    Ok(bytes)
}
