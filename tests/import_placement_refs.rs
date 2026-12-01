use nodes::{
    import::{parse_3mf, place},
    model::Mesh,
    stl_export::zip_stored,
};

fn accepted_indexed_mesh() -> Mesh {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
    let model = r#"<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" type="model"><mesh><vertices><vertex x="10" y="20" z="30"/><vertex x="12" y="20" z="30"/><vertex x="10" y="24" z="30"/><vertex x="10" y="20" z="36"/><vertex x="1000" y="-2000" z="-3000"/></vertices><triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/><triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/></triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#;
    let bytes = zip_stored(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", model.as_bytes()),
    ])
    .unwrap();
    parse_3mf(&bytes, &|| false).unwrap()
}

fn face_bounds(mesh: &Mesh) -> [[f64; 3]; 2] {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &index in mesh.triangles.iter().flatten() {
        for (axis, &x) in mesh.vertices[index as usize].iter().enumerate() {
            lo[axis] = lo[axis].min(x);
            hi[axis] = hi[axis].max(x);
        }
    }
    [lo, hi]
}

#[test]
fn imported_faces_center_and_rest_on_bed_without_dropping_unreferenced_vertex() {
    let original = accepted_indexed_mesh();
    assert_eq!((original.vertices.len(), original.triangles.len()), (5, 4));
    assert_eq!(face_bounds(&original), [[10., 20., 30.], [12., 24., 36.]]);
    for (center, bed, expected_bounds, unused) in [
        (
            false,
            false,
            [[10., 20., 30.], [12., 24., 36.]],
            [1000., -2000., -3000.],
        ),
        (
            true,
            false,
            [[-1., -2., 30.], [1., 2., 36.]],
            [989., -2022., -3000.],
        ),
        (
            false,
            true,
            [[10., 20., 0.], [12., 24., 6.]],
            [1000., -2000., -3030.],
        ),
        (
            true,
            true,
            [[-1., -2., 0.], [1., 2., 6.]],
            [989., -2022., -3030.],
        ),
    ] {
        let mut mesh = original.clone();
        place(&mut mesh, 1., center, bed).unwrap();
        assert_eq!(face_bounds(&mesh), expected_bounds);
        assert_eq!(mesh.triangles, original.triangles);
        assert_eq!(mesh.vertices.len(), 5);
        assert_eq!(mesh.vertices[4], unused);
    }

    let mut scaled = original.clone();
    place(&mut scaled, 2., true, true).unwrap();
    assert_eq!(face_bounds(&scaled), [[-2., -4., 0.], [2., 4., 12.]]);
}

#[test]
fn placement_guards_indices_all_coordinates_and_atomic_failure() {
    let original = accepted_indexed_mesh();
    let mut invalid = original.clone();
    invalid.triangles[0][0] = u32::MAX;
    let before = invalid.clone();
    assert!(place(&mut invalid, 2., true, true).is_err());
    assert_eq!(invalid, before);

    let mut big = original.clone();
    big.vertices[4][0] = -1.0e9;
    let before = big.clone();
    assert!(place(&mut big, 1., true, true).is_err());
    assert_eq!(big, before);

    let mut loose_points = Mesh {
        vertices: vec![[10., 20., 30.], [12., 24., 36.]],
        triangles: vec![],
    };
    place(&mut loose_points, 2., true, true).unwrap();
    assert_eq!(loose_points.vertices, [[-2., -4., 0.], [2., 4., 12.]]);
}
