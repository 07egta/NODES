//! Cross-format physical-size contract, not a per-codec conformance suite.
use nodes::export_3dm::encode_meshes;
use nodes::import::{parse_3dm, parse_3mf, parse_obj, parse_stl, place};
use nodes::kernel_bridge as kb;
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies, zip_stored};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

const SIZE: [f64; 3] = [200.0, 300.0, 500.0];
const MM_MIN: [f64; 3] = [-100.0, -150.0, 0.0];
const MM_MAX: [f64; 3] = [100.0, 150.0, 500.0];
const UNITS: [(&str, f64, &str, &str); 3] = [
    ("millimeter", 1.0, ".MILLI.", ",2,2HMM,"),
    ("centimeter", 10.0, ".CENTI.", ",10,2HCM,"),
    ("meter", 1000.0, "$", ",6,1HM,"),
];
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;

fn go() -> bool {
    false
}

fn raw_box(mm_per_unit: f64) -> Mesh {
    let [x, y, z] = [100.0, 150.0, 500.0].map(|v| v / mm_per_unit);
    Mesh {
        vertices: vec![
            [-x, -y, 0.0],
            [x, -y, 0.0],
            [x, y, 0.0],
            [-x, y, 0.0],
            [-x, -y, z],
            [x, -y, z],
            [x, y, z],
            [-x, y, z],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }
}

fn bounds(points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    assert!(!points.is_empty());
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for p in points {
        for (lo, (hi, v)) in low.iter_mut().zip(high.iter_mut().zip(p)) {
            assert!(v.is_finite());
            *lo = lo.min(*v);
            *hi = hi.max(*v);
        }
    }
    (low, high)
}

fn near(label: &str, actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "{label}: {actual} != {expected} (tolerance {tolerance})"
    );
}

fn check_bounds(label: &str, low: [f64; 3], high: [f64; 3], mm_per_unit: f64, tolerance: f64) {
    for (axis, (lo, hi)) in low.into_iter().zip(high).enumerate() {
        let a = MM_MIN[axis];
        let b = MM_MAX[axis];
        near(label, lo, a / mm_per_unit, tolerance);
        near(label, hi, b / mm_per_unit, tolerance);
        near(label, hi - lo, (b - a) / mm_per_unit, 2.0 * tolerance);
    }
    eprintln!("{label}: min={low:?}, max={high:?}");
}

fn check_mesh(label: &str, mesh: &Mesh, mm_per_unit: f64, tolerance: f64) {
    assert_eq!(mesh.vertices.len(), 8, "{label}");
    assert_eq!(mesh.triangles.len(), 12, "{label}");
    let (low, high) = bounds(&mesh.vertices);
    check_bounds(label, low, high, mm_per_unit, tolerance);
}

// XML authored from explicit source coordinates; zip_stored is only the container.
fn package(mesh: &Mesh, unit: Option<&str>) -> Vec<u8> {
    let mut xml =
        String::from(r#"<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02""#);
    if let Some(unit) = unit {
        write!(xml, r#" unit="{unit}""#).unwrap();
    }
    xml.push_str("><resources><object id=\"1\" type=\"model\"><mesh><vertices>");
    for [x, y, z] in &mesh.vertices {
        write!(xml, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#).unwrap();
    }
    xml.push_str("</vertices><triangles>");
    for [a, b, c] in &mesh.triangles {
        write!(xml, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#).unwrap();
    }
    xml.push_str(
        r#"</triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#,
    );
    zip_stored(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        ("3D/3dmodel.model", xml.as_bytes()),
    ])
    .unwrap()
}

#[test]
fn declared_3mf_units_produce_the_same_physical_box() {
    for (unit, scale) in [
        ("millimeter", 1.0),
        ("centimeter", 10.0),
        ("meter", 1000.0),
        ("inch", 25.4),
        ("foot", 304.8),
        ("micron", 0.001),
    ] {
        let mesh = parse_3mf(&package(&raw_box(scale), Some(unit)), &go).unwrap();
        check_mesh(unit, &mesh, 1.0, 1e-7);
    }
    let default = parse_3mf(&package(&raw_box(1.0), None), &go).unwrap();
    check_mesh("3MF omitted unit (default mm)", &default, 1.0, 1e-7);
    assert!(parse_3mf(&package(&raw_box(1.0), Some("unknown")), &go).is_err());
}

fn obj(mesh: &Mesh, label: &str) -> String {
    let mut text = format!("# units: {label}\n");
    for [x, y, z] in &mesh.vertices {
        writeln!(text, "v {x} {y} {z}").unwrap();
    }
    for [a, b, c] in &mesh.triangles {
        writeln!(text, "f {} {} {}", a + 1, b + 1, c + 1).unwrap();
    }
    text
}

fn ascii_stl(mesh: &Mesh, label: &str) -> String {
    let mut text = format!("solid units_{label}\n");
    for t in &mesh.triangles {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for &i in t {
            let [x, y, z] = mesh.vertices[i as usize];
            writeln!(text, "vertex {x} {y} {z}").unwrap();
        }
        text.push_str("endloop\nendfacet\n");
    }
    writeln!(text, "endsolid units_{label}").unwrap();
    text
}

fn binary_stl(mesh: &Mesh, label: &str) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    let name = format!("units: {label}");
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    bytes.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    for t in &mesh.triangles {
        bytes.extend_from_slice(&[0; 12]);
        for &i in t {
            for v in mesh.vertices[i as usize] {
                bytes.extend_from_slice(&(v as f32).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0; 2]);
    }
    bytes
}

#[test]
fn unitless_formats_keep_raw_numbers_until_explicit_scaling() {
    for (unit, scale, _, _) in UNITS {
        let raw = raw_box(scale);
        let cases = [
            (
                "OBJ",
                parse_obj(obj(&raw, unit).as_bytes(), &go).unwrap(),
                1e-9,
            ),
            (
                "ASCII STL",
                parse_stl(ascii_stl(&raw, unit).as_bytes(), &go).unwrap(),
                1e-9,
            ),
            (
                "binary STL",
                parse_stl(&binary_stl(&raw, unit), &go).unwrap(),
                1e-5 / scale.max(1.0) + 1e-8,
            ),
        ];
        for (format, mut mesh, tolerance) in cases {
            let label = format!("{format}/{unit}");
            check_mesh(&label, &mesh, scale, tolerance);
            place(&mut mesh, scale, false, false).unwrap();
            check_mesh(&label, &mesh, 1.0, 1e-4);
        }
    }
}

fn iges_globals(text: &str) -> String {
    text.lines()
        .filter(|line| line.as_bytes().get(72) == Some(&b'G'))
        .map(|line| line[..72].trim_end())
        .collect()
}

// Reflow the Global section and update its record count, leaving D/P bytes intact.
// The fixture writer has short ASCII Hollerith strings, so trimming record padding
// cannot remove any part of a text parameter.
fn iges_with_unit(text: &str, unit_field: &str) -> String {
    let global = iges_globals(text);
    assert_eq!(global.matches(",2,2HMM,").count(), 1);
    let global = global.replace(",2,2HMM,", unit_field);
    assert!(global.is_ascii());
    let mut output = String::new();
    let mut count = 0;
    for line in text.lines() {
        assert_eq!(line.len(), 80);
        match line.as_bytes()[72] {
            b'G' if count == 0 => {
                for chunk in global.as_bytes().chunks(72) {
                    count += 1;
                    let field = std::str::from_utf8(chunk).unwrap();
                    writeln!(output, "{field:<72}G{count:>7}").unwrap();
                }
            }
            b'G' => {}
            b'T' => {
                assert!(count > 0);
                writeln!(output, "{}G{count:>7}{}", &line[..8], &line[16..]).unwrap();
            }
            _ => writeln!(output, "{line}").unwrap(),
        }
    }
    assert!(output.lines().all(|line| line.len() == 80));
    assert_eq!(iges_globals(&output), global);
    output
}

#[test]
fn cad_declared_units_agree_with_the_mesh_dimension_oracle() {
    for (unit, scale, step_prefix, iges_field) in UNITS {
        let [w, d, h] = SIZE.map(|v| v / scale);
        let body = kb::box_solid(w, d, h, &go).unwrap();
        let step = kb::step_export(&[&body], &go).unwrap();
        let marker = "SI_UNIT(.MILLI.,.METRE.)";
        assert_eq!(step.matches(marker).count(), 1);
        let step = step.replace(marker, &format!("SI_UNIT({step_prefix},.METRE.)"));
        let iges = kb::iges_export(&[&body], &go).unwrap();
        let iges = iges_with_unit(&iges, iges_field);
        let cases = [
            ("STEP", kb::step_import(&step, &go).unwrap()),
            ("IGES", kb::iges_import(&iges, &go).unwrap()),
        ];
        for (format, bodies) in cases {
            let label = format!("{format}/{unit}");
            assert_eq!(bodies.len(), 1, "{label}");
            assert!(bodies[0].is_closed(), "{label}");
            let m = solidcraft_kernel::measure(bodies[0].body()).unwrap();
            check_bounds(
                &label,
                [m.bbox.min.x, m.bbox.min.y, m.bbox.min.z],
                [m.bbox.max.x, m.bbox.max.y, m.bbox.max.z],
                1.0,
                1e-4,
            );
            near(&label, m.area, 620_000.0, 0.02);
            near(&label, m.volume, 30_000_000.0, 1.0);
        }
    }
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check_ply(bytes: &[u8]) {
    let marker = b"end_header\n";
    let start = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len();
    let header = std::str::from_utf8(&bytes[..start]).unwrap();
    assert!(header.contains("format binary_little_endian 1.0\n"));
    assert!(header.contains("comment NODES; units: millimeters\n"));
    assert!(header.contains("element vertex 8\n"));
    assert!(header.contains("element face 12\n"));
    assert!(header.contains("property double x\nproperty double y\nproperty double z\n"));
    assert_eq!(bytes.len(), start + 8 * 24 + 12 * 13);
    let points: Vec<[f64; 3]> = bytes[start..start + 8 * 24]
        .as_chunks::<24>()
        .0
        .iter()
        .map(|record| {
            std::array::from_fn(|i| {
                f64::from_le_bytes(record[i * 8..(i + 1) * 8].try_into().unwrap())
            })
        })
        .collect();
    let (low, high) = bounds(&points);
    check_bounds("PLY export (raw f64 mm)", low, high, 1.0, 1e-7);
}

#[test]
fn normalized_3mf_input_exports_to_other_formats_without_rescaling() {
    let path =
        std::env::temp_dir().join(format!("nodes-cross-format-units-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = TempDir(path);
    // Metre-labelled input is converted to mm once, before any writer sees it.
    let mesh = parse_3mf(&package(&raw_box(1000.0), Some("meter")), &go).unwrap();
    check_mesh("3MF metre source", &mesh, 1.0, 1e-7);
    for (format, name) in [
        (OutputFormat::StlBinary, "binary.stl"),
        (OutputFormat::StlAscii, "ascii.stl"),
        (OutputFormat::Obj, "box.obj"),
        (OutputFormat::ThreeMf, "box.3mf"),
        (OutputFormat::Ply, "box.ply"),
    ] {
        let path = dir.0.join(name);
        write_bodies(format, &path, std::slice::from_ref(&mesh), false).unwrap();
        let bytes = fs::read(&path).unwrap();
        let imported = match format {
            OutputFormat::StlBinary | OutputFormat::StlAscii => parse_stl(&bytes, &go).unwrap(),
            OutputFormat::Obj => parse_obj(&bytes, &go).unwrap(),
            OutputFormat::ThreeMf => {
                let marker = b"unit=\"millimeter\"";
                assert!(bytes.windows(marker.len()).any(|w| w == marker));
                parse_3mf(&bytes, &go).unwrap()
            }
            OutputFormat::Ply => {
                check_ply(&bytes);
                continue;
            }
        };
        check_mesh(name, &imported, 1.0, 1e-4);
    }
    let (bytes, warnings) = encode_meshes(&[mesh]).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let imported = parse_3dm(&bytes, &go).unwrap();
    check_mesh("3DM canonical-mm round trip", &imported, 1.0, 1e-7);
}
