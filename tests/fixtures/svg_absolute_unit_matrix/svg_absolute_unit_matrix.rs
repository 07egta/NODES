//! Opt-in: copy to tests/svg_absolute_unit_matrix.rs on the SVG implementation branch.
use nodes::svg_io::{SvgDocument, encode_svg, parse_svg};
use std::fmt::Write;

const TABLE: &str = include_str!("fixtures/svg_absolute_unit_matrix/cases.csv");
const MM: f64 = 25.4 / 96.;
const EPS: f64 = 1e-7;

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= EPS,
        "actual={actual:e} expected={expected:e}"
    );
}

fn verify(doc: &SvgDocument, rows: &[Vec<&str>], scale: f64) {
    let [w, h] = doc.dimensions_mm();
    near(w, 50.8);
    near(h, 25.4);
    let paths = doc.curves_mm(&|| false).unwrap();
    assert_eq!(paths.len(), 9);
    let ids = std::iter::once("baseline".to_owned())
        .chain(rows.iter().map(|r| format!("u-{}", r[0])));
    for id in ids {
        let mut matches = paths.iter().filter(|p| p.id.as_deref() == Some(id.as_str()));
        let path = matches.next().expect("missing path");
        assert!(matches.next().is_none(), "duplicate path");
        assert_eq!(path.subpaths.len(), 1);
        let sub = &path.subpaths[0];
        assert!(!sub.closed);
        assert_eq!(sub.spans.len(), 1);
        let span = &sub.spans[0];
        assert_eq!(span.degree(), 1);
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let p = span.point(t).unwrap();
            near(p[0], (12. + 36. * t) * scale * MM);
            near(p[1], 25.4 - (6. + 18. * t) * scale * MM);
            near(p[2], 0.);
        }
    }
}

#[test]
fn equivalent_absolute_units_before_and_after_document_roundtrip() {
    let rows: Vec<Vec<&str>> = TABLE
        .lines()
        .skip(1)
        .map(|line| line.split(',').collect())
        .collect();
    assert_eq!(rows.len(), 8);
    assert!(rows.iter().all(|row| row.len() == 5));
    for root in &rows {
        for scale in [1., 2.] {
            let viewbox = if scale == 2. {
                r#" viewBox="0 0 96 48""#
            } else {
                ""
            };
            let mut svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}"{}><path id="baseline" d="M12 6 L48 24"/>"#,
                root[1], root[2], viewbox
            );
            for r in &rows {
                write!(
                    svg,
                    r#"<line id="u-{}" x1="12" y1="6" x2="{}" y2="{}"/>"#,
                    r[0], r[3], r[4]
                )
                .unwrap();
            }
            svg.push_str("</svg>");
            let doc = parse_svg(svg.as_bytes(), &|| false).unwrap();
            verify(&doc, &rows, scale);
            let encoded = encode_svg(&doc, &|| false).unwrap();
            assert!(encoded.contains(&format!(r#"width="{}""#, root[1])));
            assert!(encoded.contains(&format!(r#"height="{}""#, root[2])));
            let restored = parse_svg(encoded.as_bytes(), &|| false).unwrap();
            verify(&restored, &rows, scale);
        }
    }
}
