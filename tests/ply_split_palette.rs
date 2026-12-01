use nodes::model::Mesh;
use nodes::stl_export::{BODY_PALETTE, OutputFormat, encode_ply, write_bodies_colored};
use std::fs;

fn mesh(index: usize) -> Mesh {
    let x = 100_000. + index as f64 * 0.002;
    Mesh {
        vertices: vec![[x, -2., 0.], [x, -1., 0.], [x + 0.01, -2., 0.]],
        triangles: vec![[0, 2, 1]],
    }
}

fn payload(file: &[u8]) -> (&str, &[u8]) {
    let marker = b"end_header\n";
    let at = file
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len();
    (std::str::from_utf8(&file[..at]).unwrap(), &file[at..])
}

#[test]
fn split_colored_ply_keeps_the_same_palette_position_and_mesh_as_combined_export() {
    let temp = std::env::temp_dir().join(format!("nodes-ply-palette-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(temp.clone());
    let bodies: Vec<_> = (0..=BODY_PALETTE.len()).map(mesh).collect();

    let combined = temp.join("combined.ply");
    write_bodies_colored(OutputFormat::Ply, &combined, &bodies, false, true).unwrap();
    let combined = fs::read(combined).unwrap();
    let (_, combined) = payload(&combined);

    let colored = write_bodies_colored(
        OutputFormat::Ply,
        &temp.join("colored.ply"),
        &bodies,
        true,
        true,
    )
    .unwrap();
    let plain = write_bodies_colored(
        OutputFormat::Ply,
        &temp.join("plain.ply"),
        &bodies,
        true,
        false,
    )
    .unwrap();
    assert_eq!(colored.triangles, bodies.len());
    assert_eq!(colored.files.len(), bodies.len());
    assert_eq!(plain.triangles, bodies.len());
    assert_eq!(plain.files.len(), bodies.len());
    for (i, body) in bodies.iter().enumerate() {
        let colored = fs::read(&colored.files[i]).unwrap();
        let (header, data) = payload(&colored);
        assert!(header.contains("element vertex 3\n"));
        assert!(header.contains("property double x\n"));
        assert!(header.contains("property uchar red\n"));
        assert!(header.contains("element face 1\n"));
        let data_len = 3 * 27;
        assert_eq!(
            &data[..data_len],
            &combined[i * data_len..(i + 1) * data_len],
            "body {i}"
        );
        assert_eq!(&data[24..27], &BODY_PALETTE[i % BODY_PALETTE.len()]);
        let faces = &data[data_len..];
        assert_eq!(faces.first(), Some(&3));
        let (encoded_corners, remainder) = faces[1..].as_chunks::<4>();
        assert!(remainder.is_empty());
        let corners: Vec<_> = encoded_corners
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        assert_eq!(corners, body.triangles[0]);
        assert_eq!(
            fs::read(&plain.files[i]).unwrap(),
            encode_ply(std::slice::from_ref(body), false).unwrap()
        );
    }
}
