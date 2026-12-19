use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, ExportProduct, StepExportProductMetadata, StepHeader, StepOccurrenceFields,
    StepProductFields, box_solid, measure, step_export_products,
    step_export_products_with_metadata, step_import, step_read_product_metadata, step_validate,
};

fn translation(x: f64) -> [[f64; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [x, 0., 0., 1.],
    ]
}

fn fields(id: &str, revision: &str) -> StepProductFields {
    StepProductFields {
        product_id: id.into(),
        description: Some("取付用 'bracket'".into()),
        formation_id: revision.into(),
        formation_description: Some(String::new()),
        definition_id: "design-model".into(),
        definition_description: None,
    }
}

fn occurrence(id: &str, designator: &str) -> StepOccurrenceFields {
    StepOccurrenceFields {
        id: id.into(),
        description: Some("Assembly station".into()),
        reference_designator: Some(designator.into()),
    }
}

#[test]
fn metadata_and_nested_repeated_assemblies_round_trip() {
    let first = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    let second = box_solid(Vec3::ZERO, Vec3::new(2., 3., 4.)).unwrap();
    let products = [
        ExportProduct {
            name: "Frame".into(),
            bodies: vec![],
            children: vec![
                (1, translation(10.), "Module".into()),
                (1, translation(50.), "Module".into()),
                (3, translation(-8.), "".into()),
            ],
        },
        ExportProduct {
            name: "Subassembly".into(),
            bodies: vec![],
            children: vec![(2, translation(3.), "Bracket".into())],
        },
        ExportProduct {
            name: "Bracket".into(),
            bodies: vec![ExportBody {
                name: "Red body".into(),
                body: &first,
                color: Some([1., 0., 0.]),
            }],
            children: vec![],
        },
        ExportProduct {
            name: "Bracket".into(),
            bodies: vec![ExportBody {
                name: "Blue body".into(),
                body: &second,
                color: Some([0., 0., 1.]),
            }],
            children: vec![],
        },
    ];
    let metadata = [
        StepExportProductMetadata {
            fields: fields("ASM-1", "C"),
            occurrences: vec![
                occurrence("module-001", "L"),
                occurrence("module-002", "R"),
                occurrence("bracket-003", "S"),
            ],
        },
        StepExportProductMetadata {
            fields: fields("SUB-1", "A"),
            occurrences: vec![occurrence("bracket-001", "B")],
        },
        StepExportProductMetadata {
            fields: fields("PART-17", "B"),
            occurrences: vec![],
        },
        StepExportProductMetadata {
            fields: fields("PART-18", "D"),
            occurrences: vec![],
        },
    ];
    let text = step_export_products_with_metadata(&products, 0, &StepHeader::default(), &metadata)
        .unwrap();
    step_validate(&text).unwrap();
    assert!(text.contains("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"));
    assert!(text.contains("SI_UNIT(.MILLI.,.METRE.)"));
    assert_eq!(text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE").count(), 4);

    let labels = step_read_product_metadata(&text).unwrap();
    assert_eq!(labels.products.len(), 4);
    assert_eq!(labels.occurrences.len(), 4);
    for (i, record) in labels.products.iter().enumerate() {
        assert_eq!(record.fields, metadata[i].fields);
        assert_eq!(record.name, products[i].name);
    }
    let definition = |i: usize| labels.products[i].definition_entity;
    let expected = [(0, 1), (0, 1), (0, 3), (1, 2)];
    let mut recovered = metadata.clone();
    for (i, row) in recovered.iter_mut().enumerate() {
        row.fields = labels.products[i].fields.clone();
        row.occurrences.clear();
    }
    for (i, (parent, child)) in expected.into_iter().enumerate() {
        let o = &labels.occurrences[i];
        assert_eq!(o.parent_definition, definition(parent));
        assert_eq!(o.child_definition, definition(child));
        let slot = recovered[parent].occurrences.len();
        assert_eq!(o.fields, metadata[parent].occurrences[slot]);
        assert_eq!(o.name, products[parent].children[slot].2);
        recovered[parent].occurrences.push(o.fields.clone());
    }
    assert_ne!(definition(2), definition(3)); // identical display name is not identity
    assert_eq!(recovered, metadata);

    // Re-export the recovered fields with the original part-local bodies and placements.
    // Imported Body geometry is already world-placed; this is not a flattened body export.
    let again =
        step_export_products_with_metadata(&products, 0, &StepHeader::default(), &recovered)
            .unwrap();
    let reread = step_read_product_metadata(&again).unwrap();
    assert_eq!(reread.products.len(), labels.products.len());
    assert_eq!(reread.occurrences.len(), labels.occurrences.len());
    for (a, b) in reread.products.iter().zip(&labels.products) {
        assert_eq!(a.fields, b.fields);
        assert_eq!(a.name, b.name);
    }
    for (i, (parent, child)) in expected.into_iter().enumerate() {
        let o = &reread.occurrences[i];
        assert_eq!(
            o.parent_definition,
            reread.products[parent].definition_entity
        );
        assert_eq!(o.child_definition, reread.products[child].definition_entity);
        assert_eq!(o.fields, labels.occurrences[i].fields);
        assert_eq!(o.name, labels.occurrences[i].name);
    }

    for file in [&text, &again] {
        let import = step_import(file).unwrap();
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(import.tree.len(), 1);
        let root = &import.tree[0];
        assert_eq!(root.name, "Frame");
        assert_eq!(root.children.len(), 3);
        assert_eq!(root.children[0].children.len(), 1);
        assert_eq!(root.children[1].children.len(), 1);
        assert_eq!(root.children[0].transform, translation(10.));
        assert_eq!(root.children[1].transform, translation(50.));
        assert_eq!(root.children[1].children[0].transform, translation(3.));
        assert_eq!(import.bodies.len(), 3);
        for (b, (x, volume, color)) in import.bodies.iter().zip([
            (13., 30., [1., 0., 0.]),
            (53., 30., [1., 0., 0.]),
            (-8., 24., [0., 0., 1.]),
        ]) {
            let m = measure(&b.body).unwrap();
            assert!(b.closed && b.file_faces == 6);
            assert!((m.volume - volume).abs() < 1e-8);
            assert!((m.bbox.min.x - x).abs() < 1e-8);
            assert_eq!(b.color, Some(color));
        }
        assert_eq!(import.bodies[0].source_item, import.bodies[1].source_item);
        assert_eq!(import.bodies[2].instance.as_deref(), Some("S"));
    }
}

// Hand-authored AP214-style Part 21 metadata. No shape geometry is required by
// the metadata reader; independent expected values detect shared writer bugs.
const AP214: &str = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('metadata test'),'2;1');
FILE_NAME('metadata.step','2026-12-07T00:00:00',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=APPLICATION_CONTEXT('automotive design');
#2=PRODUCT_CONTEXT('',#1,'mechanical');
#3=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');
#4=PRODUCT('A-001','Same display',$,(#2));
#5=PRODUCT_DEFINITION_FORMATION('Rev A','',#4);
#6=PRODUCT_DEFINITION('design',$,#5,#3);
#7=PRODUCT('B-002','Same display','description',(#2));
#8=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('Rev B',$,#7,.NOT_KNOWN.);
#9=PRODUCT_DEFINITION('design','released',#8,#3);
#10=NEXT_ASSEMBLY_USAGE_OCCURRENCE('usage-1','',$,#6,#9,'Station A');
#11=NEXT_ASSEMBLY_USAGE_OCCURRENCE('usage-2','spare','',#6,#9,$);
ENDSEC;
END-ISO-10303-21;";

#[test]
fn reads_ap214_authored_fields_and_distinguishes_null_from_empty() {
    let m = step_read_product_metadata(AP214).unwrap();
    assert_eq!(m.products.len(), 2);
    assert_eq!(m.products[0].definition_entity, 6);
    assert_eq!(m.products[0].product_entity, 4);
    assert_eq!(m.products[0].fields.product_id, "A-001");
    assert_eq!(m.products[0].fields.description, None);
    assert_eq!(
        m.products[0].fields.formation_description.as_deref(),
        Some("")
    );
    assert_eq!(m.products[1].fields.formation_id, "Rev B");
    assert_eq!(
        m.products[1].fields.definition_description.as_deref(),
        Some("released")
    );
    assert_eq!(m.occurrences[0].name, "");
    assert_eq!(m.occurrences[0].parent_definition, 6);
    assert_eq!(m.occurrences[0].child_definition, 9);
    assert_eq!(
        m.occurrences[0].fields.reference_designator.as_deref(),
        Some("Station A")
    );
    assert_eq!(m.occurrences[1].fields.reference_designator, None);
    assert_eq!(m.occurrences[1].fields.description.as_deref(), Some(""));
}

#[test]
fn malformed_metadata_references_are_not_silently_dropped() {
    for text in [
        AP214.replace("#6,#9,'Station A'", "#6,#99,'Station A'"),
        AP214.replace("'Rev A','',#4", "'Rev A','',#99"),
        AP214.replace("'A-001','Same display',$", "'A-001','Same display',42"),
        AP214.replace("#11=NEXT_ASSEMBLY", "#10=NEXT_ASSEMBLY"),
    ] {
        assert!(step_read_product_metadata(&text).is_err());
    }
}

#[test]
fn rejects_misaligned_metadata_and_nonrigid_placements() {
    let b = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    let mut products = [
        ExportProduct {
            name: "Assembly".into(),
            bodies: vec![],
            children: vec![(1, translation(1.), "slot".into())],
        },
        ExportProduct {
            name: "Part".into(),
            bodies: vec![ExportBody {
                name: "Body".into(),
                body: &b,
                color: None,
            }],
            children: vec![],
        },
    ];
    let header = StepHeader::default();
    let mut metadata = [
        StepExportProductMetadata {
            fields: fields("A", "1"),
            occurrences: vec![occurrence("first", "S1")],
        },
        StepExportProductMetadata {
            fields: fields("B", "1"),
            occurrences: vec![],
        },
    ];
    assert!(step_export_products_with_metadata(&products, 0, &header, &metadata[..1]).is_err());
    metadata[0].occurrences.clear();
    assert!(step_export_products_with_metadata(&products, 0, &header, &metadata).is_err());
    metadata[0].occurrences.push(occurrence("first", "S1"));
    metadata[1].fields.description = Some("a\nb".into());
    assert!(step_export_products_with_metadata(&products, 0, &header, &metadata).is_err());
    metadata[1].fields.description = None;
    for (column, row, value) in [(2, 2, 2.), (2, 0, 0.1), (0, 3, 0.1), (3, 3, 2.)] {
        let mut bad = translation(1.);
        bad[column][row] = value;
        products[0].children[0].1 = bad;
        assert!(step_export_products(&products, 0, &header).is_err());
        assert!(step_export_products_with_metadata(&products, 0, &header, &metadata).is_err());
    }
}

#[test]
fn reused_nested_part_composes_parent_and_child_in_noncommuting_order() {
    let shape = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    // STEP placements are column-major, translations in millimetres.
    let child = [
        [0., 0., -1., 0.],
        [0., 1., 0., 0.],
        [1., 0., 0., 0.],
        [7., 11., 13., 1.],
    ]; // Ry(+90) then translation.
    let parent_rotated = [
        [0., 1., 0., 0.],
        [-1., 0., 0., 0.],
        [0., 0., 1., 0.],
        [100., 20., 30., 1.],
    ]; // Rz(+90) then translation.
    let parent_plain = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [-100., 20., 30., 1.],
    ];
    let products = [
        ExportProduct {
            name: "Assembly".into(),
            bodies: vec![],
            children: vec![
                (1, parent_rotated, "Turned occurrence".into()),
                (1, parent_plain, "Plain occurrence".into()),
            ],
        },
        ExportProduct {
            name: "Shared module".into(),
            bodies: vec![],
            children: vec![(2, child, "Part usage".into())],
        },
        ExportProduct {
            name: "Asymmetric part".into(),
            children: vec![],
            bodies: vec![ExportBody {
                name: "Local block".into(),
                body: &shape,
                color: None,
            }],
        },
    ];
    let bytes = step_export_products(&products, 0, &StepHeader::default()).unwrap();
    step_validate(&bytes).unwrap();
    let imported = nodes::kernel_bridge::step_import_document(&bytes, &|| false).unwrap();
    let [root] = imported.tree.as_slice() else {
        panic!("one assembly root")
    };
    assert_eq!(root.name, "Assembly");
    assert!(root.bodies.is_empty());
    let [p1, p2] = root.children.as_slice() else {
        panic!("two distinct assembly occurrences")
    };
    let near_mat = |actual: [[f64; 4]; 4], expected: [[f64; 4]; 4]| {
        assert!(
            actual
                .into_iter()
                .flatten()
                .zip(expected.into_iter().flatten())
                .all(|(x, y)| (x - y).abs() < 1e-10)
        );
    };
    assert_eq!(imported.bodies.len(), 2);
    let mut source_ids = Vec::new();
    let mut body_indices = Vec::new();
    // Independent coordinates: P1(C(x,y,z))=(89−y,27+z,43−x),
    // P2(C(x,y,z))=(−93+z,31+y,43−x). A reversed order keeps
    // volume but places the first origin at (37,31,−87).
    for (parent, transform, lo, hi) in [
        (
            p1,
            parent_rotated,
            Vec3::new(86., 27., 41.),
            Vec3::new(89., 32., 43.),
        ),
        (
            p2,
            parent_plain,
            Vec3::new(-93., 31., 41.),
            Vec3::new(-88., 34., 43.),
        ),
    ] {
        near_mat(parent.transform, transform);
        assert!(parent.bodies.is_empty());
        let [leaf] = parent.children.as_slice() else {
            panic!("one part occurrence")
        };
        near_mat(leaf.transform, child);
        assert!(leaf.children.is_empty());
        let [idx] = leaf.bodies.as_slice() else {
            panic!("one world-placed part")
        };
        let b = &imported.bodies[*idx];
        assert!(b.closed && !b.body.is_mesh() && b.file_faces == 6);
        let v = measure(&b.body).unwrap();
        assert!((v.volume - 30.).abs() < 1e-8);
        assert!(
            v.bbox.min.dist(lo) < 1e-8 && v.bbox.max.dist(hi) < 1e-8,
            "world-placement order: {:?}",
            v.bbox
        );
        body_indices.push(*idx);
        source_ids.push(b.source_item);
    }
    assert_ne!(body_indices[0], body_indices[1]);
    assert_eq!(
        source_ids[0], source_ids[1],
        "both occurrences reuse the same source geometry"
    );
}
