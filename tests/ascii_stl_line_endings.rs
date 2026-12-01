use nodes::{import::parse_stl, mesh_fabrication::signed_volume};

fn tetrahedron_records() -> Vec<String> {
    let mut records = vec!["solid name with spaces".to_string()];
    let points = [[0, 0, 0], [2, 0, 0], [0, 3, 0], [0, 0, 4]];
    for triangle in [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
        records.extend(["facet normal 0 0 0".into(), "outer loop".into()]);
        for i in triangle {
            let [x, y, z] = points[i];
            records.push(format!("vertex {x} {y} {z}"));
        }
        records.extend(["endloop".into(), "endfacet".into()]);
    }
    records.push("endsolid name with spaces".into());
    records
}

#[test]
fn ascii_stl_keeps_geometry_across_record_endings() {
    let records = tetrahedron_records();
    let lf = records.join("\n");
    let crlf = records.join("\r\n");
    let cr = records.join("\r");
    let endings = ["\r", "\n", "\r\n"];
    let mixed: String = records
        .iter()
        .enumerate()
        .map(|(i, line)| format!("{line}{}", endings[i % endings.len()]))
        .collect();
    let bom_cr = format!("\u{feff}{cr}");
    let control = parse_stl(lf.as_bytes(), &|| false).unwrap();
    assert_eq!(control.triangles.len(), 4);
    for variant in [crlf, cr, mixed, bom_cr] {
        let loaded = parse_stl(variant.as_bytes(), &|| false).unwrap();
        assert_eq!(loaded.vertices, control.vertices);
        assert_eq!(loaded.triangles, control.triangles);
        assert!((signed_volume(&loaded, &|| false).unwrap() - 4.0).abs() < 1e-12);
    }
}

#[test]
fn ascii_stl_mixed_records_keep_line_numbers_and_structural_validation() {
    const BAD: &[u8] = b"solid test\r\r\nfacet normal 0 0 1\router loop\r\nwrong 0 0 0\r";
    assert!(parse_stl(BAD, &|| false).unwrap_err().contains("5 行目"));
    let mut records = tetrahedron_records();
    records.pop();
    assert!(parse_stl(records.join("\r").as_bytes(), &|| false).is_err());
}
