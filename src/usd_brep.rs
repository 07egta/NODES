//! Bounded inspection of directly authored omniSolid BrepArray USDA layers.
//!
//! This is a schema-oriented staging boundary, not a USD composition engine or
//! a SolidCraft adapter. Keeping the original text avoids numerical rounding,
//! tessellation, and loss of properties that the inspector does not interpret.
//! Schema reference: NVIDIA USD BRep, Apache-2.0 (see docs/USD_BREP_EXCHANGE.md).

use std::collections::BTreeMap;

pub const MAX_USDA_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOKENS: usize = 1_000_000;
const MAX_DEPTH: usize = 128;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrepArraySummary {
    pub name: String,
    pub breps: usize,
    pub regions: usize,
    pub shells: usize,
    pub faces: usize,
    pub loops: usize,
    pub edges: usize,
    pub edge_uses: usize,
    pub wire_edges: usize,
    pub vertices: usize,
}

/// A single authored layer. References and metadata are not composed or resolved.
#[derive(Debug, Clone)]
pub struct AuthoredBrepLayer {
    source: String,
    summaries: Vec<BrepArraySummary>,
    has_asset_tokens: bool,
}

impl AuthoredBrepLayer {
    /// Inspect a bounded UTF-8 USDA layer. USDC is explicitly unsupported.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_USDA_BYTES {
            return Err("USDA: ファイルサイズ上限を超えています。".into());
        }
        if bytes.starts_with(b"PXR-USDC") {
            return Err("USDC: バイナリ形式にはまだ対応していません。".into());
        }
        let source = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
        if source.lines().next().map(str::trim_end) != Some("#usda 1.0") {
            return Err("USDA 1.0 のヘッダーがありません。".into());
        }
        let tokens = lex(source)?;
        let pairs = delimiters(&tokens)?;
        let mut summaries = Vec::new();
        for i in 0..tokens.len() {
            if tokens.get(i..i + 2) != Some(&["def", "BrepArray"][..]) {
                continue;
            }
            let name = tokens
                .get(i + 2)
                .and_then(|s| s.strip_prefix('"'))
                .and_then(|s| s.strip_suffix('"'))
                .ok_or("BrepArray: missing prim name")?;
            let mut body = i + 3;
            if tokens.get(body) == Some(&"(") {
                body = pairs[body] + 1;
            }
            if tokens.get(body) != Some(&"{") {
                return Err(format!("BrepArray {name}: missing body"));
            }
            let properties = attributes(&tokens, &pairs, body)?;
            summaries.push(
                inspect(name, &properties).map_err(|e| format!("BrepArray {name}: {e}"))?,
            );
        }
        if summaries.is_empty() {
            return Err("直接定義された BrepArray がありません。".into());
        }
        Ok(Self {
            source: source.into(),
            summaries,
            has_asset_tokens: tokens.iter().any(|s| s.starts_with('@')),
        })
    }

    pub fn summaries(&self) -> &[BrepArraySummary] {
        &self.summaries
    }

    /// Asset tokens are retained verbatim, never followed on disk or the network.
    pub fn has_asset_tokens(&self) -> bool {
        self.has_asset_tokens
    }

    /// Exact unchanged-layer output, not export from a NODES kernel body.
    /// Relative asset references still require the original resolution context.
    pub fn export_unchanged(&self) -> &[u8] {
        self.source.as_bytes()
    }
}

fn lex(source: &str) -> Result<Vec<&str>> {
    let b = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'#' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        if b"{}[](),=".contains(&c) {
            i += 1;
        } else if b"\"@<".contains(&c) {
            let triple = c == b'"' && b.get(i..i + 3) == Some(b"\"\"\"");
            let end = if c == b'<' { b'>' } else { c };
            i += if triple { 3 } else { 1 };
            loop {
                if i >= b.len() {
                    return Err("USDA: unterminated quoted value".into());
                }
                if c == b'"' && b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if triple && b.get(i..i + 3) == Some(b"\"\"\"") {
                    i += 3;
                    break;
                }
                if !triple && b[i] == end {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            i += 1;
            while i < b.len()
                && !b[i].is_ascii_whitespace()
                && !b"{}[](),=\"@<#".contains(&b[i])
            {
                i += 1;
            }
        }
        out.push(&source[start..i]);
        if out.len() > MAX_TOKENS {
            return Err("USDA: token limit exceeded".into());
        }
    }
    Ok(out)
}

fn delimiters(tokens: &[&str]) -> Result<Vec<usize>> {
    let mut pairs = vec![0; tokens.len()];
    let mut stack = Vec::new();
    for (i, &token) in tokens.iter().enumerate() {
        match token {
            "{" | "[" | "(" => {
                if stack.len() >= MAX_DEPTH {
                    return Err("USDA: nesting limit exceeded".into());
                }
                stack.push((i, token));
            }
            "}" | "]" | ")" => {
                let (start, open) = stack.pop().ok_or("USDA: unexpected closing delimiter")?;
                if !matches!((open, token), ("{", "}") | ("[", "]") | ("(", ")")) {
                    return Err("USDA: mismatched delimiters".into());
                }
                pairs[start] = i;
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("USDA: unclosed delimiter".into());
    }
    Ok(pairs)
}

#[derive(Clone, Copy)]
struct Array<'a> {
    kind: &'a str,
    tokens: &'a [&'a str],
}

type Attributes<'a> = BTreeMap<&'a str, Array<'a>>;

fn attributes<'a>(
    tokens: &'a [&'a str],
    pairs: &[usize],
    body: usize,
) -> Result<Attributes<'a>> {
    let mut attrs = BTreeMap::new();
    let end = pairs[body];
    let mut i = body + 1;
    while i < end {
        if i + 5 < end
            && tokens[i + 1] == "["
            && tokens[i + 2] == "]"
            && tokens[i + 4] == "="
            && tokens[i + 5] == "["
        {
            let stop = pairs[i + 5];
            let name = tokens[i + 3];
            let array = Array {
                kind: tokens[i],
                tokens: &tokens[i + 6..stop],
            };
            if attrs.insert(name, array).is_some() {
                return Err(format!("{name}: duplicate authored array"));
            }
            i = stop + 1;
        } else if matches!(tokens[i], "{" | "[" | "(") {
            // Skip child prims and property metadata, not their siblings.
            i = pairs[i] + 1;
        } else {
            i += 1;
        }
    }
    Ok(attrs)
}

fn values<'a>(
    attrs: &Attributes<'a>,
    name: &str,
    kind: &str,
    width: usize,
) -> Result<Vec<&'a str>> {
    let Some(array) = attrs.get(name) else {
        return Ok(Vec::new());
    };
    if array.kind != kind {
        return Err(format!("{name}: expected {kind}[]"));
    }
    let mut result = Vec::new();
    let mut i = 0;
    let take = |i: &mut usize, expected: &str| -> Result<()> {
        if array.tokens.get(*i) != Some(&expected) {
            return Err(format!("{name}: expected {expected}"));
        }
        *i += 1;
        Ok(())
    };
    while i < array.tokens.len() {
        if width > 1 {
            take(&mut i, "(")?;
        }
        for j in 0..width {
            if j > 0 {
                take(&mut i, ",")?;
            }
            let value = array.tokens.get(i).ok_or_else(|| format!("{name}: missing value"))?;
            result.push(*value);
            i += 1;
        }
        if width > 1 {
            take(&mut i, ")")?;
        }
        if i < array.tokens.len() {
            take(&mut i, ",")?;
        }
    }
    Ok(result)
}

fn counts(attrs: &Attributes<'_>, name: &str) -> Result<Vec<usize>> {
    values(attrs, name, "uint", 1)?
        .into_iter()
        .map(|s| {
            s.parse::<u32>()
                .map(|n| n as usize)
                .map_err(|_| format!("{name}: invalid uint"))
        })
        .collect()
}

fn numbers(
    attrs: &Attributes<'_>,
    name: &str,
    kind: &str,
    width: usize,
) -> Result<Vec<f64>> {
    values(attrs, name, kind, width)?
        .into_iter()
        .map(|s| {
            s.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("{name}: invalid finite number"))
        })
        .collect()
}

fn labels<'a>(attrs: &Attributes<'a>, name: &str) -> Result<Vec<&'a str>> {
    values(attrs, name, "token", 1)?
        .into_iter()
        .map(|s| {
            s.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or_else(|| format!("{name}: expected quoted token"))
        })
        .collect()
}

fn sum(values: &[usize]) -> Result<usize> {
    values.iter().try_fold(0usize, |total, &value| {
        total
            .checked_add(value)
            .filter(|&n| n <= MAX_TOKENS)
            .ok_or_else(|| "packed count exceeds limit".into())
    })
}

fn len(name: &str, actual: usize, expected: usize) -> Result<()> {
    if actual != expected {
        return Err(format!("{name}: expected {expected}, got {actual}"));
    }
    Ok(())
}

fn indices(name: &str, values: &[usize], bound: usize) -> Result<()> {
    if values.iter().any(|&i| i >= bound) {
        return Err(format!("{name}: index out of bounds ({bound})"));
    }
    Ok(())
}

fn check_labels(
    attrs: &Attributes<'_>,
    name: &str,
    count: usize,
    allowed: &[&str],
) -> Result<()> {
    let v = labels(attrs, name)?;
    len(name, v.len(), count)?;
    if v.iter().any(|s| !allowed.contains(s)) {
        return Err(format!("{name}: unknown token"));
    }
    Ok(())
}

fn check_vertex_indices(
    attrs: &Attributes<'_>,
    name: &str,
    edges: usize,
    vertices: usize,
) -> Result<()> {
    let v = values(attrs, name, "int2", 2)?;
    len(name, v.len(), 2 * edges)?;
    for s in v {
        let i = s.parse::<u32>().map_err(|_| format!("{name}: invalid index"))?;
        if i as usize >= vertices || i > i32::MAX as u32 {
            return Err(format!("{name}: vertex index out of bounds"));
        }
    }
    Ok(())
}

fn inspect(name: &str, a: &Attributes<'_>) -> Result<BrepArraySummary> {
    let br = counts(a, "brep:regionCount")?;
    if br.is_empty() || br.contains(&0) {
        return Err("brep:regionCount: empty BRep or missing regions".into());
    }
    let regions = sum(&br)?;
    let rs = counts(a, "region:shellCount")?;
    len("region:shellCount", rs.len(), regions)?;
    check_labels(a, "region:type", regions, &["solidRegion", "voidRegion"])?;
    let shells = sum(&rs)?;
    let sf = counts(a, "shell:faceuseCount")?;
    let sw = counts(a, "shell:wireEdgeCount")?;
    len("shell:faceuseCount", sf.len(), shells)?;
    len("shell:wireEdgeCount", sw.len(), shells)?;
    check_labels(a, "shell:pointType", shells, &["none", "BrepPointAPI"])?;
    let face_uses = sum(&sf)?;
    let wire_edges = sum(&sw)?;
    let face_index = counts(a, "faceuse:faceIndex")?;
    len("faceuse:faceIndex", face_index.len(), face_uses)?;
    check_labels(a, "faceuse:orientationType", face_uses, &["same", "opposite"])?;
    let fl = counts(a, "face:loopCount")?;
    let faces = fl.len();
    indices("faceuse:faceIndex", &face_index, faces)?;
    let surfaces = labels(a, "face:surfaceType")?;
    len("face:surfaceType", surfaces.len(), faces)?;
    check_labels(a, "face:trimType", faces, &["rectangular", "general"])?;
    let loops = sum(&fl)?;
    let le = counts(a, "loop:edgeuseCount")?;
    len("loop:edgeuseCount", le.len(), loops)?;
    let lv = counts(a, "loop:vertexIndex")?;
    len("loop:vertexIndex", lv.len(), loops)?;
    let edge_uses = sum(&le)?;
    let ei = counts(a, "edgeuse:edgeIndex")?;
    let radial = counts(a, "edgeuse:nextRadialEUIndex")?;
    len("edgeuse:edgeIndex", ei.len(), edge_uses)?;
    len("edgeuse:nextRadialEUIndex", radial.len(), edge_uses)?;
    indices("edgeuse:nextRadialEUIndex", &radial, edge_uses)?;
    for (i, &next) in radial.iter().enumerate() {
        if ei[i] != ei[next] {
            return Err("edgeuse: radial reference crosses edges".into());
        }
    }
    check_labels(a, "edgeuse:orientationType", edge_uses, &["same", "opposite"])?;
    check_labels(
        a,
        "edgeuse:thisRadialEntryType",
        edge_uses,
        &["topEntry", "bottomEntry"],
    )?;
    let ec = labels(a, "edge:curveType")?;
    let wc = labels(a, "wireEdge:curveType")?;
    let edges = ec.len();
    len("wireEdge:curveType", wc.len(), wire_edges)?;
    indices("edgeuse:edgeIndex", &ei, edges)?;
    let vertices = labels(a, "vertex:pointType")?.len();
    check_labels(a, "vertex:pointType", vertices, &["BrepPointAPI"])?;
    check_vertex_indices(a, "edge:vertexIndices", edges, vertices)?;
    check_vertex_indices(a, "wireEdge:vertexIndices", wire_edges, vertices)?;
    for (&count, &vertex) in le.iter().zip(&lv) {
        if count == 0 {
            indices("loop:vertexIndex", &[vertex], vertices)?;
        }
    }
    len(
        "brep:vertexPoint:point:position",
        numbers(a, "brep:vertexPoint:point:position", "point3d", 3)?.len(),
        3 * vertices,
    )?;
    check_curves(
        a,
        "brep:edge3dNurb:curve3d:nurb",
        ec.iter().filter(|&&s| s == "BrepCurve3dNurbAPI").count(),
        false,
    )?;
    check_curves(
        a,
        "brep:wireEdge3dNurb:curve3d:nurb",
        wc.iter().filter(|&&s| s == "BrepCurve3dNurbAPI").count(),
        false,
    )?;
    let uv = "brep:curveUv:nurb";
    if a.keys().any(|name| name.starts_with(uv)) {
        check_curves(a, uv, edge_uses, true)?;
    }
    check_surfaces(
        a,
        surfaces.iter().filter(|&&s| s == "BrepSurfaceNurbAPI").count(),
    )?;
    Ok(BrepArraySummary {
        name: name.into(),
        breps: br.len(),
        regions,
        shells,
        faces,
        loops,
        edges,
        edge_uses,
        wire_edges,
        vertices,
    })
}

fn check_knots(counts: &[usize], orders: &[usize], knots: &[f64], uv: bool) -> Result<()> {
    len("NURBS order", orders.len(), counts.len())?;
    let mut offset = 0usize;
    for (&n, &order) in counts.iter().zip(orders) {
        if uv && n == 0 && order == 0 {
            continue;
        }
        if order == 0 || order > n || n > MAX_TOKENS {
            return Err("NURBS: invalid order or control vertex count".into());
        }
        let end = offset + n + order;
        let block = knots.get(offset..end).ok_or("NURBS: missing knots")?;
        if block.windows(2).any(|p| p[0] > p[1]) || block[order - 1] >= block[n] {
            return Err("NURBS: decreasing or empty knot domain".into());
        }
        offset = end;
    }
    len("NURBS knots", knots.len(), offset)
}

fn check_weights(a: &Attributes<'_>, prefix: &str, n: usize) -> Result<()> {
    let w = numbers(a, &format!("{prefix}:weights"), "double", 1)?;
    len("NURBS weights", w.len(), n)?;
    if w.iter().any(|&v| v <= 0.0) {
        return Err("NURBS: non-positive weight".into());
    }
    Ok(())
}

fn check_curves(a: &Attributes<'_>, prefix: &str, expected: usize, uv: bool) -> Result<()> {
    let n = counts(a, &format!("{prefix}:vertexCount"))?;
    let order = counts(a, &format!("{prefix}:order"))?;
    len(prefix, n.len(), expected)?;
    let knots = numbers(a, &format!("{prefix}:knots"), "double", 1)?;
    let total = sum(&n)?;
    check_knots(&n, &order, &knots, uv)?;
    let (kind, width) = if uv { ("double2", 2) } else { ("point3d", 3) };
    let cv = numbers(a, &format!("{prefix}:controlVertices"), kind, width)?;
    len(prefix, cv.len(), total * width)?;
    check_weights(a, prefix, total)
}

fn check_surfaces(a: &Attributes<'_>, expected: usize) -> Result<()> {
    let p = "brep:surface:nurb";
    let u = counts(a, &format!("{p}:uVertexCount"))?;
    let v = counts(a, &format!("{p}:vVertexCount"))?;
    len("NURBS surfaces U", u.len(), expected)?;
    len("NURBS surfaces V", v.len(), expected)?;
    for (axis, count) in [("u", &u), ("v", &v)] {
        let order = counts(a, &format!("{p}:{axis}Order"))?;
        let knots = numbers(a, &format!("{p}:{axis}Knots"), "double", 1)?;
        check_knots(count, &order, &knots, false)?;
    }
    let total = u.iter().zip(&v).try_fold(0usize, |sum, (&u, &v)| {
        u.checked_mul(v)
            .and_then(|n| sum.checked_add(n))
            .filter(|&n| n <= MAX_TOKENS)
            .ok_or("NURBS: surface control vertex limit exceeded")
    })?;
    let cv = numbers(a, &format!("{p}:controlVertices"), "point3d", 3)?;
    len("NURBS surface control vertices", cv.len(), 3 * total)?;
    check_weights(a, p, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIRE: &str = r#"#usda 1.0
def Xform "World" {
    double3 xformOp:translate = (12.345678901234567, 0, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def BrepArray "Wire" (
        prepend apiSchemas = ["BrepPointAPI:vertexPoint", "BrepCurve3dNurbAPI:wireEdge3dNurb"]
    ) {
        uniform uint[] brep:regionCount = [1]
        uniform uint[] region:shellCount = [1]
        uniform token[] region:type = ["voidRegion"]
        uniform uint[] shell:faceuseCount = [0]
        uniform uint[] shell:wireEdgeCount = [1]
        uniform token[] shell:pointType = ["none"]
        uniform token[] wireEdge:curveType = ["BrepCurve3dNurbAPI"]
        uniform int2[] wireEdge:vertexIndices = [(0, 1)]
        uniform token[] vertex:pointType = ["BrepPointAPI", "BrepPointAPI"]
        uniform point3d[] brep:vertexPoint:point:position = [(0,0,0), (1,0,0)]
        uniform uint[] brep:wireEdge3dNurb:curve3d:nurb:vertexCount = [3]
        uniform uint[] brep:wireEdge3dNurb:curve3d:nurb:order = [3]
        uniform double[] brep:wireEdge3dNurb:curve3d:nurb:knots = [0,0,0,1,1,1]
        uniform point3d[] brep:wireEdge3dNurb:curve3d:nurb:controlVertices = [(0,0,0),(0.5,1,0),(1,0,0)]
        uniform double[] brep:wireEdge3dNurb:curve3d:nurb:weights = [1,0.7071067811865476,1]
    }
}
"#;

    #[test]
    fn authored_precision_and_metadata_roundtrip() {
        let layer = AuthoredBrepLayer::read(WIRE.as_bytes()).unwrap();
        assert_eq!(layer.summaries()[0].breps, 1);
        assert_eq!(layer.summaries()[0].wire_edges, 1);
        assert_eq!(layer.summaries()[0].vertices, 2);
        assert_eq!(layer.export_unchanged(), WIRE.as_bytes());
        let reread = AuthoredBrepLayer::read(layer.export_unchanged()).unwrap();
        assert_eq!(reread.summaries(), layer.summaries());
    }

    #[test]
    fn rejects_corrupted_topology_and_nurbs() {
        for (before, after) in [
            ("[(0, 1)]", "[(0, 2)]"),
            ("[0,0,0,1,1,1]", "[0,0,1,0,1,1]"),
            ("[1,0.7071067811865476,1]", "[1,0,1]"),
            ("wireEdgeCount = [1]", "wireEdgeCount = [2]"),
        ] {
            assert!(AuthoredBrepLayer::read(WIRE.replace(before, after).as_bytes()).is_err());
        }
    }

    #[test]
    fn rejects_binary_and_unbalanced_layers() {
        assert!(AuthoredBrepLayer::read(b"PXR-USDC").is_err());
        assert!(AuthoredBrepLayer::read(b"#usda 1.0\n def BrepArray \"a\" {").is_err());
    }

    #[test]
    fn ignores_comments_and_keeps_asset_paths() {
        let source = format!("{WIRE}\n# def BrepArray \"Fake\" {{\ndef Xform \"Other\" (prepend references = @foo.usda@) {{}}\n");
        let layer = AuthoredBrepLayer::read(source.as_bytes()).unwrap();
        assert_eq!(layer.summaries().len(), 1);
        assert!(layer.has_asset_tokens());
        assert_eq!(layer.export_unchanged(), source.as_bytes());
    }
}
