//! 3MF Core XML numeric attributes collapse XML whitespace at their edges.
use nodes::import::parse_3mf;
use nodes::stl_export::zip_stored;

const REL: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="main" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
const CT: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;

fn model(id: &str, build_id: &str, vertex_x: &str, index: &str) -> String {
    format!(
        r#"<model unit="centimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
<resources><object id="{id}" type="model"><mesh><vertices>
<vertex x="0" y="0" z="0"/><vertex x="{vertex_x}" y="0" z="0"/>
<vertex x="0" y="3" z="0"/><vertex x="0" y="0" z="4"/>
</vertices><triangles><triangle v1="0" v2="{index}" v3="1"/><triangle v1="0" v2="1" v3="3"/>
<triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/>
</triangles></mesh></object></resources>
<build><item objectid="{build_id}" transform="-1 0 0 0 1 0 0 0 1 12 -2 1"/></build></model>"#,
    )
}

fn archive(model_xml: &str) -> Vec<u8> {
    zip_stored(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", REL.as_bytes()),
        ("3D/3dmodel.model", model_xml.as_bytes()),
    ])
    .unwrap()
}

#[test]
fn xml_padded_coordinate_is_the_same_3mf_geometry() {
    let control = parse_3mf(&archive(&model("1", "1", "2", "2")), &|| false).unwrap();
    let parsed = parse_3mf(&archive(&model("1", "1", " 2E+0&#x9;&#xD;", "2")), &|| {
        false
    })
    .unwrap();
    assert_eq!(parsed.vertices, control.vertices);
    assert_eq!(parsed.triangles, control.triangles);
    assert_eq!(parsed.vertices[1], [100., -20., 10.]);
    assert_eq!(parsed.triangles[0], [0, 1, 2]); // mirror preserved right-handed orientation
}

#[test]
fn xml_padded_resource_references_and_index_are_the_same_3mf_geometry() {
    let control = parse_3mf(&archive(&model("1", "1", "2", "2")), &|| false).unwrap();
    let parsed = parse_3mf(
        &archive(&model("&#x9; 1 ", " 1&#xA;", "2", " 2&#xD;")),
        &|| false,
    )
    .unwrap();
    assert_eq!(parsed.vertices, control.vertices);
    assert_eq!(parsed.triangles, control.triangles);
}

#[test]
fn accepting_outer_xml_padding_still_rejects_invalid_numeric_tokens() {
    for x in [" 1 2 ", " 2&#xA0;", " NaN ", " Inf ", " 1E+150 "] {
        assert!(
            parse_3mf(&archive(&model("1", "1", x, "2")), &|| false).is_err(),
            "{x}"
        );
    }
    for id in [" ", " 0 ", " 1&#xA0; ", " 1 1 ", " 4294967296 "] {
        assert!(
            parse_3mf(&archive(&model(id, "1", "2", "2")), &|| false).is_err(),
            "{id}"
        );
    }
    assert!(parse_3mf(&archive(&model("1", " 3 ", "2", "2")), &|| false).is_err());
    assert!(parse_3mf(&archive(&model("1", " 1 ", "2", " 4 ")), &|| false).is_err());
}
