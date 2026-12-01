use nodes::import::parse_3mf;
use nodes::stl_export::zip_stored;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="main" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/>
</Relationships>"#;

const CONTENT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
</Types>"#;

const GROUP: &str = r#"<metadatagroup><metadata name="vendor:JobRef" preserve="true">試作 &amp; 部品</metadata></metadatagroup>"#;

fn package(object: &str, item: &str) -> Vec<u8> {
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="centimeter" xml:lang="ja-JP" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:vendor="https://example.invalid/three-mf">
<metadata name="Title">Tetra</metadata><resources><object id="1" type="model">{object}
<mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="2" y="0" z="0"/><vertex x="0" y="3" z="0"/><vertex x="0" y="0" z="4"/></vertices>
<triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/><triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/></triangles></mesh>
</object></resources><build><item objectid="1" transform="-1 0 0 0 1 0 0 0 1 12 -2 1">{item}</item></build></model>"#,
    );
    zip_stored(&[
        ("[Content_Types].xml", CONTENT.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        ("3D/3dmodel.model", model.as_bytes()),
    ])
    .unwrap()
}

#[test]
fn core_metadata_groups_leave_placed_mirrored_geometry_unchanged() {
    let control = parse_3mf(&package("", ""), &|| false).unwrap();
    for (object, item) in [(GROUP, ""), ("", GROUP), (GROUP, GROUP)] {
        let mesh = parse_3mf(&package(object, item), &|| false).unwrap();
        assert_eq!(mesh.vertices, control.vertices);
        assert_eq!(mesh.triangles, control.triangles);
    }
    assert_eq!(
        control.vertices,
        vec![
            [120., -20., 10.],
            [100., -20., 10.],
            [120., 10., 10.],
            [120., -20., 50.]
        ]
    );
    assert_eq!(
        control.triangles,
        vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]]
    );
}

#[test]
fn core_metadata_groups_do_not_admit_duplicate_foreign_or_invalid_groups() {
    let repeated = format!("{GROUP}{GROUP}");
    for (object, item) in [
        (repeated.as_str(), ""),
        ("", repeated.as_str()),
        ("<metadatagroup/>", ""),
        ("", "<metadatagroup><metadata/></metadatagroup>"),
        ("", "<metadatagroup><vendor:metadata/></metadatagroup>"),
        ("", "<metadatagroup><mesh/></metadatagroup>"),
        (
            "<metadata name=\"vendor:Before\"><metadatagroup/></metadata>",
            "",
        ),
    ] {
        assert!(parse_3mf(&package(object, item), &|| false).is_err());
    }
}
