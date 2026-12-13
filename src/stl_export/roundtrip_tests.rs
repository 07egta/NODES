//! Export round trips: every mesh writer is read back with an independent
//! in-test parser and compared with the source triangles.

use super::*;

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn temp_dir(tag: &str) -> TempDir {
    let sequence = EXPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "nodes-roundtrip-{tag}-{}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    TempDir(path)
}

/// Closed, outward-oriented torus with `2 * n * m` triangles, offset so
/// coordinates are not centred on the origin.
fn torus(n: usize, m: usize, offset: [f64; 3]) -> Mesh {
    let (big, small) = (30.0, 9.5);
    let mut vertices = Vec::with_capacity(n * m);
    for i in 0..n {
        let u = i as f64 / n as f64 * std::f64::consts::TAU;
        for j in 0..m {
            let v = j as f64 / m as f64 * std::f64::consts::TAU;
            let r = big + small * v.cos();
            vertices.push([
                offset[0] + r * u.cos(),
                offset[1] + r * u.sin(),
                offset[2] + small * v.sin(),
            ]);
        }
    }
    let id = |i: usize, j: usize| ((i % n) * m + (j % m)) as u32;
    let mut triangles = Vec::with_capacity(2 * n * m);
    for i in 0..n {
        for j in 0..m {
            let (a, b, c, d) = (id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1));
            triangles.push([a, b, c]);
            triangles.push([a, c, d]);
        }
    }
    let mut mesh = Mesh {
        vertices,
        triangles,
    };
    if signed_volume(&mesh) < 0.0 {
        for t in &mut mesh.triangles {
            t.swap(1, 2);
        }
    }
    mesh
}

fn tetra(offset: [f64; 3]) -> Mesh {
    let o = offset;
    Mesh {
        vertices: vec![
            o,
            [o[0] + 10.0, o[1], o[2]],
            [o[0], o[1] + 10.0, o[2]],
            [o[0], o[1], o[2] + 10.0],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

type Tri = [[f64; 3]; 3];

fn source_triangles(bodies: &[Mesh]) -> Vec<Tri> {
    bodies
        .iter()
        .flat_map(|b| {
            b.triangles
                .iter()
                .map(move |t| t.map(|i| b.vertices[i as usize]))
        })
        .collect()
}

fn f32_point(p: [f64; 3]) -> [f64; 3] {
    p.map(|v| f64::from(v as f32))
}

/// The stored normal must be unit length and point along the right-hand
/// winding of the stored vertices.
fn assert_normal(normal: [f64; 3], tri: Tri, context: &str) {
    let length = dot(normal, normal).sqrt();
    assert!(
        (length - 1.0).abs() < 1.0e-6,
        "{context}: normal length {length}"
    );
    let winding = unit(cross(sub(tri[1], tri[0]), sub(tri[2], tri[0])));
    assert!(
        dot(normal, winding) > 1.0 - 1.0e-6,
        "{context}: normal {normal:?} disagrees with winding {winding:?}"
    );
}

fn parse_binary_stl(raw: &[u8]) -> (String, Vec<([f64; 3], Tri)>) {
    assert!(raw.len() >= 84);
    let header = String::from_utf8_lossy(&raw[..80]).into_owned();
    assert!(
        !header.starts_with("solid"),
        "binary header must not look ASCII"
    );
    let count = u32::from_le_bytes(raw[80..84].try_into().unwrap()) as usize;
    assert_eq!(raw.len(), 84 + 50 * count, "size matches facet count");
    let float = |at: usize| f64::from(f32::from_le_bytes(raw[at..at + 4].try_into().unwrap()));
    let facets = (0..count)
        .map(|k| {
            let base = 84 + 50 * k;
            let v = |i: usize| [0, 1, 2].map(|a| float(base + 4 * (3 * i + a)));
            assert_eq!(&raw[base + 48..base + 50], &[0, 0], "attribute count");
            (v(0), [v(1), v(2), v(3)])
        })
        .collect();
    (header, facets)
}

fn parse_ascii_stl(text: &str) -> Vec<([f64; 3], Tri)> {
    let mut tokens = text.split_whitespace();
    assert_eq!(tokens.next(), Some("solid"));
    let name = tokens.next().unwrap();
    let mut facets = Vec::new();
    let number = |tokens: &mut std::str::SplitWhitespace| -> f64 {
        tokens.next().unwrap().parse::<f64>().unwrap()
    };
    loop {
        match tokens.next() {
            Some("facet") => {
                assert_eq!(tokens.next(), Some("normal"));
                let normal = [0; 3].map(|_| number(&mut tokens));
                assert_eq!(tokens.next(), Some("outer"));
                assert_eq!(tokens.next(), Some("loop"));
                let tri = [0; 3].map(|_| {
                    assert_eq!(tokens.next(), Some("vertex"));
                    [0; 3].map(|_| number(&mut tokens))
                });
                assert_eq!(tokens.next(), Some("endloop"));
                assert_eq!(tokens.next(), Some("endfacet"));
                facets.push((normal, tri));
            }
            Some("endsolid") => {
                assert_eq!(tokens.next(), Some(name));
                assert_eq!(tokens.next(), None);
                return facets;
            }
            other => panic!("unexpected ASCII STL token {other:?}"),
        }
    }
}

fn parse_obj(text: &str) -> (Vec<String>, Vec<Tri>) {
    let mut vertices = Vec::new();
    let mut objects = Vec::new();
    let mut triangles = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                let p: Vec<f64> = parts.map(|s| s.parse().unwrap()).collect();
                assert_eq!(p.len(), 3);
                vertices.push([p[0], p[1], p[2]]);
            }
            Some("f") => {
                let ids: Vec<usize> = parts.map(|s| s.parse().unwrap()).collect();
                assert_eq!(ids.len(), 3);
                triangles.push([0, 1, 2].map(|k| {
                    assert!(ids[k] >= 1 && ids[k] <= vertices.len(), "OBJ index");
                    vertices[ids[k] - 1]
                }));
            }
            Some("o") => objects.push(parts.next().unwrap().to_owned()),
            Some(s) if s.starts_with('#') => {}
            None => {}
            Some(other) => panic!("unexpected OBJ record {other}"),
        }
    }
    (objects, triangles)
}

/// Reads a stored-only ZIP, checking every CRC, sizes and the central directory.
fn unzip(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
    let u16_at = |at: usize| u16::from_le_bytes(raw[at..at + 2].try_into().unwrap()) as usize;
    let u32_at = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
    let end = raw.len() - 22;
    assert_eq!(u32_at(end), 0x0605_4b50, "end of central directory");
    let count = u16_at(end + 10);
    let (cd_size, cd_offset) = (u32_at(end + 12), u32_at(end + 16));
    assert_eq!(cd_offset + cd_size, end);
    let mut entries = Vec::new();
    let mut at = cd_offset;
    for _ in 0..count {
        assert_eq!(u32_at(at), 0x0201_4b50);
        assert_eq!(u16_at(at + 10), 0, "stored");
        let crc = u32_at(at + 16);
        let (packed, size) = (u32_at(at + 20), u32_at(at + 24));
        assert_eq!(packed, size);
        let name_len = u16_at(at + 28);
        let extra = u16_at(at + 30) + u16_at(at + 32);
        let local = u32_at(at + 42);
        let name = String::from_utf8(raw[at + 46..at + 46 + name_len].to_vec()).unwrap();
        assert_eq!(u32_at(local), 0x0403_4b50);
        assert_eq!(u32_at(local + 14), crc, "local CRC");
        assert_eq!(u32_at(local + 22), size, "local size");
        let data_at = local + 30 + u16_at(local + 26) + u16_at(local + 28);
        let data = raw[data_at..data_at + size].to_vec();
        assert_eq!(crc32(&data) as usize, crc, "CRC of {name}");
        entries.push((name, data));
        at += 46 + name_len + extra;
    }
    entries
}

#[derive(Debug, Default)]
struct XmlElement {
    name: String,
    attributes: Vec<(String, String)>,
}
impl XmlElement {
    fn get(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Minimal well-formedness check: balanced tags, quoted attributes, only the
/// five predefined entities. Returns every start/empty element in order.
fn parse_xml(text: &str) -> Vec<XmlElement> {
    let mut elements = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut rest = text
        .strip_prefix("<?xml")
        .and_then(|s| s.split_once("?>"))
        .map(|(_, s)| s)
        .expect("xml declaration");
    let check_text = |s: &str| {
        assert!(!s.contains('<'));
        let mut parts = s.split('&');
        parts.next();
        for part in parts {
            assert!(
                ["amp;", "lt;", "gt;", "quot;", "apos;"]
                    .iter()
                    .any(|e| part.starts_with(e)),
                "bare & in {s:?}"
            );
        }
    };
    while let Some(open) = rest.find('<') {
        check_text(&rest[..open]);
        let close = rest[open..].find('>').expect("unclosed tag") + open;
        let tag = &rest[open + 1..close];
        rest = &rest[close + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(stack.pop().as_deref(), Some(name.trim()), "balanced tags");
            continue;
        }
        let empty = tag.ends_with('/');
        let body = tag.trim_end_matches('/');
        let (name, mut attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let mut element = XmlElement {
            name: name.to_owned(),
            ..XmlElement::default()
        };
        loop {
            attrs = attrs.trim_start();
            if attrs.is_empty() {
                break;
            }
            let (key, after) = attrs.split_once("=\"").expect("quoted attribute");
            let (value, after) = after.split_once('"').expect("closing quote");
            check_text(value);
            assert!(
                element.get(key.trim()).is_none(),
                "duplicate attribute {key}"
            );
            element
                .attributes
                .push((key.trim().to_owned(), value.to_owned()));
            attrs = after;
        }
        if !empty {
            stack.push(element.name.clone());
        }
        elements.push(element);
    }
    check_text(rest);
    assert!(stack.is_empty(), "unclosed elements {stack:?}");
    elements
}

/// Parses the 3MF package and returns the triangles of each build item in order.
fn parse_3mf(raw: &[u8]) -> Vec<Vec<Tri>> {
    let entries = unzip(raw);
    let names: Vec<_> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
    );
    for (_, data) in &entries[..2] {
        parse_xml(std::str::from_utf8(data).unwrap());
    }
    let elements = parse_xml(std::str::from_utf8(&entries[2].1).unwrap());
    assert_eq!(elements[0].name, "model");
    assert_eq!(elements[0].get("unit"), Some("millimeter"));
    let mut ids = HashSet::new();
    let mut materials: HashMap<String, usize> = HashMap::new();
    let mut objects: HashMap<String, Vec<Tri>> = HashMap::new();
    let mut items = Vec::new();
    let mut current: Option<(String, Vec<[f64; 3]>)> = None;
    let mut bases = 0usize;
    let mut base_group: Option<String> = None;
    for e in &elements {
        match e.name.as_str() {
            "basematerials" => {
                let id = e.get("id").unwrap().to_owned();
                assert!(ids.insert(id.clone()), "duplicate resource id {id}");
                base_group = Some(id);
                bases = 0;
            }
            "base" => {
                bases += 1;
                materials.insert(base_group.clone().unwrap(), bases);
            }
            "object" => {
                let id = e.get("id").unwrap().to_owned();
                assert!(ids.insert(id.clone()), "duplicate resource id {id}");
                assert_eq!(e.get("type"), Some("model"));
                if let Some(pid) = e.get("pid") {
                    let count = materials[pid];
                    let index: usize = e.get("pindex").unwrap().parse().unwrap();
                    assert!(index < count, "pindex in range");
                }
                objects.insert(id.clone(), Vec::new());
                current = Some((id, Vec::new()));
            }
            "vertex" => {
                let p = ["x", "y", "z"].map(|k| e.get(k).unwrap().parse::<f64>().unwrap());
                current.as_mut().unwrap().1.push(p);
            }
            "triangle" => {
                let (id, vertices) = current.as_ref().unwrap();
                let tri = ["v1", "v2", "v3"].map(|k| {
                    let i: usize = e.get(k).unwrap().parse().unwrap();
                    assert!(i < vertices.len(), "3MF index {i} in range");
                    vertices[i]
                });
                objects.get_mut(id).unwrap().push(tri);
            }
            "item" => items.push(e.get("objectid").unwrap().to_owned()),
            _ => {}
        }
    }
    assert!(!items.is_empty());
    items
        .iter()
        .map(|id| {
            objects
                .get(id)
                .expect("build item refers to object")
                .clone()
        })
        .collect()
}

fn bodies() -> Vec<Mesh> {
    vec![
        torus(24, 12, [120.5, -7.25, 9.5]),
        tetra([-3.0, 4.0, 0.0]),
        torus(9, 7, [0.1, 0.2, 0.3]),
    ]
}

#[test]
fn binary_stl_round_trip_keeps_triangles_normals_and_units() {
    let dir = temp_dir("bin");
    let path = dir.0.join("a.stl");
    let bodies = bodies();
    let summary = write_bodies(OutputFormat::StlBinary, &path, &bodies, false).unwrap();
    let source = source_triangles(&bodies);
    assert_eq!(summary.triangles, source.len());
    let (header, facets) = parse_binary_stl(&fs::read(&path).unwrap());
    assert!(header.contains("millimeters"));
    assert_eq!(facets.len(), source.len());
    for (k, ((normal, tri), expected)) in facets.iter().zip(&source).enumerate() {
        assert_eq!(*tri, expected.map(f32_point), "facet {k} vertices");
        assert_normal(*normal, *tri, &format!("binary facet {k}"));
    }
}

#[test]
fn ascii_stl_round_trip_keeps_triangles_normals_and_units() {
    let dir = temp_dir("ascii");
    let path = dir.0.join("a.stl");
    let bodies = bodies();
    write_bodies(OutputFormat::StlAscii, &path, &bodies, false).unwrap();
    let source = source_triangles(&bodies);
    let facets = parse_ascii_stl(&fs::read_to_string(&path).unwrap());
    assert_eq!(facets.len(), source.len());
    for (k, ((normal, tri), expected)) in facets.iter().zip(&source).enumerate() {
        // Text keeps the full binary64 value; a float32 reader rounds identically.
        assert_eq!(tri, expected, "facet {k} vertices");
        assert_eq!(tri.map(f32_point), expected.map(f32_point));
        assert_normal(*normal, *tri, &format!("ascii facet {k}"));
        // Normals must also agree with what a float32 reader reconstructs.
        assert_normal(
            normal.map(|v| f64::from(v as f32)),
            tri.map(f32_point),
            "f32",
        );
    }
}

#[test]
fn obj_round_trip_offsets_indices_across_bodies() {
    let dir = temp_dir("obj");
    let path = dir.0.join("a.obj");
    let bodies = bodies();
    write_bodies(OutputFormat::Obj, &path, &bodies, false).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("# Units: millimeters"));
    let (objects, triangles) = parse_obj(&text);
    assert_eq!(objects, ["NODES_1", "NODES_2", "NODES_3"]);
    assert_eq!(triangles, source_triangles(&bodies));
}

#[test]
fn threemf_round_trip_is_valid_xml_with_unique_ids_and_local_indices() {
    let bodies = bodies();
    for colored in [false, true] {
        let dir = temp_dir("3mf");
        let path = dir.0.join("a.3mf");
        write_bodies_colored(OutputFormat::ThreeMf, &path, &bodies, false, colored).unwrap();
        let raw = fs::read(&path).unwrap();
        let items = parse_3mf(&raw);
        assert_eq!(items.len(), bodies.len());
        for (item, body) in items.iter().zip(&bodies) {
            assert_eq!(*item, source_triangles(std::slice::from_ref(body)));
        }
        // The in-memory encoder is byte-identical to the file writer.
        let encoded = if colored {
            encode_3mf_colored(&bodies)
        } else {
            encode_3mf(&bodies)
        }
        .unwrap();
        assert_eq!(encoded, raw);
    }
}

#[test]
fn split_files_each_round_trip() {
    let bodies = bodies();
    for format in [
        OutputFormat::StlBinary,
        OutputFormat::StlAscii,
        OutputFormat::Obj,
        OutputFormat::ThreeMf,
    ] {
        let dir = temp_dir("split");
        let path = dir.0.join(format!("p.{}", format.extension()));
        let summary = write_bodies(format, &path, &bodies, true).unwrap();
        assert_eq!(summary.files.len(), bodies.len());
        for (file, body) in summary.files.iter().zip(&bodies) {
            let expected = source_triangles(std::slice::from_ref(body));
            let raw = fs::read(file).unwrap();
            let got: Vec<Tri> = match format {
                OutputFormat::StlBinary => {
                    parse_binary_stl(&raw).1.into_iter().map(|f| f.1).collect()
                }
                OutputFormat::StlAscii => parse_ascii_stl(std::str::from_utf8(&raw).unwrap())
                    .into_iter()
                    .map(|f| f.1)
                    .collect(),
                OutputFormat::Obj => parse_obj(std::str::from_utf8(&raw).unwrap()).1,
                _ => parse_3mf(&raw).remove(0),
            };
            if format == OutputFormat::StlBinary {
                assert_eq!(
                    got,
                    expected
                        .iter()
                        .map(|t| t.map(f32_point))
                        .collect::<Vec<_>>()
                );
            } else {
                assert_eq!(got, expected, "{format:?}");
            }
        }
    }
}

#[test]
fn degenerate_triangles_are_refused_without_writing_by_every_format() {
    let mut bad = tetra([0.0; 3]);
    // Zero-area face (two identical corners) in an otherwise valid body.
    bad.triangles.push([0, 0, 1]);
    let mut sliver = tetra([0.0; 3]);
    // Collinear corners.
    sliver.vertices.push([5.0, 0.0, 0.0]);
    sliver.triangles.push([0, 4, 1]);
    for body in [bad, sliver] {
        for format in [
            OutputFormat::StlBinary,
            OutputFormat::StlAscii,
            OutputFormat::Obj,
            OutputFormat::ThreeMf,
            OutputFormat::Ply,
        ] {
            let dir = temp_dir("degenerate");
            let path = dir.0.join(format!("d.{}", format.extension()));
            let result = write_bodies(format, &path, std::slice::from_ref(&body), false);
            assert!(result.is_err(), "{format:?} accepted a zero-area face");
            assert!(!path.exists(), "{format:?} left a file behind");
            assert_eq!(
                fs::read_dir(&dir.0).unwrap().count(),
                0,
                "{format:?} staging"
            );
        }
    }
}

#[test]
fn coordinates_are_not_rescaled_by_writers() {
    // A 10 mm tetrahedron must stay 10 mm in every format (no metre/inch scaling).
    let body = tetra([0.0; 3]);
    let raw = encode_3mf(std::slice::from_ref(&body)).unwrap();
    let tris = parse_3mf(&raw).remove(0);
    let max = tris
        .iter()
        .flatten()
        .flatten()
        .fold(0.0f64, |m, &v| m.max(v));
    assert_eq!(max, 10.0);
}

/// Process high-water mark (Linux only); informational, never asserted.
fn peak_rss_kb() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Measures the large-mesh writers. Run explicitly:
/// `cargo test --lib roundtrip_tests::large -- --nocapture`.
#[test]
fn large_mesh_exports_stream_and_round_trip() {
    let triangles: usize = std::env::var("NODES_EXPORT_BENCH_TRIANGLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40_000);
    // One graph mesh is limited to 500k triangles (`model::MAX_TRIANGLES`),
    // so a large export is several bodies, as from a multi-output graph.
    let m = 250usize;
    let parts = triangles.div_ceil(250_000).max(1);
    let n = (triangles / parts / (2 * m)).max(3);
    let bodies: Vec<Mesh> = (0..parts)
        .map(|k| torus(n, m, [10.0 + 100.0 * k as f64, 20.0, 30.0]))
        .collect();
    let expected = source_triangles(&bodies[..1]);
    // `NODES_EXPORT_BENCH_FORMAT=3mf` measures one writer alone, so the peak
    // RSS line is that writer's own high-water mark.
    let only = std::env::var("NODES_EXPORT_BENCH_FORMAT").ok();
    let before_mb = peak_rss_kb().map_or(-1.0, |kb| kb as f64 / 1024.0);
    eprintln!("source meshes built, process peak RSS {before_mb:.0} MiB");
    for format in [
        OutputFormat::StlBinary,
        OutputFormat::StlAscii,
        OutputFormat::Obj,
        OutputFormat::ThreeMf,
    ] {
        if only.as_deref().is_some_and(|f| f != format.extension()) {
            continue;
        }
        let dir = temp_dir("large");
        let path = dir.0.join(format!("big.{}", format.extension()));
        let start = std::time::Instant::now();
        let summary = write_bodies(format, &path, &bodies, false).unwrap();
        let elapsed = start.elapsed();
        let peak_mb = peak_rss_kb().map_or(-1.0, |kb| kb as f64 / 1024.0);
        let size = fs::metadata(&path).unwrap().len();
        eprintln!(
            "{format:?}: {} triangles, {:.1} MB, {:.3} s, process peak RSS {peak_mb:.0} MiB",
            summary.triangles,
            size as f64 / 1.0e6,
            elapsed.as_secs_f64()
        );
        if format == OutputFormat::ThreeMf {
            let items = parse_3mf(&fs::read(&path).unwrap());
            assert_eq!(items.len(), bodies.len());
            assert_eq!(items[0].len(), expected.len());
            assert_eq!(items[0][expected.len() / 2], expected[expected.len() / 2]);
        }
    }
}

#[test]
fn ascii_stl_refuses_faces_that_collapse_at_float32_like_binary() {
    // Valid in binary64 (distinct, non-collinear corners), but at x = 65536 the
    // float32 spacing is ~0.0078 mm, so every STL reader sees a zero-area face.
    let x = 65536.0;
    let body = Mesh {
        vertices: vec![[x, 0.0, 0.0], [x + 1.0e-3, 0.0, 0.0], [x, 1.0, 0.0]],
        triangles: vec![[0, 1, 2]],
    };
    for format in [OutputFormat::StlBinary, OutputFormat::StlAscii] {
        let dir = temp_dir("f32");
        let path = dir.0.join("t.stl");
        let result = write_bodies(format, &path, std::slice::from_ref(&body), false);
        assert!(
            result.is_err(),
            "{format:?} wrote a face that collapses at float32"
        );
        assert!(!path.exists());
    }
}

#[test]
fn threemf_refuses_closed_bodies_whose_faces_collapse_at_float32() {
    // A closed, outward tetrahedron that is valid in binary64 (positive
    // volume, no zero-area face), but whose first two corners share one
    // float32 value at x = 65536. Slicers (lib3mf, PrusaSlicer, Bambu Studio)
    // store 3MF vertices as float32, so two faces become zero-area there.
    let mut body = tetra([65536.0, 0.0, 0.0]);
    body.vertices[1] = [65536.0 + 1.0e-3, 0.0, 0.0];
    assert_eq!(body.vertices[0][0] as f32, body.vertices[1][0] as f32);
    let dir = temp_dir("3mf-f32");
    let path = dir.0.join("t.3mf");
    let result = write_bodies(
        OutputFormat::ThreeMf,
        &path,
        std::slice::from_ref(&body),
        false,
    );
    assert!(result.is_err(), "3MF wrote faces that collapse at float32");
    assert!(!path.exists());
    assert!(encode_3mf(std::slice::from_ref(&body)).is_err());
    // The same body moved back near the origin is exported unchanged.
    let mut near = body.clone();
    for p in &mut near.vertices {
        p[0] -= 65536.0;
    }
    assert!(encode_3mf(std::slice::from_ref(&near)).is_ok());
}
