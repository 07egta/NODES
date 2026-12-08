//! Independent OBJ/MTL corner-index and attribute interoperability fixtures.
//! The existing geometry-only API must preserve oriented positions, but cannot
//! currently carry corner attributes. The ignored acceptance test is opt-in.
use nodes::import::{parse_obj, read_file};
use nodes::model::{Mesh, Tree, Value};
use nodes::persistence::export_obj;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const OBJ: &str = include_str!("fixtures/obj_mtl_corner_indices/corners.obj");
const MTL: &str = include_str!("fixtures/obj_mtl_corner_indices/corners.mtl");
const INPUT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/obj_mtl_corner_indices/corners.obj"
);
const A: [f64; 3] = [0., 0., 0.];
const B: [f64; 3] = [2., 0., 0.];
const C: [f64; 3] = [0., 3., 0.];
const D: [f64; 3] = [0., 0., 4.];
const TRIANGLES: [[[f64; 3]; 3]; 2] = [[A, B, C], [B, A, D]];

#[derive(Clone, Debug, PartialEq)]
struct Corner {
    position: [f64; 3],
    uv: Option<[f64; 2]>,
    normal: Option<[f64; 3]>,
}

#[derive(Debug, PartialEq)]
struct Face {
    corners: [Corner; 3],
    groups: Vec<String>,
    material: Option<String>,
}

// Deliberately independent, fixture-sized reader: triangle faces and the
// position/UV/normal, group, and material-name subset only. Not a general codec.
fn numbers<const N: usize>(words: std::str::SplitWhitespace<'_>) -> [f64; N] {
    words
        .map(|word| word.parse::<f64>().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn resolve<T: Copy>(records: &[T], word: &str) -> T {
    let n = word.parse::<isize>().unwrap();
    assert_ne!(n, 0);
    let i = if n > 0 {
        n - 1
    } else {
        isize::try_from(records.len()).unwrap() + n
    };
    records[usize::try_from(i).unwrap()]
}

fn reference_faces(text: &str) -> Vec<Face> {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut normals = Vec::new();
    let mut groups = Vec::new();
    let mut material = None;
    let mut faces = Vec::new();
    for line in text.lines() {
        let mut words = line.split('#').next().unwrap().split_whitespace();
        match words.next() {
            Some("v") => positions.push(numbers::<3>(words)),
            Some("vt") => uvs.push(numbers::<2>(words)),
            Some("vn") => normals.push(numbers::<3>(words)),
            Some("g") => {
                groups = words.map(str::to_owned).collect::<Vec<_>>();
                groups.sort_unstable();
            }
            Some("usemtl") => material = Some(words.next().unwrap().to_owned()),
            Some("f") => {
                let corners = words
                    .map(|word| {
                        let mut fields = word.split('/');
                        let position = resolve(&positions, fields.next().unwrap());
                        let uv = fields
                            .next()
                            .filter(|s| !s.is_empty())
                            .map(|s| resolve(&uvs, s));
                        let normal = fields
                            .next()
                            .filter(|s| !s.is_empty())
                            .map(|s| resolve(&normals, s));
                        assert!(fields.next().is_none());
                        Corner {
                            position,
                            uv,
                            normal,
                        }
                    })
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                faces.push(Face {
                    corners,
                    groups: groups.clone(),
                    material: material.clone(),
                });
            }
            _ => {}
        }
    }
    faces
}

fn diffuse_colors(text: &str) -> BTreeMap<String, [f64; 3]> {
    let mut colors = BTreeMap::new();
    let mut name = None;
    for line in text.lines() {
        let mut words = line.split('#').next().unwrap().split_whitespace();
        match words.next() {
            Some("newmtl") => name = Some(words.next().unwrap().to_owned()),
            Some("Kd") => {
                let previous = colors.insert(name.clone().unwrap(), numbers::<3>(words));
                assert!(previous.is_none());
            }
            _ => {}
        }
    }
    colors
}

fn expected_colors() -> BTreeMap<String, [f64; 3]> {
    BTreeMap::from([
        ("blue".to_owned(), [0., 0., 1.]),
        ("red".to_owned(), [1., 0., 0.]),
    ])
}

fn corner(position: [f64; 3], uv: [f64; 2], normal: [f64; 3]) -> Corner {
    Corner {
        position,
        uv: Some(uv),
        normal: Some(normal),
    }
}

fn expected_faces() -> [Face; 2] {
    let z = [0., 0., 1.];
    let y = [0., 1., 0.];
    [
        Face {
            corners: [
                corner(A, [0., 0.], z),
                corner(B, [0.75, 0.125], z),
                corner(C, [0.25, 0.875], z),
            ],
            groups: vec!["shell".into(), "top".into()],
            material: Some("red".into()),
        },
        Face {
            corners: [
                corner(B, [1., 0.], y),
                corner(A, [0.5, 0.5], y),
                corner(D, [0.25, 0.875], y),
            ],
            groups: vec!["side".into()],
            material: Some("blue".into()),
        },
    ]
}

fn cyclic_eq<T: PartialEq>(a: &[T; 3], b: &[T; 3]) -> bool {
    (0..3).any(|offset| (0..3).all(|i| a[i] == b[(i + offset) % 3]))
}

fn assert_positions(actual: &[[[f64; 3]; 3]]) {
    assert_eq!(actual.len(), TRIANGLES.len());
    for expected in TRIANGLES {
        assert_eq!(
            actual.iter().filter(|t| cyclic_eq(t, &expected)).count(),
            1,
            "missing, duplicated, or reversed triangle: {expected:?}"
        );
    }
}

fn mesh_positions(mesh: &Mesh) -> Vec<[[f64; 3]; 3]> {
    mesh.triangles
        .iter()
        .map(|t| t.map(|i| mesh.vertices[i as usize]))
        .collect()
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-obj-mtl-corner-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn export_fixture(path: &Path) -> String {
    let mesh = read_file(INPUT, &|| false).unwrap();
    let report = export_obj(path, &[Tree::single(Value::Mesh(Arc::new(mesh)))]).unwrap();
    assert_eq!(report.triangles, 2);
    fs::read_to_string(path).unwrap()
}

#[test]
fn reference_fixture_has_independent_indices_and_materials() {
    assert_eq!(reference_faces(OBJ), expected_faces());
    assert_eq!(diffuse_colors(MTL), expected_colors());
    assert!(OBJ.lines().any(|line| line == "mtllib corners.mtl"));
}

#[test]
fn native_import_keeps_positions_and_winding_at_face_time() {
    let mesh = read_file(INPUT, &|| false).unwrap();
    assert_positions(&mesh_positions(&mesh));
    // Exercise both signs and all four standard corner-token forms without
    // imposing a vertex-welding policy or claiming attributes are retained.
    let variants = [
        ("1/3/1 2/1/1 3/2/1", "-3/-1/-1 -4/-2/-1 -1/-4/-1"),
        ("1/3 2/1 3/2", "-3/-1 -4/-2 -1/-4"),
        ("1//1 2//1 3//1", "-3//-1 -4//-1 -1//-1"),
        ("1 2 3", "-3 -4 -1"),
        ("1/3/1 2/1/1 3/2/1", "2/5/2 1/4/2 4/2/2"),
    ];
    for (first, second) in variants {
        let input = OBJ
            .replace("1/3/1 2/1/1 3/2/1", first)
            .replace("-3/-1/-1 -4/-2/-1 -1/-4/-1", second);
        let mesh = parse_obj(input.as_bytes(), &|| false).unwrap();
        assert_positions(&mesh_positions(&mesh));
    }
}

#[test]
fn zero_and_out_of_range_position_indices_are_rejected() {
    for bad in ["0/3/1", "6/3/1", "-5/3/1"] {
        let text = OBJ.replace("1/3/1", bad);
        assert!(
            parse_obj(text.as_bytes(), &|| false).is_err(),
            "accepted invalid position index: {bad}"
        );
    }
}

#[test]
fn native_roundtrip_preserves_geometry_independently_of_the_reader() {
    let temp = TempDir::new();
    let path = temp.0.join("roundtrip.obj");
    let text = export_fixture(&path);
    let faces = reference_faces(&text);
    let actual: Vec<_> = faces
        .iter()
        .map(|f| std::array::from_fn(|i| f.corners[i].position))
        .collect();
    assert_positions(&actual);
    let mesh = read_file(path.to_str().unwrap(), &|| false).unwrap();
    assert_positions(&mesh_positions(&mesh));
}

#[test]
#[ignore = "Mesh is geometry-only; enable after corner/group/material transport exists"]
fn full_corner_group_and_material_roundtrip_acceptance() {
    let temp = TempDir::new();
    let path = temp.0.join("roundtrip.obj");
    let text = export_fixture(&path);
    let actual = reference_faces(&text);
    assert_eq!(actual.len(), 2);
    for expected in expected_faces() {
        assert!(
            actual.iter().any(|face| {
                cyclic_eq(&face.corners, &expected.corners)
                    && face.groups == expected.groups
                    && face.material == expected.material
            }),
            "lost a corner attribute, group, or material: {expected:?}"
        );
    }
    let mut colors = BTreeMap::new();
    for library in text.lines().filter_map(|line| line.strip_prefix("mtllib ")) {
        for name in library.split_whitespace() {
            // This controlled fixture only accepts sibling MTL files.
            let relative = Path::new(name);
            assert_eq!(relative.components().count(), 1);
            assert!(matches!(
                relative.components().next(),
                Some(std::path::Component::Normal(_))
            ));
            let content = fs::read_to_string(temp.0.join(relative)).unwrap();
            colors.extend(diffuse_colors(&content));
        }
    }
    assert_eq!(colors, expected_colors());
}
