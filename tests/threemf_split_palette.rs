//! Split colored 3MF writes use the body palette in the same order as combined output.
use nodes::import::parse_3mf;
use nodes::model::Mesh;
use nodes::stl_export::{
    BODY_PALETTE, OutputFormat, encode_3mf, encode_3mf_colored, write_bodies_colored,
};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use xml::reader::{EventReader, XmlEvent};

static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let id = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-3mf-palette-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tetra(offset: f64) -> Mesh {
    Mesh {
        vertices: vec![
            [offset, 0., 0.],
            [offset + 2., 0., 0.],
            [offset, 3., 0.],
            [offset, 0., 4.],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

/// The production writer emits standard ZIP storage. Find only its model part.
fn model_part(zip: &[u8]) -> &[u8] {
    let word = |p| u16::from_le_bytes(zip[p..p + 2].try_into().unwrap()) as usize;
    let dword = |p| u32::from_le_bytes(zip[p..p + 4].try_into().unwrap()) as usize;
    let mut current = 0;
    while dword(current) == 0x04034b50 {
        assert_eq!(word(current + 8), 0);
        let name = current + 30;
        let end_name = name + word(current + 26);
        let data = end_name + word(current + 28);
        let end_data = data + dword(current + 18);
        if &zip[name..end_name] == b"3D/3dmodel.model" {
            return &zip[data..end_data];
        }
        current = end_data;
    }
    panic!("no model part");
}

/// Decode the actual base-material references on build objects, not just color strings.
fn used_colors(zip: &[u8]) -> Vec<String> {
    let mut materials: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut objects = BTreeMap::<u32, (u32, usize)>::new();
    let mut group = None;
    let mut order = Vec::<u32>::new();
    for event in EventReader::new(model_part(zip)) {
        match event.unwrap() {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let attr = |key: &str| {
                    attributes
                        .iter()
                        .find(|a| a.name.local_name == key)
                        .unwrap()
                        .value
                        .as_str()
                };
                match name.local_name.as_str() {
                    "basematerials" => {
                        let id = attr("id").parse().unwrap();
                        group = Some(id);
                        assert!(materials.insert(id, Vec::new()).is_none());
                    }
                    "base" => materials
                        .get_mut(&group.unwrap())
                        .unwrap()
                        .push(attr("displaycolor").to_owned()),
                    "object" => {
                        let id = attr("id").parse().unwrap();
                        let material = attr("pid").parse().unwrap();
                        let slot = attr("pindex").parse().unwrap();
                        assert_ne!(id, material);
                        assert!(objects.insert(id, (material, slot)).is_none());
                    }
                    "item" => order.push(attr("objectid").parse().unwrap()),
                    _ => {}
                }
            }
            XmlEvent::EndElement { name } if name.local_name == "basematerials" => group = None,
            _ => {}
        }
    }
    order
        .into_iter()
        .map(|id| {
            let (group, slot) = objects[&id];
            materials[&group][slot].clone()
        })
        .collect()
}

#[test]
fn split_preserves_each_combined_3mf_color_and_exact_mesh() {
    let temp = Temporary::new();
    let bodies: Vec<_> = (0..10).map(|n| tetra(f64::from(n) * 10.)).collect();
    let expected_color: Vec<_> = (0..bodies.len())
        .map(|n| {
            let [r, g, b] = BODY_PALETTE[n % BODY_PALETTE.len()];
            format!("#{r:02X}{g:02X}{b:02X}")
        })
        .collect();
    let combined = encode_3mf_colored(&bodies).unwrap();
    assert_eq!(used_colors(&combined), expected_color);
    let written = write_bodies_colored(
        OutputFormat::ThreeMf,
        &temp.0.join("split.3mf"),
        &bodies,
        true,
        true,
    )
    .unwrap();
    assert_eq!(written.triangles, 4 * bodies.len());
    assert_eq!(written.files.len(), bodies.len());
    let mut split_colors = Vec::new();
    for (i, path) in written.files.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let colors = used_colors(&bytes);
        assert_eq!(colors.len(), 1);
        split_colors.extend(colors);
        let mesh = parse_3mf(&bytes, &|| false).unwrap();
        assert_eq!(mesh.vertices, bodies[i].vertices);
        assert_eq!(mesh.triangles, bodies[i].triangles);
    }
    eprintln!("combined={expected_color:?} split={split_colors:?}");
    assert_eq!(split_colors, expected_color);
}

#[test]
fn uncolored_3mf_stays_identical_in_a_split() {
    let temp = Temporary::new();
    let bodies = [tetra(0.), tetra(20.)];
    let written = write_bodies_colored(
        OutputFormat::ThreeMf,
        &temp.0.join("plain.3mf"),
        &bodies,
        true,
        false,
    )
    .unwrap();
    assert_eq!(written.files.len(), 2);
    for (path, body) in written.files.iter().zip(&bodies) {
        let expected = encode_3mf(std::slice::from_ref(body)).unwrap();
        assert_eq!(fs::read(path).unwrap(), expected);
    }
}
