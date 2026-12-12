//! Stable-Cargo replay of the same byte entry points used by libFuzzer.
//! Promote minimized failures to individual tests with an explicit oracle.
#[path = "../fuzz/src/lib.rs"]
mod cases;

use nodes::{cluster, ghx, import, persistence};

#[test]
fn malformed_seed_rejections_and_replay() {
    let bad_stl = [255; 84];
    let bad = b"{";
    let invalid_part = include_bytes!("../fuzz/seeds/morphpart/bad_version.json");
    assert!(persistence::decode_project(bad).is_err());
    assert!(cluster::parse_part(invalid_part).is_err());
    assert!(ghx::inspect(b"<").is_err());
    assert!(import::parse_stl(&bad_stl, &|| false).is_err());
    cases::morph(bad);
    cases::morphpart(invalid_part);
    cases::ghx(b"<");
    cases::stl(&bad_stl);
    cases::rhino(b"3D Geometry File Format ");
    cases::step(b"ISO-10303-21;");
    cases::graph_request(b"{}");
    cases::graph_edit(&[255; 24]);
    cases::data_tree(&[255, 255, 255, 0, 0]);
    cases::geometry(&[255; 96]);
    cases::numeric(b"");
    cases::multi_port(&[255; 8]);
}

#[test]
fn valid_seeds_enter_real_parsers_and_structured_oracles() {
    let project = include_bytes!("../fuzz/seeds/morph/minimal.json");
    assert!(persistence::decode_project(project).is_ok());
    cases::morph(project);
    let tagged = include_bytes!("../fuzz/seeds/morph/tagged.json");
    assert!(nodes::multi_port::PortProject::decode(tagged).is_ok());
    cases::morph(tagged);
    let part = include_bytes!("../fuzz/seeds/morphpart/number.json");
    assert!(cluster::parse_part(part).is_ok());
    cases::morphpart(part);
    let ghx = include_bytes!("../examples/interop/scalar-add.ghx");
    assert!(ghx::inspect(ghx).is_ok());
    cases::ghx(ghx);
    let stl = include_bytes!("../fuzz/seeds/stl/triangle.stl");
    assert!(import::parse_stl(stl, &|| false).is_ok());
    cases::stl(stl);
    let request = include_bytes!("../fuzz/seeds/graph_request/add.json");
    let parsed = nodes::graph_api::parse_request(request).unwrap();
    assert!(nodes::graph_api::build(&parsed).is_ok());
    cases::graph_request(request);
    cases::graph_edit(&[0, 0, 0, 0, 0, 1, 2, 0, 0, 2, 0, 0]);
    cases::data_tree(&[1, 0, 0, 0, 4, 2, 1, 1, 0, 7]);
    cases::geometry(&[0; 96]);
    let mut numeric = vec![0; 32];
    numeric.extend_from_slice(b"sqrt(x)+y/(z-w)");
    cases::numeric(&numeric);
    cases::multi_port(&[2, 0, 3, 0, 5, 0]);
}

#[test]
fn representative_binary_and_step_fixtures_replay() {
    cases::rhino(include_bytes!("fixtures/opennurbs/v7_my_mesh.3dm"));
    cases::rhino(include_bytes!("fixtures/rhino/box_rhino8_a80.3dm"));
    cases::step(include_bytes!("fixtures/step/open-square.step"));
}
