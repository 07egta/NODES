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

/// Binary STL has no lattice origin. The graph places only the export copy
/// near zero, preserving the native world's dimensions for the volume node.
fn closed_oriented_stl(bytes: &[u8]) -> f64 {
    use std::collections::BTreeMap;
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + 50 * count);
    assert!(
        (4..=64).contains(&count),
        "unexpected tiny STL size: {count}"
    );
    let mut edges = BTreeMap::<[[u32; 3]; 2], (usize, i32)>::new();
    let mut origin = None;
    let mut signed_six_volume = 0.0;
    for triangle in bytes[84..].as_chunks::<50>().0 {
        let positions: [[u32; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|axis| {
                let off = 12 + 12 * i + 4 * axis;
                let v = f32::from_le_bytes(triangle[off..off + 4].try_into().unwrap());
                assert!(v.is_finite());
                if v == 0. { 0 } else { v.to_bits() }
            })
        });
        let coords = positions.map(|p| p.map(|bits| f64::from(f32::from_bits(bits))));
        let origin = *origin.get_or_insert(coords[0]);
        let [a, b, c] =
            coords.map(|p| std::array::from_fn::<_, 3, _>(|axis| p[axis] - origin[axis]));
        signed_six_volume += a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        for i in 0..3 {
            let (a, b) = (positions[i], positions[(i + 1) % 3]);
            assert_ne!(a, b, "collapsed edge in recentered STL");
            let (edge, wind) = if a < b { ([a, b], 1) } else { ([b, a], -1) };
            let count = edges.entry(edge).or_default();
            count.0 += 1;
            count.1 += wind;
        }
    }
    assert!(
        edges.values().all(|&e| e == (2, 0)),
        "open or inconsistent STL winding"
    );
    signed_six_volume / 6.0
}

#[test]
fn tiny_far_intersections_keep_real_volume_and_refuse_contact_after_reopen() {
    let uid = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let uid = format!(
        "{uid}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let d =
        Scratch(std::env::temp_dir().join(format!("nodes-far-prism-{}-{uid}", std::process::id())));
    fs::create_dir(&d.0).unwrap();
    let src = d.0.join("far.morph");
    let saved = d.0.join("saved.morph");
    let edits = d.0.join("noop.json");
    let stl = d.0.join("local-print.stl");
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
            g["next_id"] = json!(9);
            let n = g["nodes"].as_array_mut().unwrap();
            n[2]["params"] = json!({"x": x + sx * 9.5, "y": y + sy * 10., "z": z - 1.});
            n[3]["inputs"]["brep"] = json!(7);
            n[5]["inputs"]["brep"] = json!(8);
            n.push(json!({"id":8,"kind":"exact_move","name":"recenter export only","params":{"x":-x,"y":-y,"z":-z},"inputs":{"brep":3},"position":[0,0],"preview":false}));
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
            if stl.exists() {
                fs::remove_file(&stl).unwrap();
            }
            let (code, r) = run("export-stl", &[&saved, &stl]);
            assert_eq!(code, 0, "STL {x},{y},{z} / {sx},{sy}: {r}");
            let exported = closed_oriented_stl(&fs::read(&stl).unwrap());
            assert!(
                exported.is_finite() && exported > 0. && (exported - volume).abs() <= volume * 0.01,
                "{x},{y},{z} / {sx},{sy}: outward STL at {exported} vs native volume {volume}"
            );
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

// A real intersection must not disappear when the user swaps its two wires.
#[test]
fn tiny_translated_corner_keeps_volume_and_lineage_when_inputs_are_reversed() {
    use solidcraft_kernel::history::{EdgeOrigin, FaceOrigin, Side};

    let shift = Vec3::new(65_536., 65_536., 0.);
    let stock = box_solid(Vec3::new(-8., -8., 0.), Vec3::new(8., 8., 10.)).unwrap();
    let stock = transform(&stock, shift, Vec3::ZERO, Vec3::Z, 0.).unwrap();
    let round = cylinder(shift + Vec3::new(9.5, 10., -1.), Vec3::Z, RADIUS, 12.).unwrap();
    let forward = boolean(&stock, &round, BoolOp::Intersect).unwrap().unwrap();
    let reversed = boolean(&round, &stock, BoolOp::Intersect).unwrap().unwrap();
    let f = forward.history().unwrap();
    let r = reversed.history().unwrap();
    f.check(&forward, &[&stock, &round]).unwrap();
    r.check(&reversed, &[&round, &stock]).unwrap();
    assert_eq!(forward.face_count(), 5);
    assert_eq!(reversed.face_count(), 5);
    assert!(solidcraft_kernel::boolean_checked::has_closed_native_shells(&reversed));
    let got = measure_mass(&reversed).unwrap().volume;
    assert!((got - VOLUME).abs() < 2e-8);
    assert_eq!(
        got.to_bits(),
        measure_mass(&forward).unwrap().volume.to_bits()
    );
    fn swap_face(origin: FaceOrigin) -> FaceOrigin {
        match origin {
            FaceOrigin::Face { operand, face } => FaceOrigin::Face {
                operand: 1 - operand,
                face,
            },
            FaceOrigin::Edge { operand, edge } => FaceOrigin::Edge {
                operand: 1 - operand,
                edge,
            },
            FaceOrigin::Offset { operand, face } => FaceOrigin::Offset {
                operand: 1 - operand,
                face,
            },
            other => other,
        }
    }
    for (a, b) in f.faces.iter().zip(&r.faces) {
        let mut expected: Vec<_> = a.origins.iter().copied().map(swap_face).collect();
        expected.sort_unstable();
        assert_eq!(b.origins, expected);
        assert_eq!(a.change, b.change);
    }
    assert!(
        f.edges
            .iter()
            .flat_map(|e| &e.origins)
            .any(|o| matches!(o, EdgeOrigin::Meet { .. }))
    );
    for (a, b) in f.edges.iter().zip(&r.edges) {
        assert_eq!(a.faces, b.faces);
        let mut expected: Vec<_> = a
            .origins
            .iter()
            .map(|o| match o {
                EdgeOrigin::Edge { operand, edge } => EdgeOrigin::Edge {
                    operand: 1 - *operand,
                    edge: *edge,
                },
                EdgeOrigin::Meet { a, b } => EdgeOrigin::meet(
                    Side::new(a.origins().iter().copied().map(swap_face)).unwrap(),
                    Side::new(b.origins().iter().copied().map(swap_face)).unwrap(),
                ),
            })
            .collect();
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(b.origins, expected);
    }
}
