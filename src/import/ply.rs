//! Bounded triangle PLY 1.0 import. No welding, inferred units or triangulation.
use super::{check_import_size, checked_coordinate};
use crate::engine::{cancelled, validate_mesh};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const CHECK_INTERVAL: usize = 512;
const BAD_HEADER: &str = "Invalid or unsupported PLY header";
const BAD_BODY: &str = "Invalid, truncated or extra PLY data";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Ascii,
    Little,
    Big,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scalar {
    Float,
    Double,
    Uchar,
    Int,
    Uint,
}

impl Scalar {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "float" | "float32" => Ok(Self::Float),
            "double" | "float64" => Ok(Self::Double),
            "uchar" | "uint8" => Ok(Self::Uchar),
            "int" | "int32" => Ok(Self::Int),
            "uint" | "uint32" => Ok(Self::Uint),
            _ => Err(format!("Unsupported PLY scalar: {name}")),
        }
    }

    fn size(self) -> usize {
        match self {
            Self::Uchar => 1,
            Self::Double => 8,
            _ => 4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    X,
    Y,
    Z,
    Red,
    Green,
    Blue,
}

impl Channel {
    fn parse(name: &str, scalar: Scalar) -> Result<Self, String> {
        match (name, scalar) {
            ("x", Scalar::Float | Scalar::Double) => Ok(Self::X),
            ("y", Scalar::Float | Scalar::Double) => Ok(Self::Y),
            ("z", Scalar::Float | Scalar::Double) => Ok(Self::Z),
            ("red", Scalar::Uchar) => Ok(Self::Red),
            ("green", Scalar::Uchar) => Ok(Self::Green),
            ("blue", Scalar::Uchar) => Ok(Self::Blue),
            _ => Err(format!("Unsupported PLY vertex property: {name}")),
        }
    }
}

struct Header {
    encoding: Encoding,
    vertices: usize,
    faces: usize,
    properties: Vec<(Scalar, Channel)>,
    colors: bool,
    index: Scalar,
    offset: usize,
}

fn header(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Header, String> {
    // The 64 KiB header budget starts after the optional UTF-8 BOM, but the
    // body offset still includes the BOM's three bytes.
    let mut offset = 0;
    let bytes = if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        offset = 3;
        rest
    } else {
        bytes
    };
    let prefix = &bytes[..bytes.len().min(MAX_HEADER_BYTES)];
    let mut encoding = None;
    let mut vertices = None;
    let mut faces = None;
    let mut index = None;
    let mut properties = Vec::new();
    for (line_no, line) in prefix.split_inclusive(|&b| b == b'\n').enumerate() {
        if line_no % CHECK_INTERVAL == 0 {
            cancelled(cancel)?;
        }
        offset += line.len();
        let line = line.strip_suffix(b"\n").ok_or(BAD_HEADER)?;
        let line = std::str::from_utf8(line).map_err(|_| BAD_HEADER)?;
        if line_no == 0 {
            if line != "ply" && line != "ply\r" {
                return Err(BAD_HEADER.into());
            }
            continue;
        }
        let words: Vec<_> = line.split_ascii_whitespace().collect();
        match words.as_slice() {
            ["comment" | "obj_info", ..] => {}
            ["format", name, "1.0"] if encoding.is_none() && vertices.is_none() => {
                encoding = Some(match *name {
                    "ascii" => Encoding::Ascii,
                    "binary_little_endian" => Encoding::Little,
                    "binary_big_endian" => Encoding::Big,
                    _ => return Err(BAD_HEADER.into()),
                });
            }
            ["element", "vertex", count] if encoding.is_some() && vertices.is_none() => {
                let count: usize = count.parse().map_err(|_| BAD_HEADER)?;
                if !(1..=MAX_VERTICES).contains(&count) {
                    return Err("PLY vertex count outside mesh limits".into());
                }
                vertices = Some(count);
            }
            ["element", "face", count] if vertices.is_some() && faces.is_none() => {
                let count: usize = count.parse().map_err(|_| BAD_HEADER)?;
                if !(1..=MAX_TRIANGLES).contains(&count) {
                    return Err("PLY face count outside triangle mesh limits".into());
                }
                faces = Some(count);
            }
            ["property", ty, name] if vertices.is_some() && faces.is_none() => {
                let scalar = Scalar::parse(ty)?;
                let channel = Channel::parse(name, scalar)?;
                if properties.iter().any(|&(_, existing)| existing == channel) {
                    return Err("Duplicate PLY vertex property".into());
                }
                properties.push((scalar, channel));
            }
            ["property", "list", count, ty, name]
                if faces.is_some()
                    && index.is_none()
                    && matches!(*name, "vertex_indices" | "vertex_index") =>
            {
                let scalar = Scalar::parse(ty)?;
                if Scalar::parse(count)? != Scalar::Uchar
                    || !matches!(scalar, Scalar::Int | Scalar::Uint)
                {
                    return Err("Unsupported PLY face list types".into());
                }
                index = Some(scalar);
            }
            ["end_header"] => {
                let has = |channel| properties.iter().any(|&(_, value)| value == channel);
                if ![Channel::X, Channel::Y, Channel::Z].into_iter().all(has) {
                    return Err("PLY requires x, y and z coordinates".into());
                }
                let color_count = [Channel::Red, Channel::Green, Channel::Blue]
                    .into_iter()
                    .filter(|&channel| has(channel))
                    .count();
                if !matches!(color_count, 0 | 3) {
                    return Err("Incomplete PLY RGB properties".into());
                }
                return Ok(Header {
                    encoding: encoding.ok_or(BAD_HEADER)?,
                    vertices: vertices.ok_or(BAD_HEADER)?,
                    faces: faces.ok_or(BAD_HEADER)?,
                    properties,
                    colors: color_count == 3,
                    index: index.ok_or(BAD_HEADER)?,
                    offset,
                });
            }
            _ => return Err(format!("{BAD_HEADER} at line {}", line_no + 1)),
        }
    }
    Err("Missing PLY end_header within 64 KiB".into())
}

enum Body<'a> {
    Ascii(std::str::SplitAsciiWhitespace<'a>),
    Binary { bytes: &'a [u8], little: bool },
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], String> {
    let (head, tail) = bytes.split_at_checked(N).ok_or(BAD_BODY)?;
    *bytes = tail;
    head.try_into().map_err(|_| BAD_BODY.into())
}

impl Body<'_> {
    fn scalar(&mut self, ty: Scalar) -> Result<f64, String> {
        let value = match self {
            Self::Ascii(words) => {
                let s = words.next().ok_or(BAD_BODY)?;
                match ty {
                    Scalar::Float => f64::from(s.parse::<f32>().map_err(|_| BAD_BODY)?),
                    Scalar::Double => s.parse::<f64>().map_err(|_| BAD_BODY)?,
                    Scalar::Uchar => f64::from(s.parse::<u8>().map_err(|_| BAD_BODY)?),
                    Scalar::Int => f64::from(s.parse::<i32>().map_err(|_| BAD_BODY)?),
                    Scalar::Uint => f64::from(s.parse::<u32>().map_err(|_| BAD_BODY)?),
                }
            }
            Self::Binary { bytes, little } => match ty {
                Scalar::Uchar => f64::from(take::<1>(bytes)?[0]),
                Scalar::Double => {
                    let raw = take::<8>(bytes)?;
                    if *little {
                        f64::from_le_bytes(raw)
                    } else {
                        f64::from_be_bytes(raw)
                    }
                }
                _ => {
                    let raw = take::<4>(bytes)?;
                    let bits = if *little {
                        u32::from_le_bytes(raw)
                    } else {
                        u32::from_be_bytes(raw)
                    };
                    match ty {
                        Scalar::Float => f64::from(f32::from_bits(bits)),
                        Scalar::Int => f64::from(bits as i32),
                        Scalar::Uint => f64::from(bits),
                        _ => return Err(BAD_BODY.into()),
                    }
                }
            },
        };
        if !value.is_finite() {
            return Err("Non-finite PLY scalar".into());
        }
        Ok(value)
    }

    fn finish(self) -> Result<(), String> {
        let empty = match self {
            Self::Ascii(mut words) => words.next().is_none(),
            Self::Binary { bytes, .. } => bytes.is_empty(),
        };
        if empty { Ok(()) } else { Err(BAD_BODY.into()) }
    }
}

/// Indexed triangle mesh and optional exact per-vertex RGB values.
/// Coordinates are interpreted as millimetres (PLY has no standard unit field).
/// Comments are not application metadata; normals, other attributes and arbitrary
/// polygons are rejected, not silently removed.
#[derive(Debug)]
pub struct PlyDocument {
    pub mesh: Mesh,
    pub vertex_colors: Option<Vec<[u8; 3]>>,
}

/// Decode ASCII or either binary byte order, without welding or reordering.
/// The ordinary geometry-only mesh import must not implicitly discard RGB.
pub fn parse(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<PlyDocument, String> {
    check_import_size(bytes.len())?;
    cancelled(cancel)?;
    let h = header(bytes, cancel)?;
    let data = &bytes[h.offset..];
    let mut body = if h.encoding == Encoding::Ascii {
        Body::Ascii(
            std::str::from_utf8(data)
                .map_err(|_| BAD_BODY)?
                .split_ascii_whitespace(),
        )
    } else {
        // Every supported binary face is exactly one uchar and three 32-bit indices.
        // Counts are already capped, so these calculations fit even on 32-bit targets.
        let stride: usize = h.properties.iter().map(|(ty, _)| ty.size()).sum();
        if data.len() != stride * h.vertices + 13 * h.faces {
            return Err(BAD_BODY.into());
        }
        Body::Binary {
            bytes: data,
            little: h.encoding == Encoding::Little,
        }
    };
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    let mut colors = h.colors.then(Vec::new);
    for i in 0..h.vertices {
        if i % CHECK_INTERVAL == 0 {
            cancelled(cancel)?;
        }
        let mut p = [0.; 3];
        let mut rgb = [0; 3];
        for &(ty, channel) in &h.properties {
            let v = body.scalar(ty)?;
            match channel {
                Channel::X => p[0] = checked_coordinate(v)?,
                Channel::Y => p[1] = checked_coordinate(v)?,
                Channel::Z => p[2] = checked_coordinate(v)?,
                Channel::Red => rgb[0] = v as u8,
                Channel::Green => rgb[1] = v as u8,
                Channel::Blue => rgb[2] = v as u8,
            }
        }
        vertices.push(p);
        if let Some(colors) = &mut colors {
            colors.push(rgb);
        }
    }
    for i in 0..h.faces {
        if i % CHECK_INTERVAL == 0 {
            cancelled(cancel)?;
        }
        if body.scalar(Scalar::Uchar)? != 3.0 {
            return Err("PLY only supports triangle faces".into());
        }
        let mut triangle = [0; 3];
        for slot in &mut triangle {
            let v = body.scalar(h.index)?;
            if v < 0.0 || v >= h.vertices as f64 {
                return Err("PLY face index out of range".into());
            }
            *slot = v as u32;
        }
        triangles.push(triangle);
    }
    body.finish()?;
    let mesh = Mesh {
        vertices,
        triangles,
    };
    validate_mesh(&mesh, cancel)?;
    cancelled(cancel)?;
    Ok(PlyDocument {
        mesh,
        vertex_colors: colors,
    })
}

/// The native Mesh has no vertex-color field. Fail explicitly rather than
/// returning a lossy success; callers needing RGB can use [parse].
pub fn parse_mesh(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    let document = parse(bytes, cancel)?;
    if document.vertex_colors.is_some() {
        return Err("頂点色つきPLYは通常メッシュでは色を保持できません。PLYのRGB対応APIを使用してください。".into());
    }
    Ok(document.mesh)
}
