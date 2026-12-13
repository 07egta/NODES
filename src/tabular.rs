//! Typed, bounded interchange for tables and numeric Data Trees.
//! The graph has no native Text or Null values; projection is explicit.
use crate::data_tree::{validate_path, validate_topology};
use crate::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const MAX_TABLE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CELL_BYTES: usize = 32 * 1024;
pub const MAX_SHEETS: usize = 64;
const LIMIT: &str = "表データの容量上限を超えました。";
type Res<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Cell {
    Missing,
    Text(String),
    // Keep the original numeric spelling rather than rounding the interchange data.
    Number(String),
    Boolean(bool),
    Error(String),
    Formula {
        expression: String,
        cached: Option<Box<Cell>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workbook {
    pub version: u32,
    pub sheets: Vec<Sheet>,
}

pub(crate) fn check_bytes(bytes: &[u8]) -> Res<()> {
    if bytes.len() > MAX_TABLE_BYTES {
        return Err(LIMIT.into());
    }
    Ok(())
}

fn bounded_text(s: &str) -> Res<()> {
    if s.len() > MAX_CELL_BYTES || s.contains('\0') {
        return Err(LIMIT.into());
    }
    Ok(())
}

fn finite_lexeme(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.parse::<f64>().is_ok_and(f64::is_finite)
}

fn check_cell(cell: &Cell, size: &mut usize) -> Res<()> {
    let text = match cell {
        Cell::Missing | Cell::Boolean(_) => return Ok(()),
        Cell::Text(s) | Cell::Error(s) => s,
        Cell::Number(s) => {
            if !finite_lexeme(s) {
                return Err("無効な数値です。".into());
            }
            s
        }
        Cell::Formula { expression, cached } => {
            if expression.is_empty() {
                return Err("空の数式です。".into());
            }
            if let Some(value) = cached {
                if matches!(value.as_ref(), Cell::Missing | Cell::Formula { .. }) {
                    return Err("数式キャッシュの型が無効です。".into());
                }
                check_cell(value, size)?;
            }
            expression
        }
    };
    bounded_text(text)?;
    *size = size.saturating_add(text.len());
    if *size > MAX_TABLE_BYTES {
        return Err(LIMIT.into());
    }
    Ok(())
}

impl Workbook {
    pub fn validate(&self) -> Res<()> {
        if self.version != 1 || self.sheets.len() > MAX_SHEETS {
            return Err("表形式のバージョンまたはシート数が無効です。".into());
        }
        let mut slots = 0usize;
        let mut size = 0usize;
        let mut names = BTreeSet::new();
        for sheet in &self.sheets {
            bounded_text(&sheet.name)?;
            if sheet.name.is_empty() || !names.insert(&sheet.name) {
                return Err("シート名が空か重複しています。".into());
            }
            slots = slots.saturating_add(sheet.rows.len());
            size = size.saturating_add(sheet.name.len());
            if slots > MAX_ITEMS || size > MAX_TABLE_BYTES {
                return Err(LIMIT.into());
            }
            for row in &sheet.rows {
                slots = slots.saturating_add(row.len());
                if slots > MAX_ITEMS {
                    return Err(LIMIT.into());
                }
                for cell in row {
                    check_cell(cell, &mut size)?;
                }
            }
        }
        Ok(())
    }

    pub fn from_json(bytes: &[u8]) -> Res<Self> {
        check_bytes(bytes)?;
        let result: Self =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                .map_err(|e| e.to_string())?;
        result.validate()?;
        Ok(result)
    }

    pub fn to_json(&self) -> Res<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        check_bytes(&bytes)?;
        Ok(bytes)
    }

    /// One branch per cell, at {sheet;row;column}, all zero-based.
    /// Missing and explicitly skipped cells are empty branches, not zero.
    pub fn project_numbers(&self, skip_non_numeric: bool) -> Res<Projection> {
        self.validate()?;
        let mut tree = Tree::default();
        let mut skipped = Vec::new();
        let mut missing = 0;
        for (s, sheet) in self.sheets.iter().enumerate() {
            for (r, row) in sheet.rows.iter().enumerate() {
                if row.is_empty() {
                    tree.branches.insert(vec![s as u32, r as u32], Vec::new());
                }
                for (c, cell) in row.iter().enumerate() {
                    let path = vec![s as u32, r as u32, c as u32];
                    let values = match cell {
                        Cell::Number(value) => vec![Value::Number(project_number(value)?)],
                        Cell::Missing => {
                            missing += 1;
                            Vec::new()
                        }
                        _ if skip_non_numeric => {
                            skipped.push(path.clone());
                            Vec::new()
                        }
                        _ => {
                            return Err(format!(
                                "数値以外のセル: シート {}、行 {}、列 {}",
                                s + 1,
                                r + 1,
                                c + 1
                            ));
                        }
                    };
                    tree.branches.insert(path, values);
                }
            }
        }
        validate_topology(&tree)?;
        Ok(Projection {
            tree,
            skipped,
            missing,
        })
    }

    /// Add a native fixed numeric node using the existing .morph codec.
    /// Atomic on failure; the original workbook remains separate and lossless.
    pub fn import_fixed(
        &self,
        graph: &mut Graph,
        position: [f32; 2],
        skip_non_numeric: bool,
    ) -> Res<(NodeId, Projection)> {
        let projection = self.project_numbers(skip_non_numeric)?;
        let mut candidate = graph.clone();
        let id = candidate.add(NodeKind::Number, position)?;
        candidate.bake_node(id, &projection.tree)?;
        candidate
            .node_mut(id)
            .ok_or("追加ノードがありません。")?
            .name = "表データ（固定）".into();
        candidate.validate()?;
        *graph = candidate;
        Ok((id, projection))
    }
}

#[derive(Debug)]
pub struct Projection {
    pub tree: Tree,
    pub skipped: Vec<Vec<u32>>,
    pub missing: usize,
}

fn parse_number(s: &str) -> Res<f64> {
    if !finite_lexeme(s) {
        return Err("無効な数値です。".into());
    }
    let number = s.parse::<f64>().map_err(|_| "無効な数値です。")?;
    let mantissa = s.split(['e', 'E']).next().unwrap_or(s);
    if number == 0.0 && mantissa.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        return Err("数値のアンダーフローです。".into());
    }
    Ok(number)
}

// Conservatively reject integer magnitudes beyond binary64's consecutive
// integer range. The original decimal spelling remains in the Workbook.
fn project_number(s: &str) -> Res<f64> {
    let number = parse_number(s)?;
    if number.fract() == 0.0 && number.abs() >= 9_007_199_254_740_992.0 {
        return Err(format!("数値を安全に変換できません: {s}"));
    }
    Ok(number)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    Xlsx,
}

impl Format {
    pub fn for_path(path: &Path) -> Res<Self> {
        match path
            .extension()
            .and_then(|x| x.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("csv") => Ok(Self::Csv),
            Some("tsv") => Ok(Self::Tsv),
            Some("json") => Ok(Self::Json),
            Some("xlsx") => Ok(Self::Xlsx),
            _ => Err("CSV、TSV、JSON、XLSX のいずれかを指定してください。".into()),
        }
    }
    pub fn decode(self, bytes: &[u8]) -> Res<Workbook> {
        check_bytes(bytes)?;
        match self {
            Self::Csv => read_delimited(bytes, b','),
            Self::Tsv => read_delimited(bytes, b'\t'),
            Self::Json => Workbook::from_json(bytes),
            Self::Xlsx => crate::tabular_xlsx::decode(bytes),
        }
    }
    pub fn encode(self, book: &Workbook) -> Res<Vec<u8>> {
        match self {
            Self::Csv => write_delimited(book, ','),
            Self::Tsv => write_delimited(book, '\t'),
            Self::Json => book.to_json(),
            Self::Xlsx => crate::tabular_xlsx::encode(book),
        }
    }
}

fn field_cell(bytes: &[u8], quoted: bool) -> Res<Cell> {
    let s = std::str::from_utf8(bytes).map_err(|_| "UTF-8 の表を指定してください。")?;
    bounded_text(s)?;
    Ok(if quoted {
        Cell::Text(s.into())
    } else if s.is_empty() {
        Cell::Missing
    } else if finite_lexeme(s) {
        Cell::Number(s.into())
    } else {
        Cell::Text(s.into())
    })
}

/// RFC4180-style quotes. UTF-8 BOM, LF, CRLF and CR are supported.
/// Quoted empty string is distinct from an unquoted missing cell.
fn read_delimited(bytes: &[u8], delimiter: u8) -> Res<Workbook> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = Vec::new();
    let mut quoted = false;
    let mut inside = false;
    let mut closed = false;
    let mut active = false;
    let mut slots = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        active = true;
        if inside {
            if b == b'"' {
                if bytes.get(i) == Some(&b'"') {
                    field.push(b'"');
                    i += 1;
                } else {
                    inside = false;
                    closed = true;
                }
            } else {
                field.push(b);
            }
        } else if b == delimiter || matches!(b, b'\r' | b'\n') {
            slots += 1;
            if slots > MAX_ITEMS {
                return Err(LIMIT.into());
            }
            row.push(field_cell(&field, quoted)?);
            field.clear();
            quoted = false;
            closed = false;
            if b != delimiter {
                if b == b'\r' && bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
                slots += 1;
                if slots > MAX_ITEMS {
                    return Err(LIMIT.into());
                }
                rows.push(std::mem::take(&mut row));
                active = false;
            }
        } else if closed {
            return Err("引用符の後に区切り文字が必要です。".into());
        } else if b == b'"' {
            if !field.is_empty() || quoted {
                return Err("引用符の位置が無効です。".into());
            }
            quoted = true;
            inside = true;
        } else {
            field.push(b);
        }
        if field.len() > MAX_CELL_BYTES {
            return Err(LIMIT.into());
        }
    }
    if inside {
        return Err("閉じていない引用符があります。".into());
    }
    if active {
        if slots.saturating_add(2) > MAX_ITEMS {
            return Err(LIMIT.into());
        }
        row.push(field_cell(&field, quoted)?);
        rows.push(row);
    }
    let book = Workbook {
        version: 1,
        sheets: vec![Sheet {
            name: "Sheet1".into(),
            rows,
        }],
    };
    book.validate()?;
    Ok(book)
}

fn spreadsheet_formula_like(s: &str) -> bool {
    let trimmed = s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    s.starts_with(['\t', '\r', '\n']) || trimmed.starts_with(['=', '+', '-', '@'])
}

fn write_delimited(book: &Workbook, delimiter: char) -> Res<Vec<u8>> {
    book.validate()?;
    if book.sheets.len() != 1 {
        return Err("CSV/TSV は単一シートのみです。".into());
    }
    let mut out = String::new();
    for row in &book.sheets[0].rows {
        if row.is_empty() {
            return Err("CSV/TSV はゼロ列の行を保持できません。".into());
        }
        for (index, cell) in row.iter().enumerate() {
            if index > 0 {
                out.push(delimiter);
            }
            match cell {
                Cell::Missing => {}
                Cell::Number(s) => out.push_str(s),
                Cell::Text(s) if !spreadsheet_formula_like(s) => {
                    out.push('"');
                    for ch in s.chars() {
                        if ch == '"' {
                            out.push('"');
                        }
                        out.push(ch);
                    }
                    out.push('"');
                }
                _ => {
                    return Err(
                        "CSV/TSV に安全に保持できないセルです。JSON を使用してください。".into(),
                    );
                }
            }
            if out.len() > MAX_TABLE_BYTES {
                return Err(LIMIT.into());
            }
        }
        out.push_str("\r\n");
    }
    check_bytes(out.as_bytes())?;
    Ok(out.into_bytes())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeBranch {
    path: Vec<u32>,
    numbers: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeDocument {
    version: u32,
    branches: Vec<TreeBranch>,
}

/// Separate JSON schema for arbitrary numeric Data Trees (not a Workbook).
/// Decimal strings round trip finite binary64, including negative zero.
pub fn encode_tree_json(tree: &Tree) -> Res<Vec<u8>> {
    validate_topology(tree)?;
    let mut branches = Vec::new();
    for (path, values) in &tree.branches {
        let numbers = values
            .iter()
            .map(|v| v.number().map(|n| n.to_string()))
            .collect::<Res<Vec<_>>>()?;
        branches.push(TreeBranch {
            path: path.clone(),
            numbers,
        });
    }
    let bytes = serde_json::to_vec(&TreeDocument {
        version: 1,
        branches,
    })
    .map_err(|e| e.to_string())?;
    check_bytes(&bytes)?;
    Ok(bytes)
}

pub fn decode_tree_json(bytes: &[u8]) -> Res<Tree> {
    check_bytes(bytes)?;
    let doc: TreeDocument = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if doc.version != 1 || doc.branches.len() > MAX_ITEMS {
        return Err(LIMIT.into());
    }
    let mut branches = BTreeMap::new();
    let mut items = 0usize;
    for branch in doc.branches {
        validate_path(&branch.path)?;
        items = items.saturating_add(branch.numbers.len());
        if items > MAX_ITEMS {
            return Err(LIMIT.into());
        }
        let mut values = Vec::with_capacity(branch.numbers.len());
        for spelling in branch.numbers {
            bounded_text(&spelling)?;
            values.push(Value::Number(parse_number(&spelling)?));
        }
        if branches.insert(branch.path, values).is_some() {
            return Err("Data Tree のパスが重複しています。".into());
        }
    }
    let tree = Tree { branches };
    validate_topology(&tree)?;
    Ok(tree)
}

/// Export one row per original Data Tree branch: path, followed by numbers.
/// Use the separate tree JSON codec for an exact graph round trip.
pub fn workbook_from_tree(tree: &Tree) -> Res<Workbook> {
    validate_topology(tree)?;
    let mut rows = Vec::new();
    let mut slots = 0usize;
    for (path, values) in &tree.branches {
        slots = slots.saturating_add(values.len()).saturating_add(2);
        if slots > MAX_ITEMS {
            return Err(LIMIT.into());
        }
        let mut row = vec![Cell::Text(crate::data_tree::path_text(path))];
        for value in values {
            row.push(Cell::Number(value.number()?.to_string()));
        }
        rows.push(row);
    }
    let book = Workbook {
        version: 1,
        sheets: vec![Sheet {
            name: "DataTree".into(),
            rows,
        }],
    };
    book.validate()?;
    Ok(book)
}

/// Read only a user-selected regular file; the byte limit also applies if it
/// grows after the metadata check. No file is ever read during graph evaluation.
pub fn read_file(path: &Path) -> Res<Vec<u8>> {
    use std::io::Read;
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_TABLE_BYTES as u64 {
        return Err(LIMIT.into());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("通常ファイルを指定してください。".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_TABLE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    check_bytes(&bytes)?;
    Ok(bytes)
}
