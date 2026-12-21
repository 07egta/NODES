//! Synthetic output fixtures; not executable printer programs.
use nodes::bambu_sliced::{REQUIRED_PARTS, validate_archive_with_estimates};
use nodes::gcode_job::{GcodeJob, PathKind, PathSeg, Preset, Printer, Slice};
use nodes::print_preparation::{self, Usage};
use nodes::stl_export::zip_stored;

fn package(extra: &str, outside: &str) -> Vec<u8> {
    let slice = format!(
        r#"<config><plate><metadata key="index" value="1"/><metadata key="printer_model_id" value="fixture-only"/>{outside}{extra}</plate></config>"#
    );
    let model_settings = br#"<config><plate><metadata key="plater_id" value="1"/><metadata key="gcode_file" value="Metadata/plate_1.gcode"/></plate></config>"#;
    let parts: [(&str, &[u8]); 8] = [
        ("[Content_Types].xml", b"<Types/>"),
        ("_rels/.rels", b"<Relationships/>"),
        ("3D/3dmodel.model", b"<model/>"),
        ("Metadata/model_settings.config", model_settings),
        ("Metadata/project_settings.config", b"{}"),
        ("Metadata/slice_info.config", slice.as_bytes()),
        ("Metadata/plate_1.gcode", b"G90\n"),
        // Independently computed with md5sum.
        (
            "Metadata/plate_1.gcode.md5",
            b"8791a3b5e0c7843920b7067a14bcad70",
        ),
    ];
    assert_eq!(parts.map(|(name, _)| name).as_slice(), REQUIRED_PARTS);
    zip_stored(&parts).unwrap()
}

const INSIDE: &str = r#"<metadata key="outside" value="false"/>"#;

#[test]
fn published_metadata_shape_and_units() {
    let extra = r##"
      <metadata key="prediction" value="120"/>
      <metadata key="weight" value="9.5"/>
      <filament id="1" type="PLA" color="#123456" used_m="1.25" used_g="3.5"/>
      <filament id="2" type="PETG" color="#ABCDEF" used_m="2.5" used_g="6"/>
      <filament id="255" type="PLA"/>
    "##;
    let (info, report) =
        validate_archive_with_estimates(&package(extra, INSIDE), "fixture-only", &|| false)
            .unwrap();
    assert_eq!(info.gcode_bytes, 4);
    assert_eq!(report.prediction_seconds, Some(120.0));
    assert_eq!(report.weight_g, Some(9.5));
    assert_eq!(report.filaments.len(), 3);
    assert_eq!(report.filaments[0].id, 1);
    assert_eq!(report.filaments[0].color.as_deref(), Some("#123456"));
    assert_eq!(report.filaments[1].material.as_deref(), Some("PETG"));
    assert_eq!(report.filaments[1].used_m, Some(2.5));
    assert_eq!(report.filaments[0].used_g, Some(3.5));
    assert_eq!(report.filaments[2].id, 255);
    assert_eq!(report.filaments[2].used_g, None);
    assert_eq!(report.filaments[2].used_m, None);
}

#[test]
fn absent_estimates_are_unknown_and_malformed_are_rejected() {
    let (_, report) =
        validate_archive_with_estimates(&package("", INSIDE), "fixture-only", &|| false).unwrap();
    assert_eq!(report.prediction_seconds, None);
    assert_eq!(report.weight_g, None);
    assert!(report.filaments.is_empty());
    for extra in [
        r#"<metadata key="prediction" value="NaN"/>"#,
        r#"<metadata key="weight" value="-1"/>"#,
        r#"<filament id="1" used_m="inf"/>"#,
        r#"<filament id="1" used_g="abc"/>"#,
        r#"<filament id="0"/>"#,
        r#"<filament id="256"/>"#,
    ] {
        let result =
            validate_archive_with_estimates(&package(extra, INSIDE), "fixture-only", &|| false);
        assert!(result.is_err());
    }
    for outside in ["", r#"<metadata key="outside" value="true"/>"#] {
        let result =
            validate_archive_with_estimates(&package("", outside), "fixture-only", &|| false);
        assert!(result.is_err());
    }
    assert!(
        validate_archive_with_estimates(&package("", INSIDE), "fixture-only", &|| true).is_err()
    );
}

#[test]
fn color_boundaries_and_firmware_are_independent() {
    let mut job = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
    for layer in 0..60 {
        let z = f64::from(layer + 1) * 0.2;
        job.slices.push(Slice {
            z_top: z,
            loops: vec![],
        });
        job.paths.push(PathSeg {
            pts: vec![[20.0, 20.0, z], [30.0, 20.0, z]],
            kind: PathKind::Outer,
            layer,
            rank: 0,
            closed: false,
        });
    }
    let colors = [0xFF0000, 0x00FF00, 0x0000FF];
    let plan = print_preparation::color_plan(&job, &[5.0, 10.0], &colors, 3, &|| false).unwrap();
    assert_eq!(plan.changes, [25, 50]);
    assert_eq!(plan.starts_mm, [0.0, 5.0, 10.0]);
    assert_eq!(plan.colors, colors);
    assert!(plan.enough_filaments);
    for preset in Preset::ALL {
        let mut printer = Printer::from_preset(preset);
        assert!(!printer.can_emit_m600());
        printer.m600_confirmed = true;
        assert_eq!(printer.can_emit_m600(), preset == Preset::GenericMarlin);
    }
    assert_eq!(Preset::BambuA1MiniCorner.bed(), [180.0; 3]);
    assert_eq!(Preset::BambuA1MiniCenter.bed(), [180.0; 3]);
}

#[test]
fn coupons_match_nominal_envelope_and_single_path_totals() {
    let stop = || false;
    let bridge = print_preparation::bridge(10.0, 2.0, 5.0, 8.0, &stop).unwrap();
    assert!(print_preparation::fit(&bridge, [14.0, 8.0, 7.0]).is_ok());
    for bed in [[13.9, 8.0, 7.0], [14.0, 7.9, 7.0], [14.0, 8.0, 6.9]] {
        assert!(print_preparation::fit(&bridge, bed).is_err());
    }
    let mut job = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
    job.paths.push(PathSeg {
        pts: vec![[20.0, 20.0, 0.2], [30.0, 20.0, 0.2]],
        kind: PathKind::Inner,
        layer: 0,
        rank: 0,
        closed: false,
    });
    let b = print_preparation::breakdown(&job, &stop).unwrap();
    let s = job.stats(&stop).unwrap();
    let seconds: f64 = b.buckets().iter().map(|u| u.seconds).sum();
    let material: f64 = b.buckets().iter().map(|u| u.filament_mm).sum();
    assert!((seconds - s.seconds).abs() <= s.seconds * 0.001);
    assert!((material - s.filament_mm).abs() <= s.filament_mm * 0.001);
    for i in [0, 2, 3] {
        assert_eq!(b.print[i], Usage::default());
    }
    assert!(b.print[1].seconds > 0.0);
    assert!(b.print[1].filament_mm > 0.0);
}

/// Read the writer's stored local ZIP entries without using the NODES ZIP reader.
fn stored_model(bytes: &[u8]) -> &str {
    let mut offset = 0;
    while bytes.get(offset..offset + 4) == Some(b"PK\x03\x04".as_slice()) {
        let h = &bytes[offset..offset + 30];
        assert_eq!(u16::from_le_bytes(h[8..10].try_into().unwrap()), 0);
        let size = u32::from_le_bytes(h[18..22].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(h[26..28].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(h[28..30].try_into().unwrap()) as usize;
        let name = &bytes[offset + 30..offset + 30 + name_len];
        let data = offset + 30 + name_len + extra_len;
        if name == b"3D/3dmodel.model" {
            return std::str::from_utf8(&bytes[data..data + size]).unwrap();
        }
        offset = data + size;
    }
    panic!("3MF model part missing");
}

#[test]
fn colored_core_3mf_keeps_object_material_references() {
    let stop = || false;
    let a = print_preparation::bridge(10.0, 2.0, 5.0, 8.0, &stop).unwrap();
    let mut b = a.clone();
    for p in &mut b.vertices {
        p[0] += 30.0;
    }
    let archive = nodes::stl_export::encode_3mf_colored(&[a, b]).unwrap();
    let xml = stored_model(&archive);
    assert!(xml.contains(r#"unit="millimeter""#));
    assert!(xml.contains(r#"<basematerials id="3">"#));
    assert!(xml.contains(r##"name="NODES_1" displaycolor="#E64B35""##));
    assert!(xml.contains(r##"name="NODES_2" displaycolor="#4DBBD5""##));
    assert!(xml.contains(r#"id="1" name="NODES_1" type="model" pid="3" pindex="0""#));
    assert!(xml.contains(r#"id="2" name="NODES_2" type="model" pid="3" pindex="1""#));
    assert!(xml.contains(r#"<item objectid="1"/>"#));
    assert!(xml.contains(r#"<item objectid="2"/>"#));
    // A colored geometry file is not a sliced printer archive.
    assert!(validate_archive_with_estimates(&archive, "fixture-only", &stop).is_err());
}

fn assert_closed_binary_stl(bytes: &[u8], expected: [f64; 3]) {
    use std::collections::BTreeMap;
    type Point = [u32; 3];
    type Edge = (Point, Point);
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert!(count > 0);
    assert_eq!(bytes.len(), 84 + 50 * count);
    let mut edges = BTreeMap::<Edge, (u32, i32)>::new();
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for facet in bytes[84..].as_chunks::<50>().0 {
        let points: [Point; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|axis| {
                let off = 12 + 12 * i + 4 * axis;
                let value = f32::from_le_bytes(facet[off..off + 4].try_into().unwrap());
                assert!(value.is_finite());
                lo[axis] = lo[axis].min(f64::from(value));
                hi[axis] = hi[axis].max(f64::from(value));
                // Both signs of zero are the same geometric point.
                if value == 0.0 { 0 } else { value.to_bits() }
            })
        });
        for i in 0..3 {
            let (a, b) = (points[i], points[(i + 1) % 3]);
            assert_ne!(a, b);
            let (edge, direction) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            let entry = edges.entry(edge).or_default();
            entry.0 += 1;
            entry.1 += direction;
        }
    }
    for (count, direction) in edges.values() {
        assert_eq!((*count, *direction), (2, 0));
    }
    for axis in 0..3 {
        assert!((hi[axis] - lo[axis] - expected[axis]).abs() < 1e-4);
    }
}

#[test]
fn all_five_coupon_types_export_closed_binary_stl() {
    use nodes::stl_export::{OutputFormat, write_bodies};
    use std::path::PathBuf;
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let directory = std::env::temp_dir().join(format!(
        "nodes-bambu-coupon-contract-{}",
        std::process::id()
    ));
    std::fs::create_dir(&directory).unwrap();
    let _cleanup = Cleanup(directory.clone());
    let stop = || false;
    let specimens = [
        (
            print_preparation::bridge(10.0, 2.0, 5.0, 8.0, &stop).unwrap(),
            [14.0, 8.0, 7.0],
        ),
        (
            print_preparation::stepped_tower(12.0, 10.0, 5.0, 1.0, 4, &stop).unwrap(),
            [12.0, 10.0, 20.0],
        ),
        (
            print_preparation::wall_coupon(0.4, 0.2, 3.0, 10.0, 4, &stop).unwrap(),
            [1.0, 10.0, 12.0],
        ),
        (
            print_preparation::overhang(45.0, 5.0, 2.0, 10.0, &stop).unwrap(),
            [7.0, 10.0, 5.0],
        ),
        (
            print_preparation::hole_coupon(10.0, 0.2, 20.0, 4.0, &stop).unwrap(),
            [20.0, 20.0, 4.0],
        ),
    ];
    for (index, (mesh, expected)) in specimens.into_iter().enumerate() {
        let path = directory.join(format!("coupon-{index}.stl"));
        write_bodies(OutputFormat::StlBinary, &path, &[mesh], false).unwrap();
        assert_closed_binary_stl(&std::fs::read(path).unwrap(), expected);
    }
}
