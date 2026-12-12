use nodes::dxf::{Document, Group};

fn fixture() -> Vec<u8> {
    // Independent group-code fixture. Not a complete CAD-generated drawing;
    // external semantic validation uses tools/verify_dxf_interop.py.
    concat!(
        "  0\r\nSECTION\r\n  2\r\nHEADER\r\n",
        "  9\r\n$ACADVER\r\n  1\r\nAC1027\r\n",
        "  9\r\n$INSUNITS\r\n 70\r\n4\r\n0\r\nENDSEC\r\n",
        "0\r\nSECTION\r\n2\r\nTABLES\r\n0\r\nTABLE\r\n2\r\nLAYER\r\n",
        "0\r\nLAYER\r\n2\r\nCUT\r\n70\r\n0\r\n62\r\n-3\r\n6\r\nCONTINUOUS\r\n",
        "0\r\nENDTAB\r\n0\r\nENDSEC\r\n",
        "0\r\nSECTION\r\n2\r\nBLOCKS\r\n0\r\nBLOCK\r\n2\r\nPART\r\n",
        "10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n",
        "0\r\nLINE\r\n8\r\n0\r\n10\r\n0\r\n20\r\n0\r\n11\r\n5\r\n21\r\n0\r\n",
        "0\r\nENDBLK\r\n0\r\nENDSEC\r\n",
        "0\r\nSECTION\r\n2\r\nENTITIES\r\n",
        "0\r\nLINE\r\n5\r\nAB\r\n8\r\nCUT\r\n10\r\n1.2345678901234567\r\n20\r\n-0.0\r\n11\r\n3\r\n21\r\n4\r\n",
        "0\r\nCIRCLE\r\n10\r\n0\r\n20\r\n0\r\n40\r\n2\r\n",
        "0\r\nARC\r\n10\r\n0\r\n20\r\n0\r\n40\r\n2\r\n50\r\n350\r\n51\r\n10\r\n",
        "0\r\nLWPOLYLINE\r\n90\r\n2\r\n70\r\n1\r\n10\r\n0\r\n20\r\n0\r\n42\r\n0.5\r\n10\r\n4\r\n20\r\n0\r\n",
        "0\r\nSPLINE\r\n70\r\n4\r\n71\r\n1\r\n72\r\n4\r\n73\r\n2\r\n74\r\n0\r\n",
        "40\r\n0\r\n40\r\n0\r\n40\r\n1\r\n40\r\n1\r\n41\r\n1\r\n41\r\n2\r\n",
        "10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n10\r\n4\r\n20\r\n1\r\n30\r\n0\r\n",
        "0\r\nPOLYLINE\r\n70\r\n0\r\n0\r\nVERTEX\r\n10\r\n1\r\n20\r\n1\r\n0\r\nSEQEND\r\n",
        "0\r\nTEXT\r\n1\r\n  日本語  \r\n10\r\n2\r\n20\r\n2\r\n40\r\n1\r\n",
        "0\r\nMTEXT\r\n3\r\npart one\r\n1\r\npart two\r\n",
        "0\r\nDIMENSION\r\n2\r\n*D1\r\n70\r\n0\r\n1\r\n<>\r\n",
        "0\r\nHATCH\r\n91\r\n2\r\n92\r\n2\r\n93\r\n3\r\n92\r\n2\r\n93\r\n3\r\n",
        "0\r\nINSERT\r\n2\r\nPART\r\n41\r\n-2\r\n42\r\n3\r\n50\r\n30\r\n",
        "0\r\nVENDOR_ENTITY\r\n1000\r\nopaque\r\n1004\r\n00FF\r\n",
        "999\r\n preserve this comment  \r\n0\r\nENDSEC\r\n",
        "0\r\nSECTION\r\n2\r\nOBJECTS\r\n0\r\nDICTIONARY\r\n5\r\nD0\r\n3\r\nCUSTOM\r\n350\r\nAB\r\n",
        "0\r\nENDSEC\r\n0\r\nEOF\r\n",
    )
    .as_bytes()
    .to_vec()
}

#[test]
fn all_groups_and_reference_records_survive() {
    let original = Document::parse(&fixture(), &|| false).unwrap();
    assert_eq!(original.units_code(), Some(4));
    assert_eq!(original.header_value("$ACADVER", 1), Some("AC1027"));
    let records: Vec<_> = original.records().collect();
    let line = records
        .iter()
        .copied()
        .find(|r| r.section == "ENTITIES" && r.kind == "LINE")
        .unwrap();
    assert_eq!(line.point(10).unwrap()[0], 1.2345678901234567);
    assert!(line.point(10).unwrap()[1].is_sign_negative());
    assert_eq!(line.point(11).unwrap(), [3.0, 4.0, 0.0]);
    assert_eq!(line.first(5), Some("AB"));
    assert_eq!(line.first(8), Some("CUT"));
    let find = |kind: &str| records.iter().copied().find(|r| r.kind == kind).unwrap();
    assert_eq!(find("LAYER").first(62), Some("-3"));
    assert_eq!(
        find("SPLINE").values(40).collect::<Vec<_>>(),
        ["0", "0", "1", "1"]
    );
    assert_eq!(find("SPLINE").values(41).collect::<Vec<_>>(), ["1", "2"]);
    assert_eq!(find("LWPOLYLINE").first(42), Some("0.5"));
    assert_eq!(find("ARC").first(50), Some("350"));
    assert_eq!(find("TEXT").first(1), Some("  日本語  "));
    assert_eq!(find("MTEXT").first(3), Some("part one"));
    assert_eq!(find("DIMENSION").first(2), Some("*D1"));
    assert_eq!(find("HATCH").values(92).count(), 2);
    assert_eq!(find("INSERT").first(41), Some("-2"));
    assert_eq!(find("DICTIONARY").first(350), Some("AB"));
    assert_eq!(find("VENDOR_ENTITY").first(1004), Some("00FF"));
    let encoded = original.encode(&|| false).unwrap();
    assert_eq!(Document::parse(&encoded, &|| false).unwrap(), original);
    let json = serde_json::to_vec(&original).unwrap();
    assert_eq!(serde_json::from_slice::<Document>(&json).unwrap(), original);
}

#[test]
fn edits_preserve_unrelated_groups() {
    let mut doc = Document::parse(&fixture(), &|| false).unwrap();
    let index = doc
        .records()
        .find(|r| r.kind == "TEXT")
        .map(|r| r.start + r.groups.iter().position(|g| g.code == 1).unwrap())
        .unwrap();
    let mut expected = doc.clone();
    expected.groups[index].value = "改訂".into();
    doc.groups[index].value = "改訂".into();
    let output = doc.encode(&|| false).unwrap();
    assert_eq!(Document::parse(&output, &|| false).unwrap(), expected);
    doc.groups[index].value = "line\n0\nEOF".into();
    assert!(doc.encode(&|| false).is_err());
}

#[test]
fn rejects_truncated_binary_legacy_and_invalid_numeric_streams() {
    for input in [
        b"AC1032binary".as_slice(),
        b"AutoCAD Binary DXF\r\n\x1a\0",
        b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\nNaN\n0\nENDSEC\n0\nEOF\n",
        b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n1e999\n0\nENDSEC\n0\nEOF\n",
        b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10",
        b"0\nSECTION\n2\nENTITIES\n0\nEOF\n",
        b"0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n0\nLINE\n",
        b"0\nSECTION\n2\nENTITIES\n0\nTEXT\n1\n\xff\n0\nENDSEC\n0\nEOF\n",
    ] {
        assert!(Document::parse(input, &|| false).is_err());
    }
    let old = String::from_utf8(fixture())
        .unwrap()
        .replace("AC1027", "AC1015");
    assert!(Document::parse(old.as_bytes(), &|| false).is_err());
    let unitless = b"0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n0\n0\nENDSEC\n0\nEOF\n";
    assert_eq!(
        Document::parse(unitless, &|| false).unwrap().units_code(),
        Some(0)
    );
    let unspecified = b"0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n";
    assert_eq!(
        Document::parse(unspecified, &|| false)
            .unwrap()
            .units_code(),
        None
    );
}

#[test]
fn cancellation_and_encode_validation() {
    let bytes = fixture();
    assert!(Document::parse(&bytes, &|| true).is_err());
    let mut doc = Document::parse(&bytes, &|| false).unwrap();
    assert!(doc.encode(&|| true).is_err());
    doc.groups.push(Group {
        code: 0,
        value: "LINE".into(),
    });
    assert!(doc.encode(&|| false).is_err());
}
