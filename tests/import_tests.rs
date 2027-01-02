//! Mesh import (STL and OBJ) on small in-memory samples. Not compiled or run in the
//! session that wrote it; CI is the first check.
use nodes::import::{Format, format_of, parse_obj, parse_stl, place, read_file};
use nodes::model::{Mesh, NodeKind};
use std::collections::BTreeSet;
use std::path::Path;

type Tri = [[f32; 3]; 3];

fn no_cancel() -> bool {
    false
}

/// Unit cube on [0,1]^3 as 12 outward-facing triangles, each corner written out.
fn cube() -> Vec<Tri> {
    let p = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ];
    let faces: [[usize; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2], // bottom
        [4, 5, 6],
        [4, 6, 7], // top
        [0, 1, 5],
        [0, 5, 4], // front
        [3, 6, 2],
        [3, 7, 6], // back
        [0, 4, 7],
        [0, 7, 3], // left
        [1, 2, 6],
        [1, 6, 5], // right
    ];
    faces.iter().map(|f| [p[f[0]], p[f[1]], p[f[2]]]).collect()
}

fn binary_stl(tris: &[Tri], header: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out[..header.len()].copy_from_slice(header);
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for tri in tris {
        out.extend_from_slice(&[0u8; 12]);
        for point in tri {
            for value in point {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0u8; 2]);
    }
    out
}

fn ascii_stl(tris: &[Tri]) -> String {
    let mut text = String::from("solid cube\n");
    for tri in tris {
        text.push_str("  facet normal 0 0 0\n    outer loop\n");
        for point in tri {
            text.push_str(&format!(
                "      vertex {} {} {}\n",
                point[0], point[1], point[2]
            ));
        }
        text.push_str("    endloop\n  endfacet\n");
    }
    text.push_str("endsolid cube\n");
    text
}

/// Every triangle with three corners but no shared vertices, indexed as an OBJ file.
fn obj_text(tris: &[Tri]) -> String {
    let mut text = String::new();
    for tri in tris {
        for point in tri {
            text.push_str(&format!("v {} {} {}\n", point[0], point[1], point[2]));
        }
    }
    for i in 0..tris.len() {
        let b = 3 * i;
        text.push_str(&format!("f {} {} {}\n", b + 1, b + 2, b + 3));
    }
    text
}

/// Each undirected edge is used by exactly two triangles, once in each direction.
fn assert_closed(mesh: &Mesh) {
    let mut directed = BTreeSet::new();
    for t in &mesh.triangles {
        for k in 0..3 {
            directed.insert((t[k], t[(k + 1) % 3]));
        }
    }
    assert_eq!(
        directed.len(),
        mesh.triangles.len() * 3,
        "an edge runs twice in the same direction"
    );
    for &(a, b) in &directed {
        assert!(
            directed.contains(&(b, a)),
            "edge {a}-{b} has no opposite side"
        );
    }
}

#[test]
fn binary_stl_counts_triangles_and_welds_the_cube() {
    let mesh = parse_stl(&binary_stl(&cube(), b"binary cube"), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 12);
    assert_eq!(mesh.vertices.len(), 8);
    assert_closed(&mesh);
}

#[test]
fn binary_stl_accepts_short_trailing_padding_and_rejects_bad_tails() {
    let base = binary_stl(&cube(), b"binary cube");
    let expected = parse_stl(&base, &no_cancel).unwrap();
    for padding in 4..=16 {
        let mut padded = base.clone();
        padded.extend((0..padding).map(|i| (i as u8).wrapping_mul(37).wrapping_add(11)));
        assert_eq!(
            parse_stl(&padded, &no_cancel).unwrap(),
            expected,
            "padding {padding}"
        );
    }
    for padding in [1usize, 2, 3, 17, 64] {
        let mut padded = base.clone();
        padded.resize(base.len() + padding, 0);
        assert!(parse_stl(&padded, &no_cancel).is_err(), "padding {padding}");
    }
    for cut in [1usize, 4, 50] {
        assert!(
            parse_stl(&base[..base.len() - cut], &no_cancel).is_err(),
            "truncated {cut}"
        );
    }
}

#[test]
fn ascii_stl_counts_triangles_and_welds_the_cube() {
    let mesh = parse_stl(ascii_stl(&cube()).as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 12);
    assert_eq!(mesh.vertices.len(), 8);
    assert_closed(&mesh);
}

#[test]
fn binary_file_whose_header_starts_with_solid_is_still_binary() {
    let bytes = binary_stl(&cube(), b"solid but binary");
    let mesh = parse_stl(&bytes, &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 12);
    assert_closed(&mesh);
}

#[test]
fn obj_triangulates_polygons_and_ignores_normals_and_uvs() {
    let text = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 1\nvt 0 0\nf 1/1/1 2/2/1 3/3/1 4/4/1\n";
    let mesh = parse_obj(text.as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.vertices.len(), 4);
}

#[test]
fn obj_accepts_negative_indices() {
    let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n";
    let mesh = parse_obj(text.as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 1);
    assert_eq!(mesh.vertices.len(), 3);
}

#[test]
fn obj_cube_with_unshared_corners_is_welded_closed() {
    let mesh = parse_obj(obj_text(&cube()).as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 12);
    assert_eq!(mesh.vertices.len(), 8);
    assert_closed(&mesh);
}

#[test]
fn truncated_binary_is_rejected() {
    let bytes = binary_stl(&cube(), b"");
    assert!(parse_stl(&bytes[..bytes.len() - 10], &no_cancel).is_err());
}

#[test]
fn huge_count_header_without_matching_size_is_rejected() {
    let mut bytes = vec![0u8; 84];
    bytes[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(parse_stl(&bytes, &no_cancel).is_err());
}

#[test]
fn count_over_the_triangle_limit_is_rejected_before_parsing() {
    // 500,001 records: the size matches the header, so only the limit can reject it.
    let count: u32 = 500_001;
    let mut bytes = vec![0u8; 84 + 50 * count as usize];
    bytes[80..84].copy_from_slice(&count.to_le_bytes());
    assert!(parse_stl(&bytes, &no_cancel).is_err());
}

#[test]
fn garbage_bytes_are_rejected() {
    assert!(parse_stl(&[0xFF; 200], &no_cancel).is_err());
    assert!(parse_stl(b"hello", &no_cancel).is_err());
    assert!(parse_obj(&[0xFF, 0x00, b'v'], &no_cancel).is_err());
}

#[test]
fn nan_and_infinite_coordinates_are_rejected() {
    let mut bytes = binary_stl(&cube(), b"");
    bytes[84 + 12..84 + 16].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(parse_stl(&bytes, &no_cancel).is_err());

    let text = ascii_stl(&cube()).replacen("vertex 1 0 0", "vertex NaN 0 0", 1);
    assert!(text.contains("NaN"));
    assert!(parse_stl(text.as_bytes(), &no_cancel).is_err());

    let obj = "v inf 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    assert!(parse_obj(obj.as_bytes(), &no_cancel).is_err());
}

#[test]
fn ascii_stl_with_an_incomplete_facet_is_rejected() {
    let text = "solid x\n vertex 0 0 0\n vertex 1 0 0\nendsolid x\n";
    assert!(parse_stl(text.as_bytes(), &no_cancel).is_err());
}

#[test]
fn obj_index_out_of_range_or_zero_is_rejected() {
    let out_of_range = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 4\n";
    assert!(parse_obj(out_of_range.as_bytes(), &no_cancel).is_err());
    let zero = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 0 1 2\n";
    assert!(parse_obj(zero.as_bytes(), &no_cancel).is_err());
}

#[test]
fn place_scales_centres_and_puts_the_lowest_point_on_the_bed() {
    let mut mesh = parse_stl(&binary_stl(&cube(), b""), &no_cancel).unwrap();
    place(&mut mesh, 2.0, true, true).unwrap();
    // The unit cube scaled by 2 spans [0,2]^3. Centring X and Y gives [-1,1]; the bed sets Z to [0,2].
    let range = |axis: usize| {
        mesh.vertices
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[axis]), hi.max(p[axis]))
            })
    };
    assert_eq!(range(0), (-1.0, 1.0));
    assert_eq!(range(1), (-1.0, 1.0));
    assert_eq!(range(2), (0.0, 2.0));
}

#[test]
fn place_rejects_a_zero_scale() {
    let mut mesh = parse_stl(&binary_stl(&cube(), b""), &no_cancel).unwrap();
    assert!(place(&mut mesh, 0.0, false, false).is_err());
}

#[test]
fn file_kind_comes_from_the_extension() {
    assert_eq!(format_of(Path::new("part.STL")), Some(Format::Stl));
    assert_eq!(format_of(Path::new("part.obj")), Some(Format::Obj));
    assert_eq!(format_of(Path::new("part.3MF")), Some(Format::ThreeMf));
    assert_eq!(format_of(Path::new("work.morph")), None);
}

#[test]
fn empty_and_missing_paths_are_japanese_errors() {
    assert!(read_file("", &no_cancel).is_err());
    assert!(read_file("/nonexistent-morphlet-test/none.stl", &no_cancel).is_err());
}

#[test]
fn import_node_keeps_its_serde_name_and_is_listed() {
    assert_eq!(
        serde_json::to_string(&NodeKind::ImportMesh).unwrap(),
        "\"import_mesh\""
    );
    assert!(NodeKind::all().contains(&NodeKind::ImportMesh));
}

#[test]
fn ascii_stl_rejects_vertices_spanning_facets() {
    let text = "solid x\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 0 1 0\nendloop\nendfacet\nendsolid x\n";
    assert!(parse_stl(text.as_bytes(), &no_cancel).is_err());
}

#[test]
fn ascii_stl_rejects_missing_endsolid() {
    let text = ascii_stl(&cube());
    let truncated = text.strip_suffix("endsolid cube\n").unwrap();
    assert!(parse_stl(truncated.as_bytes(), &no_cancel).is_err());
}

#[test]
fn obj_accepts_inline_comments_on_faces() {
    let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3 # triangle\n";
    let mesh = parse_obj(text.as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 1);
}

#[test]
fn ascii_stl_allows_bom_whitespace_and_multiple_solids() {
    let part = ascii_stl(&cube());
    let shifted: Vec<Tri> = cube()
        .into_iter()
        .map(|tri| {
            tri.map(|mut p| {
                p[0] += 3.;
                p
            })
        })
        .collect();
    let source = format!("\u{feff}\n  {part}{}", ascii_stl(&shifted));
    let mesh = parse_stl(source.as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 24);
    assert_eq!(mesh.vertices.len(), 16);
    assert_closed(&mesh);
}

#[test]
fn ascii_stl_rejects_six_vertices_in_one_facet_and_trailing_geometry() {
    let one = ascii_stl(&cube()[..1]);
    let bad = one.replacen(
        "    endloop",
        "      vertex 0 0 2\n      vertex 1 0 2\n      vertex 0 1 2\n    endloop",
        1,
    );
    assert!(parse_stl(bad.as_bytes(), &no_cancel).is_err());
    let trailing = format!("{one}vertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\n");
    assert!(parse_stl(trailing.as_bytes(), &no_cancel).is_err());
}

#[test]
fn reads_and_triangulates_the_opennurbs_v7_mesh_example() {
    use nodes::import::parse_3dm;

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/opennurbs/v7_my_mesh.3dm"
    );
    assert_eq!(format_of(Path::new("MODEL.3DM")), Some(Format::Rhino3dm));
    let mesh = read_file(path, &no_cancel).unwrap();
    // The public example pyramid has four triangle sides and one quad base.
    // The base corners are duplicated in the source to carry different normals.
    assert_eq!(mesh.vertices.len(), 9);
    assert_eq!(mesh.triangles.len(), 6);
    assert!(mesh.vertices.contains(&[1.0, 1.5, 5.0]));
    for triangle in &mesh.triangles {
        assert!(
            triangle
                .iter()
                .all(|&index| (index as usize) < mesh.vertices.len())
        );
    }

    let bytes = include_bytes!("fixtures/opennurbs/v7_my_mesh.3dm");
    assert!(parse_3dm(b"not a mesh", &no_cancel).is_err());
    assert!(parse_3dm(bytes, &|| true).is_err());
}

#[test]
fn obj_accepts_a_leading_byte_order_mark() {
    let text = "\u{feff}v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mesh = parse_obj(text.as_bytes(), &no_cancel).unwrap();
    assert_eq!(mesh.triangles.len(), 1);
    assert_eq!(mesh.vertices.len(), 3);
}

#[test]
fn direct_import_apis_honor_cancellation_before_parsing() {
    let obj = parse_obj(b"", &|| true).unwrap_err();
    let stl = parse_stl(b"", &|| true).unwrap_err();
    assert_eq!(obj, stl, "both report the same cancellation message");
    assert_ne!(
        obj,
        parse_obj(b"", &no_cancel).unwrap_err(),
        "cancellation is reported before the (different) empty-input error"
    );
}

const VERTICES: &str = "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 1 1 0\nv 0 2 0\n";

#[test]
fn wrapped_concave_face_retains_the_same_winding_vertices_and_triangles() {
    let plain = format!("{VERTICES}f -5 -4 -3 -2 -1\n");
    let wrapped = format!("{VERTICES}f -5 -4 \\\n -3 -2 \\\n -1 # end of face\n");
    let expected = parse_obj(plain.as_bytes(), &|| false).unwrap();
    let actual = parse_obj(wrapped.as_bytes(), &|| false).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.vertices.len(), 5);
    assert_eq!(actual.triangles.len(), 3);
    let area: f64 = actual
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| actual.vertices[i as usize]);
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.
        })
        .sum();
    assert_eq!(area, 3.);
}

#[test]
fn wrapped_vertex_and_face_preserve_windows_crlf_and_comments() {
    let plain = format!("{VERTICES}f 1 2 3 4 5\n");
    let wrapped = "\u{feff}v 0 0 0 # note ending in \\\r\nv 2 \\\r\n0 0\r\nv 2 2 0\r\nv 1 1 0\r\nv 0 2 0\r\nf 1 2 3 \\   \r\n4 5\r\n";
    assert_eq!(
        parse_obj(wrapped.as_bytes(), &|| false).unwrap(),
        parse_obj(plain.as_bytes(), &|| false).unwrap()
    );
}

#[test]
fn unfinished_continued_statement_is_not_partially_imported() {
    let input = format!("{VERTICES}f 1 2 3\nf 1 3 5 \\");
    assert!(
        parse_obj(input.as_bytes(), &|| false)
            .unwrap_err()
            .contains("7 行目")
    );
}

#[test]
fn unsupported_continued_records_are_skipped_as_one_record() {
    let plain = format!("{VERTICES}f 1 2 3 4 5\n");
    let wrapped = format!("g multi-word \\\nf 9 9 9\n{plain}");
    assert_eq!(
        parse_obj(wrapped.as_bytes(), &|| false).unwrap(),
        parse_obj(plain.as_bytes(), &|| false).unwrap()
    );
}

#[test]
fn cancelled_while_reading_continued_records() {
    let input = format!(
        "g skipped \\\n{}end\n{VERTICES}f 1 2 3\n",
        "more \\\n".repeat(5000)
    );
    let calls = std::cell::Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    let error = parse_obj(input.as_bytes(), &stop).unwrap_err();
    assert!(error.contains("停止"));
    assert_eq!(calls.get(), 3);
}

/// Regression tests moved from binary_stl_degenerate_facets.rs.
mod binary_stl_degenerate_facets {
    use nodes::{import::parse_stl, mesh_fabrication::signed_volume};

    fn write_binary_fixture(faces: &[[[f32; 3]; 3]]) -> Vec<u8> {
        let mut data = vec![0; 80];
        data.extend_from_slice(&(faces.len() as u32).to_le_bytes());
        for triangle in faces {
            data.extend_from_slice(&[0; 12]); // STL normals are not used by the importer.
            for value in triangle.iter().flatten() {
                data.extend_from_slice(&value.to_le_bytes());
            }
            data.extend_from_slice(&[0; 2]);
        }
        data
    }

    #[test]
    fn binary_stl_degenerate_facets_cannot_change_remaining_geometry() {
        let (a, b, c, d) = (
            [0.0, 0.0, 0.0],
            [1.0, 4e-7, 0.0],
            [2.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
        );
        let genuine = [[a, b, c], [a, d, b], [b, d, c], [c, d, a]];
        // This collinear facet's midpoint quantizes into the bin containing b.
        let ignored = [a, [1.0, 0.0, 0.0], c];
        let load =
            |facets: &[[[f32; 3]; 3]]| parse_stl(&write_binary_fixture(facets), &|| false).unwrap();
        let control = load(&genuine);
        assert_eq!(control.triangles.len(), 4);
        assert!((signed_volume(&control, &|| false).unwrap() - 4e-7 / 3.0).abs() < 1e-14);
        let prefix = [[ignored].as_slice(), &genuine].concat();
        let suffix = [genuine.as_slice(), &[ignored]].concat();
        for altered in [prefix, suffix] {
            let loaded = load(&altered);
            assert_eq!(loaded.vertices, control.vertices);
            assert_eq!(loaded.triangles, control.triangles);
        }
    }
}

#[cfg(test)]
mod obj_legacy_faces {
    use nodes::import::parse_obj;
    use nodes::mesh_fabrication::{audit, signed_volume};

    const MIXED: &str = concat!(
        "# two tetrahedra\n",
        "o Modern\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n",
        "f 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n",
        "o Legacy\nv 10 0 0\nv 11 0 0\nv 10 1 0\nv 10 0 1\n",
        "fo 5 7 6\nfo -4 -3 -1\nfo 5 8 \\\n 7\nfo -3 -2 -1\n",
    );

    #[test]
    fn mixed_modern_and_legacy_faces_do_not_silently_drop_a_model() {
        let model = parse_obj(MIXED.as_bytes(), &|| false).unwrap();
        let canonical = parse_obj(MIXED.replace("\nfo ", "\nf ").as_bytes(), &|| false).unwrap();
        assert_eq!(model.vertices.len(), 8);
        assert_eq!(model.triangles.len(), 8);
        assert_eq!(model.vertices, canonical.vertices);
        assert_eq!(model.triangles, canonical.triangles);
        assert!(audit(&model, &|| false).unwrap().closed_oriented());
        assert!((signed_volume(&model, &|| false).unwrap() - 1.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn invalid_legacy_face_fails_under_the_same_index_and_polygon_checks() {
        for invalid in ["0 2 3", "1 2 99", "1 1 2"] {
            let result = parse_obj(format!("{MIXED}fo {invalid}\n").as_bytes(), &|| false);
            assert!(
                result.is_err(),
                "invalid legacy face {invalid} dropped instead of rejected"
            );
        }
    }

    #[test]
    fn unrelated_point_line_material_statements_remain_ignored() {
        let mesh = parse_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\no triangle\nusemtl dark\np 1\nl 1 2\nf 1 2 3\n",
            &|| false,
        )
        .unwrap();
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.triangles.len(), 1);
    }
}

/// Regression tests moved from ascii_stl_line_endings.rs.
mod ascii_stl_line_endings {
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
}

// Regression: separately declared ASCII STL solids are not welded together when they touch.
mod ascii_stl_solid_scope {
    use nodes::import::parse_stl;
    use nodes::mesh_fabrication::{audit, signed_volume, split_islands};

    type Triangle = [[f64; 3]; 3];

    fn tetra(sign: f64) -> [Triangle; 4] {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., sign, 0.], [0., 0., sign]];
        [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]].map(|face| face.map(|i| vertices[i]))
    }

    fn solid(name: &str, triangles: &[Triangle]) -> String {
        use std::fmt::Write;
        let mut out = format!("solid {name}\r\n");
        for face in triangles {
            out.push_str("  facet normal 0 0 0\r\n    outer loop\r\n");
            for &[x, y, z] in face {
                writeln!(&mut out, "      vertex {x} {y} {z}\r").unwrap();
            }
            out.push_str("    endloop\r\n  endfacet\r\n");
        }
        write!(&mut out, "endsolid {name}\r\n").unwrap();
        out
    }

    fn pair(name_a: &str, name_b: &str) -> String {
        format!(
            "{}{}",
            solid(name_a, &tetra(1.)),
            solid(name_b, &tetra(-1.))
        )
    }

    #[test]
    fn ascii_stl_touching_solid_blocks_keep_their_own_topology() {
        for (a, b) in [("upper", "lower"), ("part", "part"), ("", "")] {
            let text = format!("\u{feff}{}", pair(a, b));
            let mesh = parse_stl(text.as_bytes(), &|| false).unwrap();
            assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (8, 8));
            assert!(audit(&mesh, &|| false).unwrap().closed_oriented());
            let islands = split_islands(&mesh, &|| false).unwrap();
            assert_eq!(islands.len(), 2);
            for island in islands {
                assert_eq!((island.vertices.len(), island.triangles.len()), (4, 4));
                assert!(audit(&island, &|| false).unwrap().closed_oriented());
                assert!((signed_volume(&island, &|| false).unwrap() - 1. / 6.).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn one_ascii_solid_and_binary_keep_existing_position_welding() {
        let both = [tetra(1.), tetra(-1.)].concat();
        let ascii = solid("combined", &both);
        let mut binary = vec![0u8; 80];
        binary.extend_from_slice(&(both.len() as u32).to_le_bytes());
        for triangle in &both {
            binary.extend_from_slice(&[0u8; 12]);
            for corner in triangle {
                for coordinate in corner {
                    binary.extend_from_slice(&(*coordinate as f32).to_le_bytes());
                }
            }
            binary.extend_from_slice(&[0u8; 2]);
        }
        for file in [ascii.as_bytes(), &binary] {
            let mesh = parse_stl(file, &|| false).unwrap();
            assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (6, 8));
            assert_eq!(audit(&mesh, &|| false).unwrap().non_manifold_edges, 1);
        }
    }

    #[test]
    fn empty_blocks_and_second_block_failure_do_not_change_atomic_import() {
        let one = solid("first", &tetra(1.));
        let empty = solid("empty", &[]);
        let text = format!("{empty}{one}{empty}");
        assert_eq!(
            parse_stl(text.as_bytes(), &|| false).unwrap(),
            parse_stl(one.as_bytes(), &|| false).unwrap()
        );
        let cropped = format!("{one}solid second\nfacet normal 0 0 1\n");
        assert!(parse_stl(cropped.as_bytes(), &|| false).is_err());
        assert!(parse_stl(text.as_bytes(), &|| true).is_err());
    }
}

// OBJ named-body round-trip regressions (PR 471)
mod obj_named_bodies_regressions {
    use nodes::import::parse_obj;
    use nodes::mesh_fabrication::{audit, split_islands};
    use nodes::model::{Mesh, Tree, Value};
    use nodes::persistence::export_obj;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodes-obj-named-bodies-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tetra(sign: f64) -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., sign, 0.], [0., 0., sign]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }

    fn export_fixture() -> String {
        let tmp = Dir::new();
        let path = tmp.0.join("edge-touching.obj");
        let tree = Tree {
            branches: BTreeMap::from([(
                vec![0],
                vec![
                    Value::Mesh(tetra(1.).into()),
                    Value::Mesh(tetra(-1.).into()),
                ],
            )]),
        };
        export_obj(&path, &[tree]).unwrap();
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn obj_round_trip_preserves_separate_named_bodies_touching_at_an_edge() {
        let text = export_fixture();
        assert_eq!(
            text.lines().filter(|line| line.starts_with("o ")).count(),
            2
        );
        let input = parse_obj(text.as_bytes(), &|| false).unwrap();
        assert_eq!((input.vertices.len(), input.triangles.len()), (8, 8));
        let summary = audit(&input, &|| false).unwrap();
        assert_eq!((summary.non_manifold_edges, summary.boundary_edges), (0, 0));
        let bodies = split_islands(&input, &|| false).unwrap();
        assert_eq!(bodies.len(), 2);
        for body in bodies {
            assert_eq!((body.vertices.len(), body.triangles.len()), (4, 4));
        }
    }

    #[test]
    fn explicit_global_indices_can_still_join_faces_from_different_obj_objects() {
        let text = export_fixture()
            .replace("f 5 7 6", "f 1 7 2")
            .replace("f 5 6 8", "f 1 2 8")
            .replace("f 5 8 7", "f 1 8 7")
            .replace("f 6 7 8", "f 2 7 8");
        let input = parse_obj(text.as_bytes(), &|| false).unwrap();
        assert_eq!((input.vertices.len(), input.triangles.len()), (6, 8));
        assert_eq!(audit(&input, &|| false).unwrap().non_manifold_edges, 1);
        assert_eq!(split_islands(&input, &|| false).unwrap().len(), 1);
    }

    #[test]
    fn obj_without_named_objects_retains_legacy_weld_behavior() {
        let text = export_fixture()
            .lines()
            .filter(|line| !line.starts_with("o "))
            .collect::<Vec<_>>()
            .join("\n");
        let input = parse_obj(text.as_bytes(), &|| false).unwrap();
        assert_eq!(input.vertices.len(), 6);
        assert_eq!(audit(&input, &|| false).unwrap().non_manifold_edges, 1);
    }
}

mod external_references {
    use nodes::external_references::{
        MAX_REFERENCE_DEPTH, ReferenceError, ReferenceGeometry, ReferenceId, ReferenceMode,
        ReferenceSnapshot, ReferenceState, ReferenceStore,
    };
    use nodes::model::Mesh;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
    const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    const UPDATED: &str = "v 0 0 0\nv 123 0 0\nv 0 1 0\nf 1 2 3\n";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            loop {
                let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
                let dir =
                    std::env::temp_dir().join(format!("nodes-xref-{}-{id}", std::process::id()));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(fs::canonicalize(dir).unwrap()),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => panic!("{error}"),
                }
            }
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        fn write(&self, relative: &str, data: impl AsRef<[u8]>) {
            let path = self.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }

        fn store(&self) -> ReferenceStore {
            ReferenceStore::new(self.path("host.morph")).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn attach(store: &mut ReferenceStore, path: &str) -> ReferenceId {
        store
            .attach(None, PathBuf::from(path), ReferenceMode::Mesh)
            .unwrap()
    }

    fn last_good(store: &ReferenceStore, id: ReferenceId) -> Arc<ReferenceSnapshot> {
        Arc::clone(store.get(id).unwrap().last_good().unwrap())
    }

    fn mesh(snapshot: &ReferenceSnapshot) -> &Mesh {
        match snapshot.geometry() {
            ReferenceGeometry::Mesh(mesh) => mesh,
            ReferenceGeometry::Breps(_) => panic!("expected mesh"),
        }
    }

    #[test]
    fn relative_reload_preserves_old_preview_and_independent_local_edits() {
        let dir = Scratch::new();
        dir.write("parts/part.obj", TRIANGLE);
        let mut store = dir.store();
        let id = attach(&mut store, "parts/part.obj");
        assert_eq!(store.get(id).unwrap().path(), Path::new("parts/part.obj"));
        assert_eq!(store.poll(id).unwrap(), ReferenceState::Unloaded);
        store.reload(id, &|| false).unwrap();
        let before = last_good(&store, id);
        assert_eq!(before.source(), dir.path("parts/part.obj"));
        assert!(mesh(&before).vertices.contains(&[1., 0., 0.]));

        let mut local = mesh(&before).clone();
        local.vertices[0] = [5., 6., 7.];
        dir.write("parts/part.obj", UPDATED);
        assert_eq!(store.poll(id).unwrap(), ReferenceState::Changed);
        assert!(store.get(id).unwrap().current().is_none());
        assert!(Arc::ptr_eq(&before, &last_good(&store, id)));

        store.reload(id, &|| false).unwrap();
        let after = last_good(&store, id);
        assert!(!Arc::ptr_eq(&before, &after));
        assert!(mesh(&after).vertices.contains(&[123., 0., 0.]));
        assert!(mesh(&before).vertices.contains(&[1., 0., 0.]));
        assert_eq!(local.vertices[0], [5., 6., 7.]);
        assert_eq!(store.poll(id).unwrap(), ReferenceState::Current);
        assert_eq!(
            fs::read(dir.path("parts/part.obj")).unwrap(),
            UPDATED.as_bytes()
        );
    }

    #[test]
    fn missing_then_restored_and_bad_reload_keep_last_good_snapshot() {
        let dir = Scratch::new();
        let mut store = dir.store();
        let id = attach(&mut store, "part.obj");
        assert!(matches!(
            store.poll(id).unwrap(),
            ReferenceState::Failed(ReferenceError::Missing(_))
        ));
        assert!(store.get(id).unwrap().last_good().is_none());

        dir.write("part.obj", TRIANGLE);
        assert_eq!(store.poll(id).unwrap(), ReferenceState::Unloaded);
        store.reload(id, &|| false).unwrap();
        let before = last_good(&store, id);
        fs::remove_file(dir.path("part.obj")).unwrap();
        assert!(matches!(
            store.reload(id, &|| false),
            Err(ReferenceError::Missing(_))
        ));
        assert!(store.get(id).unwrap().current().is_none());
        assert!(Arc::ptr_eq(&before, &last_good(&store, id)));

        dir.write("part.obj", "v broken\nf 1 2 3\n");
        assert!(matches!(
            store.reload(id, &|| false),
            Err(ReferenceError::Load(_))
        ));
        assert!(Arc::ptr_eq(&before, &last_good(&store, id)));
        assert!(store.get(id).unwrap().last_reload_error().is_some());

        dir.write("part.obj", UPDATED);
        store.reload(id, &|| false).unwrap();
        assert!(store.get(id).unwrap().last_reload_error().is_none());
        assert!(
            mesh(&last_good(&store, id))
                .vertices
                .contains(&[123., 0., 0.])
        );
    }

    #[test]
    fn cancelled_and_concurrently_modified_reload_never_publish_a_candidate() {
        let dir = Scratch::new();
        dir.write("part.obj", TRIANGLE);
        let mut store = dir.store();
        let id = attach(&mut store, "part.obj");
        store.reload(id, &|| false).unwrap();
        let before = last_good(&store, id);
        assert_eq!(store.reload(id, &|| true), Err(ReferenceError::Cancelled));
        assert!(Arc::ptr_eq(&before, &last_good(&store, id)));
        assert!(store.get(id).unwrap().current().is_none());

        // The first call is before probing; the second is at the importer's
        // first bounded read. Change the byte count without relying on mtime.
        let calls = std::cell::Cell::new(0);
        let change_during_read = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                dir.write("part.obj", UPDATED);
            }
            false
        };
        assert_eq!(
            store.reload(id, &change_during_read),
            Err(ReferenceError::ChangedDuringRead)
        );
        assert!(Arc::ptr_eq(&before, &last_good(&store, id)));
        store.reload(id, &|| false).unwrap();
        assert!(
            mesh(&last_good(&store, id))
                .vertices
                .contains(&[123., 0., 0.])
        );
    }

    #[test]
    fn nested_relative_links_detect_cycles_and_follow_relocated_parent() {
        let dir = Scratch::new();
        dir.write("a/parent.obj", TRIANGLE);
        dir.write("a/child.obj", TRIANGLE);
        dir.write("b/parent.obj", TRIANGLE);
        dir.write("b/child.obj", UPDATED);
        let mut store = dir.store();
        let parent = attach(&mut store, "a/parent.obj");
        let child = store
            .attach(Some(parent), "child.obj".into(), ReferenceMode::Mesh)
            .unwrap();
        store.reload(child, &|| false).unwrap();
        let old_child = last_good(&store, child);
        assert_eq!(old_child.source(), dir.path("a/child.obj"));

        for path in ["parent.obj", "../host.morph", "./parent.obj"] {
            assert!(matches!(
                store.attach(Some(parent), path.into(), ReferenceMode::Mesh),
                Err(ReferenceError::Cycle(_))
            ));
        }
        assert!(matches!(
            store.attach(Some(child), "parent.obj".into(), ReferenceMode::Mesh),
            Err(ReferenceError::Cycle(_))
        ));
        assert_eq!(store.detach(parent), Err(ReferenceError::HasChildren));
        store.relink(parent, "b/parent.obj".into()).unwrap();
        assert_eq!(store.get(child).unwrap().state(), &ReferenceState::Changed);
        assert!(Arc::ptr_eq(&old_child, &last_good(&store, child)));
        store.reload(child, &|| false).unwrap();
        assert_eq!(last_good(&store, child).source(), dir.path("b/child.obj"));
        assert!(
            mesh(&last_good(&store, child))
                .vertices
                .contains(&[123., 0., 0.])
        );
        store.detach(child).unwrap();
        store.detach(parent).unwrap();
        assert_eq!(store.iter().count(), 0);
    }

    #[test]
    fn parent_relink_rejects_descendant_cycle_without_mutating_snapshots() {
        let dir = Scratch::new();
        dir.write("a/parent.obj", TRIANGLE);
        dir.write("a/child.obj", TRIANGLE);
        dir.write("b/child.obj", UPDATED);
        let mut store = dir.store();
        let parent = attach(&mut store, "a/parent.obj");
        let child = store
            .attach(Some(parent), "child.obj".into(), ReferenceMode::Mesh)
            .unwrap();
        store.reload(parent, &|| false).unwrap();
        store.reload(child, &|| false).unwrap();
        let before_parent = last_good(&store, parent);
        let before_child = last_good(&store, child);
        assert!(matches!(
            store.relink(parent, "b/child.obj".into()),
            Err(ReferenceError::Cycle(_))
        ));
        assert_eq!(store.get(parent).unwrap().path(), Path::new("a/parent.obj"));
        assert_eq!(store.get(child).unwrap().state(), &ReferenceState::Current);
        assert!(Arc::ptr_eq(&before_parent, &last_good(&store, parent)));
        assert!(Arc::ptr_eq(&before_child, &last_good(&store, child)));
    }

    #[test]
    fn host_rebase_rejects_cycle_and_retains_original_resolution() {
        let dir = Scratch::new();
        dir.write("old/part.obj", TRIANGLE);
        let mut store = ReferenceStore::new(dir.path("old/host.morph")).unwrap();
        let id = store
            .attach(None, dir.path("old/part.obj"), ReferenceMode::Mesh)
            .unwrap();
        store.reload(id, &|| false).unwrap();
        let before = last_good(&store, id);
        assert!(matches!(
            store.rebase_host(dir.path("old/part.obj")),
            Err(ReferenceError::Cycle(_))
        ));
        assert_eq!(store.poll(id).unwrap(), ReferenceState::Current);
        assert!(Arc::ptr_eq(&before, &last_good(&store, id)));
    }

    #[test]
    fn rebasing_host_keeps_relative_link_text_and_detects_new_source() {
        let dir = Scratch::new();
        dir.write("old/part.obj", TRIANGLE);
        dir.write("new/part.obj", UPDATED);
        let mut store = ReferenceStore::new(dir.path("old/host.morph")).unwrap();
        let relative = attach(&mut store, "part.obj");
        let absolute = store
            .attach(None, dir.path("old/part.obj"), ReferenceMode::Mesh)
            .unwrap();
        store.reload(relative, &|| false).unwrap();
        store.reload(absolute, &|| false).unwrap();
        store.rebase_host(dir.path("new/host.morph")).unwrap();
        assert_eq!(
            store.get(relative).unwrap().state(),
            &ReferenceState::Changed
        );
        assert_eq!(
            store.get(absolute).unwrap().state(),
            &ReferenceState::Current
        );
        assert_eq!(store.get(relative).unwrap().path(), Path::new("part.obj"));
        store.reload(relative, &|| false).unwrap();
        assert_eq!(
            last_good(&store, relative).source(),
            dir.path("new/part.obj")
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_aliases_cannot_hide_a_cycle_and_retargeting_is_detected() {
        use std::os::unix::fs::symlink;

        let dir = Scratch::new();
        dir.write("a.obj", TRIANGLE);
        dir.write("b.obj", UPDATED);
        symlink(dir.path("a.obj"), dir.path("alias.obj")).unwrap();
        let mut store = dir.store();
        let id = attach(&mut store, "alias.obj");
        store.reload(id, &|| false).unwrap();
        assert!(matches!(
            store.attach(Some(id), "a.obj".into(), ReferenceMode::Mesh),
            Err(ReferenceError::Cycle(_))
        ));
        fs::remove_file(dir.path("alias.obj")).unwrap();
        symlink(dir.path("b.obj"), dir.path("alias.obj")).unwrap();
        assert_eq!(store.poll(id).unwrap(), ReferenceState::Changed);
        store.reload(id, &|| false).unwrap();
        assert_eq!(last_good(&store, id).source(), dir.path("b.obj"));
    }

    #[test]
    fn declaration_manifest_round_trip_is_lazy_and_portable() {
        let dir = Scratch::new();
        dir.write("old/parent.obj", TRIANGLE);
        dir.write("old/child.obj", UPDATED);
        let mut store = ReferenceStore::new(dir.path("old/host.morph")).unwrap();
        let parent = attach(&mut store, "parent.obj");
        let child = store
            .attach(Some(parent), "child.obj".into(), ReferenceMode::Mesh)
            .unwrap();
        store.reload(child, &|| false).unwrap();
        let removed = attach(&mut store, "unused.obj");
        store.detach(removed).unwrap();
        let bytes = store.manifest_json().unwrap();
        fs::rename(dir.path("old"), dir.path("moved")).unwrap();
        fs::remove_file(dir.path("moved/child.obj")).unwrap();
        let mut restored =
            ReferenceStore::from_manifest(dir.path("moved/host.morph"), &bytes).unwrap();
        assert_eq!(restored.manifest_json().unwrap(), bytes);
        assert_eq!(restored.get(child).unwrap().parent(), Some(parent));
        assert_eq!(restored.get(child).unwrap().mode(), ReferenceMode::Mesh);
        assert_eq!(
            restored.get(child).unwrap().state(),
            &ReferenceState::Unloaded
        );
        assert!(restored.get(child).unwrap().last_good().is_none());
        assert!(matches!(
            restored.reload(child, &|| false),
            Err(ReferenceError::Missing(_))
        ));
        dir.write("moved/child.obj", UPDATED);
        restored.reload(child, &|| false).unwrap();
        assert_eq!(
            last_good(&restored, child).source(),
            dir.path("moved/child.obj")
        );
        assert_ne!(attach(&mut restored, "unused.obj"), removed);
    }

    #[test]
    fn manifest_rejects_invalid_parent_graph_without_opening_sources() {
        let dir = Scratch::new();
        let host = dir.path("host.morph");
        let mut store = dir.store();
        let parent = attach(&mut store, "parent.obj");
        store
            .attach(Some(parent), "child.obj".into(), ReferenceMode::Mesh)
            .unwrap();
        let original = store.manifest_json().unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
        for (field, value) in [
            ("parent", serde_json::json!(2)),
            ("parent", serde_json::json!(99)),
            ("id", serde_json::json!(2)),
            ("id", serde_json::json!(0)),
        ] {
            let mut broken = manifest.clone();
            broken["links"][0][field] = value;
            let bytes = serde_json::to_vec(&broken).unwrap();
            assert!(ReferenceStore::from_manifest(host.clone(), &bytes).is_err());
        }
        let mut future = manifest;
        future["version"] = serde_json::json!(2);
        assert!(
            ReferenceStore::from_manifest(host, &serde_json::to_vec(&future).unwrap()).is_err()
        );
        assert_eq!(store.manifest_json().unwrap(), original);
    }

    #[test]
    fn reference_depth_is_bounded_even_for_missing_sources() {
        let dir = Scratch::new();
        let mut store = dir.store();
        let mut parent = None;
        for i in 0..MAX_REFERENCE_DEPTH {
            let path = format!("{i}.obj");
            parent = Some(
                store
                    .attach(parent, path.into(), ReferenceMode::Mesh)
                    .unwrap(),
            );
        }
        assert_eq!(
            store.attach(parent, "too-deep.obj".into(), ReferenceMode::Mesh),
            Err(ReferenceError::TooDeep)
        );
    }

    #[test]
    fn explicit_exact_mode_does_not_downgrade_mesh_only_3dm() {
        let dir = Scratch::new();
        dir.write(
            "mesh.3dm",
            include_bytes!("fixtures/opennurbs/v7_my_mesh.3dm"),
        );
        let mut store = dir.store();
        let mesh_id = attach(&mut store, "mesh.3dm");
        let exact_id = store
            .attach(None, "mesh.3dm".into(), ReferenceMode::ExactBrep)
            .unwrap();
        store.reload(mesh_id, &|| false).unwrap();
        assert!(matches!(
            last_good(&store, mesh_id).geometry(),
            ReferenceGeometry::Mesh(_)
        ));
        assert!(matches!(
            store.reload(exact_id, &|| false),
            Err(ReferenceError::Load(_))
        ));
        assert!(store.get(exact_id).unwrap().last_good().is_none());
    }

    #[test]
    fn existing_step_import_produces_a_read_only_exact_snapshot() {
        let dir = Scratch::new();
        dir.write(
            "sheet.step",
            include_bytes!("fixtures/step/open-square.step"),
        );
        let mut store = dir.store();
        let id = store
            .attach(None, "sheet.step".into(), ReferenceMode::ExactBrep)
            .unwrap();
        store.reload(id, &|| false).unwrap();
        let snapshot = last_good(&store, id);
        let ReferenceGeometry::Breps(bodies) = snapshot.geometry() else {
            panic!("exact STEP reference was converted to a mesh");
        };
        assert_eq!(bodies.len(), 1);
        assert!(!bodies[0].preview().triangles.is_empty());
    }
}
