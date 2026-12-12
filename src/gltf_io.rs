//! Bounded glTF 2.0 / GLB static-scene interchange.
//!
//! The document retains JSON and binary buffers separately from the native Mesh.
//! Mesh projection deliberately bakes transforms and discards appearance attributes.
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;

const LIMIT: usize = 64 * 1024 * 1024;
const MAX_OBJECTS: usize = 65_536;
const MAX_ACCESSOR_COUNT: usize = MAX_TRIANGLES * 3;
const MAX_DEPTH: usize = 128;
const JSON_CHUNK: u32 = 0x4e4f534a;
const BIN_CHUNK: u32 = 0x004e4942;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
type Result<T> = std::result::Result<T, String>;
type Matrix = [f64; 16];

fn fail(message: &str) -> String {
    format!("glTF: {message}")
}

fn checkpoint(cancel: &dyn Fn() -> bool) -> Result<()> {
    if cancel() {
        Err(fail("処理を停止しました"))
    } else {
        Ok(())
    }
}

fn integer(value: &Value) -> Result<usize> {
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| fail("整数の参照またはサイズが不正です"))
}

fn offset(value: &Value) -> Result<usize> {
    if value.is_null() {
        Ok(0)
    } else {
        integer(value)
    }
}

fn array<'a>(document: &'a Value, key: &str) -> Result<&'a [Value]> {
    if let Some(value) = document.get(key) {
        let values = value.as_array().ok_or_else(|| fail("配列が不正です"))?;
        if values.len() > MAX_OBJECTS {
            return Err(fail("要素数の上限を超えています"));
        }
        Ok(values)
    } else {
        Ok(&[])
    }
}

fn at<'a>(values: &'a [Value], index: &Value) -> Result<&'a Value> {
    values
        .get(integer(index)?)
        .ok_or_else(|| fail("参照が範囲外です"))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| fail("サイズが不正です"))?;
    let value: [u8; 4] = bytes
        .get(offset..end)
        .ok_or_else(|| fail("バイナリが途中で切れています"))?
        .try_into()
        .map_err(|_| fail("バイナリが不正です"))?;
    Ok(u32::from_le_bytes(value))
}

fn split_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    if read_u32(bytes, 4)? != 2 || read_u32(bytes, 8)? as usize != bytes.len() {
        return Err(fail("GLB のバージョンまたは全長が不正です"));
    }
    let mut cursor = 12usize;
    let mut json_bytes = None;
    let mut bin = None;
    while cursor < bytes.len() {
        let len = read_u32(bytes, cursor)? as usize;
        let kind = read_u32(bytes, cursor + 4)?;
        let start = cursor + 8;
        let end = start
            .checked_add(len)
            .ok_or_else(|| fail("チャンク長が不正です"))?;
        if len % 4 != 0 {
            return Err(fail("チャンクの4バイト境界が不正です"));
        }
        let chunk = bytes
            .get(start..end)
            .ok_or_else(|| fail("チャンクが範囲外です"))?;
        match kind {
            JSON_CHUNK if cursor == 12 => json_bytes = Some(chunk),
            BIN_CHUNK if json_bytes.is_some() && bin.is_none() => bin = Some(chunk),
            JSON_CHUNK | BIN_CHUNK => return Err(fail("重複または順序が不正な GLB チャンクです")),
            _ if json_bytes.is_some() => {} // glTF 2.0 requires unknown chunks to be ignored.
            _ => return Err(fail("最初のチャンクが JSON ではありません")),
        }
        cursor = end;
    }
    Ok((
        json_bytes.ok_or_else(|| fail("JSON チャンクがありません"))?,
        bin,
    ))
}

fn base64_decode(text: &str, maximum: usize) -> Result<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(fail("base64 の長さが不正です"));
    }
    let padding = (bytes.last() == Some(&b'=')) as usize
        + (bytes.iter().rev().nth(1) == Some(&b'=')) as usize;
    let size = bytes.len() / 4 * 3 - padding;
    if size > maximum {
        return Err(fail("バッファの上限を超えています"));
    }
    fn digit(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(size);
    let bad = || fail("base64 が不正です");
    for (i, group) in bytes.chunks_exact(4).enumerate() {
        let last = i + 1 == bytes.len() / 4;
        let a = digit(group[0]).ok_or_else(bad)?;
        let b = digit(group[1]).ok_or_else(bad)?;
        out.push((a << 2) | (b >> 4));
        if last && padding == 2 {
            if group[2] != b'=' || group[3] != b'=' || b & 15 != 0 {
                return Err(bad());
            }
            continue;
        }
        let c = digit(group[2]).ok_or_else(bad)?;
        out.push((b << 4) | (c >> 2));
        if last && padding == 1 {
            if group[3] != b'=' || c & 3 != 0 {
                return Err(bad());
            }
            continue;
        }
        let d = digit(group[3]).ok_or_else(bad)?;
        out.push((c << 6) | d);
    }
    Ok(out)
}

fn data_uri(bytes: &[u8]) -> String {
    const PREFIX: &str = "data:application/octet-stream;base64,";
    let mut out = String::with_capacity(PREFIX.len() + 4 * bytes.len().div_ceil(3));
    out.push_str(PREFIX);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        out.push(char::from(ALPHABET[(a >> 2) as usize]));
        out.push(char::from(ALPHABET[((a & 3) << 4 | b >> 4) as usize]));
        out.push(if chunk.len() > 1 {
            char::from(ALPHABET[((b & 15) << 2 | c >> 6) as usize])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(ALPHABET[(c & 63) as usize])
        } else {
            '='
        });
    }
    out
}

/// Loss-aware interchange document. Raw attributes, PBR materials, hierarchy, and
/// extras survive container conversions; native Mesh does not represent them.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    json: Value,
    buffers: Vec<Vec<u8>>,
}

impl Document {
    /// Decode a self-contained glTF JSON or GLB. No filesystem or network access.
    pub fn decode(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Self> {
        Self::decode_with(bytes, cancel, |_, _| {
            Err(fail("外部バッファは明示的なリゾルバーが必要です"))
        })
    }

    /// Decode using an explicit external-buffer resolver. The caller is responsible
    /// for URI authorization and bounded reads; the supplied maximum is remaining
    /// declared buffer length. Network/filesystem access is never implicit.
    pub fn decode_with(
        bytes: &[u8],
        cancel: &dyn Fn() -> bool,
        mut resolve: impl FnMut(&str, usize) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        checkpoint(cancel)?;
        if bytes.len() > LIMIT {
            return Err(fail("ファイルの上限 64 MiB を超えています"));
        }
        let (source, bin) = if bytes.starts_with(b"glTF") {
            split_glb(bytes)?
        } else {
            (bytes, None)
        };
        let doc: Value = serde_json::from_slice(source)
            .map_err(|error| fail(&format!("JSON を解析できません: {error}")))?;
        let mut buffers = Vec::new();
        let mut total = 0usize;
        let mut used_bin = false;
        for (i, descriptor) in array(&doc, "buffers")?.iter().enumerate() {
            checkpoint(cancel)?;
            let len = integer(&descriptor["byteLength"])?;
            if len == 0 || len > LIMIT - total {
                return Err(fail("バッファの上限を超えています"));
            }
            let data = match descriptor.get("uri") {
                None if i == 0 => {
                    let raw = bin.ok_or_else(|| fail("BIN チャンクがありません"))?;
                    if raw.len() < len
                        || raw.len() - len > 3
                        || raw[len..].iter().any(|byte| *byte != 0)
                    {
                        return Err(fail("BIN チャンクの長さまたはパディングが不正です"));
                    }
                    used_bin = true;
                    raw[..len].to_vec()
                }
                Some(uri) => {
                    let uri = uri.as_str().ok_or_else(|| fail("URI が不正です"))?;
                    if let Some(encoded) = uri
                        .strip_prefix("data:application/octet-stream;base64,")
                        .or_else(|| uri.strip_prefix("data:application/gltf-buffer;base64,"))
                    {
                        base64_decode(encoded, len)?
                    } else if uri.starts_with("data:") {
                        return Err(fail("未対応のデータ URI です"));
                    } else {
                        resolve(uri, len)?
                    }
                }
                None => return Err(fail("バッファ URI がありません")),
            };
            if data.len() != len {
                return Err(fail("バッファの byteLength と実長が異なります"));
            }
            total += len;
            buffers.push(data);
        }
        if bin.is_some() && !used_bin {
            return Err(fail("未参照の BIN チャンクです"));
        }
        Self::from_parts(doc, buffers)
    }

    /// Construct a document from resolved buffers and its original JSON.
    pub fn from_parts(json: Value, buffers: Vec<Vec<u8>>) -> Result<Self> {
        if json["asset"]["version"] != "2.0" {
            return Err(fail("glTF 2.0 のみ対応しています"));
        }
        if let Some(min) = json["asset"].get("minVersion")
            && min != "2.0"
        {
            return Err(fail("未対応の最小バージョンです"));
        }
        let descriptors = array(&json, "buffers")?;
        if descriptors.len() != buffers.len() {
            return Err(fail("バッファ数が一致しません"));
        }
        let mut total = 0usize;
        for (descriptor, bytes) in descriptors.iter().zip(&buffers) {
            if bytes.is_empty()
                || integer(&descriptor["byteLength"])? != bytes.len()
                || bytes.len() > LIMIT - total
            {
                return Err(fail("バッファサイズが不正です"));
            }
            total += bytes.len();
        }
        let result = Self { json, buffers };
        for view in array(&result.json, "bufferViews")? {
            result.view(view)?;
        }
        for accessor in array(&result.json, "accessors")? {
            result.accessor(accessor)?;
        }
        Ok(result)
    }

    pub fn json(&self) -> &Value {
        &self.json
    }
    pub fn buffers(&self) -> &[Vec<u8>] {
        &self.buffers
    }

    fn view<'a>(&'a self, view: &Value) -> Result<&'a [u8]> {
        let buffer = self
            .buffers
            .get(integer(&view["buffer"])?)
            .ok_or_else(|| fail("bufferView のバッファ参照が不正です"))?;
        let start = offset(&view["byteOffset"])?;
        let len = integer(&view["byteLength"])?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| fail("bufferView が大きすぎます"))?;
        if len == 0 {
            return Err(fail("空の bufferView です"));
        }
        buffer
            .get(start..end)
            .ok_or_else(|| fail("bufferView がバッファ範囲外です"))
    }

    fn accessor(&self, value: &Value) -> Result<Accessor<'_>> {
        if value.get("sparse").is_some() {
            return Err(fail("sparse accessor は未対応です"));
        }
        let view = at(array(&self.json, "bufferViews")?, &value["bufferView"])?;
        let bytes = self.view(view)?;
        let component = integer(&value["componentType"])?;
        let size = match component {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(fail("accessor の componentType が不正です")),
        };
        let width = match value["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => return Err(fail("未対応の accessor 型です")),
        };
        let count = integer(&value["count"])?;
        let start = offset(&value["byteOffset"])?;
        let stride = if let Some(stride) = view.get("byteStride") {
            let stride = integer(stride)?;
            if !(4..=252).contains(&stride) || stride % 4 != 0 {
                return Err(fail("byteStride が不正です"));
            }
            stride
        } else {
            size * width
        };
        let absolute = offset(&view["byteOffset"])?
            .checked_add(start)
            .ok_or_else(|| fail("accessor オフセットが不正です"))?;
        if count == 0
            || count > MAX_ACCESSOR_COUNT
            || stride < size * width
            || start % size != 0
            || absolute % size != 0
        {
            return Err(fail("accessor の要素数または境界が不正です"));
        }
        let end = (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(start))
            .and_then(|n| n.checked_add(size * width))
            .ok_or_else(|| fail("accessor の範囲が大きすぎます"))?;
        let bytes = bytes
            .get(start..end)
            .ok_or_else(|| fail("accessor が bufferView 範囲外です"))?;
        let normalized = match value.get("normalized") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| fail("normalized が不正です"))?,
            None => false,
        };
        if normalized && matches!(component, 5125 | 5126) {
            return Err(fail("正規化できない componentType です"));
        }
        Ok(Accessor {
            bytes,
            component,
            count,
            width,
            stride,
            normalized,
        })
    }

    // Do not silently make relative image links invalid when exporting elsewhere.
    fn ensure_embedded_images(&self) -> Result<()> {
        for image in array(&self.json, "images")? {
            if let Some(uri) = image.get("uri") {
                if !uri.as_str().is_some_and(|uri| uri.starts_with("data:")) {
                    return Err(fail("外部画像を埋め込んでから書き出してください"));
                }
                if image.get("bufferView").is_some() {
                    return Err(fail("画像の URI と bufferView が重複しています"));
                }
            } else {
                at(array(&self.json, "bufferViews")?, &image["bufferView"])?;
            }
        }
        Ok(())
    }

    /// Write JSON glTF with embedded data URIs, retaining scene metadata.
    pub fn encode_gltf(&self) -> Result<Vec<u8>> {
        self.ensure_embedded_images()?;
        let mut doc = self.json.clone();
        if !self.buffers.is_empty() {
            let descriptors = doc["buffers"]
                .as_array_mut()
                .ok_or_else(|| fail("バッファ配列が不正です"))?;
            // Bound the expanded representation before allocating base64 strings.
            let bytes: usize = self.buffers.iter().map(Vec::len).sum();
            if bytes > LIMIT / 4 * 3 {
                return Err(fail("JSON glTF の base64 サイズ上限を超えています"));
            }
            for (descriptor, bytes) in descriptors.iter_mut().zip(&self.buffers) {
                descriptor["uri"] = Value::String(data_uri(bytes));
            }
        }
        let bytes = serde_json::to_vec(&doc).map_err(|error| fail(&error.to_string()))?;
        if bytes.len() > LIMIT {
            return Err(fail("JSON glTF が大きすぎます"));
        }
        Ok(bytes)
    }

    /// Write GLB. A multi-buffer core document is repacked with four-byte alignment.
    /// Extension-defined buffer references cannot safely be rewritten.
    pub fn encode_glb(&self) -> Result<Vec<u8>> {
        self.ensure_embedded_images()?;
        let mut doc = self.json.clone();
        let mut bin_len = 0usize;
        if self.buffers.len() > 1 {
            if !array(&doc, "extensionsUsed")?.is_empty()
                || !array(&doc, "extensionsRequired")?.is_empty()
            {
                return Err(fail("拡張付き複数バッファの GLB 変換は未対応です"));
            }
            // Compute the same aligned layout without allocating a staging BIN.
            let mut starts = Vec::with_capacity(self.buffers.len());
            for bytes in &self.buffers {
                let start = bin_len + padding_len(bin_len);
                if start > LIMIT || bytes.len() > LIMIT - start {
                    return Err(fail("GLB バッファが大きすぎます"));
                }
                starts.push(start);
                bin_len = start + bytes.len();
            }
            if let Some(views) = doc.get_mut("bufferViews") {
                for view in views
                    .as_array_mut()
                    .ok_or_else(|| fail("bufferViews が不正です"))?
                {
                    let start = starts[integer(&view["buffer"])?] + offset(&view["byteOffset"])?;
                    view["buffer"] = json!(0);
                    view["byteOffset"] = json!(start);
                }
            }
            doc["buffers"] = json!([{"byteLength": bin_len}]);
        } else if let Some(bytes) = self.buffers.first() {
            bin_len = bytes.len();
            doc["buffers"][0]
                .as_object_mut()
                .ok_or_else(|| fail("buffer が不正です"))?
                .remove("uri");
        }
        let mut source = serde_json::to_vec(&doc).map_err(|error| fail(&error.to_string()))?;
        pad(&mut source, b' ');
        let padded_bin_len = bin_len + padding_len(bin_len);
        let total = 20 + source.len() + if bin_len == 0 { 0 } else { 8 + padded_bin_len };
        if total > LIMIT {
            return Err(fail("GLB が大きすぎます"));
        }
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        push_u32(&mut out, 2);
        push_u32(&mut out, total as u32);
        push_u32(&mut out, source.len() as u32);
        push_u32(&mut out, JSON_CHUNK);
        out.extend_from_slice(&source);
        if bin_len != 0 {
            push_u32(&mut out, padded_bin_len as u32);
            push_u32(&mut out, BIN_CHUNK);
            // The header and JSON chunk end on a four-byte boundary, so
            // padding the output here exactly reproduces relative BIN offsets.
            for bytes in &self.buffers {
                pad(&mut out, 0);
                out.extend_from_slice(bytes);
            }
            pad(&mut out, 0);
        }
        debug_assert_eq!(out.len(), total);
        Ok(out)
    }

    /// Project the default static scene to native Z-up millimetre mesh geometry.
    /// UVs, normals, colours, materials and hierarchy are not part of Mesh.
    pub fn to_mesh(&self, cancel: &dyn Fn() -> bool) -> Result<Mesh> {
        checkpoint(cancel)?;
        if !array(&self.json, "extensionsRequired")?.is_empty() {
            return Err(fail("必須拡張を含むシーンのメッシュ変換は未対応です"));
        }
        let scenes = array(&self.json, "scenes")?;
        let scene_index = offset(&self.json["scene"])?;
        let scene = scenes
            .get(scene_index)
            .ok_or_else(|| fail("シーンがありません"))?;
        let nodes = array(&self.json, "nodes")?;
        let meshes = array(&self.json, "meshes")?;
        let mut stack = Vec::new();
        for root in array(scene, "nodes")?.iter().rev() {
            stack.push((integer(root)?, IDENTITY, 0usize));
        }
        let mut seen = vec![false; nodes.len()];
        let mut result = Mesh::default();
        while let Some((index, parent, depth)) = stack.pop() {
            checkpoint(cancel)?;
            if depth > MAX_DEPTH {
                return Err(fail("シーン階層が深すぎます"));
            }
            let node = nodes
                .get(index)
                .ok_or_else(|| fail("node 参照が不正です"))?;
            if seen[index] {
                return Err(fail("循環または複数親のノードです"));
            }
            seen[index] = true;
            if node.get("skin").is_some() || node.get("weights").is_some() {
                return Err(fail("skin / morph target は未対応です"));
            }
            let transform = multiply(parent, node_matrix(node)?);
            if transform.iter().any(|v| !v.is_finite()) {
                return Err(fail("ノード変換が有限ではありません"));
            }
            if let Some(mesh) = node.get("mesh") {
                for primitive in array(at(meshes, mesh)?, "primitives")? {
                    self.append_primitive(primitive, transform, &mut result, cancel)?;
                }
            }
            for child in array(node, "children")?.iter().rev() {
                if stack.len() >= MAX_OBJECTS {
                    return Err(fail("ノード参照数が多すぎます"));
                }
                stack.push((integer(child)?, transform, depth + 1));
            }
        }
        if result.triangles.is_empty() {
            return Err(fail("三角形がありません"));
        }
        Ok(result)
    }

    fn append_primitive(
        &self,
        primitive: &Value,
        transform: Matrix,
        result: &mut Mesh,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        if primitive.get("targets").is_some() {
            return Err(fail("morph target は未対応です"));
        }
        let mode = primitive.get("mode").map(integer).transpose()?.unwrap_or(4);
        if !matches!(mode, 4..=6) {
            return Err(fail("点・線プリミティブは未対応です"));
        }
        let accessors = array(&self.json, "accessors")?;
        let attributes = primitive["attributes"]
            .as_object()
            .ok_or_else(|| fail("attributes がありません"))?;
        let positions = self.accessor(at(
            accessors,
            attributes
                .get("POSITION")
                .ok_or_else(|| fail("POSITION がありません"))?,
        )?)?;
        if positions.component != 5126 || positions.width != 3 || positions.normalized {
            return Err(fail("POSITION は FLOAT VEC3 が必要です"));
        }
        if let Some(material) = primitive.get("material") {
            at(array(&self.json, "materials")?, material)?;
        }
        let indices = primitive
            .get("indices")
            .map(|index| self.accessor(at(accessors, index)?))
            .transpose()?;
        let count = if let Some(accessor) = &indices {
            if accessor.width != 1
                || accessor.normalized
                || !matches!(accessor.component, 5121 | 5123 | 5125)
                || accessor.stride
                    != match accessor.component {
                        5121 => 1,
                        5123 => 2,
                        _ => 4,
                    }
            {
                return Err(fail("インデックス accessor が不正です"));
            }
            accessor.count
        } else {
            positions.count
        };
        let faces = match mode {
            4 if count % 3 == 0 => count / 3,
            5 | 6 if count >= 3 => count - 2,
            _ => return Err(fail("プリミティブの要素数が不正です")),
        };
        if positions.count > MAX_VERTICES - result.vertices.len()
            || faces > MAX_TRIANGLES - result.triangles.len()
        {
            return Err(fail("三角形または頂点数の上限・整合性エラーです"));
        }
        if attributes.len() > 32 {
            return Err(fail("頂点属性数の上限を超えています"));
        }
        for (semantic, reference) in attributes {
            let attribute = self.accessor(at(accessors, reference)?)?;
            if attribute.count != positions.count {
                return Err(fail("頂点属性の要素数が一致しません"));
            }
            let float = attribute.component == 5126 && !attribute.normalized;
            let normalized_unsigned =
                matches!(attribute.component, 5121 | 5123) && attribute.normalized;
            let valid = if semantic == "POSITION" || semantic == "NORMAL" {
                float && attribute.width == 3
            } else if semantic == "TANGENT" {
                float && attribute.width == 4
            } else if semantic.starts_with("TEXCOORD_") {
                (float || normalized_unsigned) && attribute.width == 2
            } else if semantic.starts_with("COLOR_") {
                (float || normalized_unsigned) && matches!(attribute.width, 3 | 4)
            } else {
                true
            };
            if !valid {
                return Err(fail("頂点属性の型が不正です"));
            }
            // POSITION is checked when applying the node transform below.
            if float && semantic != "POSITION" {
                for i in 0..attribute.count {
                    if i % 4096 == 0 {
                        checkpoint(cancel)?;
                    }
                    for axis in 0..attribute.width {
                        let value = f32::from_bits(read_u32(
                            attribute.bytes,
                            i * attribute.stride + axis * 4,
                        )?);
                        if !value.is_finite()
                            || (semantic.starts_with("COLOR_") && !(0.0..=1.0).contains(&value))
                        {
                            return Err(fail("頂点属性の数値が不正です"));
                        }
                    }
                }
            }
        }
        let base = result.vertices.len() as u32;
        for i in 0..positions.count {
            if i % 4096 == 0 {
                checkpoint(cancel)?;
            }
            let p = positions.position(i)?;
            let [x, y, z] = transform_point(transform, p);
            let p = [x * 1000.0, -z * 1000.0, y * 1000.0];
            if p.iter().any(|v| !v.is_finite() || v.abs() > 1.0e9) {
                return Err(fail("座標が有限範囲を超えています"));
            }
            result.vertices.push(p);
        }
        let mirrored = determinant(transform) < 0.0;
        for face in 0..faces {
            if face % 4096 == 0 {
                checkpoint(cancel)?;
            }
            let source = match mode {
                4 => [face * 3, face * 3 + 1, face * 3 + 2],
                5 if face % 2 == 0 => [face, face + 1, face + 2],
                5 => [face + 1, face, face + 2],
                6 => [0, face + 1, face + 2],
                _ => unreachable!("primitive mode was checked"),
            };
            let mut triangle = [0; 3];
            for (j, output) in triangle.iter_mut().enumerate() {
                let index = if let Some(accessor) = &indices {
                    accessor.index(source[j])?
                } else {
                    source[j] as u32
                };
                if index as usize >= positions.count {
                    return Err(fail("三角形インデックスが頂点範囲外です"));
                }
                *output = base + index;
            }
            // Triangle strips may use repeated vertices to bridge sections.
            if mode == 5
                && (triangle[0] == triangle[1]
                    || triangle[1] == triangle[2]
                    || triangle[0] == triangle[2])
            {
                continue;
            }
            if mirrored {
                triangle.swap(1, 2);
            }
            result.triangles.push(triangle);
        }
        Ok(())
    }

    /// Build a glTF scene from native meshes. Each body is a separate node and mesh.
    /// Missing native appearance attributes are not invented.
    pub fn from_meshes(meshes: &[Mesh], cancel: &dyn Fn() -> bool) -> Result<Self> {
        let mut total_vertices = 0usize;
        let mut total_triangles = 0usize;
        let mut bin_len = 0usize;
        if meshes.is_empty() || meshes.len() > MAX_OBJECTS / 2 {
            return Err(fail("メッシュ数が不正です"));
        }
        // Size preflight visits mesh counts only; payload validation remains in
        // the writing pass. Bound the reservation before allocating any BIN.
        for mesh in meshes {
            checkpoint(cancel)?;
            if mesh.vertices.is_empty()
                || mesh.triangles.is_empty()
                || mesh.vertices.len() > MAX_VERTICES - total_vertices
                || mesh.triangles.len() > MAX_TRIANGLES - total_triangles
            {
                return Err(fail("頂点または三角形の上限を超えています"));
            }
            total_vertices += mesh.vertices.len();
            total_triangles += mesh.triangles.len();
            let index_size = if mesh.vertices.len() <= u16::MAX as usize {
                2
            } else {
                4
            };
            // The global vertex/triangle limits bound these multiplications
            // (including on a 32-bit target).
            let body_len = mesh.vertices.len() * 12 + mesh.triangles.len() * 3 * index_size;
            let aligned = body_len + padding_len(body_len);
            if aligned > LIMIT - bin_len {
                return Err(fail("バッファサイズが不正です"));
            }
            bin_len += aligned;
        }
        let mut bin = Vec::new();
        bin.try_reserve_exact(bin_len)
            .map_err(|_| fail("バッファを確保できません"))?;
        let mut views = Vec::with_capacity(meshes.len() * 2);
        let mut accessors = Vec::with_capacity(meshes.len() * 2);
        let mut assets = Vec::with_capacity(meshes.len());
        let mut nodes = Vec::with_capacity(meshes.len());
        for (body, mesh) in meshes.iter().enumerate() {
            checkpoint(cancel)?;
            let start = bin.len();
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for (i, &[x, y, z]) in mesh.vertices.iter().enumerate() {
                if i % 4096 == 0 {
                    checkpoint(cancel)?;
                }
                if [x, y, z].iter().any(|v| !v.is_finite() || v.abs() > 1.0e9) {
                    return Err(fail("座標が有限範囲を超えています"));
                }
                let p = [
                    (x / 1000.0) as f32,
                    (z / 1000.0) as f32,
                    (-y / 1000.0) as f32,
                ];
                for (axis, value) in p.into_iter().enumerate() {
                    min[axis] = min[axis].min(value);
                    max[axis] = max[axis].max(value);
                    bin.extend_from_slice(&value.to_le_bytes());
                }
            }
            let position = accessors.len();
            views.push(
                json!({"buffer":0,"byteOffset":start,"byteLength":bin.len()-start,"target":34962}),
            );
            accessors.push(json!({"bufferView":views.len()-1,"componentType":5126,
                "count":mesh.vertices.len(),"type":"VEC3","min":min,"max":max}));
            let start = bin.len();
            let narrow = mesh.vertices.len() <= u16::MAX as usize;
            for (i, triangle) in mesh.triangles.iter().enumerate() {
                if i % 4096 == 0 {
                    checkpoint(cancel)?;
                }
                for &index in triangle {
                    if index as usize >= mesh.vertices.len() {
                        return Err(fail("書き出しインデックスが範囲外です"));
                    }
                    if narrow {
                        bin.extend_from_slice(&(index as u16).to_le_bytes());
                    } else {
                        push_u32(&mut bin, index);
                    }
                }
            }
            let indices = accessors.len();
            views.push(
                json!({"buffer":0,"byteOffset":start,"byteLength":bin.len()-start,"target":34963}),
            );
            accessors.push(
                json!({"bufferView":views.len()-1,"componentType":if narrow {5123} else {5125},
                "count":mesh.triangles.len()*3,"type":"SCALAR"}),
            );
            pad(&mut bin, 0);
            assets.push(
                json!({"primitives":[{"attributes":{"POSITION":position},"indices":indices}]}),
            );
            nodes.push(json!({"mesh":body,"name":format!("Body {}",body+1)}));
        }
        debug_assert_eq!(bin.len(), bin_len);
        Self::from_parts(
            json!({
                "asset":{"version":"2.0","generator":"NODES"},
                "scene":0,"scenes":[{"nodes":(0..nodes.len()).collect::<Vec<_>>()}],
                "nodes":nodes,"meshes":assets,"buffers":[{"byteLength":bin.len()}],
                "bufferViews":views,"accessors":accessors
            }),
            vec![bin],
        )
    }

    /// Atomically write a self-contained .gltf or .glb file.
    pub fn write(&self, path: &Path) -> Result<()> {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        let bytes = if extension.eq_ignore_ascii_case("glb") {
            self.encode_glb()?
        } else if extension.eq_ignore_ascii_case("gltf") {
            self.encode_gltf()?
        } else {
            return Err(fail("拡張子は .gltf または .glb が必要です"));
        };
        crate::persistence::atomic_write(path, |file| file.write_all(&bytes))
    }
}

struct Accessor<'a> {
    bytes: &'a [u8],
    component: usize,
    count: usize,
    width: usize,
    stride: usize,
    normalized: bool,
}

impl Accessor<'_> {
    fn position(&self, index: usize) -> Result<[f64; 3]> {
        let start = index * self.stride;
        let mut p = [0.0; 3];
        for (axis, value) in p.iter_mut().enumerate() {
            *value = f32::from_bits(read_u32(self.bytes, start + axis * 4)?) as f64;
        }
        Ok(p)
    }

    fn index(&self, index: usize) -> Result<u32> {
        let start = index * self.stride;
        let (value, sentinel) = match self.component {
            5121 => (u32::from(self.bytes[start]), u8::MAX as u32),
            5123 => (
                u32::from(u16::from_le_bytes([
                    self.bytes[start],
                    self.bytes[start + 1],
                ])),
                u16::MAX as u32,
            ),
            5125 => (read_u32(self.bytes, start)?, u32::MAX),
            _ => return Err(fail("インデックス型が不正です")),
        };
        if value == sentinel {
            return Err(fail("禁止された primitive restart インデックスです"));
        }
        Ok(value)
    }
}

fn padding_len(len: usize) -> usize {
    (4 - len % 4) % 4
}

fn pad(bytes: &mut Vec<u8>, value: u8) {
    bytes.resize(bytes.len() + padding_len(bytes.len()), value);
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

const IDENTITY: Matrix = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

fn numeric_array<const N: usize>(value: &Value, default: [f64; N]) -> Result<[f64; N]> {
    if value.is_null() {
        return Ok(default);
    }
    let array = value
        .as_array()
        .ok_or_else(|| fail("ノード変換が不正です"))?;
    if array.len() != N {
        return Err(fail("ノード変換の要素数が不正です"));
    }
    let mut out = default;
    for (dst, src) in out.iter_mut().zip(array) {
        *dst = src
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| fail("変換が有限ではありません"))?;
    }
    Ok(out)
}

fn node_matrix(node: &Value) -> Result<Matrix> {
    if let Some(matrix) = node.get("matrix") {
        if ["translation", "rotation", "scale"]
            .iter()
            .any(|key| node.get(*key).is_some())
        {
            return Err(fail("matrix と TRS の同時指定はできません"));
        }
        let m = numeric_array(matrix, IDENTITY)?;
        if m[3] != 0.0 || m[7] != 0.0 || m[11] != 0.0 || m[15] != 1.0 {
            return Err(fail("アフィン変換ではありません"));
        }
        return Ok(m);
    }
    let [tx, ty, tz] = numeric_array(&node["translation"], [0.; 3])?;
    let [sx, sy, sz] = numeric_array(&node["scale"], [1.; 3])?;
    let [x, y, z, w] = numeric_array(&node["rotation"], [0., 0., 0., 1.])?;
    let norm = x * x + y * y + z * z + w * w;
    if (norm - 1.0).abs() > 1.0e-4 {
        return Err(fail("回転 quaternion が単位長ではありません"));
    }
    let s = 2.0 / norm;
    Ok([
        (1. - s * (y * y + z * z)) * sx,
        s * (x * y + z * w) * sx,
        s * (x * z - y * w) * sx,
        0.,
        s * (x * y - z * w) * sy,
        (1. - s * (x * x + z * z)) * sy,
        s * (y * z + x * w) * sy,
        0.,
        s * (x * z + y * w) * sz,
        s * (y * z - x * w) * sz,
        (1. - s * (x * x + y * y)) * sz,
        0.,
        tx,
        ty,
        tz,
        1.,
    ])
}

fn multiply(a: Matrix, b: Matrix) -> Matrix {
    let mut out = [0.; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn transform_point(m: Matrix, [x, y, z]: [f64; 3]) -> [f64; 3] {
    [
        m[0] * x + m[4] * y + m[8] * z + m[12],
        m[1] * x + m[5] * y + m[9] * z + m[13],
        m[2] * x + m[6] * y + m[10] * z + m[14],
    ]
}

fn determinant(m: Matrix) -> f64 {
    m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2])
        + m[8] * (m[1] * m[6] - m[5] * m[2])
}
