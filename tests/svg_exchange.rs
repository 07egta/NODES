//! Public-spec geometry fixtures and independent coordinate oracles.
use nodes::svg_io::{Command, Geometry, SvgDocument, encode_svg, parse_svg};

fn roundtrip(source: &str) -> SvgDocument {
    let document = parse_svg(source.as_bytes(), &|| false).unwrap();
    let output = encode_svg(&document, &|| false).unwrap();
    let restored = parse_svg(output.as_bytes(), &|| false).unwrap();
    assert_eq!(restored, document);
    assert_eq!(encode_svg(&restored, &|| false).unwrap(), output);
    restored
}

#[test]
fn w3c_triangle01_geometry() {
    // Adapted geometry from W3C SVG 2 section 9.3.1, triangle01:
    // https://www.w3.org/TR/SVG2/paths.html#PathDataGeneralInformation
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4cm" height="4cm" viewBox="0 0 400 400"><title>Triangle</title><desc>Three vertices on a 40 mm page</desc><rect x="1" y="1" width="398" height="398" fill="none" stroke="blue"/><path d="M100 100 L300 100 L200 300 z" fill="red" stroke="blue" stroke-width="3"/></svg>"#;
    let doc = roundtrip(source);
    let curves = doc.curves_mm(&|| false).unwrap();
    assert_eq!(curves.len(), 2);
    let triangle = &curves[1].subpaths[0];
    assert!(triangle.closed);
    assert_eq!(triangle.spans.len(), 3);
    let expected = [[10., 30.], [30., 30.], [20., 10.], [10., 30.]];
    for (index, span) in triangle.spans.iter().enumerate() {
        assert_eq!(span.degree(), 1);
        let p = span.control_points();
        for (a, b) in p[0][..2].iter().zip(expected[index]) {
            assert!((a - b).abs() < 1e-10);
        }
        for (a, b) in p[1][..2].iter().zip(expected[index + 1]) {
            assert!((a - b).abs() < 1e-10);
        }
    }
}

#[test]
fn w3c_compact_path_grammar_oracles() {
    // SVG 2 section 9.3.9 illustrates greedy numeric tokens.
    // https://www.w3.org/TR/SVG2/paths.html#PathDataBNF
    let d = nodes::svg_io::parse_path("M100-200L0.6.5", &|| false).unwrap();
    assert_eq!(d, [Command::Move([100., -200.]), Command::Line([0.6, 0.5])]);
}

#[test]
fn rotated_ellipse_and_nested_group_roundtrip() {
    let source = r##"<svg xmlns="http://www.w3.org/2000/svg" width="2in" height="25.4mm" viewBox="-10 -5 40 20" preserveAspectRatio="none"><g transform="translate(1 2)" fill-rule="evenodd" fill="#234567"><g transform="matrix(1 0.2 0.4 1 0 0)"><path d="M0 0 A8 5 32 1 0 8 9 Z M2 3 Q4 9 6 3 Z"/></g></g></svg>"##;
    let doc = roundtrip(source);
    let Geometry::Group(groups) = doc.root().geometry() else {
        panic!("root group")
    };
    assert_eq!(groups[0].style().get("fill-rule"), Some("evenodd"));
    let paths = doc.curves_mm(&|| false).unwrap();
    assert_eq!(paths[0].subpaths.len(), 2);
    let first = &paths[0].subpaths[0];
    assert!(first.closed);
    assert!(
        first
            .spans
            .iter()
            .any(|c| c.degree() == 2 && c.weights().iter().any(|w| *w < 1.))
    );
    let points = first.spans[0].control_points();
    let expected = [11. * 50.8 / 40., 25.4 - 7. * 25.4 / 20., 0.];
    for (a, b) in points[0].iter().zip(expected) {
        assert!((a - b).abs() < 1e-10);
    }
}

#[test]
fn reject_unbounded_depth_and_relative_viewport() {
    let mut nested = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\">");
    for _ in 0..70 {
        nested.push_str("<g>");
    }
    for _ in 0..70 {
        nested.push_str("</g>");
    }
    nested.push_str("</svg>");
    assert!(parse_svg(nested.as_bytes(), &|| false).is_err());
    assert!(
        parse_svg(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="100%"/>"#,
            &|| false
        )
        .is_err()
    );
    assert!(
        parse_svg(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 0 1"/>"#,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn xml_encoding_declaration_accepts_utf8_and_ascii_only_us_ascii() {
    let body = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><title>図形</title><g id="グループ"><path id="線" d="M0 0 L1 0 L0 1 Z"/></g></svg>"#;
    let declared = format!(r#"<?xml version="1.0" encoding="UTF-8"?>{body}"#);
    let with_bom = |bytes: &[u8]| {
        let mut out = vec![0xef, 0xbb, 0xbf];
        out.extend_from_slice(bytes);
        out
    };
    let cases = [
        ("no-declaration", body.as_bytes().to_vec()),
        ("declaration", declared.as_bytes().to_vec()),
        ("bom-no-declaration", with_bom(body.as_bytes())),
        ("bom-declaration", with_bom(declared.as_bytes())),
    ];
    for (label, bytes) in cases {
        let doc = parse_svg(&bytes, &|| false).unwrap_or_else(|error| panic!("{label}: {error}"));
        let Geometry::Group(roots) = doc.root().geometry() else {
            panic!("{label}: root group");
        };
        assert_eq!(roots.len(), 1, "{label}");
        assert_eq!(roots[0].id(), Some("グループ"), "{label}");
        let Geometry::Group(children) = roots[0].geometry() else {
            panic!("{label}: path group");
        };
        assert_eq!(children[0].id(), Some("線"), "{label}");
    }
    let ascii_body = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><title>Triangle</title><g id="group"><path id="line" d="M0 0 L1 0 L0 1 Z"/></g></svg>"#;
    for encoding in ["US-ASCII", "us-ascii", "ASCII"] {
        let bytes = format!(r#"<?xml version="1.0" encoding="{encoding}"?>{ascii_body}"#);
        let doc = parse_svg(bytes.as_bytes(), &|| false)
            .unwrap_or_else(|error| panic!("ascii {encoding}: {error}"));
        let Geometry::Group(roots) = doc.root().geometry() else {
            panic!("ascii {encoding}: root group");
        };
        assert_eq!(roots.len(), 1, "ascii {encoding}");
        assert_eq!(roots[0].id(), Some("group"), "ascii {encoding}");
        let Geometry::Group(children) = roots[0].geometry() else {
            panic!("ascii {encoding}: path group");
        };
        assert_eq!(children[0].id(), Some("line"), "ascii {encoding}");
    }
    for encoding in ["ISO-8859-1", "US-ASCII", "Shift_JIS"] {
        let bytes = format!(r#"<?xml version="1.0" encoding="{encoding}"?>{body}"#);
        let error = parse_svg(bytes.as_bytes(), &|| false).expect_err(encoding);
        assert!(error.contains("文字コード"), "{encoding}: {error}");
        assert!(error.contains(encoding), "{encoding}: {error}");
    }
    for encoding in ["ISO-8859-1", "Shift_JIS"] {
        let bytes = format!(r#"<?xml version="1.0" encoding="{encoding}"?>{ascii_body}"#);
        let error = parse_svg(bytes.as_bytes(), &|| false).expect_err(encoding);
        assert!(error.contains("文字コード"), "{encoding}: {error}");
        assert!(error.contains(encoding), "{encoding}: {error}");
    }
}
