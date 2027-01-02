//! Static SVG exchange: a bounded vector document, not a web renderer.
//! SVG path coordinates and group transforms remain intact on re-export.
mod native;
mod path;

pub use native::{CurvePath, CurveSubpath};
pub use path::{Command, Point, parse_path};

use path::{MAX_COMMANDS, Res, Scanner, finite, numbers, path_text};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const NS: &str = "http://www.w3.org/2000/svg";
pub const MAX_SVG_BYTES: usize = 8 * 1024 * 1024;
const MAX_ELEMENTS: usize = 20_000;
const MAX_DEPTH: usize = 64;
const MM_PER_PX: f64 = 25.4 / 96.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine([f64; 6]);

impl Affine {
    pub const IDENTITY: Self = Self([1., 0., 0., 1., 0., 0.]);

    pub fn coefficients(self) -> [f64; 6] {
        self.0
    }

    fn checked(values: [f64; 6]) -> Res<Self> {
        for value in values {
            finite(value)?;
        }
        Ok(Self(values))
    }

    /// Column-vector convention: parent * local.
    pub fn then(self, local: Self) -> Res<Self> {
        let [a, b, c, d, e, f] = self.0;
        let [g, h, i, j, k, l] = local.0;
        Self::checked([
            a * g + c * h,
            b * g + d * h,
            a * i + c * j,
            b * i + d * j,
            a * k + c * l + e,
            b * k + d * l + f,
        ])
    }

    pub fn apply(self, [x, y]: Point) -> Res<Point> {
        let [a, b, c, d, e, f] = self.0;
        Ok([finite(a * x + c * y + e)?, finite(b * x + d * y + f)?])
    }
}

/// Parse SVG transform lists in their specified matrix multiplication order.
pub fn parse_transform(text: &str) -> Res<Affine> {
    let mut scan = Scanner::new(text);
    let mut matrix = Affine::IDENTITY;
    let mut count = 0;
    loop {
        scan.ws();
        if scan.peek().is_none() {
            return Ok(matrix);
        }
        if count > 0 && scan.peek() == Some(b',') {
            scan.at += 1;
            scan.ws();
        }
        count += 1;
        if count > 256 {
            return Err("SVG: too many transforms".into());
        }
        let start = scan.at;
        while scan.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            scan.at += 1;
        }
        let name = &text[start..scan.at];
        scan.ws();
        if scan.peek() != Some(b'(') {
            return Err("SVG: expected transform arguments".into());
        }
        scan.at += 1;
        let start = scan.at;
        while scan.peek().is_some_and(|c| c != b')') {
            scan.at += 1;
        }
        if scan.peek().is_none() {
            return Err("SVG: unclosed transform".into());
        }
        let args = numbers(&text[start..scan.at], 6)?;
        scan.at += 1;
        let m = match (name, args.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Affine([*a, *b, *c, *d, *e, *f]),
            ("translate", [x]) => Affine([1., 0., 0., 1., *x, 0.]),
            ("translate", [x, y]) => Affine([1., 0., 0., 1., *x, *y]),
            ("scale", [s]) => Affine([*s, 0., 0., *s, 0., 0.]),
            ("scale", [x, y]) => Affine([*x, 0., 0., *y, 0., 0.]),
            ("rotate", [a]) => rotation(*a, 0., 0.)?,
            ("rotate", [a, x, y]) => rotation(*a, *x, *y)?,
            ("skewX" | "skewY", [a]) => {
                let (s, c) = a.rem_euclid(360.).to_radians().sin_cos();
                if c.abs() < 1e-14 {
                    return Err("SVG: singular skew".into());
                }
                if name == "skewX" {
                    Affine([1., 0., s / c, 1., 0., 0.])
                } else {
                    Affine([1., s / c, 0., 1., 0., 0.])
                }
            }
            _ => return Err("SVG: unsupported transform or wrong argument count".into()),
        };
        matrix = matrix.then(m)?;
    }
}

fn rotation(angle: f64, x: f64, y: f64) -> Res<Affine> {
    let (s, c) = angle.rem_euclid(360.).to_radians().sin_cos();
    Affine::checked([c, s, -s, c, x - c * x + s * y, y - s * x - c * y])
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style(BTreeMap<String, String>);

impl Style {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn set(&mut self, key: &str, raw: &str) -> Res<()> {
        let value = raw.trim();
        let valid = match key {
            "fill" | "stroke" | "color" => solid_paint(value),
            "fill-rule" => matches!(value, "nonzero" | "evenodd" | "inherit"),
            "opacity" | "fill-opacity" | "stroke-opacity" => {
                value == "inherit" || value.parse::<f64>().is_ok_and(|x| (0.0..=1.0).contains(&x))
            }
            "stroke-width" => value == "inherit" || length_px(value).is_ok_and(|v| v >= 0.),
            "stroke-linecap" => matches!(value, "butt" | "round" | "square" | "inherit"),
            "stroke-linejoin" => matches!(value, "miter" | "round" | "bevel" | "inherit"),
            "stroke-miterlimit" => {
                value == "inherit"
                    || value
                        .parse::<f64>()
                        .is_ok_and(|x| (1.0..=1e12).contains(&x))
            }
            _ => false,
        };
        if !valid {
            return Err(format!("SVG: unsupported style property or value: {key}"));
        }
        self.0.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
}

const STYLE_KEYS: &[&str] = &[
    "fill",
    "stroke",
    "color",
    "fill-rule",
    "opacity",
    "fill-opacity",
    "stroke-opacity",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
];

fn solid_paint(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|x| x.is_ascii_hexdigit());
    }
    // CSS named colors and static paint keywords, not arbitrary CSS identifiers.
    const NAMES: &str = concat!(
        "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood ",
        "cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod ",
        "darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon ",
        "darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey ",
        "dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey ",
        "honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral ",
        "lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue ",
        "lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine ",
        "mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred ",
        "midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid ",
        "palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple ",
        "red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue slategray ",
        "slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen ",
        "none transparent currentcolor inherit"
    );
    if value.len() <= 32
        && NAMES
            .split_ascii_whitespace()
            .any(|name| name.eq_ignore_ascii_case(value))
    {
        return true;
    }
    for (prefix, count) in [("rgb(", 3), ("rgba(", 4)] {
        if let Some(body) = value.strip_prefix(prefix).and_then(|v| v.strip_suffix(')')) {
            let args: Vec<_> = body.split(',').collect();
            return args.len() == count
                && args.iter().enumerate().all(|(i, s)| {
                    let s = s.trim();
                    let (number, limit) = if let Some(p) = s.strip_suffix('%') {
                        (p, 100.)
                    } else {
                        (s, if i == 3 { 1. } else { 255. })
                    };
                    number
                        .parse::<f64>()
                        .is_ok_and(|x| (0.0..=limit).contains(&x))
                });
        }
    }
    false
}

fn length_px(text: &str) -> Res<f64> {
    let text = text.trim();
    let mut s = Scanner::new(text);
    let value = s.number(false)?;
    let factor = match &text[s.at..] {
        "" | "px" => 1.,
        "mm" => 1. / MM_PER_PX,
        "cm" => 10. / MM_PER_PX,
        "in" => 96.,
        "pt" => 96. / 72.,
        "pc" => 16.,
        "Q" | "q" => 0.25 / MM_PER_PX,
        _ => return Err("SVG: relative or unsupported length unit".into()),
    };
    finite(value * factor)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Group(Vec<Node>),
    Path(Vec<Command>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    id: Option<String>,
    transform: Affine,
    style: Style,
    geometry: Geometry,
}

impl Node {
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
    pub fn transform(&self) -> Affine {
        self.transform
    }
    pub fn style(&self) -> &Style {
        &self.style
    }
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Aspect {
    None,
    Meet(u8, u8),
}

impl Aspect {
    fn parse(value: &str) -> Res<Self> {
        let args: Vec<_> = value.split_ascii_whitespace().collect();
        if args.as_slice() == ["none"] {
            return Ok(Self::None);
        }
        let ([name] | [name, "meet"]) = args.as_slice() else {
            return Err("SVG: unsupported preserveAspectRatio (slice clips geometry)".into());
        };
        let (x, y) = match *name {
            "xMinYMin" => (0, 0),
            "xMidYMin" => (1, 0),
            "xMaxYMin" => (2, 0),
            "xMinYMid" => (0, 1),
            "xMidYMid" => (1, 1),
            "xMaxYMid" => (2, 1),
            "xMinYMax" => (0, 2),
            "xMidYMax" => (1, 2),
            "xMaxYMax" => (2, 2),
            _ => return Err("SVG: invalid preserveAspectRatio".into()),
        };
        Ok(Self::Meet(x, y))
    }

    fn text(self) -> String {
        match self {
            Self::None => "none".into(),
            Self::Meet(x, y) => format!(
                "x{}Y{} meet",
                ["Min", "Mid", "Max"][usize::from(x)],
                ["Min", "Mid", "Max"][usize::from(y)]
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgDocument {
    width_px: f64,
    height_px: f64,
    width_attr: String,
    height_attr: String,
    view_box: Option<[f64; 4]>,
    aspect: Aspect,
    root: Node,
}

impl SvgDocument {
    pub fn dimensions_mm(&self) -> Point {
        [self.width_px * MM_PER_PX, self.height_px * MM_PER_PX]
    }
    pub fn root(&self) -> &Node {
        &self.root
    }

    fn viewport(&self) -> Res<Affine> {
        let Some([x, y, w, h]) = self.view_box else {
            return Ok(Affine::IDENTITY);
        };
        let sx = self.width_px / w;
        let sy = self.height_px / h;
        let (sx, sy, dx, dy) = match self.aspect {
            Aspect::None => (sx, sy, 0., 0.),
            Aspect::Meet(x, y) => {
                let s = sx.min(sy);
                (
                    s,
                    s,
                    (self.width_px - w * s) * f64::from(x) / 2.,
                    (self.height_px - h * s) * f64::from(y) / 2.,
                )
            }
        };
        Affine::checked([sx, 0., 0., sy, dx - x * sx, dy - y * sy])
    }

    // Root SVG transform is outside its viewBox transform. CAD has y up;
    // the bottom-left of the viewport becomes the CAD origin.
    fn root_mm(&self) -> Res<Affine> {
        Affine([
            MM_PER_PX,
            0.,
            0.,
            -MM_PER_PX,
            0.,
            self.height_px * MM_PER_PX,
        ])
        .then(self.root.transform)?
        .then(self.viewport()?)
    }
}

type Attrs = BTreeMap<String, String>;

fn attributes(attrs: Vec<OwnedAttribute>) -> Res<Attrs> {
    let mut map = BTreeMap::new();
    for a in attrs {
        if a.name.namespace.is_some() || map.insert(a.name.local_name, a.value).is_some() {
            return Err("SVG: namespaced or duplicate attribute".into());
        }
    }
    Ok(map)
}

fn common(attrs: &mut Attrs, geometry: Geometry) -> Res<Node> {
    let id = attrs.remove("id");
    let transform = attrs
        .remove("transform")
        .map(|x| parse_transform(&x))
        .transpose()?
        .unwrap_or(Affine::IDENTITY);
    let mut style = Style::default();
    for key in STYLE_KEYS {
        if let Some(value) = attrs.remove(*key) {
            style.set(key, &value)?;
        }
    }
    if let Some(inline) = attrs.remove("style") {
        for property in inline.split(';').filter(|x| !x.trim().is_empty()) {
            let (key, value) = property
                .split_once(':')
                .ok_or("SVG: malformed inline style")?;
            style.set(key.trim(), value)?;
        }
    }
    if let Some(key) = attrs.keys().next() {
        return Err(format!("SVG: unsupported attribute: {key}"));
    }
    Ok(Node {
        id,
        transform,
        style,
        geometry,
    })
}

fn take_length(attrs: &mut Attrs, key: &str, default: f64) -> Res<f64> {
    attrs
        .remove(key)
        .map(|x| length_px(&x))
        .transpose()
        .map(|x| x.unwrap_or(default))
}

fn primitive(name: &str, attrs: &mut Attrs, stop: &dyn Fn() -> bool) -> Res<Vec<Command>> {
    use Command::{Arc, Close, Line, Move};
    let p = match name {
        "path" => {
            let data = attrs.remove("d").unwrap_or_default();
            if data.trim() == "none" {
                Vec::new()
            } else {
                parse_path(&data, stop)?
            }
        }
        "line" => vec![
            Move([take_length(attrs, "x1", 0.)?, take_length(attrs, "y1", 0.)?]),
            Line([take_length(attrs, "x2", 0.)?, take_length(attrs, "y2", 0.)?]),
        ],
        "polyline" | "polygon" => {
            let values = numbers(
                &attrs.remove("points").unwrap_or_default(),
                2 * MAX_COMMANDS,
            )?;
            if values.len() % 2 != 0 {
                return Err("SVG: odd coordinate count".into());
            }
            let mut result: Vec<_> = values
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    if i == 0 {
                        Move([p[0], p[1]])
                    } else {
                        Line([p[0], p[1]])
                    }
                })
                .collect();
            if name == "polygon" && !result.is_empty() {
                result.push(Close);
            }
            result
        }
        "rect" => {
            let x = take_length(attrs, "x", 0.)?;
            let y = take_length(attrs, "y", 0.)?;
            let w = take_length(attrs, "width", 0.)?;
            let h = take_length(attrs, "height", 0.)?;
            let rx = attrs.remove("rx").map(|x| length_px(&x)).transpose()?;
            let ry = attrs.remove("ry").map(|x| length_px(&x)).transpose()?;
            let rx = rx.or(ry).unwrap_or(0.);
            let ry = ry.unwrap_or(rx);
            if w < 0. || h < 0. || rx < 0. || ry < 0. {
                return Err("SVG: negative rectangle dimension".into());
            }
            if w == 0. || h == 0. {
                return Ok(Vec::new());
            }
            let (x2, y2) = (finite(x + w)?, finite(y + h)?);
            let (rx, ry) = (rx.min(w / 2.), ry.min(h / 2.));
            if rx == 0. || ry == 0. {
                vec![
                    Move([x, y]),
                    Line([x2, y]),
                    Line([x2, y2]),
                    Line([x, y2]),
                    Close,
                ]
            } else {
                let arc = |end| Arc {
                    radii: [rx, ry],
                    rotation: 0.,
                    large: false,
                    sweep: true,
                    end,
                };
                vec![
                    Move([x + rx, y]),
                    Line([x2 - rx, y]),
                    arc([x2, y + ry]),
                    Line([x2, y2 - ry]),
                    arc([x2 - rx, y2]),
                    Line([x + rx, y2]),
                    arc([x, y2 - ry]),
                    Line([x, y + ry]),
                    arc([x + rx, y]),
                    Close,
                ]
            }
        }
        "circle" | "ellipse" => {
            let x = take_length(attrs, "cx", 0.)?;
            let y = take_length(attrs, "cy", 0.)?;
            let rx = take_length(attrs, if name == "circle" { "r" } else { "rx" }, 0.)?;
            let ry = if name == "circle" {
                rx
            } else {
                take_length(attrs, "ry", 0.)?
            };
            if rx < 0. || ry < 0. {
                return Err("SVG: negative ellipse radius".into());
            }
            if rx == 0. || ry == 0. {
                return Ok(Vec::new());
            }
            let a = [finite(x + rx)?, y];
            let b = [finite(x - rx)?, y];
            let arc = |end| Arc {
                radii: [rx, ry],
                rotation: 0.,
                large: false,
                sweep: true,
                end,
            };
            vec![Move(a), arc(b), arc(a), Close]
        }
        _ => return Err(format!("SVG: unsupported element: {name}")),
    };
    Ok(p)
}

/// Extract the encoding pseudo-attribute from an XML declaration at the start
/// of the document (after an optional UTF-8 BOM). Malformed declarations are
/// left to the XML parser; only a complete leading declaration is inspected.
fn declared_xml_encoding(bytes: &[u8]) -> Option<&str> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let rest = bytes.strip_prefix(b"<?xml")?;
    if !rest
        .first()
        .is_some_and(|&byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
    {
        return None;
    }
    let end = rest
        .windows(2)
        .position(|window| window[0] == b'?' && window[1] == b'>')?;
    let declaration = std::str::from_utf8(&rest[..end]).ok()?;
    let mut remaining = declaration.trim_start_matches([' ', '\t', '\r', '\n']);
    while !remaining.is_empty() {
        let name_end = remaining
            .find(|c: char| c.is_ascii_whitespace() || c == '=')
            .unwrap_or(remaining.len());
        let name = &remaining[..name_end];
        let tail = remaining[name_end..].trim_start_matches([' ', '\t', '\r', '\n']);
        let tail = tail
            .strip_prefix('=')?
            .trim_start_matches([' ', '\t', '\r', '\n']);
        let quote = tail.chars().next()?;
        if !matches!(quote, '"' | '\'') {
            return None;
        }
        let value_and_rest = &tail[quote.len_utf8()..];
        let value_end = value_and_rest.find(quote)?;
        let value = &value_and_rest[..value_end];
        if name == "encoding" {
            return Some(value);
        }
        remaining = value_and_rest[value_end + quote.len_utf8()..]
            .trim_start_matches([' ', '\t', '\r', '\n']);
    }
    None
}

/// Strict static subset. No script, external retrieval, DTD, CSS selectors,
/// references, clipping, animation, filters, images or text-to-outline work.
/// Unsupported visual content returns an error, never a partial drawing.
pub fn parse_svg(bytes: &[u8], stop: &dyn Fn() -> bool) -> Res<SvgDocument> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err("SVG: byte limit".into());
    }
    if let Some(encoding) = declared_xml_encoding(bytes) {
        let utf8 = encoding.eq_ignore_ascii_case("utf-8") || encoding.eq_ignore_ascii_case("utf8");
        let ascii =
            encoding.eq_ignore_ascii_case("us-ascii") || encoding.eq_ignore_ascii_case("ascii");
        if !utf8 && !(ascii && bytes.is_ascii()) {
            return Err(format!(
                "SVG: XML 宣言の文字コード「{encoding}」は未対応、または内容と一致しません。UTF-8 で保存してください。"
            ));
        }
    }
    let source = std::str::from_utf8(bytes)
        .map_err(|_| "SVG: UTF-8 の文字列として読み込めません（文字コードを確認してください）。")?;
    if source.contains('\0') || source.contains("<!DOCTYPE") || source.contains("<!ENTITY") {
        return Err("SVG: DTD/entities are disabled".into());
    }
    let mut stack: Vec<Node> = Vec::new();
    let mut document = None;
    let mut root_info = None;
    let mut elements = 0;
    let mut total_commands = 0;
    let mut in_metadata = false;
    for event in EventReader::new(bytes) {
        if stop() {
            return Err("SVG: cancelled".into());
        }
        match event.map_err(|e| format!("SVG: XML error: {e}"))? {
            XmlEvent::StartElement {
                name,
                attributes: raw,
                ..
            } => {
                elements += 1;
                if elements > MAX_ELEMENTS || stack.len() >= MAX_DEPTH {
                    return Err("SVG: element or nesting limit".into());
                }
                if name.namespace.as_deref() != Some(NS) {
                    return Err("SVG: SVG namespace required".into());
                }
                let mut attrs = attributes(raw)?;
                let tag = name.local_name.as_str();
                if in_metadata {
                    return Err("SVG: nested metadata is unsupported".into());
                }
                if !stack.is_empty() && matches!(tag, "title" | "desc") {
                    if !attrs.is_empty() {
                        return Err("SVG: unsupported metadata attributes".into());
                    }
                    in_metadata = true;
                    continue;
                }
                let geometry = if stack.is_empty() {
                    if tag != "svg" || root_info.is_some() || document.is_some() {
                        return Err("SVG: expected one svg root".into());
                    }
                    attrs.remove("version");
                    let width_attr = attrs
                        .remove("width")
                        .unwrap_or_else(|| "300px".into())
                        .trim()
                        .to_owned();
                    let height_attr = attrs
                        .remove("height")
                        .unwrap_or_else(|| "150px".into())
                        .trim()
                        .to_owned();
                    let w = length_px(&width_attr)?;
                    let h = length_px(&height_attr)?;
                    if w <= 0. || h <= 0. {
                        return Err("SVG: non-positive viewport".into());
                    }
                    let vb = if let Some(raw) = attrs.remove("viewBox") {
                        let v = numbers(&raw, 4)?;
                        let a: [f64; 4] = v
                            .try_into()
                            .map_err(|_| "SVG: viewBox needs four numbers")?;
                        if a[2] <= 0. || a[3] <= 0. {
                            return Err("SVG: invalid viewBox dimensions".into());
                        }
                        Some(a)
                    } else {
                        None
                    };
                    let aspect = Aspect::parse(
                        &attrs
                            .remove("preserveAspectRatio")
                            .unwrap_or_else(|| "xMidYMid meet".into()),
                    )?;
                    root_info = Some((w, h, width_attr, height_attr, vb, aspect));
                    Geometry::Group(Vec::new())
                } else if tag == "g" {
                    Geometry::Group(Vec::new())
                } else {
                    let path = primitive(tag, &mut attrs, stop)?;
                    total_commands += path.len();
                    if total_commands > MAX_COMMANDS {
                        return Err("SVG: document path command limit".into());
                    }
                    Geometry::Path(path)
                };
                if stack
                    .last()
                    .is_some_and(|n| matches!(&n.geometry, Geometry::Path(_)))
                {
                    return Err("SVG: geometry element cannot contain elements".into());
                }
                stack.push(common(&mut attrs, geometry)?);
            }
            XmlEvent::EndElement { .. } => {
                if in_metadata {
                    in_metadata = false;
                    continue;
                }
                let node = stack.pop().ok_or("SVG: unbalanced structure")?;
                if let Some(parent) = stack.last_mut() {
                    let Geometry::Group(children) = &mut parent.geometry else {
                        return Err("SVG: invalid geometry child".into());
                    };
                    children.push(node);
                } else {
                    let (width_px, height_px, width_attr, height_attr, view_box, aspect) =
                        root_info.take().ok_or("SVG: missing root")?;
                    document = Some(SvgDocument {
                        width_px,
                        height_px,
                        width_attr,
                        height_attr,
                        view_box,
                        aspect,
                        root: node,
                    });
                }
            }
            XmlEvent::Characters(s) if in_metadata || s.trim().is_empty() => {}
            XmlEvent::CData(_) if in_metadata => {}
            XmlEvent::StartDocument { .. }
            | XmlEvent::EndDocument
            | XmlEvent::Comment(_)
            | XmlEvent::Whitespace(_) => {}
            _ => return Err("SVG: active content or unsupported text".into()),
        }
    }
    let doc = document.ok_or("SVG: missing root")?;
    doc.root_mm()?;
    Ok(doc)
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_common(out: &mut String, node: &Node) {
    if let Some(id) = &node.id {
        write!(out, " id=\"{}\"", escape(id)).expect("String");
    }
    if node.transform != Affine::IDENTITY {
        let [a, b, c, d, e, f] = node.transform.0;
        write!(
            out,
            " transform=\"matrix({a:e} {b:e} {c:e} {d:e} {e:e} {f:e})\""
        )
        .expect("String");
    }
    for (key, value) in &node.style.0 {
        write!(out, " {key}=\"{}\"", escape(value)).expect("String");
    }
}

fn write_node(out: &mut String, node: &Node, stop: &dyn Fn() -> bool) -> Res<()> {
    if stop() || out.len() > MAX_SVG_BYTES {
        return Err("SVG: cancelled or output byte limit".into());
    }
    match &node.geometry {
        Geometry::Group(children) => {
            out.push_str("<g");
            write_common(out, node);
            out.push_str(">\n");
            for child in children {
                write_node(out, child, stop)?;
            }
            out.push_str("</g>\n");
        }
        Geometry::Path(commands) => {
            out.push_str("<path");
            write_common(out, node);
            writeln!(out, " d=\"{}\"/>", path_text(commands)).expect("String");
        }
    }
    Ok(())
}

/// Deterministic static SVG output; groups and compound paths are not flattened.
pub fn encode_svg(doc: &SvgDocument, stop: &dyn Fn() -> bool) -> Res<String> {
    let mut out = format!(
        "<svg xmlns=\"{NS}\" width=\"{}\" height=\"{}\"",
        escape(&doc.width_attr),
        escape(&doc.height_attr)
    );
    if let Some([x, y, w, h]) = doc.view_box {
        write!(out, " viewBox=\"{x:e} {y:e} {w:e} {h:e}\"").expect("String");
    }
    write!(out, " preserveAspectRatio=\"{}\"", doc.aspect.text()).expect("String");
    write_common(&mut out, &doc.root);
    out.push_str(">\n");
    let Geometry::Group(children) = &doc.root.geometry else {
        return Err("SVG: invalid document root".into());
    };
    for child in children {
        write_node(&mut out, child, stop)?;
    }
    out.push_str("</svg>\n");
    if stop() || out.len() > MAX_SVG_BYTES {
        return Err("SVG: cancelled or output byte limit".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> SvgDocument {
        parse_svg(s.as_bytes(), &|| false).unwrap()
    }

    #[test]
    fn static_group_compound_path_roundtrip() {
        let source = r##"<svg xmlns="http://www.w3.org/2000/svg" width="25.4mm" height="1in" viewBox="0 0 100 50"><g id="a&amp;b" transform="translate(10 20) scale(2)" fill="#f00" style="fill-rule:evenodd;stroke:rgb(0,0,0)"><path d="M0 0 Q2 4 6 0 C8 1 9 2 10 0 A2 3 20 0 1 12 0 Z M2 2 L3 3 Z"/></g></svg>"##;
        let doc = parse(source);
        assert!((doc.dimensions_mm()[0] - 25.4).abs() < 1e-12);
        assert!((doc.dimensions_mm()[1] - 25.4).abs() < 1e-12);
        let output = encode_svg(&doc, &|| false).unwrap();
        assert_eq!(parse(&output), doc);
        assert!(output.contains(" Q") && output.contains(" C") && output.contains(" A"));
        assert!(output.contains("fill-rule=\"evenodd\""));
    }

    #[test]
    fn viewport_and_transform_oracles() {
        let doc = parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="96px" height="96px" viewBox="0 0 100 50"><g transform="translate(10 20) scale(2)"><path d="M1 2 L3 4"/></g></svg>"#,
        );
        let viewport = doc.root_mm().unwrap();
        let p = viewport.apply([0., 0.]).unwrap();
        assert!((p[0]).abs() < 1e-12 && (p[1] - 19.05).abs() < 1e-12);
        assert_eq!(
            parse_transform("translate(10 20) scale(2)")
                .unwrap()
                .apply([1., 2.])
                .unwrap(),
            [12., 24.]
        );
        assert!(parse_transform("scale(1),").is_err());
    }

    #[test]
    fn reject_active_or_visually_unsupported_content() {
        for body in [
            "<script/>",
            "<image href=\"https://example.invalid/a\"/>",
            "<use href=\"#a\"/>",
            "<path d=\"M0 0\" onclick=\"evil()\"/>",
            "<path fill=\"url(#paint)\"/>",
            "<path style=\"display:none\" d=\"M0 0\"/>",
            "<text>abc</text>",
            "<g clip-path=\"url(#clip)\"/>",
        ] {
            let text = format!("<svg xmlns=\"{NS}\">{body}</svg>");
            assert!(parse_svg(text.as_bytes(), &|| false).is_err(), "{body}");
        }
        assert!(
            parse_svg(
                b"<!DOCTYPE svg [<!ENTITY x SYSTEM 'file:///a'>]><svg/>",
                &|| false
            )
            .is_err()
        );
        assert!(
            parse_svg(
                b"<?xml-stylesheet href='https://example.invalid/a'?><svg/>",
                &|| false
            )
            .is_err()
        );
        assert!(parse_svg(&vec![b' '; MAX_SVG_BYTES + 1], &|| false).is_err());
        assert!(parse_svg(format!("<svg xmlns=\"{NS}\"/>").as_bytes(), &|| true).is_err());
    }
}
