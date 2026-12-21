//! Cross-format length-unit contract. All expectations are independent analytic dimensions.
//! No codec, unit conversion API, shared fixtures or dependencies are modified.
//!
//! 3MF Core specification, model/ST_Unit:
//! https://github.com/3MFConsortium/spec_core/blob/master/3MF%20Core%20Specification.md
//! STEP ISO 10303-41 units schema; IGES 5.3 Global parameters 13–15.
//! STL, OBJ, PLY and XYZ do not have a standard length-unit field in these routes.

use nodes::{export_3dm, import, kernel_bridge as kb, model::Mesh, point_cloud, stl_export};
use std::fmt::Write as _;

const LOW: [f64; 3] = [-10., -15., 0.];
const HIGH: [f64; 3] = [10., 15., 40.];

fn go() -> bool {
    false
}

fn close(label: &str, actual: f64, expected: f64) {
    let tolerance = 1e-6 * expected.abs().max(1.);
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "{label}: {actual} != {expected} (tol {tolerance})"
    );
}

fn box_mesh(raw_scale: f64) -> Mesh {
    let [x0, y0, z0] = LOW;
    let [x1, y1, z1] = HIGH;
    let vertices = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ]
    .map(|p| p.map(|v| v * raw_scale))
    .to_vec();
    Mesh {
        vertices,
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

fn assert_bounds(label: &str, points: &[[f64; 3]], scale: f64) {
    assert!(!points.is_empty(), "{label}: no vertices");
    for axis in 0..3 {
        assert!(points.iter().all(|p| p[axis].is_finite()));
        let lo = points.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
        let hi = points
            .iter()
            .map(|p| p[axis])
            .fold(f64::NEG_INFINITY, f64::max);
        close(label, lo, LOW[axis] * scale);
        close(label, hi, HIGH[axis] * scale);
        close(label, hi - lo, (HIGH[axis] - LOW[axis]) * scale);
    }
}

// Hand-authored XML and independent dimensions; zip_stored only packages the bytes.
fn three_mf(unit: Option<&str>, raw_scale: f64) -> Vec<u8> {
    let mesh = box_mesh(raw_scale);
    let attribute = unit.map_or(String::new(), |u| format!(" unit=\"{u}\""));
    let mut xml = format!(
        "<model xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\"{attribute}>\
         <resources><object id=\"1\" type=\"model\"><mesh><vertices>"
    );
    for [x, y, z] in mesh.vertices {
        write!(&mut xml, "<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>").unwrap();
    }
    xml.push_str("</vertices><triangles>");
    for [a, b, c] in mesh.triangles {
        write!(&mut xml, "<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"/>").unwrap();
    }
    xml.push_str(
        "</triangles></mesh></object></resources><build><item objectid=\"1\"/></build></model>",
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Target="/3D/3dmodel.model" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
    stl_export::zip_stored(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", xml.as_bytes()),
    ])
    .unwrap()
}

#[test]
fn declared_3mf_units_distinguish_raw_numbers_from_physical_size() {
    // Exact length factors, not obtained from the implementation under test.
    for (unit, factor) in [
        (Some("micron"), 0.001),
        (Some("millimeter"), 1.),
        (Some("centimeter"), 10.),
        (Some("meter"), 1000.),
        (Some("inch"), 25.4),
        (Some("foot"), 304.8),
        (None, 1.),
    ] {
        let label = unit.unwrap_or("3MF default mm");
        let same_numbers = import::parse_3mf(&three_mf(unit, 1.), &go).unwrap();
        assert_bounds(label, &same_numbers.vertices, factor);
        let same_size = import::parse_3mf(&three_mf(unit, 1. / factor), &go).unwrap();
        assert_bounds(label, &same_size.vertices, 1.);
        assert_eq!(same_size.vertices.len(), 8, "{label}");
        assert_eq!(same_size.triangles.len(), 12, "{label}");
    }
    assert!(import::parse_3mf(&three_mf(Some("centimetre"), 1.), &go).is_err());
}

fn normal(mesh: &Mesh, t: [u32; 3]) -> [f32; 3] {
    let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
    let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = n.iter().map(|x| x * x).sum::<f64>().sqrt();
    n.map(|x| (x / length) as f32)
}

fn ascii_stl(mesh: &Mesh, hint: &str) -> String {
    let mut s = format!("solid {hint}\n");
    for &t in &mesh.triangles {
        let [x, y, z] = normal(mesh, t);
        writeln!(&mut s, "facet normal {x} {y} {z}\nouter loop").unwrap();
        for i in t {
            let [x, y, z] = mesh.vertices[i as usize];
            writeln!(&mut s, "vertex {x} {y} {z}").unwrap();
        }
        s.push_str("endloop\nendfacet\n");
    }
    writeln!(&mut s, "endsolid {hint}").unwrap();
    s
}

fn binary_stl(mesh: &Mesh, hint: &str) -> Vec<u8> {
    let mut b = vec![0; 80];
    b[..hint.len()].copy_from_slice(hint.as_bytes());
    b.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    for &t in &mesh.triangles {
        for n in normal(mesh, t) {
            b.extend_from_slice(&n.to_le_bytes());
        }
        for i in t {
            for x in mesh.vertices[i as usize] {
                b.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        b.extend_from_slice(&0u16.to_le_bytes());
    }
    b
}

fn obj(mesh: &Mesh, hint: &str) -> String {
    let mut s = format!("# {hint}\n");
    for &[x, y, z] in &mesh.vertices {
        writeln!(&mut s, "v {x} {y} {z}").unwrap();
    }
    for &[a, b, c] in &mesh.triangles {
        writeln!(&mut s, "f {} {} {}", a + 1, b + 1, c + 1).unwrap();
    }
    s
}

#[test]
fn unitless_inputs_preserve_raw_coordinates_even_with_informal_hints() {
    // A comment or an STL name/header is not an interoperable unit declaration.
    // The same physical part written numerically in cm or m must remain smaller
    // until the caller explicitly supplies its scale.
    for (hint, factor) in [("units: mm", 1.), ("units: cm", 10.), ("units: m", 1000.)] {
        let source = box_mesh(1. / factor);
        let ascii = ascii_stl(&source, hint);
        let binary = binary_stl(&source, hint);
        let obj = obj(&source, hint);
        let mut xyz = format!("# {hint}\n");
        for [x, y, z] in &source.vertices {
            writeln!(&mut xyz, "{x} {y} {z}").unwrap();
        }
        for (label, mut mesh) in [
            (
                "ASCII STL",
                import::parse_stl(ascii.as_bytes(), &go).unwrap(),
            ),
            ("binary STL", import::parse_stl(&binary, &go).unwrap()),
            ("OBJ", import::parse_obj(obj.as_bytes(), &go).unwrap()),
        ] {
            assert_bounds(label, &mesh.vertices, 1. / factor);
            // Existing explicit mesh placement API: scale once, no repositioning.
            import::place(&mut mesh, factor, false, false).unwrap();
            assert_bounds(label, &mesh.vertices, 1.);
        }
        let points = point_cloud::parse_xyz(xyz.as_bytes(), &go).unwrap();
        assert_eq!(points.len(), 8);
        assert_bounds("XYZ (caller units)", &points, 1. / factor);
    }
}

#[test]
fn canonical_mm_exports_agree_with_independent_geometry() {
    let mesh = box_mesh(1.);
    let package = stl_export::encode_3mf(std::slice::from_ref(&mesh)).unwrap();
    let marker = b"unit=\"millimeter\"";
    assert!(package.windows(marker.len()).any(|w| w == marker));
    let read = import::parse_3mf(&package, &go).unwrap();
    assert_bounds("3MF mm export", &read.vertices, 1.);

    // Native Rhino mesh writer/reader, currently exporting archive 70 in mm.
    // This is an internal round trip, not an external non-mm Rhino oracle.
    let (archive, warnings) = export_3dm::encode_meshes(std::slice::from_ref(&mesh)).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let read = import::parse_3dm(&archive, &go).unwrap();
    assert_bounds("3DM mm round trip", &read.vertices, 1.);

    // PLY is export-only here. Independently read the documented binary
    // vertex records; the NODES mm comment is not a PLY unit field.
    let ply = stl_export::encode_ply(&[mesh], false).unwrap();
    let marker = b"end_header\n";
    let end = ply.windows(marker.len()).position(|w| w == marker).unwrap() + marker.len();
    let header = std::str::from_utf8(&ply[..end]).unwrap();
    assert!(header.contains("format binary_little_endian 1.0\n"));
    assert!(header.contains("comment NODES; units: millimeters\n"));
    assert!(header.contains("element vertex 8\n"));
    assert!(header.contains("property double x\nproperty double y\nproperty double z\n"));
    assert!(header.contains("element face 12\n"));
    assert_eq!(ply.len() - end, 8 * 24 + 12 * 13);
    let points: Vec<[f64; 3]> = ply[end..end + 8 * 24]
        .as_chunks::<24>()
        .0
        .iter()
        .map(|p| {
            std::array::from_fn(|i| f64::from_le_bytes(p[i * 8..i * 8 + 8].try_into().unwrap()))
        })
        .collect();
    assert_bounds("PLY mm export", &points, 1.);
}

// Replace the IGES Global section, leaving every Directory/Parameter record
// intact. Update Global and Terminate record counts; all records remain 80 bytes.
// Pattern follows the existing cad_exchange_regressions global-section fixture.
fn iges_unit(source: &str, flag: &str, name: &str) -> String {
    let fields = [
        "1H,",
        "1H;",
        "4HQAIO",
        "8Hunit.igs",
        "4HQAIO",
        "4HQAIO",
        "32",
        "38",
        "6",
        "308",
        "15",
        "4HQAIO",
        "1.",
        flag,
        name,
        "1",
        "1.",
        "15H20261209.000000",
        "1.E-6",
        "40.",
        "",
        "",
        "11",
        "0",
        "15H20261209.000000",
    ];
    let global = fields.join(",") + ";";
    let mut out = String::new();
    let mut records = 0;
    for line in source.lines() {
        assert_eq!(line.len(), 80);
        match line.as_bytes()[72] {
            b'S' => {
                writeln!(&mut out, "{line}").unwrap();
                for (i, chunk) in global.as_bytes().chunks(72).enumerate() {
                    let text = std::str::from_utf8(chunk).unwrap();
                    records = i + 1;
                    writeln!(&mut out, "{text:<72}G{records:>7}").unwrap();
                }
            }
            b'G' => {}
            b'T' => {
                let counts = format!("{}G{records:>7}{}", &line[..8], &line[16..32]);
                writeln!(&mut out, "{counts:<72}T{:>7}", 1).unwrap();
            }
            _ => writeln!(&mut out, "{line}").unwrap(),
        }
    }
    assert!(records > 0);
    assert!(out.lines().all(|line| line.len() == 80));
    out
}

fn assert_cad_box(label: &str, imported: solidcraft_kernel::StepImport, factor: f64) {
    assert!(
        imported.warnings.is_empty(),
        "{label}: {:?}",
        imported.warnings
    );
    assert_eq!(imported.bodies.len(), 1, "{label}");
    assert!(imported.bodies[0].closed, "{label}");
    let m = solidcraft_kernel::measure(&imported.bodies[0].body).unwrap();
    let a = m.bbox.min;
    let b = m.bbox.max;
    assert_bounds(label, &[[a.x, a.y, a.z], [b.x, b.y, b.z]], factor);
    close(label, m.area, 5200. * factor.powi(2));
    close(label, m.volume, 24000. * factor.powi(3));
}

#[test]
fn same_numbers_in_step_iges_and_3mf_have_the_same_physical_dimensions() {
    let body = kb::box_solid(20., 30., 40., &go).unwrap();
    let step = kb::step_export(&[&body], &go).unwrap();
    let iges = kb::iges_export(&[&body], &go).unwrap();
    let mm = "SI_UNIT(.MILLI.,.METRE.)";
    assert!(step.contains(mm));
    for (unit, factor, si, flag, name) in [
        ("millimeter", 1., mm, "2", "2HMM"),
        ("centimeter", 10., "SI_UNIT(.CENTI.,.METRE.)", "10", "2HCM"),
        ("meter", 1000., "SI_UNIT($,.METRE.)", "6", "1HM"),
    ] {
        let step_input = step.replace(mm, si);
        let iges_input = iges_unit(&iges, flag, name);
        assert_cad_box(
            &format!("STEP {unit}"),
            kb::step_import_document(&step_input, &go).unwrap(),
            factor,
        );
        assert_cad_box(
            &format!("IGES {unit}"),
            kb::iges_import_document(&iges_input, &go).unwrap(),
            factor,
        );
        let mesh = import::parse_3mf(&three_mf(Some(unit), 1.), &go).unwrap();
        assert_bounds(&format!("3MF {unit}"), &mesh.vertices, factor);
    }
    // Also qualify the unmodified native IGES writer's default unit.
    assert_cad_box(
        "IGES native mm",
        kb::iges_import_document(&iges, &go).unwrap(),
        1.,
    );
}
