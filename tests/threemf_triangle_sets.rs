use nodes::import::parse_3mf;
use nodes::mesh_fabrication::signed_volume;
use nodes::stl_export::zip_stored;

const TRI: &str = "http://schemas.microsoft.com/3dmanufacturing/trianglesets/2021/07";
const REL: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="main" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
const CT: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
const SELECTION: &str = r#"<t:trianglesets><t:triangleset name="Tagged faces" identifier="t:selection">
<t:ref index="0"/><t:refrange startindex="2" endindex="3"/>
</t:triangleset></t:trianglesets>"#;

fn model(prefix: &str, namespace: &str, before: &str, after: &str) -> String {
    let model_prefix = format!("xmlns:{prefix}=\"{namespace}\"");
    format!(
        r#"<model unit="centimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" {model_prefix}>
<resources><object id="1" type="model"><mesh><vertices>
<vertex x="0" y="0" z="0"/><vertex x="2" y="0" z="0"/>
<vertex x="0" y="3" z="0"/><vertex x="0" y="0" z="4"/>
</vertices>{before}<triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/>
<triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/>
</triangles>{after}</mesh></object></resources>
<build><item objectid="1" transform="-1 0 0 0 1 0 0 0 1 12 2 1"/></build></model>"#,
    )
}

fn package(xml: &str) -> Vec<u8> {
    zip_stored(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", REL.as_bytes()),
        ("3D/3dmodel.model", xml.as_bytes()),
    ])
    .unwrap()
}

#[test]
fn optional_face_selection_does_not_change_the_placed_mesh() {
    let plain = parse_3mf(&package(&model("t", TRI, "", "")), &|| false).unwrap();
    for (prefix, selection) in [
        ("t", SELECTION.to_string()),
        ("s", SELECTION.replace("t:", "s:")),
    ] {
        let file = model(prefix, TRI, "", &selection);
        let grouped = parse_3mf(&package(&file), &|| false).unwrap();
        assert_eq!(grouped, plain);
        assert_eq!(grouped.vertices[1], [100., 20., 10.]);
        assert_eq!(grouped.triangles[0], [0, 1, 2]);
        assert!((signed_volume(&grouped, &|| false).unwrap() - 4000.).abs() < 1e-9);
    }
}

#[test]
fn only_optional_and_well_placed_triangle_sets_are_accepted() {
    let good = model("t", TRI, "", SELECTION);
    let outside_core = good.replace("<model ", "<model requiredextensions=\"t\" ");
    let unknown_ns = model("t", "http://example.invalid/trianglesets", "", SELECTION);
    let wrong_order = model("t", TRI, SELECTION, "");
    let duplicate = model("t", TRI, "", &format!("{SELECTION}{SELECTION}"));
    let non_selection = good.replace("<t:ref index=\"0\"/>", "<t:vertex x=\"12\"/>");
    let bad_ref = good.replace("index=\"0\"", "index=\"4\"");
    let reversed = good.replace("startindex=\"2\"", "startindex=\"4\"");
    let extra_attribute = good.replace("<t:ref ", "<t:ref t:unrecognized=\"2\" ");
    for case in [
        outside_core,
        unknown_ns,
        wrong_order,
        duplicate,
        non_selection,
        bad_ref,
        reversed,
        extra_attribute,
    ] {
        assert!(parse_3mf(&package(&case), &|| false).is_err());
    }
    assert!(parse_3mf(&package(&good), &|| true).is_err());
}

#[test]
fn each_mesh_has_its_own_optional_triangle_sets() {
    let one = model("t", TRI, "", SELECTION);
    let object = one
        .split_once("<resources>")
        .unwrap()
        .1
        .split_once("</resources>")
        .unwrap()
        .0;
    let second = object.replacen("id=\"1\"", "id=\"2\"", 1);
    let two = one
        .replace("</resources>", &format!("{second}</resources>"))
        .replace(
            "</build>",
            "<item objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 20 2 1\"/></build>",
        );
    let mesh = parse_3mf(&package(&two), &|| false).unwrap();
    assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (8, 8));
    assert_eq!(mesh.vertices[5], [220., 20., 10.]);
    assert!((signed_volume(&mesh, &|| false).unwrap() - 8000.).abs() < 1e-9);
}
