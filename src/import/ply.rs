//! Strict geometry-only PLY subset matching the NODES binary writer.
//! Reject unsupported properties rather than silently dropping attributes.
use crate::model::{Mesh, MAX_TRIANGLES, MAX_VERTICES};
use super::{check_import_size, checked_coordinate, MIN_CROSS};
use crate::engine::{cancelled, cross, length, sub};

pub fn parse_ply(bytes: &[u8], stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    check_import_size(bytes.len())?;
    cancelled(stop)?;
    let mut pos = 0usize;
    let mut line = || -> Result<&str, String> {
        let tail = bytes.get(pos..).ok_or("PLY header truncated")?;
        let end = tail.iter().take(4096).position(|&b| b == b'\n').ok_or("PLY header line too long or truncated")?;
        let s = std::str::from_utf8(&tail[..end]).map_err(|_| "PLY header is not UTF-8")?;
        pos += end + 1;
        if pos > 65536 { return Err("PLY header exceeds 64 KiB".into()); }
        Ok(s.trim_end_matches('\r'))
    };
    if line()? != "ply" || line()? != "format binary_little_endian 1.0" {
        return Err("PLY: binary_little_endian 1.0 のみ対応しています。".into());
    }
    let mut next = || -> Result<&str, String> {
        loop {
            let s = line()?;
            if !s.starts_with("comment ") { return Ok(s); }
            // PLY has no standardized unit field. Only accept the writer's explicit unit
            // comment or unrecognized free-form comments; caller supplies scale.
            if s.contains("units:") && !s.ends_with("units: millimeters") {
                return Err("PLY: mm 以外の明示単位は未対応です。".into());
            }
        }
    };
    let count = |s: &str, prefix: &str, max: usize| -> Result<usize, String> {
        let n = s.strip_prefix(prefix).ok_or("PLY element order unsupported")?
            .parse::<usize>().map_err(|_| "PLY invalid element count")?;
        if n == 0 || n > max { return Err("PLY element count outside limits".into()); }
        Ok(n)
    };
    let nv = count(next()?, "element vertex ", MAX_VERTICES)?;
    for expected in ["property double x", "property double y", "property double z"] {
        if next()? != expected { return Err("PLY: double XYZ のみ対応しています。".into()); }
    }
    let nf = count(next()?, "element face ", MAX_TRIANGLES)
        .map_err(|_| "PLY: 色・追加属性・点群は未対応です。三角形メッシュのみ読み込めます。")?;
    if next()? != "property list uchar uint vertex_indices" || next()? != "end_header" {
        return Err("PLY: 追加属性または未対応の面形式です。".into());
    }
    let expected = nv.checked_mul(24).and_then(|n| nf.checked_mul(13).and_then(|m| n.checked_add(m)))
        .ok_or("PLY size overflow")?;
    if bytes.len().checked_sub(pos) != Some(expected) {
        return Err("PLY: データ長がヘッダーと一致しません。".into());
    }
    let mut vertices = Vec::with_capacity(nv);
    let mut triangles = Vec::with_capacity(nf);
    for i in 0..nv {
        if i % 4096 == 0 { cancelled(stop)?; }
        let mut p = [0.; 3];
        for v in &mut p {
            let raw = bytes.get(pos..pos+8).and_then(|b| <[u8;8]>::try_from(b).ok()).ok_or("PLY truncated vertex")?;
            *v = checked_coordinate(f64::from_le_bytes(raw))?;
            pos += 8;
        }
        vertices.push(p);
    }
    for i in 0..nf {
        if i % 4096 == 0 { cancelled(stop)?; }
        if bytes.get(pos) != Some(&3) { return Err("PLY: 三角形以外の面は未対応です。".into()); }
        pos += 1;
        let mut t = [0u32; 3];
        for v in &mut t {
            let raw = bytes.get(pos..pos+4).and_then(|b| <[u8;4]>::try_from(b).ok()).ok_or("PLY truncated face")?;
            *v = u32::from_le_bytes(raw);
            if *v as usize >= nv { return Err("PLY invalid vertex index".into()); }
            pos += 4;
        }
        let [a,b,c] = t.map(|i| vertices[i as usize]);
        if length(cross(sub(b,a),sub(c,a))) < MIN_CROSS {
            return Err("PLY: 面積ゼロの面は読み込めません。".into());
        }
        triangles.push(t);
    }
    Ok(Mesh { vertices, triangles })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stl_export::encode_ply;
    fn fixture() -> Mesh {
        Mesh { vertices: vec![[0.123456789012345,0.,0.],[1.,0.,0.],[0.,1.,0.]], triangles: vec![[0,1,2]] }
    }
    #[test]
    fn geometry_and_topology_roundtrip_exact() {
        let mesh = fixture();
        let bytes = encode_ply(&[mesh.clone()], false).unwrap();
        assert_eq!(parse_ply(&bytes, &|| false).unwrap(), mesh);
    }
    #[test]
    fn refuses_color_loss_truncation_and_cancel() {
        let mesh = fixture();
        let colored = encode_ply(&[mesh.clone()], true).unwrap();
        assert!(parse_ply(&colored, &|| false).is_err());
        let mut plain = encode_ply(&[mesh], false).unwrap();
        assert!(parse_ply(&plain, &|| true).is_err());
        plain.pop();
        assert!(parse_ply(&plain, &|| false).is_err());
    }
}
