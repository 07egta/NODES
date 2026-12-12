//! Signed-axis exchange regression: no scale/unit/codec changes.
//! 3MF Core 1.4 sections 3.1, 3.3 and 4.1:
//! https://github.com/3MFConsortium/spec_core/blob/master/3MF%20Core%20Specification.md

use nodes::export_3dm::encode_meshes;
use nodes::import::{parse_3dm, parse_3mf};
use nodes::model::Mesh;
use nodes::stl_export::{encode_3mf, encode_ply, zip_stored};

// Four identifiable landmarks, off origin, unequal axis lengths (2, 3, 5).
// The signed tetrahedron determinant has magnitude 30, volume 5.
const SOURCE: [[f64; 3]; 4] = [
    [-7., 11., 19.],
    [-5., 11., 19.],
    [-7., 14., 19.],
    [-7., 11., 24.],
];
const TRANSLATION: [f64; 3] = [101., 211., 307.];
const PERMUTATIONS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
// Hand-authored geometry; not produced by the NODES mesh/3MF encoder.
// The same object is instantiated with each of the 48 signed axis maps.
const MODEL: &str = r#"<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" unit="millimeter">
<resources><object id="1" type="model"><mesh><vertices>
<vertex x="-7" y="11" z="19"/><vertex x="-5" y="11" z="19"/>
<vertex x="-7" y="14" z="19"/><vertex x="-7" y="11" z="24"/>
</vertices><triangles>
<triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/>
<triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/>
</triangles></mesh></object></resources>
<build><item objectid="1" transform="AXIS_MATRIX"/></build></model>"#;

fn signs(mask: u8) -> [f64; 3] {
    std::array::from_fn(|axis| if mask & (1 << axis) == 0 { 1. } else { -1. })
}

fn package(permutation: [usize; 3], sign: [f64; 3]) -> Vec<u8> {
    // 3MF serializes the first three columns of a row-vector affine matrix.
    let mut rows = [[0.; 3]; 4];
    for (destination, source) in permutation.into_iter().enumerate() {
        rows[source][destination] = sign[destination];
    }
    rows[3] = TRANSLATION;
    let matrix = rows
        .into_iter()
        .flatten()
        .map(|value| value.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let xml = MODEL.replace("AXIS_MATRIX", &matrix);
    zip_stored(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        ("3D/3dmodel.model", xml.as_bytes()),
    ])
    .unwrap()
}

// Independent landmark oracle: no production transform or matrix multiplication.
fn expected(permutation: [usize; 3], sign: [f64; 3]) -> [[f64; 3]; 4] {
    SOURCE.map(|point| {
        std::array::from_fn(|axis| sign[axis] * point[permutation[axis]] + TRANSLATION[axis])
    })
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn triple(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    a[0] * (b[1] * c[2] - b[2] * c[1])
        + a[1] * (b[2] * c[0] - b[0] * c[2])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}

// Match absolute coordinates, not just bounds, centroid or unsigned volume.
// Match faces by their opposite landmark, tolerating reindexing/cyclic rotations.
// Every face must point away from the fourth vertex; a reflection without
// winding correction fails even when all four positions are correct.
fn assert_tetra(mesh: &Mesh, points: [[f64; 3]; 4]) {
    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(mesh.triangles.len(), 4);
    let mut seen_vertices = [false; 4];
    let labels: Vec<usize> = mesh
        .vertices
        .iter()
        .map(|point| {
            let label = points
                .iter()
                .position(|expected| expected == point)
                .unwrap_or_else(|| panic!("unexpected landmark {point:?}; expected {points:?}"));
            assert!(!seen_vertices[label], "duplicate landmark {point:?}");
            seen_vertices[label] = true;
            label
        })
        .collect();
    let mut seen_faces = [false; 4];
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|index| labels[index as usize]);
        assert!(a != b && b != c && a != c);
        let opposite = (0..4).find(|&i| i != a && i != b && i != c).unwrap();
        assert!(!seen_faces[opposite], "duplicate face");
        seen_faces[opposite] = true;
        let orientation = triple(
            sub(points[b], points[a]),
            sub(points[c], points[a]),
            sub(points[opposite], points[a]),
        );
        assert_eq!(orientation, -30., "face {triangle:?} must face outward");
    }
    assert!(seen_faces.into_iter().all(|seen| seen));
}

#[test]
fn core_3mf_all_48_signed_axis_maps_keep_landmarks_and_outward_faces() {
    let mut proper = 0;
    let mut reflected = 0;
    for permutation in PERMUTATIONS {
        for mask in 0..8 {
            let sign = signs(mask);
            let points = expected(permutation, sign);
            let determinant = triple(
                sub(points[1], points[0]),
                sub(points[2], points[0]),
                sub(points[3], points[0]),
            );
            assert_eq!(determinant.abs(), 30.);
            if determinant > 0. {
                proper += 1;
            } else {
                reflected += 1;
            }
            let input = package(permutation, sign);
            let mesh = parse_3mf(&input, &|| false).unwrap();
            assert_tetra(&mesh, points);
            // Export baked world coordinates, then reimport without a second
            // placement. The analytic oracle catches any net double transform.
            let output = encode_3mf(std::slice::from_ref(&mesh)).unwrap();
            assert_tetra(&parse_3mf(&output, &|| false).unwrap(), points);
        }
    }
    assert_eq!((proper, reflected), (24, 24));
}

// Independent reader for the current uncolored binary PLY writer's documented
// XYZ (double LE) and triangle (uchar count, uint LE indices) record layout.
// PLY import is not present in this main; do not claim a PLY round trip.
fn read_ply_axis_fixture(bytes: &[u8]) -> Mesh {
    let marker = b"end_header\n";
    let header_start = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap();
    let end = header_start + marker.len();
    let header = std::str::from_utf8(&bytes[..end]).unwrap();
    assert!(header.starts_with("ply\nformat binary_little_endian 1.0\n"));
    for layout in [
        "element vertex 4\nproperty double x\nproperty double y\nproperty double z\n",
        "element face 4\nproperty list uchar uint vertex_indices\n",
    ] {
        assert!(header.contains(layout));
    }
    let data = &bytes[end..];
    assert_eq!(data.len(), 4 * 24 + 4 * 13);
    let vertices = data[..96]
        .as_chunks::<24>()
        .0
        .iter()
        .map(|record| {
            std::array::from_fn(|axis| {
                let start = axis * 8;
                f64::from_le_bytes(record[start..start + 8].try_into().unwrap())
            })
        })
        .collect();
    let triangles = data[96..]
        .as_chunks::<13>()
        .0
        .iter()
        .map(|record| {
            assert_eq!(record[0], 3);
            std::array::from_fn(|axis| {
                let start = 1 + axis * 4;
                u32::from_le_bytes(record[start..start + 4].try_into().unwrap())
            })
        })
        .collect();
    Mesh {
        vertices,
        triangles,
    }
}

#[test]
fn signed_axis_world_coordinates_survive_ply_export_and_3dm_mesh_roundtrip() {
    // For each permutation, test two opposite determinant signs.
    // This is not an external Rhino/openNURBS interoperability measurement.
    for permutation in PERMUTATIONS {
        for mask in [0, 1] {
            let sign = signs(mask);
            let points = expected(permutation, sign);
            let mesh = parse_3mf(&package(permutation, sign), &|| false).unwrap();
            let ply = encode_ply(std::slice::from_ref(&mesh), false).unwrap();
            assert_tetra(&read_ply_axis_fixture(&ply), points);
            let (rhino, warnings) = encode_meshes(std::slice::from_ref(&mesh)).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            assert_tetra(&parse_3dm(&rhino, &|| false).unwrap(), points);
        }
    }
}
