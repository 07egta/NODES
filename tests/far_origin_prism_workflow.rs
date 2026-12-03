//! Check the exact world-space Boolean, not just a centered user workaround.
use serde_json::{Value, json};
use solidcraft_geom::Vec3;
use solidcraft_kernel::{BoolOp, boolean, box_solid, cylinder, measure_mass, transform};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const OFFSETS: [[f64; 3]; 2] = [[16_384., -8_192., 128.], [65_536., 65_536., 0.]];
const SIGNS: [[f64; 2]; 4] = [[1., 1.], [-1., 1.], [1., -1.], [-1., -1.]];
const RADIUS: f64 = 2.500244140625;
const VOLUME: f64 = 6.208_546_338_717_508e-7;

#[test]
fn tiny_world_prism_intersect_preserves_operand_lineage() {
    let original = box_solid(Vec3::new(-8., -8., 0.), Vec3::new(8., 8., 10.)).unwrap();
    for [x, y, z] in OFFSETS {
        let stock = transform(&original, Vec3::new(x, y, z), Vec3::ZERO, Vec3::Z, 0.).unwrap();
        for [sx, sy] in SIGNS {
            let center = Vec3::new(x + sx * 9.5, y + sy * 10., z - 1.);
            let bore = cylinder(center, Vec3::Z, RADIUS, 12.).unwrap();
            let result = boolean(&stock, &bore, BoolOp::Intersect)
                .unwrap_or_else(|error| panic!("{x},{y},{z} / {sx},{sy}: {error}"))
                .unwrap_or_else(|| panic!("{x},{y},{z} / {sx},{sy}: no native overlap"));
            assert_eq!(result.face_count(), 5);
            assert!(solidcraft_kernel::boolean_checked::has_closed_native_shells(&result));
            let history = result
                .history()
                .expect("intersect retains its two operands");
            history.check(&result, &[&stock, &bore]).unwrap();
            assert_eq!(history.operands, 2);
            assert!(history.faces.iter().all(|face| !face.origins.is_empty()));
            let bounds = result.outline_bounds();
            assert!((bounds.min.z - z).abs() < 1e-8 && (bounds.max.z - z - 10.).abs() < 1e-8);
            for (actual, target) in [
                (
                    if sx > 0. { bounds.max.x } else { bounds.min.x },
                    x + sx * 8.,
                ),
                (
                    if sy > 0. { bounds.max.y } else { bounds.min.y },
                    y + sy * 8.,
                ),
            ] {
                assert!((actual - target).abs() < 1e-8, "{actual} vs {target}");
            }
            let v = measure_mass(&result).unwrap().volume;
            assert!((v - VOLUME).abs() < 2e-8, "{x},{y},{z} / {sx},{sy}: {v}");
        }
    }
}

fn run(op: &str, args: &[&Path]) -> (i32, Value) {
    let p = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(op)
        .args(args)
        .output()
        .unwrap();
    if !p.status.success() && !p.stderr.is_empty() {
        eprintln!("native trace: {}", String::from_utf8_lossy(&p.stderr));
    }
    (
        p.status.code().unwrap(),
        serde_json::from_slice(&p.stdout)
            .unwrap_or_else(|e| panic!("{op}: {e}, {}", String::from_utf8_lossy(&p.stderr))),
    )
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn tiny_far_intersections_keep_real_volume_and_refuse_contact_after_reopen() {
    let uid = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d =
        Scratch(std::env::temp_dir().join(format!("nodes-far-prism-{}-{uid}", std::process::id())));
    fs::create_dir(&d.0).unwrap();
    let src = d.0.join("far.morph");
    let saved = d.0.join("saved.morph");
    let edits = d.0.join("noop.json");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let read = |r: &Value| {
        let entries = r["result"]["evaluation"]["nodes"].as_array().unwrap();
        let preview =
            |id| &entries.iter().find(|n| n["node_id"] == id).unwrap()["data"]["preview"][0];
        assert_eq!(preview(3)["closed"], true);
        assert_eq!(preview(3)["faces"], 5);
        preview(4)["value"].as_f64().unwrap()
    };
    for [x, y, z] in OFFSETS {
        for [sx, sy] in SIGNS {
            let mut doc: Value = serde_json::from_slice(include_bytes!(
                "fixtures/boolean-tiny-corner-intersect.morph"
            ))
            .unwrap();
            let g = &mut doc["graph"];
            g["next_id"] = json!(8);
            let n = g["nodes"].as_array_mut().unwrap();
            n[2]["params"] = json!({"x": x + sx * 9.5, "y": y + sy * 10., "z": z - 1.});
            n[3]["inputs"]["brep"] = json!(7);
            n.push(json!({"id": 7, "kind":"exact_move", "name":"world stock", "params":{"x":x,"y":y,"z":z},"inputs":{"brep":0},"position":[0,0],"preview":false}));
            fs::write(&src, serde_json::to_vec(&doc).unwrap()).unwrap();
            let (code, r) = run("evaluate", &[&src]);
            assert_eq!(code, 0, "{x},{y},{z} / {sx},{sy}: {r}");
            let volume = read(&r);
            assert!((volume - VOLUME).abs() < 2e-8, "{volume}");
            if saved.exists() {
                fs::remove_file(&saved).unwrap();
            }
            let (code, r) = run("apply", &[&src, &edits, &saved]);
            assert_eq!(code, 0, "{r}");
            let (code, r) = run("evaluate", &[&saved]);
            assert_eq!(code, 0, "{r}");
            assert_eq!(read(&r).to_bits(), volume.to_bits());
            let saved_bytes = fs::read(&saved).unwrap();
            for radius in [2.5, 2.5 - 1. / 256.] {
                doc["graph"]["nodes"][1]["params"]["radius"] = json!(radius);
                fs::write(&src, serde_json::to_vec(&doc).unwrap()).unwrap();
                let (code, r) = run("apply", &[&src, &edits, &saved]);
                assert_eq!(code, 1, "{r}");
                assert!(
                    r["error"]["nodes"].as_array().unwrap().iter().any(|n| {
                        n["node_id"] == 3
                            && n["message"]
                                .as_str()
                                .is_some_and(|s| s.contains("結果が空"))
                    }),
                    "{r}"
                );
                assert_eq!(fs::read(&saved).unwrap(), saved_bytes);
            }
        }
    }
}
