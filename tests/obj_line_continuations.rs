use nodes::import::parse_obj;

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
