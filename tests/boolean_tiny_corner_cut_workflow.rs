//! A real positive corner overlap must not disappear due to tiny cap area.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const INPUT: &[u8] = include_bytes!("fixtures/boolean-tiny-corner-cut.morph");

fn run(command: &str, args: &[&Path]) -> Value {
    let p = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(command)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        p.status.code(),
        Some(0),
        "{command}: {}",
        String::from_utf8_lossy(&p.stdout)
    );
    serde_json::from_slice(&p.stdout).unwrap()
}

#[test]
fn tiny_box_corner_cut_is_a_closed_native_part_after_reopen() {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let d = std::env::temp_dir().join(format!(
        "nodes-tiny-corner-{}-{}",
        std::process::id(),
        t.as_nanos()
    ));
    fs::create_dir(&d).unwrap();
    struct Guard(std::path::PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let d = Guard(d);
    let start = d.0.join("input.morph");
    let request = d.0.join("noop.json");
    let saved = d.0.join("saved.morph");
    fs::write(&start, INPUT).unwrap();
    fs::write(&request, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let inspect = |file: &Path| {
        let r = run("evaluate", &[file]);
        let nodes = r["result"]["evaluation"]["nodes"].as_array().unwrap();
        let row = |id| &nodes.iter().find(|n| n["node_id"] == id).unwrap()["data"]["preview"][0];
        let r = row(3);
        assert_eq!(r["kind"], "brep");
        assert_eq!(r["closed"], true);
        let volume = row(4)["value"].as_f64().unwrap();
        // Independent integral of the circular section clipped by both walls,
        // times the ten millimetre extrusion height.
        assert!(
            (volume - (2560. - 6.208_546_338_717_508e-7)).abs() < 2e-8,
            "{volume}"
        );
        assert_eq!(r["faces"], 7);
        volume
    };
    let before = inspect(&start);
    run("apply", &[&start, &request, &saved]);
    assert_eq!(inspect(&saved).to_bits(), before.to_bits());
    assert_eq!(
        run("diff-content", &[&start, &saved])["result"]["changed"],
        false
    );
    // Exact tangent and a small gap still leave the same closed six-face stock.
    for radius in [2.5, 2.5 - 2_f64.powi(-8)] {
        let mut control: Value = serde_json::from_slice(INPUT).unwrap();
        control["graph"]["nodes"][1]["params"]["radius"] = Value::from(radius);
        let path = d.0.join(format!("radius-{radius}.morph"));
        fs::write(&path, serde_json::to_vec(&control).unwrap()).unwrap();
        let r = run("evaluate", &[&path]);
        let nodes = r["result"]["evaluation"]["nodes"].as_array().unwrap();
        let row = |id| &nodes.iter().find(|n| n["node_id"] == id).unwrap()["data"]["preview"][0];
        assert_eq!(row(3)["faces"], 6);
        assert_eq!(
            row(4)["value"].as_f64().unwrap().to_bits(),
            2560_f64.to_bits()
        );
    }
    assert_eq!(fs::read(&start).unwrap(), INPUT);
}
