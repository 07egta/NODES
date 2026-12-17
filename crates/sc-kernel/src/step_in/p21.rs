//! ISO 10303-21 ("Part 21") exchange structure parser: the HEADER and the DATA section's entity
//! instances, simple (`#1=NAME(...)`) and complex (`#2=(A(...) B(...))`). Written from the
//! public standard. Input is hostile: sizes, entity counts and nesting depth are capped and every
//! error is a message, never a panic.

use std::collections::HashMap;

#[path = "p21_pages.rs"]
mod pages;

/// Largest STEP text we parse.
pub const MAX_BYTES: usize = 512 << 20;
/// Most entity instances in one file.
pub const MAX_ENTITIES: usize = 20_000_000;
/// Deepest parameter list nesting.
const MAX_DEPTH: usize = 64;

/// A parameter value.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    Int(i64),
    Real(f64),
    Str(String),
    /// `.NAME.` (`.T.`/`.F.` included).
    Enum(String),
    Ref(u64),
    List(Vec<Param>),
    /// `NAME(params)` (a typed value such as `LENGTH_MEASURE(1.)`).
    Typed(String, Vec<Param>),
    Binary(String),
    /// `$`
    Null,
    /// `*`
    Derived,
}

impl Param {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Param::Real(x) => Some(*x).filter(|x| x.is_finite()),
            Param::Int(i) => Some(*i as f64),
            Param::Typed(_, v) if v.len() == 1 => v.first().and_then(Param::as_f64),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Param::Int(i) => Some(*i),
            Param::Real(x) if x.fract() == 0.0 && x.abs() < 9e15 => Some(*x as i64),
            _ => None,
        }
    }
    pub fn as_ref_id(&self) -> Option<u64> {
        match self {
            Param::Ref(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Param::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_enum(&self) -> Option<&str> {
        match self {
            Param::Enum(s) => Some(s),
            _ => None,
        }
    }
    /// `.T.` → true, `.F.` → false (`.U.` and anything else → None).
    pub fn as_bool(&self) -> Option<bool> {
        match self.as_enum()? {
            "T" => Some(true),
            "F" => Some(false),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Param]> {
        match self {
            Param::List(v) => Some(v),
            _ => None,
        }
    }
}

/// One record of an entity instance: a simple instance has one, a complex one several.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub name: String,
    pub params: Vec<Param>,
}

/// An entity instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub records: Vec<Record>,
}

impl Entity {
    pub fn is_complex(&self) -> bool {
        self.records.len() > 1
    }
    /// Name of a simple instance (the first record of a complex one).
    pub fn name(&self) -> &str {
        self.records.first().map(|r| r.name.as_str()).unwrap_or("")
    }
    /// Parameters of the record called `name`.
    pub fn record(&self, name: &str) -> Option<&[Param]> {
        self.records.iter().find(|r| r.name == name).map(|r| r.params.as_slice())
    }
    pub fn has(&self, name: &str) -> bool {
        self.records.iter().any(|r| r.name == name)
    }
    /// Parameters of a simple instance.
    pub fn params(&self) -> &[Param] {
        self.records.first().map(|r| r.params.as_slice()).unwrap_or(&[])
    }
}

/// A parsed exchange file.
#[derive(Clone, Debug, Default)]
pub struct Exchange {
    /// FILE_SCHEMA names.
    pub schemas: Vec<String>,
    /// FILE_NAME originating system.
    pub originating_system: String,
    /// FILE_NAME preprocessor version.
    pub preprocessor: String,
    /// FILE_DESCRIPTION text, its lines joined by a space.
    pub description: String,
    pub entities: HashMap<u64, Entity>,
    /// Ids defined more than once (the first definition is kept).
    pub duplicates: Vec<u64>,
    /// [`Exchange::vertex_extent`], worked out on first use.
    extent: std::sync::OnceLock<f64>,
}

impl Exchange {
    pub fn get(&self, id: u64) -> Option<&Entity> {
        self.entities.get(&id)
    }

    /// The size of the model in the file's own coordinates: the diagonal of the box around every
    /// VERTEX_POINT (0 for a file without one). Non-finite coordinates are skipped.
    pub fn vertex_extent(&self) -> f64 {
        *self.extent.get_or_init(|| {
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for e in self.entities.values().filter(|e| e.name() == "VERTEX_POINT") {
                let Some(p) = e.params().get(1).and_then(Param::as_ref_id).and_then(|id| self.get(id)) else { continue };
                let Some(xyz) = p.params().get(1).and_then(Param::as_list) else { continue };
                let c: Vec<f64> = xyz.iter().take(3).filter_map(Param::as_f64).collect();
                if c.len() != 3 || !c.iter().all(|x| x.is_finite()) {
                    continue;
                }
                for ((l, h), x) in lo.iter_mut().zip(hi.iter_mut()).zip(c) {
                    *l = l.min(x);
                    *h = h.max(x);
                }
            }
            let d = lo.iter().zip(&hi).map(|(l, h)| (h - l).powi(2)).sum::<f64>().sqrt();
            if d.is_finite() { d } else { 0.0 }
        })
    }
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

fn err<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

impl<'a> Lexer<'a> {
    fn line(&self) -> usize {
        self.s.get(..self.i).map(|b| b.iter().filter(|c| **c == b'\n').count() + 1).unwrap_or(0)
    }
    fn fail<T>(&self, msg: &str) -> Result<T, String> {
        err(format!("STEP syntax error at line {}: {msg}", self.line()))
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    /// Skip whitespace and comments.
    fn ws(&mut self) -> Result<(), String> {
        loop {
            match self.peek() {
                Some(c) if c.is_ascii_whitespace() => self.i += 1,
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'*') => {
                    let rest = self.s.get(self.i + 2..).unwrap_or(&[]);
                    match rest.windows(2).position(|w| w == b"*/") {
                        Some(p) => self.i += p + 4,
                        None => return self.fail("unterminated comment"),
                    }
                }
                _ => return Ok(()),
            }
        }
    }
    fn eat(&mut self, c: u8) -> Result<bool, String> {
        self.ws()?;
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.eat(c)? { Ok(()) } else { self.fail(&format!("expected `{}`", c as char)) }
    }
    /// Skip optional Part 21 metadata, without interpreting its entries or
    /// resolving references. Only a terminator at a record boundary counts.
    fn skip_optional_section(&mut self) -> Result<(), String> {
        self.expect(b';')?;
        let mut entry_start = true;
        loop {
            self.ws()?;
            let rest = self.s.get(self.i..).unwrap_or_default();
            if rest.starts_with(br"\N\") || rest.starts_with(br"\F\") {
                self.i += 3;
                continue;
            }
            if entry_start && rest.starts_with(b"ENDSEC;") {
                self.i += 7;
                return Ok(());
            }
            let Some(c) = self.peek() else { return self.fail("unterminated section") };
            if entry_start && !matches!(c, b'<' | b'#' | b'@') {
                return self.fail("expected an optional metadata entry or ENDSEC;");
            }
            self.i += 1;
            entry_start = c == b';';
            if let Some(end) = match c {
                b'<' => Some(b'>'),
                b'\'' | b'"' => Some(c),
                _ => None,
            } {
                // Comments and semicolons inside an opaque resource/string
                // are not record separators. STEP apostrophes double in strings.
                loop {
                    let Some(offset) = self.s.get(self.i..).and_then(|s| s.iter().position(|&b| b == end)) else {
                        return self.fail("unterminated literal in optional section");
                    };
                    self.i += offset + 1;
                    if end != b'\'' || self.peek() != Some(end) {
                        break;
                    }
                    self.i += 1;
                }
            }
        }
    }

    fn keyword(&mut self) -> Result<String, String> {
        self.ws()?;
        let st = self.i;
        if self.peek() == Some(b'!') {
            self.i += 1;
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i == st {
            return self.fail("expected a keyword");
        }
        Ok(String::from_utf8_lossy(self.s.get(st..self.i).unwrap_or(&[])).to_ascii_uppercase())
    }
    fn number(&mut self) -> Result<Param, String> {
        // A STEP numeric token has an optional sign, digits, an optional decimal
        // point, and an optional exponent with its own sign. A second sign or
        // exponent must not be swallowed and normalized into a different value.
        let st = self.i;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        let mut digits = 0usize;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
            digits += 1;
        }
        let mut real = false;
        if self.peek() == Some(b'.') {
            real = true;
            self.i += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return self.fail("bad number (no digits)");
        }
        if matches!(self.peek(), Some(b'E' | b'e')) {
            real = true;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            let exponent_start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i == exponent_start {
                return self.fail("bad number (missing exponent digits)");
            }
        }
        let t = std::str::from_utf8(self.s.get(st..self.i).unwrap_or(&[])).unwrap_or("");
        if !real && let Ok(i) = t.parse::<i64>() {
            return Ok(Param::Int(i));
        }
        match t.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(Param::Real(x)),
            _ => self.fail(&format!("bad number `{t}`")),
        }
    }
    fn string(&mut self) -> Result<String, String> {
        // Opening quote consumed by the caller.
        let mut raw = Vec::new();
        loop {
            match self.peek() {
                None => return self.fail("unterminated string"),
                Some(b'\'') => {
                    if self.s.get(self.i + 1) == Some(&b'\'') {
                        raw.push(b'\'');
                        self.i += 2;
                    } else {
                        self.i += 1;
                        break;
                    }
                }
                Some(b'\n') | Some(b'\r') => self.i += 1,
                Some(c) => {
                    raw.push(c);
                    self.i += 1;
                }
            }
        }
        Ok(decode_string(&raw))
    }
    fn param(&mut self, depth: usize) -> Result<Param, String> {
        if depth > MAX_DEPTH {
            return self.fail("parameters nested too deeply");
        }
        self.ws()?;
        let Some(c) = self.peek() else { return self.fail("unexpected end of file") };
        match c {
            b'$' => {
                self.i += 1;
                Ok(Param::Null)
            }
            b'*' => {
                self.i += 1;
                Ok(Param::Derived)
            }
            b'\'' => {
                self.i += 1;
                Ok(Param::Str(self.string()?))
            }
            b'"' => {
                self.i += 1;
                let st = self.i;
                while self.peek().is_some_and(|c| c != b'"') {
                    self.i += 1;
                }
                let v = String::from_utf8_lossy(self.s.get(st..self.i).unwrap_or(&[])).to_string();
                self.expect(b'"')?;
                Ok(Param::Binary(v))
            }
            b'#' => {
                self.i += 1;
                let st = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
                let t = std::str::from_utf8(self.s.get(st..self.i).unwrap_or(&[])).unwrap_or("");
                t.parse::<u64>().map(Param::Ref).or_else(|_| self.fail("bad entity reference"))
            }
            b'.' if self.s.get(self.i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') => {
                self.i += 1;
                let st = self.i;
                while self.peek().is_some_and(|c| c != b'.') {
                    self.i += 1;
                }
                let v = String::from_utf8_lossy(self.s.get(st..self.i).unwrap_or(&[])).trim().to_ascii_uppercase();
                self.expect(b'.')?;
                Ok(Param::Enum(v))
            }
            b'(' => {
                self.i += 1;
                Ok(Param::List(self.list_rest(depth + 1)?))
            }
            c if c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.') => self.number(),
            c if c.is_ascii_alphabetic() || c == b'!' => {
                let name = self.keyword()?;
                self.expect(b'(')?;
                Ok(Param::Typed(name, self.list_rest(depth + 1)?))
            }
            _ => self.fail(&format!("unexpected `{}`", c as char)),
        }
    }
    /// Parameters after an opening `(` up to and including the `)`.
    fn list_rest(&mut self, depth: usize) -> Result<Vec<Param>, String> {
        let mut v = Vec::new();
        if self.eat(b')')? {
            return Ok(v);
        }
        loop {
            v.push(self.param(depth)?);
            if self.eat(b',')? {
                continue;
            }
            self.expect(b')')?;
            return Ok(v);
        }
    }
    fn record(&mut self) -> Result<Record, String> {
        let name = self.keyword()?;
        self.expect(b'(')?;
        Ok(Record { name, params: self.list_rest(1)? })
    }
}

/// Decode the Part 21 string escapes (`\X\hh`, `\X2\…\X0\`, `\X4\…\X0\`, `\S\c`, `\\`).
fn decode_string(raw: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    // ALPHABET directives affect only this literal, and only PAGE escapes.
    let mut page = b'A';
    let hex = |b: &[u8]| std::str::from_utf8(b).ok().and_then(|t| u32::from_str_radix(t, 16).ok());
    while let Some(&c) = raw.get(i) {
        if c == b'\\' {
            let rest = raw.get(i..).unwrap_or(&[]);
            if rest.starts_with(b"\\\\") {
                out.push('\\');
                i += 2;
                continue;
            }
            if rest.starts_with(b"\\X\\")
                && let Some(v) = rest.get(3..5).and_then(hex)
            {
                out.push(char::from_u32(v).unwrap_or('?'));
                i += 5;
                continue;
            }
            let mut run = false;
            for (tag, width) in [(&b"\\X2\\"[..], 4usize), (&b"\\X4\\"[..], 8)] {
                if rest.starts_with(tag)
                    && let Some(end) = rest.windows(4).position(|w| w == b"\\X0\\")
                {
                    let body = rest.get(4..end).unwrap_or(&[]);
                    let units: Vec<u32> = body.chunks(width).filter_map(hex).collect();
                    if width == 4 {
                        let u16s: Vec<u16> = units.iter().map(|u| *u as u16).collect();
                        out.push_str(&String::from_utf16_lossy(&u16s));
                    } else {
                        out.extend(units.iter().map(|u| char::from_u32(*u).unwrap_or('?')));
                    }
                    i += end + 4;
                    run = true;
                    break;
                }
            }
            // A run may be followed straight away by the backslash of the next escape (#2344).
            if run {
                continue;
            }
            if let [b'\\', b'P', code @ b'A'..=b'I', b'\\', ..] = rest {
                page = *code;
                i += 4;
                continue;
            }
            if let [b'\\', b'S', b'\\', ch @ 0x20..=0x7e, ..] = rest {
                out.push(pages::extended(page, *ch));
                i += 4;
                continue;
            }
            out.push('\\');
            i += 1;
            continue;
        }
        // Plain bytes: keep UTF-8 runs intact.
        let st = i;
        while raw.get(i).is_some_and(|c| *c != b'\\') {
            i += 1;
        }
        out.push_str(&String::from_utf8_lossy(raw.get(st..i).unwrap_or(&[])));
    }
    out
}

/// Parse a Part 21 file.
pub fn parse(text: &str) -> Result<Exchange, String> {
    if text.len() > MAX_BYTES {
        return err(format!("STEP file too large ({} MB, limit {} MB)", text.len() >> 20, MAX_BYTES >> 20));
    }
    // Tolerate the UTF-8 signature some text editors prepend to STEP files.
    // Strip exactly one marker before lexing, not any in entity strings.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lx = Lexer { s: text.as_bytes(), i: 0 };
    let magic = lx.keyword()?;
    if magic != "ISO-10303-21" {
        return err("not a STEP file (no ISO-10303-21 header)");
    }
    lx.expect(b';')?;
    let mut ex = Exchange::default();
    let watch = crate::watch::current();
    loop {
        lx.ws()?;
        if lx.peek().is_none() {
            return err("STEP file ends without END-ISO-10303-21");
        }
        let kw = lx.keyword()?;
        match kw.as_str() {
            "HEADER" => {
                lx.expect(b';')?;
                loop {
                    let k = lx.keyword()?;
                    if k == "ENDSEC" {
                        lx.expect(b';')?;
                        break;
                    }
                    lx.expect(b'(')?;
                    let params = lx.list_rest(1)?;
                    lx.expect(b';')?;
                    match k.as_str() {
                        "FILE_SCHEMA" => {
                            if let Some(Param::List(v)) = params.first() {
                                ex.schemas = v.iter().filter_map(|p| p.as_str().map(str::to_string)).collect();
                            }
                        }
                        "FILE_DESCRIPTION" => {
                            if let Some(Param::List(v)) = params.first() {
                                ex.description = v.iter().filter_map(|p| p.as_str()).collect::<Vec<_>>().join(" ");
                            }
                        }
                        "FILE_NAME" => {
                            ex.preprocessor = params.get(4).and_then(Param::as_str).unwrap_or("").to_string();
                            ex.originating_system = params.get(5).and_then(Param::as_str).unwrap_or("").to_string();
                        }
                        _ => {}
                    }
                }
            }
            "DATA" => {
                // Optional `DATA('name', ('schema'));`
                if lx.eat(b'(')? {
                    lx.list_rest(1)?;
                }
                lx.expect(b';')?;
                loop {
                    lx.ws()?;
                    if lx.peek() != Some(b'#') {
                        let k = lx.keyword()?;
                        if k == "ENDSEC" {
                            lx.expect(b';')?;
                            break;
                        }
                        return lx.fail(&format!("unexpected `{k}` in DATA"));
                    }
                    lx.i += 1;
                    let st = lx.i;
                    while lx.peek().is_some_and(|c| c.is_ascii_digit()) {
                        lx.i += 1;
                    }
                    let id: u64 = match std::str::from_utf8(lx.s.get(st..lx.i).unwrap_or(&[])).ok().and_then(|t| t.parse().ok()) {
                        Some(id) => id,
                        None => return lx.fail("bad entity id"),
                    };
                    lx.expect(b'=')?;
                    let records = if lx.eat(b'(')? {
                        let mut rs = Vec::new();
                        while !lx.eat(b')')? {
                            if rs.len() > 64 {
                                return lx.fail("complex entity with too many parts");
                            }
                            rs.push(lx.record()?);
                        }
                        rs
                    } else {
                        vec![lx.record()?]
                    };
                    lx.expect(b';')?;
                    if ex.entities.len() % 4096 == 0
                        && let Some(w) = &watch
                    {
                        if w.cancelled() {
                            return err("STEP import cancelled");
                        }
                        w.progress("reading", lx.i, lx.s.len());
                    }
                    if ex.entities.len() >= MAX_ENTITIES {
                        return err(format!("STEP file has more than {MAX_ENTITIES} entities"));
                    }
                    // A duplicate id is invalid; some writers emit them for geometry nobody
                    // reads. Keep the first definition and report it.
                    match ex.entities.entry(id) {
                        std::collections::hash_map::Entry::Occupied(_) => ex.duplicates.push(id),
                        std::collections::hash_map::Entry::Vacant(v) => {
                            v.insert(Entity { records });
                        }
                    }
                }
            }
            "END-ISO-10303-21" => {
                lx.expect(b';')?;
                return Ok(ex);
            }
            // Local geometry does not depend on parsing names in optional metadata.
            "ANCHOR" | "REFERENCE" => lx.skip_optional_section()?,
            "SIGNATURE" => {
                let rest = lx.s.get(lx.i..).unwrap_or(&[]);
                match rest.windows(7).position(|w| w == b"ENDSEC;") {
                    Some(p) => lx.i += p + 7,
                    None => return lx.fail("unterminated section"),
                }
            }
            _ => return lx.fail(&format!("unexpected `{kw}`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_one_leading_utf8_bom_without_changing_entity_strings() {
        let source = "ISO-10303-21;DATA;#1=LABEL('\u{feff}source');ENDSEC;END-ISO-10303-21;";
        let exchange = parse(&format!("\u{feff}{source}")).unwrap();
        assert_eq!(exchange.get(1).unwrap().params()[0].as_str(), Some("\u{feff}source"));
        assert!(parse(&format!("\u{feff}\u{feff}{source}")).is_err());
    }

    #[test]
    fn parses_simple_and_complex() {
        let t = "ISO-10303-21;\nHEADER;FILE_DESCRIPTION((''),'2;1');\nFILE_NAME('a','',(''),(''),'','sys','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;\nDATA;\n#1=CARTESIAN_POINT('p',(0.,1.5E1,-2));\n/* c */ #2=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#3=X('it''s','\\X2\\00E9\\X0\\',$,#1,LENGTH_MEASURE(1.E-3),\"0F\");\nENDSEC;\nEND-ISO-10303-21;\n";
        let ex = parse(t).unwrap();
        assert_eq!(ex.schemas, vec!["AUTOMOTIVE_DESIGN"]);
        assert_eq!(ex.originating_system, "sys");
        let p = ex.get(1).unwrap();
        assert_eq!(p.name(), "CARTESIAN_POINT");
        let xyz: Vec<f64> = p.params()[1].as_list().unwrap().iter().filter_map(Param::as_f64).collect();
        assert_eq!(xyz, vec![0.0, 15.0, -2.0]);
        let u = ex.get(2).unwrap();
        assert!(u.is_complex() && u.has("SI_UNIT"));
        assert_eq!(u.record("SI_UNIT").unwrap()[0].as_enum(), Some("MILLI"));
        let x = ex.get(3).unwrap().params();
        assert_eq!(x[0].as_str(), Some("it's"));
        assert_eq!(x[1].as_str(), Some("\u{e9}"));
        assert_eq!(x[2], Param::Null);
        assert_eq!(x[3].as_ref_id(), Some(1));
        assert_eq!(x[4].as_f64(), Some(1e-3));
    }

    #[test]
    fn numeric_tokens_do_not_swallow_adjacent_signs_or_exponents() {
        let valid = [("0", 0.0), ("-23", -23.0), ("+17", 17.0), (".5", 0.5), ("-.5", -0.5), ("1.", 1.0), ("1.E-3", 0.001), ("-2.5E+2", -250.0)];
        for (token, expected) in valid {
            let text = format!("ISO-10303-21;DATA;#1=A({token});ENDSEC;END-ISO-10303-21;");
            let ex = parse(&text).unwrap_or_else(|e| panic!("{token}: {e}"));
            assert_eq!(ex.get(1).unwrap().params()[0].as_f64(), Some(expected));
        }

        // Adjacent tokens without a separator, doubled signs, unfinished exponents
        // and non-finite values must not be interpreted as a valid CAD dimension.
        for token in ["1-2", "1+2", "1E2-3", "1E2E3", "--1", "+-1", "1E", "1E+", ".", "-.", "1e999"] {
            let text = format!("ISO-10303-21;DATA;#1=A({token});ENDSEC;END-ISO-10303-21;");
            assert!(parse(&text).is_err(), "accepted malformed numeric token: {token}");
        }
    }

    #[test]
    fn numeric_parser_preserves_exact_box_dimensions_and_topology() {
        // Self-generated geometry: no external CAD fixture or license dependency.
        let body = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
        let text =
            step_export_bodies(&[ExportBody { body: &body, name: "P21 numeric dimensions".into(), color: None }], &StepHeader::default()).unwrap();
        let imported = step_import(&text).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        assert_eq!(imported.bodies.len(), 1);
        let part = &imported.bodies[0];
        assert!(part.closed);
        assert_eq!(part.file_faces, 6);
        let volume = measure(&part.body).unwrap().volume;
        assert!((volume - 30.0).abs() < 1e-6, "volume {volume}");
    }

    #[test]
    fn hostile_text_is_an_error() {
        for t in [
            "",
            "garbage",
            "ISO-10303-21;",
            "ISO-10303-21;DATA;#1=A(",
            "ISO-10303-21;DATA;#1=A('x",
            "ISO-10303-21;DATA;#1=A(/*",
            "ISO-10303-21;DATA;#=A();ENDSEC;END-ISO-10303-21;",
            "ISO-10303-21;DATA;#99999999999999999999999=A();ENDSEC;END-ISO-10303-21;",
            "ISO-10303-21;DATA;#1=A(1e999999.);ENDSEC;END-ISO-10303-21;",
        ] {
            let _ = parse(t);
        }
        let deep = format!("ISO-10303-21;DATA;#1=A({}{});ENDSEC;END-ISO-10303-21;", "(".repeat(10_000), ")".repeat(10_000));
        assert!(parse(&deep).is_err());
        let dup = parse("ISO-10303-21;DATA;#1=A(1);#1=B();ENDSEC;END-ISO-10303-21;").unwrap();
        assert_eq!(dup.duplicates, vec![1]);
        assert_eq!(dup.get(1).unwrap().name(), "A");
        assert_eq!(decode_string(b"\\X\\E9"), "\u{e9}");
        assert_eq!(decode_string(b"a\\X2\\00E900E8\\X0\\b"), "a\u{e9}\u{e8}b");
        assert_eq!(decode_string(b"\\"), "\\");
        // One run per character, as `step_out` writes them (#2344).
        assert_eq!(decode_string(b"\\X2\\5706\\X0\\\\X2\\89D2\\X0\\20"), "\u{5706}\u{89d2}20");
        assert_eq!(decode_string(b"\\X4\\0001F600\\X0\\\\X2\\00E9\\X0\\\\S\\a"), "\u{1f600}\u{e9}\u{e1}");
    }
    #[test]
    fn legacy_alphabet_directives_are_scoped_to_the_current_literal() {
        let text = r"ISO-10303-21;DATA;#1=LABEL('\PE\\S\*\S\U\S\b','\S\D','\PB\\S\!\PA\\S\!');ENDSEC;END-ISO-10303-21;";
        let ex = parse(text).unwrap();
        let label = ex.get(1).unwrap().params();
        assert_eq!(label[0].as_str(), Some("Њет"));
        assert_eq!(label[1].as_str(), Some("Ä"));
        assert_eq!(label[2].as_str(), Some("Ą¡"));
    }

    #[test]
    fn each_legacy_alphabet_has_its_own_graphic_extension() {
        for (encoded, decoded) in [
            (br"\PA\\S\!".as_slice(), "¡"),
            (br"\PB\\S\!", "Ą"),
            (br"\PC\\S\!", "Ħ"),
            (br"\PD\\S\!", "Ą"),
            (br"\PE\\S\!", "Ё"),
            (br"\PF\\S\,", "،"),
            (br"\PG\\S\!", "‘"),
            (br"\PH\\S\*", "×"),
            (br"\PI\\S\P", "Ğ"),
        ] {
            assert_eq!(decode_string(encoded), decoded);
        }
    }

    #[test]
    fn legacy_alphabet_keeps_other_encodings_and_literal_backslashes() {
        // X and UTF-8 input do not depend on the selected ISO 8859 code page.
        assert_eq!(decode_string(concat!(r"\PE\\S\*\X\A7\X2\65E5\X0\日本\X4\0001F600\X0\", r"\\PA", r"\S\b").as_bytes()), "Њ§日日本😀\\PAт");
        // Undefined ISO 8859-3 A5; a non-directive cannot change the active page.
        assert_eq!(decode_string(br"\PC\\S\%"), "�");
        assert_eq!(decode_string(br"\PZ\-\S\D"), r"\PZ\-Ä");
    }

    use crate::{ExportBody, StepHeader, box_solid, measure, step_export_bodies, step_import};
    use solidcraft_geom::Vec3;

    #[test]
    fn legacy_alphabet_names_round_trip_through_the_native_step_kernel() {
        let b = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
        let id = "ROOT_ALPHABET_6451";
        let source = step_export_bodies(&[ExportBody { body: &b, name: id.into(), color: None }], &StepHeader::default()).unwrap();
        let needle = format!("'{id}'");
        assert!(source.contains(&needle));
        let cases = [
            (r"\PA\\S\D", "Ä"),
            (r"\PB\\S\!", "Ą"),
            (r"\PC\\S\!", "Ħ"),
            (r"\PD\\S\!", "Ą"),
            (r"\PE\\S\*\S\U\S\b", "Њет"),
            (r"\PF\\S\,", "،"),
            (r"\PG\\S\!", "‘"),
            (r"\PH\\S\*", "×"),
            (r"\PI\\S\P", "Ğ"),
            (r"\PE\\S\*\X\A7\X2\65E5\X0\日本\X4\0001F600\X0\", "Њ§日日本😀"),
            (r"\PA\\S\\", "Ü"),
            (r"\PA\\S\''", "§"),
            (r"\X2\040A04350442\X0\", "Њет"),
            (r"ABC\\PE", "ABC\\PE"),
        ];
        for (encoded, result) in cases {
            let input = source.replace(&needle, &format!("'{encoded}'"));
            let out = step_import(&input).unwrap();
            assert_eq!(out.bodies.len(), 1);
            assert!(out.warnings.is_empty());
            let own = &out.bodies[0];
            assert!(own.closed);
            assert_eq!(own.name, result, "{encoded:?}");
            let vol = measure(&own.body).unwrap().volume;
            assert!((vol - 30.).abs() < 1e-6, "{vol}");
            println!("{encoded:?} -> {result:?}: one closed body, {vol:.6} mm³");
        }
    }
}
