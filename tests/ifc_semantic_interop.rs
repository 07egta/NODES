use solidcraft_kernel::ifc::{PropertyValue, parse_ifc4};

const IFC: &str = include_str!("fixtures/interop/semantic-box.ifc");

#[test]
fn ifc4_independent_dimensions_placement_hierarchy_and_properties() {
    let doc = parse_ifc4(IFC).unwrap();
    assert_eq!(doc.schema, "IFC4");
    assert_eq!(doc.length_unit_mm, Some(10.));
    assert_eq!(doc.objects.len(), 9);
    let wall = &doc.objects[&15];
    assert_eq!(wall.global_id, "0000000000000000000006");
    assert_eq!(wall.name.as_deref(), Some("Wall"));
    assert_eq!(wall.parent, Some(13));
    assert_eq!(doc.objects[&14].parent, Some(13));
    assert_eq!(doc.objects[&13].parent, Some(12));
    assert_eq!(doc.objects[&12].parent, Some(11));
    assert_eq!(doc.objects[&11].parent, Some(10));
    // Building rotated 90 degrees: (10,20) -> (-20,10) centimetres.
    assert_eq!(wall.frame.unwrap().origin_mm, [800., 2100., 3000.]);
    let prism = wall.rectangular_extrusion.as_ref().unwrap();
    assert_eq!(prism.dimensions_mm, [4000., 200., 2500.]);
    assert_eq!(prism.corners_mm[0], [900., 100., 3000.]);
    assert_eq!(prism.corners_mm[6], [700., 4100., 5500.]);
    assert_eq!(wall.property_sets, vec![61]);
    let nominal = doc.property_sets[&61].properties[&60].nominal.as_ref().unwrap();
    assert!(
        matches!(nominal, PropertyValue::Typed(kind, value) if kind == "IFCLABEL" && matches!(value.as_ref(), PropertyValue::Text(text) if text == "EI60"))
    );
    assert_eq!(doc.other_entity_types["IFCDOOR"], 1);
    assert!(doc.diagnostics.iter().any(|d| d.contains("#24")));
    assert_eq!(doc.original_source(), IFC);
    let reparsed = parse_ifc4(doc.original_source()).unwrap();
    assert_eq!(
        serde_json::to_value(&doc).unwrap(),
        serde_json::to_value(&reparsed).unwrap()
    );
}

#[test]
fn ifc4_unsupported_geometry_and_unit_never_become_a_box() {
    let unsupported = IFC.replace("IFCRECTANGLEPROFILEDEF", "IFCCIRCLEPROFILEDEF");
    let doc = parse_ifc4(&unsupported).unwrap();
    assert!(doc.objects[&15].rectangular_extrusion.is_none());
    assert!(doc.diagnostics.iter().any(|d| d.contains("#15")));
    assert_eq!(doc.original_source(), unsupported);
    let no_unit = IFC.replace(".CENTI.", ".UNKNOWN.");
    let doc = parse_ifc4(&no_unit).unwrap();
    assert_eq!(doc.length_unit_mm, None);
    assert!(doc.objects[&15].frame.is_none());
    assert!(doc.objects[&15].rectangular_extrusion.is_none());
}

#[test]
fn ifc4_rejects_duplicate_ids_hierarchy_cycles_and_other_schema() {
    let duplicate = IFC.replace("#41=IFCDIRECTION", "#40=IFCDIRECTION");
    let cycle = IFC.replace("#10,(#11)", "#13,(#11)");
    for invalid in [
        duplicate,
        cycle,
        IFC.replace("('IFC4')", "('IFC2X3')"),
        IFC.replace("#13,(#14)", "#999,(#14)"),
    ] {
        assert!(parse_ifc4(&invalid).is_err());
    }
    let placement_cycle = IFC.replace("#30=IFCLOCALPLACEMENT($,", "#30=IFCLOCALPLACEMENT(#33,");
    let doc = parse_ifc4(&placement_cycle).unwrap();
    assert!(doc.objects[&15].frame.is_none());
    assert!(doc.objects[&15].rectangular_extrusion.is_none());
}

#[test]
fn ifc4_honors_existing_kernel_cancellation_watch() {
    use solidcraft_kernel::watch::{Watch, watching};
    use std::sync::Arc;
    struct Stop;
    impl Watch for Stop {
        fn cancelled(&self) -> bool {
            true
        }
        fn progress(&self, _: &'static str, _: usize, _: usize) {}
    }
    assert!(watching(Arc::new(Stop), || parse_ifc4(IFC)).is_err());
}
