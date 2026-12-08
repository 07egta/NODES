//! Independent negative smoke fixtures across product trust boundaries.
use nodes::import::{parse_3dm, parse_3mf, parse_obj, parse_stl};
use nodes::node_package::{MAX_PACKAGE_BYTES, Package};
use nodes::script::{ScriptInputs, run_script};

#[test]
fn malformed_binary_formats_are_rejected() {
    let bytes = b"\xff\xfe\0PK\x03\x04";
    assert!(parse_stl(bytes, &|| false).is_err());
    assert!(parse_obj(bytes, &|| false).is_err());
    assert!(parse_3dm(bytes, &|| false).is_err());
    assert!(parse_3mf(bytes, &|| false).is_err());
}

#[test]
fn package_envelope_cannot_admit_unknown_fields_or_oversize() {
    let raw = br#"{"format":"nodes-cluster-package","schema_version":1,"manifest":{},"part_json":"","native_library":"plugin.dll"}"#;
    assert!(Package::decode(raw).is_err());
    let oversized = vec![b' '; MAX_PACKAGE_BYTES + 1];
    assert!(Package::decode(&oversized).is_err());
}

#[test]
fn script_host_has_no_process_network_or_file_capability() {
    let inputs = ScriptInputs {
        numbers: [vec![1.], vec![2.], vec![3.], vec![4.]],
        geometry: None,
    };
    assert!(run_script("1 + 2", &inputs, &|| false).is_ok());
    for source in [
        r#"import "std/net" as net; 1"#,
        r#"write_file("nodes-security-fixture.txt", "test")"#,
        r#"http_get("https://example.invalid")"#,
        r#"spawn("nodes-security-fixture")"#,
    ] {
        assert!(run_script(source, &inputs, &|| false).is_err());
    }
}
